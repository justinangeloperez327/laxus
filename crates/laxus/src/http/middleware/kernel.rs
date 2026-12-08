//! The HTTP kernel: redirect targets, flash data and error rendering.

#[allow(unused_imports)]
use super::*;

/// The HTTP kernel: resolves redirect targets, applies flash data and renders errors
/// as JSON, HTML or a redirect depending on the request.
pub(crate) async fn kernel<F, Fut>(app: &Application, req: Request, run: F) -> Response
where
    F: FnOnce(Request) -> Fut,
    Fut: Future<Output = Response>,
{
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
    let mut res = run(req).await;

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
        return render_error(app, &report, json, referer, session);
    }
    res
}

pub(super) fn render_error(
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

pub(super) fn escape(s: &str) -> String {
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
