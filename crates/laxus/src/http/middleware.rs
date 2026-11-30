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

// ---------------------------------------------------------------------------
// Global middleware
// ---------------------------------------------------------------------------

/// Turns `POST` + `_method=PUT` (form field or `X-HTTP-Method-Override`) into `PUT`.
pub(crate) async fn method_spoofing(mut req: Request, next: Next) -> Response {
    if req.method() == Method::POST {
        let header_override = req
            .headers()
            .get("x-http-method-override")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let mut method = header_override;
        let is_form = req
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|ct| ct.starts_with("application/x-www-form-urlencoded"));
        if method.is_none() && is_form {
            let (parts, body) = req.into_parts();
            let bytes = match axum::body::to_bytes(body, 16 * 1024 * 1024).await {
                Ok(b) => b,
                Err(_) => return Error::http(413, "Payload Too Large").into_response(),
            };
            method = form_urlencoded::parse(&bytes)
                .find(|(k, _)| k == "_method")
                .map(|(_, v)| v.into_owned());
            req = Request::from_parts(parts, Body::from(bytes));
        }
        if let Some(m) =
            method.and_then(|m| Method::from_bytes(m.to_ascii_uppercase().as_bytes()).ok())
        {
            if matches!(m, Method::PUT | Method::PATCH | Method::DELETE) {
                *req.method_mut() = m;
            }
        }
    }
    next.run(req).await
}

/// Adds an `x-request-id` header (reusing the incoming one).
pub(crate) async fn request_id(mut req: Request, next: Next) -> Response {
    let id = req
        .headers()
        .get("x-request-id")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    if let Ok(v) = HeaderValue::from_str(&id) {
        req.headers_mut().insert("x-request-id", v.clone());
        let mut res = next.run(req).await;
        res.headers_mut().insert("x-request-id", v);
        return res;
    }
    next.run(req).await
}

/// Whether `url` is a relative path or points at `host`.
pub(crate) fn same_origin(url: &str, host: Option<&str>) -> bool {
    if url.starts_with('/') {
        return !url.starts_with("//") && !url.starts_with("/\\");
    }
    let Some(rest) = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
    else {
        return false;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    host.is_some_and(|h| authority.eq_ignore_ascii_case(h))
}

/// Adds conservative security headers unless the response already set them
/// (`app.security_headers = false` turns this off).
pub(crate) async fn security_headers(
    State(app): State<Application>,
    req: Request,
    next: Next,
) -> Response {
    let mut res = next.run(req).await;
    if app.config().bool("app.security_headers", true) {
        let h = res.headers_mut();
        for (name, value) in [
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
            (header::X_FRAME_OPTIONS, "SAMEORIGIN"),
            (header::REFERRER_POLICY, "strict-origin-when-cross-origin"),
        ] {
            if !h.contains_key(&name) {
                h.insert(name, HeaderValue::from_static(value));
            }
        }
    }
    res
}

/// Returns 503 while `storage/framework/down` exists (`laxus down`).
pub(crate) async fn maintenance(
    State(app): State<Application>,
    req: Request,
    next: Next,
) -> Response {
    let marker = app.path("storage/framework/down");
    if marker.exists() {
        let secret = std::fs::read_to_string(&marker).unwrap_or_default();
        let secret = secret.trim();
        let bypass = !secret.is_empty()
            && req.uri().query().is_some_and(|q| {
                form_urlencoded::parse(q.as_bytes()).any(|(k, v)| {
                    k == "secret" && crate::crypt::constant_time_eq(v.as_bytes(), secret.as_bytes())
                })
            });
        if !bypass {
            if wants_json(req.headers(), req.uri().path()) {
                return (
                    StatusCode::SERVICE_UNAVAILABLE,
                    axum::Json(serde_json::json!({"message": "Service Unavailable"})),
                )
                    .into_response();
            }
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                Html(simple_page(503, "Service Unavailable", None)),
            )
                .into_response();
        }
    }
    next.run(req).await
}

