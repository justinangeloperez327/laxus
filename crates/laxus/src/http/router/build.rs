//! Compiling route definitions into an axum router.

#[allow(unused_imports)]
use super::*;

impl Router {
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
