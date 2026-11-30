//! Laravel-style router built on top of axum.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use axum::extract::{Request, State};
use axum::handler::Handler;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::routing::{MethodFilter, MethodRouter, on};
use serde::Serialize;

use super::middleware::{Middleware, MiddlewareParams};
use crate::app::Application;
use crate::error::{Error, Result};
use crate::sync::MutexExt;

struct RouteDef {
    method: String,
    path: String,
    name: Option<String>,
    middleware: Vec<String>,
    endpoint: MethodRouter,
}

#[derive(Default)]
struct Shared {
    routes: Vec<RouteDef>,
    static_dirs: Vec<(String, std::path::PathBuf)>,
    fallback: Option<MethodRouter>,
}

/// Collects route definitions. Passed to `routes(r: &mut Router)` functions.
#[derive(Clone)]
pub struct Router {
    shared: Arc<Mutex<Shared>>,
    prefix: String,
    middleware: Vec<String>,
    name_prefix: String,
}

impl Default for Router {
    fn default() -> Self {
        Self::new()
    }
}

fn join_path(prefix: &str, path: &str) -> String {
    let p = format!(
        "{}/{}",
        prefix.trim_end_matches('/'),
        path.trim_start_matches('/')
    );
    let p = if p.len() > 1 {
        p.trim_end_matches('/').to_string()
    } else {
        p
    };
    if p.starts_with('/') {
        p
    } else {
        format!("/{p}")
    }
}

impl Router {
    pub fn new() -> Self {
        Self {
            shared: Arc::default(),
            prefix: String::new(),
            middleware: vec![],
            name_prefix: String::new(),
        }
    }

    fn push(&mut self, method: &str, path: &str, endpoint: MethodRouter) -> RouteHandle {
        let mut shared = self.shared.lock_safe();
        shared.routes.push(RouteDef {
            method: method.to_string(),
            path: join_path(&self.prefix, path),
            name: None,
            middleware: self.middleware.clone(),
            endpoint,
        });
        RouteHandle {
            shared: self.shared.clone(),
            index: shared.routes.len() - 1,
            name_prefix: self.name_prefix.clone(),
        }
    }

    fn add<H, T>(
        &mut self,
        filter: MethodFilter,
        label: &str,
        path: &str,
        handler: H,
    ) -> RouteHandle
    where
        H: Handler<T, ()>,
        T: 'static,
    {
        self.push(label, path, on(filter, handler))
    }

