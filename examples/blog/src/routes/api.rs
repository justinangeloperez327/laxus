use laxus::prelude::*;

/// API routes: prefixed with `/api`, rate limited (the `api` middleware group).
pub fn routes(r: &mut Router) {
    r.get("/health", || async {
        Json(laxus::serde_json::json!({ "status": "ok" }))
    })
    .name("api.health");
}
