use laxus::prelude::*;

use crate::http::controllers::{auth_controller, password_controller, verification_controller};

/// Authentication routes (installed by `laxus make:auth`).
pub fn routes(r: &mut Router) {
    r.middleware(["guest"]).group(|r| {
        r.get("/login", auth_controller::show_login).name("login");
        r.post("/login", auth_controller::login)
            .middleware(["throttle:10,1"]);
        r.get("/register", auth_controller::show_register)
            .name("register");
        r.post("/register", auth_controller::register);
        r.get("/forgot-password", password_controller::show_forgot)
            .name("password.request");
        r.post("/forgot-password", password_controller::send_link)
            .name("password.email")
            .middleware(["throttle:6,1"]);
        r.get("/reset-password/{token}", password_controller::show_reset)
            .name("password.reset");
        r.post("/reset-password", password_controller::reset)
            .name("password.store");
    });

    r.middleware(["auth"]).group(|r| {
        r.post("/logout", auth_controller::logout).name("logout");
        r.get("/email/verify", verification_controller::notice)
            .name("verification.notice");
        r.get("/email/verify/{id}/{hash}", verification_controller::verify)
            .name("verification.verify")
            .middleware(["signed", "throttle:6,1"]);
        r.post(
            "/email/verification-notification",
            verification_controller::resend,
        )
        .name("verification.send")
        .middleware(["throttle:6,1"]);
    });

    r.middleware(["auth", "verified"]).group(|r| {
        r.get("/dashboard", auth_controller::dashboard)
            .name("dashboard");
    });
}