    pub fn get<H: Handler<T, ()>, T: 'static>(&mut self, path: &str, handler: H) -> RouteHandle {
        self.add(MethodFilter::GET, "GET|HEAD", path, handler)
    }

    pub fn post<H: Handler<T, ()>, T: 'static>(&mut self, path: &str, handler: H) -> RouteHandle {
        self.add(MethodFilter::POST, "POST", path, handler)
    }

    pub fn put<H: Handler<T, ()>, T: 'static>(&mut self, path: &str, handler: H) -> RouteHandle {
        self.add(MethodFilter::PUT, "PUT", path, handler)
    }

    pub fn patch<H: Handler<T, ()>, T: 'static>(&mut self, path: &str, handler: H) -> RouteHandle {
        self.add(MethodFilter::PATCH, "PATCH", path, handler)
    }

    pub fn delete<H: Handler<T, ()>, T: 'static>(&mut self, path: &str, handler: H) -> RouteHandle {
        self.add(MethodFilter::DELETE, "DELETE", path, handler)
    }

    pub fn options<H: Handler<T, ()>, T: 'static>(
        &mut self,
        path: &str,
        handler: H,
    ) -> RouteHandle {
        self.add(MethodFilter::OPTIONS, "OPTIONS", path, handler)
    }

    /// Matches every HTTP method.
    pub fn any<H: Handler<T, ()>, T: 'static>(&mut self, path: &str, handler: H) -> RouteHandle {
        self.push("ANY", path, axum::routing::any(handler))
    }

    /// Matches the given methods, e.g. `r.match_(&["GET", "POST"], "/", h)`.
    pub fn match_<H: Handler<T, ()>, T: 'static>(
        &mut self,
        methods: &[&str],
        path: &str,
        handler: H,
    ) -> RouteHandle {
        let mut filter: Option<MethodFilter> = None;
        for m in methods {
            let f = match m.to_ascii_uppercase().as_str() {
                "GET" => MethodFilter::GET,
                "POST" => MethodFilter::POST,
                "PUT" => MethodFilter::PUT,
                "PATCH" => MethodFilter::PATCH,
                "DELETE" => MethodFilter::DELETE,
                "OPTIONS" => MethodFilter::OPTIONS,
                "HEAD" => MethodFilter::HEAD,
                other => panic!("unknown HTTP method `{other}`"),
            };
            filter = Some(filter.map_or(f, |x| x.or(f)));
        }
        let label = methods.join("|").to_ascii_uppercase();
        // Calling `match_` with no methods is a programming error (like axum's own routing panics).
        #[allow(clippy::expect_used)]
        let filter = filter.expect("Router::match_ needs at least one method");
        self.add(filter, &label, path, handler)
    }

    /// Renders a template: `r.view("/about", "pages.about")`.
    pub fn view(&mut self, path: &str, template: &str) -> RouteHandle {
        let template = template.to_string();
        self.get(path, move |views: crate::view::Views| {
            let template = template.clone();
            async move { views.render(&template, minijinja::context! {}) }
        })
    }

    /// Permanent-free redirect route.
    pub fn redirect(&mut self, from: &str, to: &str) -> RouteHandle {
        let to = to.to_string();
        self.any(from, move || {
            let to = to.clone();
            async move { axum::response::Redirect::to(&to) }
        })
    }

    /// Serves files from `dir` under `url_prefix`.
    pub fn static_dir(&mut self, url_prefix: &str, dir: impl Into<std::path::PathBuf>) {
        let path = join_path(&self.prefix, url_prefix);
        self.shared.lock_safe().static_dirs.push((path, dir.into()));
    }

    /// Handler for unmatched requests (default: `public/` files, then 404).
    pub fn fallback<H: Handler<T, ()>, T: 'static>(&mut self, handler: H) {
        self.shared.lock_safe().fallback = Some(axum::routing::any(handler));
    }

    /// Starts a group with a path prefix.
    pub fn prefix(&mut self, prefix: &str) -> GroupBuilder<'_> {
        GroupBuilder::new(self).prefix(prefix)
    }

    /// Starts a group with middleware.
    pub fn middleware<I: IntoIterator<Item = S>, S: Into<String>>(
        &mut self,
        names: I,
    ) -> GroupBuilder<'_> {
        GroupBuilder::new(self).middleware(names)
    }

    /// Starts a group with a route-name prefix (`admin.`).
    pub fn name(&mut self, prefix: &str) -> GroupBuilder<'_> {
        GroupBuilder::new(self).name(prefix)
    }

    /// Plain group (shares the current attributes).
    pub fn group(&mut self, f: impl FnOnce(&mut Router)) {
        f(self)
    }

    /// Registers RESTful routes for a resource:
    ///
    /// | Verb      | Path                 | Name            |
    /// |-----------|----------------------|-----------------|
    /// | GET       | /photos              | photos.index    |
    /// | GET       | /photos/create       | photos.create   |
    /// | POST      | /photos              | photos.store    |
    /// | GET       | /photos/{photo}      | photos.show     |
    /// | GET       | /photos/{photo}/edit | photos.edit     |
    /// | PUT/PATCH | /photos/{photo}      | photos.update   |
    /// | DELETE    | /photos/{photo}      | photos.destroy  |
    pub fn resource(&mut self, name: &str, resource: Resource) {
        let base = format!("/{}", name.trim_matches('/'));
        let leaf = name.rsplit('/').next().unwrap_or(name);
        let param = format!("{{{}}}", laxus_naming::singular(&leaf.replace('-', "_")));
        let route_name = name.trim_matches('/').replace('/', ".");
        let item = format!("{base}/{param}");
        let Resource {
            index,
            create,
            store,
            show,
            edit,
            update,
            destroy,
        } = resource;
        // `create` must be registered before `{param}` routes; axum prefers static segments anyway.
        let entries: [(Option<MethodRouter>, &str, String, &str); 7] = [
            (index, "GET|HEAD", base.clone(), "index"),
            (create, "GET|HEAD", format!("{base}/create"), "create"),
            (store, "POST", base.clone(), "store"),
            (show, "GET|HEAD", item.clone(), "show"),
            (edit, "GET|HEAD", format!("{item}/edit"), "edit"),
            (update, "PUT|PATCH", item.clone(), "update"),
            (destroy, "DELETE", item.clone(), "destroy"),
        ];
        for (endpoint, method, path, action) in entries {
            if let Some(endpoint) = endpoint {
                self.push(method, &path, endpoint)
                    .name(&format!("{route_name}.{action}"));
            }
        }
    }

    pub(crate) fn build(self, app: &Application) -> Result<(axum::Router, RouteTable)> {
        let shared = std::mem::take(&mut *self.shared.lock_safe());
        let registry = app.middleware();
        let mut order: Vec<String> = vec![];
        let mut by_path: HashMap<String, MethodRouter> = HashMap::new();
        let mut table = RouteTable::default();
        for def in shared.routes {
            let names = registry.expand(&def.middleware)?;
            let mut endpoint = def.endpoint;
            for spec in names.iter().rev() {
                let (base, params) = match spec.split_once(':') {
                    Some((b, p)) => (b, p.split(',').map(str::to_string).collect()),
                    None => (spec.as_str(), vec![]),
                };
                let m = registry.get(base).ok_or_else(|| {
                    Error::Config(format!("middleware `{base}` is not registered"))
                })?;
                let state = (m, Arc::new(MiddlewareParams(params)));
                endpoint =
                    endpoint.layer(axum::middleware::from_fn_with_state(state, run_middleware));
            }
            if let Some(name) = &def.name {
                if table.names.insert(name.clone(), def.path.clone()).is_some() {
                    return Err(Error::Config(format!("duplicate route name `{name}`")));
                }
            }
            table.routes.push(RouteInfo {
                method: def.method,
                path: def.path.clone(),
                name: def.name,
                middleware: names,
            });
            match by_path.remove(&def.path) {
                Some(existing) => {
                    by_path.insert(def.path, existing.merge(endpoint));
                }
                None => {
                    order.push(def.path.clone());
                    by_path.insert(def.path, endpoint);
                }
            }
        }
        let mut router = axum::Router::new();
        for path in order {
            if let Some(endpoint) = by_path.remove(&path) {
                router = router.route(&path, endpoint);
            }
        }
        for (url, dir) in shared.static_dirs {
            router = router.nest_service(&url, tower_http::services::ServeDir::new(dir));
        }
        let storage_public = app.path("storage/app/public");
        if storage_public.is_dir() && !table.routes.iter().any(|r| r.path.starts_with("/storage")) {
            // User uploads are served sandboxed: even an uploaded .html or .svg
            // can't run script in the application's origin.
            use tower_http::set_header::SetResponseHeaderLayer;
            let uploads = tower::ServiceBuilder::new()
                .layer(SetResponseHeaderLayer::overriding(
                    axum::http::header::CONTENT_SECURITY_POLICY,
                    axum::http::HeaderValue::from_static(UPLOAD_CSP),
                ))
                .layer(SetResponseHeaderLayer::overriding(
                    axum::http::header::X_CONTENT_TYPE_OPTIONS,
                    axum::http::HeaderValue::from_static("nosniff"),
                ))
                .service(tower_http::services::ServeDir::new(storage_public));
            router = router.nest_service("/storage", uploads);
        }
        router = match shared.fallback {
            Some(f) => router.fallback_service(f),
            None => {
                let public = app.path("public");
                let not_found = axum::routing::any(|| async { Error::NotFound });
                router.fallback_service(
                    tower_http::services::ServeDir::new(public).fallback(not_found),
                )
            }
        };
        Ok((router, table))
    }
}

