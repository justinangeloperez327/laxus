//! Templates (minijinja / Jinja2 syntax) with Laravel-style helpers.
//!
//! Templates live in `resources/views`; `"posts.index"` resolves to
//! `resources/views/posts/index.html`. Available helpers:
//! `route(name, **params)`, `url(path)`, `asset(path)`, `config(key)`,
//! `csrf_field()`, `csrf_token()`, `method_field(m)`, `old(key, default)`,
//! `error(field)`, `session(key)`, `trans(key)`, and the `errors` variable.

use std::path::PathBuf;
use std::sync::{Arc, OnceLock, RwLock};

use axum::extract::FromRequestParts;
use axum::http::request::Parts;
use axum::response::Html;
use minijinja::value::Kwargs;
use minijinja::{Environment, State, Value};

use crate::app::Application;
use crate::config::Config;
use crate::error::{Error, Result};
use crate::http::RouteTable;
use crate::session::Session;
use crate::sync::RwLockExt;
use crate::translation::Translator;

/// Owns the template environment.
pub struct ViewFactory {
    env: RwLock<Environment<'static>>,
    dir: PathBuf,
    reload: bool,
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#x27;")
}

impl ViewFactory {
    pub fn new(
        dir: PathBuf,
        reload: bool,
        routes: Arc<OnceLock<RouteTable>>,
        config: Config,
        translator: Arc<Translator>,
    ) -> Self {
        let mut env = Environment::new();
        env.set_loader(minijinja::path_loader(&dir));
        env.set_trim_blocks(true);
        env.set_lstrip_blocks(true);

        add_url_helpers(&mut env, routes, &config);
        add_request_helpers(&mut env);
        add_trans(&mut env, translator);

        Self {
            env: RwLock::new(env),
            dir,
            reload,
        }
    }

    /// `"posts.index"` → `"posts/index.html"`.
    pub fn template_name(name: &str) -> String {
        if name.ends_with(".html") || name.ends_with(".txt") || name.contains('/') {
            name.to_string()
        } else {
            format!("{}.html", name.replace('.', "/"))
        }
    }

    pub fn exists(&self, name: &str) -> bool {
        self.dir.join(Self::template_name(name)).is_file()
    }

    pub fn dir(&self) -> &PathBuf {
        &self.dir
    }

    /// Renders a template with only the given context.
    pub fn render_template(&self, name: &str, ctx: Value) -> Result<String> {
        if self.reload {
            self.env.write_safe().clear_templates();
        }
        let env = self.env.read_safe();
        let tmpl = env.get_template(&Self::template_name(name))?;
        Ok(tmpl.render(ctx)?)
    }

    /// Renders a template from a string (no file).
    pub fn render_str(&self, source: &str, ctx: Value) -> Result<String> {
        Ok(self.env.read_safe().render_str(source, ctx)?)
    }
}

/// URLs are attribute-escaped but keep their slashes readable.
fn safe_url(url: &str) -> Value {
    Value::from_safe_string(html_escape(url))
}

/// `route`, `url`, `asset` and `config`.
fn add_url_helpers(
    env: &mut Environment<'static>,
    routes: Arc<OnceLock<RouteTable>>,
    config: &Config,
) {
    let app_url = config
        .string("app.url", "")
        .trim_end_matches('/')
        .to_string();
    let asset_url = config
        .string("app.asset_url", &app_url)
        .trim_end_matches('/')
        .to_string();

    env.add_function(
        "route",
        move |name: String, kwargs: Kwargs| -> std::result::Result<Value, minijinja::Error> {
            let table = routes
                .get()
                .ok_or_else(|| err("routes are not built yet"))?;
            let mut params = vec![];
            for key in kwargs.args() {
                let v: Value = kwargs.get(key)?;
                params.push((key, v.to_string()));
            }
            table
                .url(&name, &params)
                .map(|u| safe_url(&u))
                .map_err(|e| err(&e.to_string()))
        },
    );
    let base = app_url.clone();
    env.add_function("url", move |path: String| {
        safe_url(&format!("{base}/{}", path.trim_start_matches('/')))
    });
    env.add_function("asset", move |path: String| {
        safe_url(&format!("{asset_url}/{}", path.trim_start_matches('/')))
    });
    let cfg = config.clone();
    env.add_function("config", move |key: String| -> Value {
        cfg.value(&key)
            .map(Value::from_serialize)
            .unwrap_or(Value::UNDEFINED)
    });
}

