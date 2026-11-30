//! # Laxus
//!
//! A batteries-included, Laravel-inspired web framework for Rust.
//!
//! ```no_run
//! use laxus::prelude::*;
//!
//! async fn hello() -> &'static str { "Hello from Laxus" }
//!
//! fn main() {
//!     laxus::run(Application::builder().routes(|r| { r.get("/", hello).name("home"); }));
//! }
//! ```

extern crate self as laxus;

pub mod app;
pub mod auth;
pub mod broadcast;
pub mod cache;
pub mod config;
pub mod console;
pub mod container;
pub mod crypt;
pub mod db;
pub mod error;
pub mod events;
pub mod fake;
pub mod http;
mod logging;
pub mod mail;
pub mod notification;
pub mod queue;
#[cfg(feature = "redis")]
pub mod redis;
pub mod schedule;
pub mod session;
pub mod storage;
mod sync;
pub mod testing;
pub mod translation;
pub mod validation;
pub mod view;

pub use app::{AppBuilder, Application, ServiceProvider};
pub use error::{Error, Result, ValidationErrors};
pub use laxus_macros::{Model, Validate};

// Re-exports used by generated code and applications.
pub use async_trait::async_trait;
pub use minijinja::context;
pub use {axum, chrono, clap, minijinja, serde, serde_json, sqlx, tokio, tracing};

/// Everything a typical controller or provider needs.
pub mod prelude {
    pub use crate::app::{AppBuilder, Application, ServiceProvider};
    pub use crate::auth::{Auth, Authenticatable, Gate, Policy};
    pub use crate::console::Command;
    pub use crate::crypt::Hash;
    pub use crate::db::{Blueprint, Db, Factory, Migration, Model, Schema, Seeder, Value};
    pub use crate::error::{Error, Result, ValidationErrors};
    pub use crate::events::Listener;
    pub use crate::fake::Faker;
    pub use crate::http::{
        Bound, Form, Html, Inject, IntoResponse, Json, Middleware, Next, Pagination, Path, Query,
        Redirect, Request, Resource, Response, Router, StatusCode, UploadedFile, abort, back, json,
        or_404, redirect,
    };
    pub use crate::mail::Mailable;
    pub use crate::queue::Job;
    pub use crate::schedule::Schedule;
    pub use crate::session::Session;
    pub use crate::validation::{Valid, Validate};
    pub use crate::view::Views;
    pub use crate::{Model, Validate, async_trait, context};
    pub use serde::{Deserialize, Serialize};
    pub use std::sync::Arc;
}

/// Builds the application and runs the console kernel with the process arguments
/// (no arguments = `serve`). Exits the process with the command's status.
pub fn run(builder: AppBuilder) {
    let rt = match tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => rt,
        Err(e) => {
            eprintln!("error: could not start the async runtime: {e}");
            std::process::exit(1);
        }
    };
    let code = rt.block_on(async move {
        let app = match builder.build().await {
            Ok(a) => a,
            Err(e) => {
                eprintln!("error: {e}");
                return 1;
            }
        };
        match console::run(&app, std::env::args().collect()).await {
            Ok(()) => 0,
            Err(e) => {
                eprintln!("error: {e}");
                1
            }
        }
    });
    std::process::exit(code)
}