/// Content-Security-Policy for files under `/storage` (user uploads).
pub const UPLOAD_CSP: &str = "default-src 'none'; img-src 'self' data:; media-src 'self'; style-src 'unsafe-inline'; sandbox";

async fn run_middleware(
    State((m, params)): State<(Arc<dyn Middleware>, Arc<MiddlewareParams>)>,
    mut req: Request,
    next: Next,
) -> Response {
    req.extensions_mut().insert((*params).clone());
    m.handle(req, next).await
}

/// Returned by route registration; sets the name or extra middleware.
pub struct RouteHandle {
    shared: Arc<Mutex<Shared>>,
    index: usize,
    name_prefix: String,
}

impl RouteHandle {
    /// Names the route (prefixed by enclosing `name()` groups).
    pub fn name(self, name: &str) -> Self {
        self.shared.lock_safe().routes[self.index].name =
            Some(format!("{}{name}", self.name_prefix));
        self
    }

    /// Adds middleware to this route only.
    pub fn middleware<I: IntoIterator<Item = S>, S: Into<String>>(self, names: I) -> Self {
        let mut shared = self.shared.lock_safe();
        shared.routes[self.index]
            .middleware
            .extend(names.into_iter().map(Into::into));
        drop(shared);
        self
    }
}

/// Builder for grouped routes.
pub struct GroupBuilder<'a> {
    router: &'a mut Router,
    prefix: String,
    middleware: Vec<String>,
    name: String,
}

impl<'a> GroupBuilder<'a> {
    fn new(router: &'a mut Router) -> Self {
        Self {
            router,
            prefix: String::new(),
            middleware: vec![],
            name: String::new(),
        }
    }

    pub fn prefix(mut self, prefix: &str) -> Self {
        self.prefix = join_path(&self.prefix, prefix);
        self
    }

    pub fn middleware<I: IntoIterator<Item = S>, S: Into<String>>(mut self, names: I) -> Self {
        self.middleware.extend(names.into_iter().map(Into::into));
        self
    }

    pub fn name(mut self, prefix: &str) -> Self {
        self.name.push_str(prefix);
        self
    }

