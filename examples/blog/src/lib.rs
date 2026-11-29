//! Blog: application bootstrap.

pub mod console;
pub mod database;
pub mod events;
pub mod http;
pub mod jobs;
pub mod listeners;
pub mod mail;
pub mod models;
pub mod policies;
pub mod providers;
pub mod routes;

use laxus::AppBuilder;

/// Builds the application. Used by `main.rs` and by tests.
pub fn app() -> AppBuilder {
    laxus::Application::builder()
        .provider(providers::AppServiceProvider)
        .provider(providers::EventServiceProvider)
        .middleware("admin", http::middleware::ensure_admin::EnsureAdmin)
        .routes(routes::web::routes)
        .api_routes(routes::api::routes)
        .migrations(database::migrations::all())
        .seeders(database::seeders::all())
        .commands(console::commands())
        .schedule(routes::console::schedule)
}
