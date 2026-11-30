//! Global middleware: method spoofing, request ids, security headers, maintenance mode.

#[allow(unused_imports)]
use super::*;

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
