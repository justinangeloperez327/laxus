//! Running named middleware on a route.

#[allow(unused_imports)]
use super::*;

/// Content-Security-Policy for files under `/storage` (user uploads).
pub const UPLOAD_CSP: &str = "default-src 'none'; img-src 'self' data:; media-src 'self'; style-src 'unsafe-inline'; sandbox";

pub(super) async fn run_middleware(
    State((m, params)): State<(Arc<dyn Middleware>, Arc<MiddlewareParams>)>,
    mut req: Request,
    next: Next,
) -> Response {
    req.extensions_mut().insert((*params).clone());
    m.handle(req, next).await
}
