//! Starting sessions per request, and CSRF verification.

#[allow(unused_imports)]
use super::*;

pub(crate) fn read_cookie(headers: &axum::http::HeaderMap, name: &str) -> Option<String> {
    for h in headers.get_all(header::COOKIE) {
        let Ok(s) = h.to_str() else { continue };
        for pair in s.split(';') {
            if let Some((k, v)) = pair.trim().split_once('=') {
                if k == name {
                    return Some(v.to_string());
                }
            }
        }
    }
    None
}

/// Signed cookie value for a session id.
pub(crate) fn cookie_value(app: &Application, id: &str) -> Result<String> {
    Ok(format!("{id}.{}", app.encrypter()?.sign(id)))
}

/// Starts the session, runs the request, then saves the session and sets the cookie.
pub(crate) async fn start_session<F, Fut>(app: &Application, mut req: Request, run: F) -> Response
where
    F: FnOnce(Request) -> Fut,
    Fut: std::future::Future<Output = Response>,
{
    let Some(mgr) = app.sessions() else {
        return run(req).await;
    };
    let enc = match app.encrypter() {
        Ok(e) => e,
        Err(e) => return e.into_response(),
    };
    let incoming = read_cookie(req.headers(), &mgr.cookie).and_then(|v| {
        let (id, sig) = v.rsplit_once('.')?;
        enc.verify(id, sig).then(|| id.to_string())
    });
    let loaded = match &incoming {
        Some(id) => mgr
            .store
            .load(id)
            .await
            .ok()
            .flatten()
            .map(|d| (id.clone(), d)),
        None => None,
    };
    let fresh = loaded.is_none();
    // A new session's id is generated only if it ends up being saved.
    let (id, data) = loaded.unwrap_or_else(|| (String::new(), SessionMap::new()));
    let session = Session::new(id, data);
    session.age_flash();
    req.extensions_mut().insert(session.clone());

    let mut res = run(req).await;

    let (hits, out_of) = mgr.lottery;
    if out_of > 0 && rand::Rng::gen_range(&mut rand::thread_rng(), 0..out_of) < hits {
        let store = mgr.store.clone();
        tokio::spawn(async move {
            match store.gc().await {
                Ok(n) if n > 0 => tracing::debug!("session gc removed {n} expired sessions"),
                Ok(_) => {}
                Err(e) => tracing::warn!("session gc failed: {e}"),
            }
        });
    }
    let (id, data) = {
        let mut inner = session.inner.lock_safe();
        // A new session nobody wrote to isn't stored and gets no cookie, so
        // anonymous and API traffic doesn't fill the session store.
        if fresh && !inner.invalidate && !inner.regenerate && Session::is_blank(&inner.data) {
            return res;
        }
        if inner.invalidate || inner.regenerate {
            let old = std::mem::replace(&mut inner.id, new_id());
            if !old.is_empty() {
                let store = mgr.store.clone();
                tokio::spawn(async move {
                    let _ = store.destroy(&old).await;
                });
            }
        }
        if inner.id.is_empty() {
            inner.id = new_id();
        }
        (inner.id.clone(), inner.data.clone())
    };
    if let Err(e) = mgr.store.save(&id, &data, mgr.lifetime).await {
        tracing::error!("failed to save session: {e}");
    }
    let mut cookie = format!(
        "{}={}.{}; Path=/; HttpOnly; SameSite={}; Max-Age={}",
        mgr.cookie,
        id,
        enc.sign(&id),
        mgr.same_site,
        mgr.lifetime.as_secs()
    );
    if mgr.secure {
        cookie.push_str("; Secure");
    }
    if let Ok(v) = HeaderValue::from_str(&cookie) {
        res.headers_mut().append(header::SET_COOKIE, v);
    }
    res
}

/// `csrf` middleware: requires `_token` (form field) or `X-CSRF-TOKEN` on unsafe methods.
/// Skipped in the `testing` environment and for paths listed in `session.csrf_except`.
pub struct VerifyCsrfToken;

#[async_trait]
impl Middleware for VerifyCsrfToken {
    async fn handle(&self, req: Request, next: Next) -> Response {
        if matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS) {
            return next.run(req).await;
        }
        let Some(app) = req.extensions().get::<Application>().cloned() else {
            return next.run(req).await;
        };
        if app.environment() == "testing" && !app.config().bool("session.csrf_in_tests", false) {
            return next.run(req).await;
        }
        let except: Vec<String> = app.config().get_or("session.csrf_except", vec![]);
        let path = req.uri().path().to_string();
        if except
            .iter()
            .any(|e| e == &path || (e.ends_with('*') && path.starts_with(e.trim_end_matches('*'))))
        {
            return next.run(req).await;
        }
        let Some(session) = req.extensions().get::<Session>().cloned() else {
            return next.run(req).await;
        };
        let mut token = req
            .headers()
            .get("x-csrf-token")
            .or_else(|| req.headers().get("x-xsrf-token"))
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let mut req = req;
        if token.is_none() {
            let is_form = req
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|ct| ct.starts_with("application/x-www-form-urlencoded"));
            if is_form {
                let (parts, body) = req.into_parts();
                let bytes = match axum::body::to_bytes(body, 16 * 1024 * 1024).await {
                    Ok(b) => b,
                    Err(_) => return Error::http(413, "Payload Too Large").into_response(),
                };
                token = form_urlencoded::parse(&bytes)
                    .find(|(k, _)| k == "_token")
                    .map(|(_, v)| v.into_owned());
                req = Request::from_parts(parts, Body::from(bytes));
            }
        }
        let expected = session.token();
        match token {
            Some(t) if constant_eq(t.as_bytes(), expected.as_bytes()) => next.run(req).await,
            _ => Error::http(419, "CSRF token mismatch.").into_response(),
        }
    }
}

pub(super) fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}