    pub fn group(self, f: impl FnOnce(&mut Router)) {
        let mut child = Router {
            shared: self.router.shared.clone(),
            prefix: if self.prefix.is_empty() {
                self.router.prefix.clone()
            } else {
                join_path(&self.router.prefix, &self.prefix)
            },
            middleware: self
                .router
                .middleware
                .iter()
                .cloned()
                .chain(self.middleware)
                .collect(),
            name_prefix: format!("{}{}", self.router.name_prefix, self.name),
        };
        f(&mut child)
    }
}

/// Handlers for a resource controller. Unset actions are not registered.
///
/// ```no_run
/// # use laxus::prelude::*;
/// # mod posts { use laxus::prelude::*; pub async fn index() -> &'static str { "" } pub async fn show(Path(_id): Path<i64>) -> &'static str { "" } }
/// # fn routes(r: &mut Router) {
/// r.resource("posts", Resource::new().index(posts::index).show(posts::show));
/// # }
/// ```
#[derive(Default)]
pub struct Resource {
    index: Option<MethodRouter>,
    create: Option<MethodRouter>,
    store: Option<MethodRouter>,
    show: Option<MethodRouter>,
    edit: Option<MethodRouter>,
    update: Option<MethodRouter>,
    destroy: Option<MethodRouter>,
}

impl Resource {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn index<H: Handler<T, ()>, T: 'static>(mut self, h: H) -> Self {
        self.index = Some(on(MethodFilter::GET, h));
        self
    }
    pub fn create<H: Handler<T, ()>, T: 'static>(mut self, h: H) -> Self {
        self.create = Some(on(MethodFilter::GET, h));
        self
    }
    pub fn store<H: Handler<T, ()>, T: 'static>(mut self, h: H) -> Self {
        self.store = Some(on(MethodFilter::POST, h));
        self
    }
    pub fn show<H: Handler<T, ()>, T: 'static>(mut self, h: H) -> Self {
        self.show = Some(on(MethodFilter::GET, h));
        self
    }
    pub fn edit<H: Handler<T, ()>, T: 'static>(mut self, h: H) -> Self {
        self.edit = Some(on(MethodFilter::GET, h));
        self
    }
    pub fn update<H: Handler<T, ()>, T: 'static>(mut self, h: H) -> Self {
        self.update = Some(on(MethodFilter::PUT.or(MethodFilter::PATCH), h));
        self
    }
    pub fn destroy<H: Handler<T, ()>, T: 'static>(mut self, h: H) -> Self {
        self.destroy = Some(on(MethodFilter::DELETE, h));
        self
    }
}

/// One registered route (for `route:list`).
#[derive(Debug, Clone, Serialize)]
pub struct RouteInfo {
    pub method: String,
    pub path: String,
    pub name: Option<String>,
    pub middleware: Vec<String>,
}

/// All routes and the name → path map used for URL generation.
#[derive(Debug, Clone, Default)]
pub struct RouteTable {
    pub routes: Vec<RouteInfo>,
    names: HashMap<String, String>,
}

impl RouteTable {
    pub fn has(&self, name: &str) -> bool {
        self.names.contains_key(name)
    }

    /// Builds the path for a named route. Unused parameters become the query string.
    pub fn url(&self, name: &str, params: &[(&str, String)]) -> Result<String> {
        let template = self
            .names
            .get(name)
            .ok_or_else(|| Error::msg(format!("route `{name}` is not defined")))?;
        let mut path = template.clone();
        let mut query = vec![];
        for (k, v) in params {
            let encoded: String = form_urlencoded::byte_serialize(v.as_bytes()).collect();
            let plain = format!("{{{k}}}");
            let wildcard = format!("{{*{k}}}");
            if path.contains(&plain) {
                path = path.replace(&plain, &encoded);
            } else if path.contains(&wildcard) {
                path = path.replace(&wildcard, v);
            } else {
                query.push(format!("{k}={encoded}"));
            }
        }
        if path.contains('{') {
            return Err(Error::msg(format!(
                "missing parameters for route `{name}` ({path})"
            )));
        }
        if !query.is_empty() {
            path.push('?');
            path.push_str(&query.join("&"));
        }
        Ok(path)
    }
}

impl IntoResponse for RouteTable {
    fn into_response(self) -> Response {
        axum::Json(self.routes).into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_and_names() {
        assert_eq!(join_path("", "/"), "/");
        assert_eq!(join_path("/admin", "/"), "/admin");
        assert_eq!(join_path("/admin/", "posts"), "/admin/posts");
        let mut t = RouteTable::default();
        t.names.insert("posts.show".into(), "/posts/{post}".into());
        assert_eq!(
            t.url("posts.show", &[("post", "5".into()), ("tab", "a b".into())])
                .unwrap(),
            "/posts/5?tab=a+b"
        );
        assert!(t.url("posts.show", &[]).is_err());
    }
}
