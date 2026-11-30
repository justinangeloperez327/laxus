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

mod build;
mod group;
mod middleware_layer;
mod resource;
mod table;

#[allow(unused_imports)]
pub use build::*;
#[allow(unused_imports)]
pub use group::*;
#[allow(unused_imports)]
pub use middleware_layer::*;
#[allow(unused_imports)]
pub use resource::*;
#[allow(unused_imports)]
pub use table::*;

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

    /// The broadcasting WebSocket endpoint (see [`crate::broadcast`]).
    pub fn broadcasting(&mut self, path: &str) -> RouteHandle {
        self.get(path, crate::broadcast::socket)
            .name("broadcasting")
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
