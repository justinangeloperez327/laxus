use laxus::prelude::*;

use crate::http::controllers::api_controller;

/// API routes: prefixed with `/api`, rate limited (the `api` middleware group).
/// Route names get an `api.` prefix so they don't clash with the web routes.
pub fn routes(r: &mut Router) {
    r.name("api.").group(|r| {
        r.get("/health", || async {
            Json(laxus::serde_json::json!({ "status": "ok" }))
        })
        .name("health");
        r.post("/tokens", api_controller::create_token)
            .name("tokens.store");
        r.resource(
            "posts",
            Resource::new()
                .index(api_controller::index)
                .show(api_controller::show),
        );

        // Bearer-token (or session) authenticated.
        r.middleware(["auth"]).group(|r| {
            r.get("/me", api_controller::me).name("me");
            r.post("/posts", api_controller::store).name("posts.store");
        });
    });
}
