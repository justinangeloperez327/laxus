use laxus::prelude::*;

use crate::http::controllers::{
    admin_controller, comment_controller, home_controller, post_controller,
};

/// Web routes: sessions, cookies and CSRF protection (the `web` middleware group).
pub fn routes(r: &mut Router) {
    r.get("/", home_controller::index).name("home");

    // Login, registration, password reset, email verification, dashboard.
    crate::routes::auth::routes(r);

    // Public: list and read posts.
    r.resource(
        "posts",
        Resource::new()
            .index(post_controller::index)
            .show(post_controller::show),
    );

    r.middleware(["auth", "verified"]).group(|r| {
        r.resource(
            "posts",
            Resource::new()
                .create(post_controller::create)
                .store(post_controller::store)
                .edit(post_controller::edit)
                .update(post_controller::update)
                .destroy(post_controller::destroy),
        );
        r.post("/posts/{post}/comments", comment_controller::store)
            .name("posts.comments.store");
        r.get("/admin", admin_controller::index)
            .name("admin")
            .middleware(["admin"]);
    });
}
