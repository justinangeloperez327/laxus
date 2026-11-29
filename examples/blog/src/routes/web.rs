use laxus::prelude::*;

use crate::http::controllers::home_controller;

/// Web routes: sessions, cookies and CSRF protection (the `web` middleware group).
pub fn routes(r: &mut Router) {
    r.get("/", home_controller::index).name("home");

    r.middleware(["guest"]).group(|r| {
        r.get(
            "/login",
            crate::http::controllers::auth_controller::show_login,
        )
        .name("login");
        r.post("/login", crate::http::controllers::auth_controller::login)
            .middleware(["throttle:10,1"]);
        r.get(
            "/register",
            crate::http::controllers::auth_controller::show_register,
        )
        .name("register");
        r.post(
            "/register",
            crate::http::controllers::auth_controller::register,
        );
    });
    r.middleware(["auth"]).group(|r| {
        r.get(
            "/dashboard",
            crate::http::controllers::auth_controller::dashboard,
        )
        .name("dashboard");
        r.post("/logout", crate::http::controllers::auth_controller::logout)
            .name("logout");
    });
}
