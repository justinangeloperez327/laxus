//! Global middleware: method spoofing, request ids, security headers, maintenance mode.

#[allow(unused_imports)]
use super::*;

// ---------------------------------------------------------------------------
// Global middleware
// ---------------------------------------------------------------------------

/// Every request's framework middleware in one pass (one axum layer instead
/// of seven, which matters: each layer clones its inner service per request).
///
/// Order: method spoofing, request id, maintenance mode, `Application`
/// extension, session, kernel (redirects, flash, error rendering); on the way
/// out, security headers and the request id header.
pub(crate) async fn pipeline(State(app): State<Application>, req: Request, next: Next) -> Response {
    let mut req = match spoof_method(req).await {
        Ok(req) => req,
        Err(res) => return res,
    };
    let id = request_id(&mut req);
    let mut res = match maintenance_response(&app, &req) {
        Some(res) => res,
        None => {
            req.extensions_mut().insert(app.clone());
            crate::session::start_session(&app, req, |req| {
                super::kernel(&app, req, |req| next.run(req))
            })
            .await
        }
    };
    add_security_headers(&app, &mut res);
    if let Some(id) = id {
        res.headers_mut().insert("x-request-id", id);
    }
    res
}

/// Turns `POST` + `_method=PUT` (form field or `X-HTTP-Method-Override`) into `PUT`.
async fn spoof_method(mut req: Request) -> std::result::Result<Request, Response> {
    if req.method() != Method::POST {
        return Ok(req);
    }
    let mut method = req
        .headers()
        .get("x-http-method-override")
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let is_form = req
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|ct| ct.starts_with("application/x-www-form-urlencoded"));
    if method.is_none() && is_form {
        let (parts, body) = req.into_parts();
        let bytes = axum::body::to_bytes(body, 16 * 1024 * 1024)
            .await
            .map_err(|_| Error::http(413, "Payload Too Large").into_response())?;
        method = form_urlencoded::parse(&bytes)
            .find(|(k, _)| k == "_method")
            .map(|(_, v)| v.into_owned());
        req = Request::from_parts(parts, Body::from(bytes));
    }
    if let Some(m) = method.and_then(|m| Method::from_bytes(m.to_ascii_uppercase().as_bytes()).ok())
    {
        if matches!(m, Method::PUT | Method::PATCH | Method::DELETE) {
            *req.method_mut() = m;
        }
    }
    Ok(req)
}

/// Ensures the request has an `x-request-id` (reusing the incoming one) and
/// returns it for the response.
fn request_id(req: &mut Request) -> Option<HeaderValue> {
    let id = match req.headers().get("x-request-id") {
        Some(v) if v.to_str().is_ok() => return Some(v.clone()),
        _ => HeaderValue::from_str(&uuid::Uuid::new_v4().to_string()).ok()?,
    };
    req.headers_mut().insert("x-request-id", id.clone());
    Some(id)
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
fn add_security_headers(app: &Application, res: &mut Response) {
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
}

/// A 503 while `storage/framework/down` exists (`laxus down`), unless the
/// request carries the bypass secret.
fn maintenance_response(app: &Application, req: &Request) -> Option<Response> {
    let secret = app.maintenance_secret()?;
    let secret: &str = &secret;
    let bypass = !secret.is_empty()
        && req.uri().query().is_some_and(|q| {
            form_urlencoded::parse(q.as_bytes()).any(|(k, v)| {
                k == "secret" && crate::crypt::constant_time_eq(v.as_bytes(), secret.as_bytes())
            })
        });
    if bypass {
        return None;
    }
    if wants_json(req.headers(), req.uri().path()) {
        return Some(
            (
                StatusCode::SERVICE_UNAVAILABLE,
                axum::Json(serde_json::json!({"message": "Service Unavailable"})),
            )
                .into_response(),
        );
    }
    Some(
        (
            StatusCode::SERVICE_UNAVAILABLE,
            Html(simple_page(503, "Service Unavailable", None)),
        )
            .into_response(),
    )
}
