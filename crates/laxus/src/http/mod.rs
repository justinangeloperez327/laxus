//! HTTP layer: routing, middleware, extractors and responses.

pub mod api_resource;
pub mod extract;
pub mod middleware;
pub mod response;
pub mod router;
pub mod upload;

use axum::http::HeaderMap;

pub use axum::http::{Method, StatusCode};
pub use axum::response::{Html, IntoResponse, Response};
pub use axum::{
    Form, Json, body::Body, extract::Path, extract::Query, extract::Request, middleware::Next,
};
/// WebSocket types for custom socket routes.
pub mod ws {
    pub use axum::extract::ws::{CloseFrame, Message, Utf8Bytes, WebSocket, WebSocketUpgrade};
}

pub use extract::{Bound, Inject, Pagination, QueryMap};
pub use middleware::{Middleware, MiddlewareParams, MiddlewareRegistry, middleware_fn};
pub use response::{Redirect, abort, back, json, or_404, redirect};
pub use router::{Resource, RouteHandle, RouteInfo, RouteTable, Router};
pub use upload::UploadedFile;

/// Whether the client expects JSON (Accept header, AJAX request, or an `/api` path).
pub fn wants_json(headers: &HeaderMap, path: &str) -> bool {
    let accept = headers
        .get(axum::http::header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default();
    let ajax = headers
        .get("x-requested-with")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("xmlhttprequest"));
    accept.contains("/json")
        || accept.contains("+json")
        || ajax
        || path == "/api"
        || path.starts_with("/api/")
}
