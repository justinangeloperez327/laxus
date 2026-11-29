use laxus::prelude::*;

use crate::http::controllers::home_controller;

/// Web routes: sessions, cookies and CSRF protection (the `web` middleware group).
pub fn routes(r: &mut Router) {
    r.get("/", home_controller::index).name("home");

    // laxus:auth-routes
}
