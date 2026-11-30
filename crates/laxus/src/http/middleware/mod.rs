//! Middleware trait, registry and the framework's global middleware.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{Html, IntoResponse, Response};

use super::response::{FlashData, RedirectTarget};
use super::wants_json;
use crate::app::Application;
use crate::error::{Error, ErrorKind, ErrorReport, Result};
use crate::session::Session;
use crate::sync::{MutexExt, RwLockExt};

mod global;
mod kernel;
mod throttle;

#[allow(unused_imports)]
pub use global::*;
#[allow(unused_imports)]
pub use kernel::*;
#[allow(unused_imports)]
pub use throttle::*;

/// Route middleware. Register with `AppBuilder::middleware("name", m)`.
#[async_trait]
pub trait Middleware: Send + Sync + 'static {
    async fn handle(&self, req: Request, next: Next) -> Response;
}

/// Parameters given after a colon: `"throttle:60,1"` → `["60", "1"]`.
#[derive(Debug, Clone, Default)]
pub struct MiddlewareParams(pub Vec<String>);

struct FnMiddleware<F>(F);

#[async_trait]
impl<F, Fut> Middleware for FnMiddleware<F>
where
    F: Fn(Request, Next) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Response> + Send + 'static,
{
    async fn handle(&self, req: Request, next: Next) -> Response {
        (self.0)(req, next).await
    }
}

/// Wraps an async function as middleware.
///
/// ```no_run
/// # use laxus::http::middleware_fn;
/// let log_requests = middleware_fn(|req, next| async move {
///     println!("{} {}", req.method(), req.uri());
///     next.run(req).await
/// });
/// # let _ = laxus::Application::builder().middleware_arc("log", log_requests);
/// ```
pub fn middleware_fn<F, Fut>(f: F) -> Arc<dyn Middleware>
where
    F: Fn(Request, Next) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Response> + Send + 'static,
{
    Arc::new(FnMiddleware(f))
}

/// Named middleware and middleware groups.
#[derive(Default)]
pub struct MiddlewareRegistry {
    named: RwLock<HashMap<String, Arc<dyn Middleware>>>,
    groups: RwLock<HashMap<String, Vec<String>>>,
}

impl MiddlewareRegistry {
    pub fn register(&self, name: &str, m: Arc<dyn Middleware>) {
        self.named.write_safe().insert(name.to_string(), m);
    }

    pub fn group(&self, name: &str, members: Vec<String>) {
        self.groups.write_safe().insert(name.to_string(), members);
    }

    /// Adds middleware to the end of an existing group.
    pub fn append_to_group(&self, name: &str, member: &str) {
        self.groups
            .write_safe()
            .entry(name.to_string())
            .or_default()
            .push(member.to_string());
    }

    pub fn get(&self, name: &str) -> Option<Arc<dyn Middleware>> {
        self.named.read_safe().get(name).cloned()
    }

    /// Expands group names recursively, removing duplicates (first wins).
    pub fn expand(&self, names: &[String]) -> Result<Vec<String>> {
        let groups = self.groups.read_safe();
        let mut out = vec![];
        fn walk(
            n: &str,
            groups: &HashMap<String, Vec<String>>,
            out: &mut Vec<String>,
            depth: usize,
        ) -> Result<()> {
            if depth > 16 {
                return Err(Error::Config(format!(
                    "middleware group `{n}` is recursive"
                )));
            }
            match groups.get(n) {
                Some(members) => {
                    for m in members {
                        walk(m, groups, out, depth + 1)?;
                    }
                }
                None => {
                    if !out.iter().any(|o| o == n) {
                        out.push(n.to_string());
                    }
                }
            }
            Ok(())
        }
        for n in names {
            walk(n, &groups, &mut out, 0)?;
        }
        Ok(out)
    }
}

/// `signed` — rejects requests whose URL signature is missing, invalid or expired.
pub struct ValidateSignature;

#[async_trait]
impl Middleware for ValidateSignature {
    async fn handle(&self, req: Request, next: Next) -> Response {
        let Some(app) = req.extensions().get::<Application>().cloned() else {
            return Error::msg("application missing").into_response();
        };
        let uri = req.uri().to_string();
        match app.encrypter() {
            Ok(enc) if crate::crypt::verify_signed_url(&enc, &uri) => next.run(req).await,
            _ => Error::http(403, "Invalid signature.").into_response(),
        }
    }
}
