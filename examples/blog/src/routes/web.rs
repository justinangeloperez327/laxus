use laxus::prelude::*;

use crate::http::controllers::{
    admin_controller, auth_controller, comment_controller, home_controller, post_controller,
};

/// Web routes: sessions, cookies and CSRF protection (the `web` middleware group).
pub fn routes(r: &mut Router) {
    r.get("/", home_controller::index).name("home");

    r.middleware(["guest"]).group(|r| {
        r.get("/login", auth_controller::show_login).name("login");
        r.post("/login", auth_controller::login)
            .middleware(["throttle:10,1"]);
        r.get("/register", auth_controller::show_register)
            .name("register");
        r.post("/register", auth_controller::register);
    });

    // Public: list and read posts.
    r.resource(
        "posts",
        Resource::new()
            .index(post_controller::index)
            .show(post_controller::show),
    );

    r.middleware(["auth"]).group(|r| {
        r.get("/dashboard", auth_controller::dashboard)
            .name("dashboard");
        r.post("/logout", auth_controller::logout).name("logout");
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