/// The HTTP kernel: resolves redirect targets, applies flash data and renders errors
/// as JSON, HTML or a redirect depending on the request.
pub(crate) async fn kernel(State(app): State<Application>, req: Request, next: Next) -> Response {
    let json = wants_json(req.headers(), req.uri().path());
    let referer = req
        .headers()
        .get(header::REFERER)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let host = req
        .headers()
        .get(header::HOST)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    // Only same-site referers are used for `back()`; anything else could send
    // users to another site (open redirect).
    let referer = referer.filter(|r| same_origin(r, host.as_deref()));
    let session = req.extensions().get::<Session>().cloned();
    let mut res = next.run(req).await;

    if let Some(FlashData(items)) = res.extensions_mut().remove::<FlashData>() {
        if let Some(s) = &session {
            for (k, v) in items {
                s.flash(&k, v);
            }
        }
    }
    if let Some(target) = res.extensions_mut().remove::<RedirectTarget>() {
        let url = match target {
            RedirectTarget::Back => referer.clone().unwrap_or_else(|| "/".into()),
            RedirectTarget::Route(name, params) => {
                let p: Vec<(&str, String)> = params
                    .iter()
                    .map(|(k, v)| (k.as_str(), v.clone()))
                    .collect();
                match app.route_url(&name, &p) {
                    Ok(u) => u,
                    Err(e) => return e.into_response(),
                }
            }
        };
        if let Ok(v) = HeaderValue::from_str(&url) {
            res.headers_mut().insert(header::LOCATION, v);
        }
    }
    if let Some(report) = res.extensions().get::<Arc<ErrorReport>>().cloned() {
        return render_error(&app, &report, json, referer, session);
    }
    res
}

fn render_error(
    app: &Application,
    report: &ErrorReport,
    json: bool,
    referer: Option<String>,
    session: Option<Session>,
) -> Response {
    let debug = app.is_debug();
    if !json {
        if report.kind == ErrorKind::Validation {
            if let Some(s) = &session {
                if let Some(errors) = &report.errors {
                    s.flash("errors", serde_json::to_value(errors).unwrap_or_default());
                }
                if let Some(input) = &report.input {
                    let mut input = input.clone();
                    if let Some(obj) = input.as_object_mut() {
                        for secret in ["password", "password_confirmation", "_token"] {
                            obj.remove(secret);
                        }
                    }
                    s.flash("_old_input", input);
                }
                let to = referer.unwrap_or_else(|| "/".into());
                return axum::response::Redirect::to(&to).into_response();
            }
        }
        if report.kind == ErrorKind::Unauthenticated {
            let login = app.config().string("auth.login_path", "/login");
            return axum::response::Redirect::to(&login).into_response();
        }
    }
    if json {
        let mut body = serde_json::json!({ "message": report.message, "code": report.code });
        if let Some(errors) = &report.errors {
            body["errors"] = serde_json::to_value(errors).unwrap_or_default();
        }
        if debug && report.status.is_server_error() {
            body["exception"] = serde_json::Value::String(report.detail.clone());
        }
        return (report.status, axum::Json(body)).into_response();
    }
    let template = format!("errors.{}", report.status.as_u16());
    if let Ok(views) = app.views() {
        if views.exists(&template) {
            let ctx = minijinja::context! { status => report.status.as_u16(), message => report.message.clone() };
            if let Ok(html) = views.render_template(&template, ctx) {
                return (report.status, Html(html)).into_response();
            }
        }
    }
    let detail = (debug && report.status.is_server_error()).then_some(report.detail.as_str());
    (
        report.status,
        Html(simple_page(report.status.as_u16(), &report.message, detail)),
    )
        .into_response()
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub(crate) fn simple_page(status: u16, message: &str, detail: Option<&str>) -> String {
    let detail = detail
        .map(|d| format!("<pre style=\"text-align:left;white-space:pre-wrap;background:#f4f4f5;padding:1rem;border-radius:6px;overflow:auto\">{}</pre>", escape(d)))
        .unwrap_or_default();
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
         <title>{status} {msg}</title></head><body style=\"font-family:system-ui,sans-serif;color:#18181b;max-width:56rem;margin:15vh auto;padding:0 1rem;text-align:center\">\
         <h1 style=\"font-size:1.25rem;font-weight:500\">{status} | {msg}</h1>{detail}</body></html>",
        msg = escape(message)
    )
}

// ---------------------------------------------------------------------------
// Built-in route middleware
// ---------------------------------------------------------------------------

/// Entries kept before the limiter sweeps expired windows.
const THROTTLE_SWEEP_AT: usize = 1_024;
/// Hard cap on tracked keys; above it the limiter starts over (fail open)
/// rather than grow without bound.
const THROTTLE_MAX_KEYS: usize = 100_000;

struct Window {
    start: Instant,
    length: Duration,
    hits: u64,
}