/// Helpers that read per-request data: `csrf_*`, `method_field`, `old`, `error`, `session`.
fn add_request_helpers(env: &mut Environment<'static>) {
    env.add_function("csrf_token", |state: &State| -> String {
        state
            .lookup("__csrf_token")
            .map(|v| v.to_string())
            .unwrap_or_default()
    });
    env.add_function("csrf_field", |state: &State| -> Value {
        let token = state
            .lookup("__csrf_token")
            .map(|v| v.to_string())
            .unwrap_or_default();
        Value::from_safe_string(format!(
            "<input type=\"hidden\" name=\"_token\" value=\"{}\">",
            html_escape(&token)
        ))
    });
    env.add_function("method_field", |method: String| -> Value {
        Value::from_safe_string(format!(
            "<input type=\"hidden\" name=\"_method\" value=\"{}\">",
            html_escape(&method.to_ascii_uppercase())
        ))
    });
    env.add_function(
        "old",
        |state: &State, key: String, default: Option<Value>| -> Value {
            state
                .lookup("__old")
                .and_then(|o| o.get_attr(&key).ok())
                .filter(|v| !v.is_undefined() && !v.is_none())
                .or(default)
                .unwrap_or_else(|| Value::from(""))
        },
    );
    env.add_function("error", |state: &State, field: String| -> Value {
        state
            .lookup("errors")
            .and_then(|e| e.get_attr(&field).ok())
            .and_then(|list| list.get_item(&Value::from(0)).ok())
            .filter(|v| !v.is_undefined() && !v.is_none())
            .unwrap_or_else(|| Value::from(""))
    });
    env.add_function("session", |state: &State, key: String| -> Value {
        state
            .lookup("__session")
            .and_then(|s| s.get_attr(&key).ok())
            .filter(|v| !v.is_undefined() && !v.is_none())
            .unwrap_or_else(|| Value::from(""))
    });
}

/// `trans(key, **replacements)`.
fn add_trans(env: &mut Environment<'static>, translator: Arc<Translator>) {
    env.add_function(
        "trans",
        move |key: String, kwargs: Kwargs| -> std::result::Result<String, minijinja::Error> {
            let mut repl = vec![];
            for k in kwargs.args() {
                let v: Value = kwargs.get(k)?;
                repl.push((k.to_string(), v.to_string()));
            }
            let r: Vec<(&str, &str)> = repl.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
            Ok(translator.get(&key, &r))
        },
    );
}

fn err(msg: &str) -> minijinja::Error {
    minijinja::Error::new(minijinja::ErrorKind::InvalidOperation, msg.to_string())
}

/// Extractor that renders templates with request data (CSRF token, errors,
/// old input, flash/session values) already in the context.
///
/// ```no_run
/// # use laxus::prelude::*;
/// # #[derive(Debug, Clone, Default, Serialize, Model)] struct Post { id: i64, title: String }
/// async fn index(views: Views, db: Db) -> Result<Html<String>> {
///     let posts = Post::all(&db).await?;
///     views.render("posts.index", context! { posts })
/// }
/// ```
pub struct Views {
    factory: Arc<ViewFactory>,
    globals: Value,
}

impl<S: Send + Sync> FromRequestParts<S> for Views {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self> {
        let app = parts
            .extensions
            .get::<Application>()
            .cloned()
            .ok_or_else(|| Error::msg("application missing"))?;
        let factory = app.views()?;
        let session = parts.extensions.get::<Session>().cloned();
        let globals = match &session {
            Some(s) => minijinja::context! {
                __csrf_token => s.token(),
                errors => Value::from_serialize(s.errors()),
                __old => Value::from_serialize(s.get_value("_old_input").unwrap_or_default()),
                __session => Value::from_serialize(s.all()),
                auth_id => s.get::<i64>("_auth_id"),
            },
            None => minijinja::context! { errors => Value::from_serialize(serde_json::json!({})) },
        };
        Ok(Views { factory, globals })
    }
}

impl Views {
    /// Renders `name` with `ctx` merged over the request globals.
    pub fn render(&self, name: &str, ctx: Value) -> Result<Html<String>> {
        let merged = minijinja::context! { ..ctx, ..self.globals.clone() };
        self.factory.render_template(name, merged).map(Html)
    }

    /// Renders to a `String`.
    pub fn render_string(&self, name: &str, ctx: Value) -> Result<String> {
        let merged = minijinja::context! { ..ctx, ..self.globals.clone() };
        self.factory.render_template(name, merged)
    }

    pub fn factory(&self) -> &Arc<ViewFactory> {
        &self.factory
    }
}
