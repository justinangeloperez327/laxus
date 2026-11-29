use laxus::prelude::*;

/// Register in `src/lib.rs`: `.middleware("ensure-admin", ensure_admin::EnsureAdmin)`
/// then use it on routes: `r.get("/", h).middleware(["ensure-admin"])`.
pub struct EnsureAdmin;

#[async_trait]
impl Middleware for EnsureAdmin {
    async fn handle(&self, req: Request, next: Next) -> Response {
        // Before the request...
        let response = next.run(req).await;
        // ...after the response.
        response
    }
}
