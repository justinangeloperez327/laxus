use laxus::prelude::*;

/// Only the first registered user (id 1) is an admin in this example.
/// Registered as `admin` in `src/lib.rs`; must run after `auth`.
pub struct EnsureAdmin;

#[async_trait]
impl Middleware for EnsureAdmin {
    async fn handle(&self, req: Request, next: Next) -> Response {
        let is_admin = req
            .extensions()
            .get::<Session>()
            .and_then(|s| s.get::<i64>("_auth_id"))
            .is_some_and(|id| id == 1);
        if !is_admin {
            return abort(403, "Admins only.").into_response();
        }
        next.run(req).await
    }
}