/// `throttle:<max>,<minutes>`: fixed-window rate limit per client IP and path.
///
/// Memory is bounded: expired windows are swept once more than 1,024 keys are
/// tracked (at most once a second), and the table is reset above 100,000 keys.
pub struct Throttle {
    windows: Mutex<HashMap<String, Window>>,
    last_sweep: Mutex<Instant>,
    max_keys: usize,
}

impl Default for Throttle {
    fn default() -> Self {
        Self::with_max_keys(THROTTLE_MAX_KEYS)
    }
}

impl Throttle {
    /// A limiter that tracks at most `max_keys` clients/paths.
    pub fn with_max_keys(max_keys: usize) -> Self {
        Self {
            windows: Mutex::default(),
            last_sweep: Mutex::new(Instant::now()),
            max_keys: max_keys.max(1),
        }
    }

    /// Number of keys currently tracked.
    pub fn tracked(&self) -> usize {
        self.windows.lock().map(|w| w.len()).unwrap_or(0)
    }

    /// Records a hit; returns `(remaining, seconds until reset)`.
    fn hit(&self, key: String, max: u64, length: Duration) -> (i64, u64) {
        let now = Instant::now();
        let mut windows = match self.windows.lock() {
            Ok(w) => w,
            Err(poisoned) => poisoned.into_inner(),
        };
        if windows.len() >= THROTTLE_SWEEP_AT.min(self.max_keys) {
            let mut last = self.last_sweep.lock_safe();
            if now.duration_since(*last) >= Duration::from_secs(1) || windows.len() >= self.max_keys
            {
                windows.retain(|_, w| now.duration_since(w.start) < w.length);
                *last = now;
            }
            if windows.len() >= self.max_keys {
                tracing::warn!("rate limiter tracked {} keys; resetting", windows.len());
                windows.clear();
            }
        }
        let w = windows.entry(key).or_insert(Window {
            start: now,
            length,
            hits: 0,
        });
        if now.duration_since(w.start) >= w.length {
            *w = Window {
                start: now,
                length,
                hits: 0,
            };
        }
        w.hits += 1;
        let retry = w
            .length
            .saturating_sub(now.duration_since(w.start))
            .as_secs();
        (max as i64 - w.hits as i64, retry)
    }
}

#[async_trait]
impl Middleware for Throttle {
    async fn handle(&self, req: Request, next: Next) -> Response {
        let params = req
            .extensions()
            .get::<MiddlewareParams>()
            .cloned()
            .unwrap_or_default();
        let max: u64 = params.0.first().and_then(|p| p.parse().ok()).unwrap_or(60);
        let minutes: u64 = params.0.get(1).and_then(|p| p.parse().ok()).unwrap_or(1);
        let key = format!("{}|{}", client_ip(&req), req.uri().path());
        let (remaining, retry_after) = self.hit(key, max, Duration::from_secs(minutes.max(1) * 60));
        if remaining < 0 {
            let mut res = Error::http(429, "Too Many Attempts.").into_response();
            res.headers_mut()
                .insert("retry-after", HeaderValue::from(retry_after));
            return res;
        }
        let mut res = next.run(req).await;
        res.headers_mut()
            .insert("x-ratelimit-limit", HeaderValue::from(max));
        res.headers_mut().insert(
            "x-ratelimit-remaining",
            HeaderValue::from(remaining.max(0) as u64),
        );
        res
    }
}

/// The client's IP address.
///
/// `X-Forwarded-For` is only believed when the connecting peer is a trusted
/// proxy (`app.trusted_proxies`, a list of IPs, or `["*"]` to trust any peer);
/// then the right-most address that isn't itself a trusted proxy is used, since
/// everything to its left can be forged by the client.
pub fn client_ip(req: &Request) -> String {
    let peer = req
        .extensions()
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .map(|c| c.0.ip().to_string());
    let trusted: Vec<String> = req
        .extensions()
        .get::<Application>()
        .map(|a| a.config().get_or("app.trusted_proxies", vec![]))
        .unwrap_or_default();
    let trust_all = trusted.iter().any(|t| t == "*");
    let peer_trusted = trust_all || peer.as_ref().is_some_and(|p| trusted.contains(p));
    if peer_trusted {
        if let Some(chain) = req
            .headers()
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
        {
            let hops: Vec<&str> = chain
                .split(',')
                .map(str::trim)
                .filter(|h| !h.is_empty())
                .collect();
            let client = hops
                .iter()
                .rev()
                .find(|h| trust_all || !trusted.iter().any(|t| t == *h));
            if let Some(ip) = client.or(hops.first()) {
                return ip.to_string();
            }
        }
    }
    peer.unwrap_or_else(|| "unknown".into())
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
