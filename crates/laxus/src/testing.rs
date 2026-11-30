//! HTTP and database testing helpers.
//!
//! ```no_run
//! use laxus::prelude::*;
//! use laxus::testing::TestApp;
//!
//! #[tokio::test]
//! async fn home_page() {
//!     let app = Application::builder().routes(|r| { r.get("/", || async { "Welcome" }); });
//!     let t = TestApp::with_database(app).await;
//!     t.get("/").await.assert_ok().assert_see("Welcome");
//! }
//! # fn main() {}
//! ```

// Test helpers fail by panicking, like `assert!`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::HashMap;
use std::sync::Mutex;

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use bytes::Bytes;
use serde::de::DeserializeOwned;
use serde_json::Value as Json;
use tower::ServiceExt;

use crate::app::{AppBuilder, Application};
use crate::db::{Db, Value};
use crate::session::SessionMap;
use crate::sync::MutexExt;

fn test_database_url() -> Option<String> {
    std::env::var("LAXUS_TEST_DATABASE_URL")
        .ok()
        .filter(|u| !u.is_empty())
}

/// An application under test with a cookie jar.
pub struct TestApp {
    app: Application,
    router: axum::Router,
    cookies: Mutex<HashMap<String, String>>,
}

impl TestApp {
    /// Builds the app with [`AppBuilder::testing`] settings.
    ///
    /// Set `LAXUS_TEST_DATABASE_URL` to run against a real database server
    /// instead of in-memory SQLite (run such tests with `--test-threads=1`).
    pub async fn new(builder: AppBuilder) -> Self {
        let mut builder = builder.testing();
        if let Some(url) = test_database_url() {
            builder = builder.set("database.connections.testing.url", url);
        }
        let app = builder.build().await.expect("failed to build application");
        let router = app.http();
        Self {
            app,
            router,
            cookies: Mutex::default(),
        }
    }

    /// Like [`TestApp::new`] and runs all migrations on a fresh database
    /// (dropping existing tables first when `LAXUS_TEST_DATABASE_URL` is set).
    pub async fn with_database(builder: AppBuilder) -> Self {
        let t = Self::new(builder).await;
        let migrator = t.app.migrator().expect("database");
        if test_database_url().is_some() {
            migrator.fresh().await.expect("migrations failed");
        } else {
            migrator.run().await.expect("migrations failed");
        }
        t
    }

    pub fn app(&self) -> &Application {
        &self.app
    }

    pub fn db(&self) -> Db {
        self.app.db().expect("database")
    }

    /// The `Cookie` header the next request would send (e.g. for a WebSocket client).
    pub fn cookie_header(&self) -> Option<String> {
        let jar = self.cookies.lock_safe();
        (!jar.is_empty()).then(|| {
            jar.iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("; ")
        })
    }

    /// Sends a request (adding cookies) and records `Set-Cookie`.
    pub async fn send(&self, mut req: Request<Body>) -> TestResponse {
        // Browsers always send Host; same-origin checks (e.g. `back()`) rely on it.
        if !req.headers().contains_key(header::HOST) {
            req.headers_mut().insert(
                header::HOST,
                axum::http::HeaderValue::from_static("localhost"),
            );
        }
        if let Some(c) = self.cookie_header() {
            req.headers_mut().insert(header::COOKIE, c.parse().unwrap());
        }
        let res = self.router.clone().oneshot(req).await.expect("infallible");
        for v in res.headers().get_all(header::SET_COOKIE) {
            let Ok(s) = v.to_str() else { continue };
            let first = s.split(';').next().unwrap_or_default();
            if let Some((k, val)) = first.split_once('=') {
                let mut jar = self.cookies.lock_safe();
                if s.contains("Max-Age=0") || val.is_empty() {
                    jar.remove(k);
                } else {
                    jar.insert(k.to_string(), val.to_string());
                }
            }
        }
        let status = res.status();
        let headers = res.headers().clone();
        let body = axum::body::to_bytes(res.into_body(), usize::MAX)
            .await
            .unwrap_or_default();
        TestResponse {
            status,
            headers,
            body,
        }
    }

    fn request(method: &str, uri: &str) -> axum::http::request::Builder {
        Request::builder().method(method).uri(uri)
    }

    pub async fn get(&self, uri: &str) -> TestResponse {
        self.send(Self::request("GET", uri).body(Body::empty()).unwrap())
            .await
    }

    /// GET with `Accept: application/json`.
    pub async fn get_json(&self, uri: &str) -> TestResponse {
        self.send(
            Self::request("GET", uri)
                .header(header::ACCEPT, "application/json")
                .body(Body::empty())
                .unwrap(),
        )
        .await
    }

    async fn form(&self, method: &str, uri: &str, fields: &[(&str, &str)]) -> TestResponse {
        let body = serde_urlencoded::to_string(fields).unwrap();
        let req = Self::request(method, uri)
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .header(header::REFERER, "http://localhost/previous")
            .body(Body::from(body))
            .unwrap();
        self.send(req).await
    }

    async fn json(&self, method: &str, uri: &str, body: Json) -> TestResponse {
        let req = Self::request(method, uri)
            .header(header::CONTENT_TYPE, "application/json")
            .header(header::ACCEPT, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        self.send(req).await
    }

    /// `multipart/form-data` POST with text fields and files `(field, file name, content type, bytes)`.
    pub async fn post_multipart(
        &self,
        uri: &str,
        fields: &[(&str, &str)],
        files: &[(&str, &str, &str, &[u8])],
    ) -> TestResponse {
        let boundary = "laxus-test-boundary-7MA4YWxkTrZu0gW";
        let mut body: Vec<u8> = vec![];
        for (k, v) in fields {
            body.extend(
                format!(
                    "--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}\r\n"
                )
                .as_bytes(),
            );
        }
        for (k, name, ct, data) in files {
            body.extend(
                format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"; filename=\"{name}\"\r\nContent-Type: {ct}\r\n\r\n")
                    .as_bytes(),
            );
            body.extend_from_slice(data);
            body.extend(b"\r\n");
        }
        body.extend(format!("--{boundary}--\r\n").as_bytes());
        let req = Self::request("POST", uri)
            .header(
                header::CONTENT_TYPE,
                format!("multipart/form-data; boundary={boundary}"),
            )
            .header(header::ACCEPT, "application/json")
            .body(Body::from(body))
            .unwrap();
        self.send(req).await
    }

    /// Form POST (with `Referer: http://localhost/previous`).
    pub async fn post(&self, uri: &str, fields: &[(&str, &str)]) -> TestResponse {
        self.form("POST", uri, fields).await
    }
    pub async fn put(&self, uri: &str, fields: &[(&str, &str)]) -> TestResponse {
        self.form("PUT", uri, fields).await
    }
    pub async fn patch(&self, uri: &str, fields: &[(&str, &str)]) -> TestResponse {
        self.form("PATCH", uri, fields).await
    }
    pub async fn delete(&self, uri: &str) -> TestResponse {
        self.form("DELETE", uri, &[]).await
    }
    pub async fn post_json(&self, uri: &str, body: Json) -> TestResponse {
        self.json("POST", uri, body).await
    }
    pub async fn put_json(&self, uri: &str, body: Json) -> TestResponse {
        self.json("PUT", uri, body).await
    }
    pub async fn patch_json(&self, uri: &str, body: Json) -> TestResponse {
        self.json("PATCH", uri, body).await
    }
    pub async fn delete_json(&self, uri: &str) -> TestResponse {
        self.json("DELETE", uri, serde_json::json!({})).await
    }

    /// Logs in as `user_id` for subsequent requests.
    pub async fn acting_as(&self, user_id: i64) -> &Self {
        let mgr = self.app.sessions().expect("sessions are disabled");
        let id: String = uuid::Uuid::new_v4().simple().to_string();
        let mut data = SessionMap::new();
        data.insert("_auth_id".into(), user_id.into());
        mgr.store.save(&id, &data, mgr.lifetime).await.unwrap();
        let value = crate::session::cookie_value(&self.app, &id).unwrap();
        self.cookies.lock_safe().insert(mgr.cookie.clone(), value);
        self
    }

    /// Current session contents.
    pub async fn session(&self) -> SessionMap {
        let Some(mgr) = self.app.sessions() else {
            return SessionMap::new();
        };
        let Some(raw) = self.cookies.lock_safe().get(&mgr.cookie).cloned() else {
            return SessionMap::new();
        };
        let id = raw
            .rsplit_once('.')
            .map(|(i, _)| i.to_string())
            .unwrap_or(raw);
        mgr.store.load(&id).await.ok().flatten().unwrap_or_default()
    }

    pub async fn assert_session_has(&self, key: &str) {
        let s = self.session().await;
        assert!(
            s.get(key).is_some_and(|v| !v.is_null()),
            "session is missing `{key}`: {s:?}"
        );
    }

    /// Asserts the session has validation errors for `fields`.
    pub async fn assert_session_has_errors(&self, fields: &[&str]) {
        let s = self.session().await;
        let errors = s.get("errors").cloned().unwrap_or_default();
        for f in fields {
            assert!(
                errors.get(f).is_some(),
                "session has no error for `{f}`: {errors}"
            );
        }
    }

    pub async fn assert_session_has_no_errors(&self) {
        let s = self.session().await;
        assert!(
            s.get("errors")
                .is_none_or(|e| e.as_object().is_none_or(|o| o.is_empty())),
            "unexpected errors: {:?}",
            s.get("errors")
        );
    }

    fn where_all(&self, table: &str, data: &[(&str, Value)]) -> crate::db::QueryBuilder {
        let mut q = self.db().table(table);
        for (k, v) in data {
            q = q.where_(k, v.clone());
        }
        q
    }

    pub async fn assert_database_has(&self, table: &str, data: &[(&str, Value)]) {
        let n = self.where_all(table, data).count().await.unwrap();
        assert!(n > 0, "no row in `{table}` matching {data:?}");
    }

    pub async fn assert_database_missing(&self, table: &str, data: &[(&str, Value)]) {
        let n = self.where_all(table, data).count().await.unwrap();
        assert_eq!(n, 0, "found a row in `{table}` matching {data:?}");
    }

    pub async fn assert_database_count(&self, table: &str, expected: i64) {
        let n = self.db().table(table).count().await.unwrap();
        assert_eq!(
            n, expected,
            "expected {expected} rows in `{table}`, found {n}"
        );
    }
}

/// A captured response with fluent assertions.
#[derive(Debug, Clone)]
pub struct TestResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Bytes,
}

impl TestResponse {
    pub fn status(&self) -> u16 {
        self.status.as_u16()
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).to_string()
    }

    pub fn json<T: DeserializeOwned>(&self) -> T {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|e| panic!("response is not valid JSON ({e}): {}", self.text()))
    }

    pub fn header(&self, name: &str) -> Option<String> {
        self.headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
    }

    #[track_caller]
    pub fn assert_status(&self, status: u16) -> &Self {
        assert_eq!(
            self.status.as_u16(),
            status,
            "unexpected status; body: {}",
            self.text()
        );
        self
    }

    #[track_caller]
    pub fn assert_ok(&self) -> &Self {
        self.assert_status(200)
    }
    #[track_caller]
    pub fn assert_created(&self) -> &Self {
        self.assert_status(201)
    }
    #[track_caller]
    pub fn assert_no_content(&self) -> &Self {
        self.assert_status(204)
    }
    #[track_caller]
    pub fn assert_not_found(&self) -> &Self {
        self.assert_status(404)
    }
    #[track_caller]
    pub fn assert_unauthorized(&self) -> &Self {
        self.assert_status(401)
    }
    #[track_caller]
    pub fn assert_forbidden(&self) -> &Self {
        self.assert_status(403)
    }
    #[track_caller]
    pub fn assert_unprocessable(&self) -> &Self {
        self.assert_status(422)
    }

    /// Asserts a 3xx redirect, optionally to a location ending with `to`.
    #[track_caller]
    pub fn assert_redirect(&self, to: Option<&str>) -> &Self {
        assert!(
            self.status.is_redirection(),
            "expected redirect, got {}; body: {}",
            self.status,
            self.text()
        );
        if let Some(to) = to {
            let loc = self.header("location").unwrap_or_default();
            assert!(
                loc.ends_with(to),
                "expected redirect to `{to}`, got `{loc}`"
            );
        }
        self
    }

    #[track_caller]
    pub fn assert_see(&self, text: &str) -> &Self {
        assert!(
            self.text().contains(text),
            "response does not contain `{text}`:\n{}",
            self.text()
        );
        self
    }

    #[track_caller]
    pub fn assert_dont_see(&self, text: &str) -> &Self {
        assert!(
            !self.text().contains(text),
            "response unexpectedly contains `{text}`"
        );
        self
    }

    #[track_caller]
    pub fn assert_header(&self, name: &str, value: &str) -> &Self {
        assert_eq!(self.header(name).as_deref(), Some(value), "header `{name}`");
        self
    }

    /// Asserts the JSON value at a dotted path (`data.0.title`).
    #[track_caller]
    pub fn assert_json_path(&self, path: &str, expected: Json) -> &Self {
        let root: Json = self.json();
        let mut cur = &root;
        for part in path.split('.') {
            cur = match part.parse::<usize>() {
                Ok(i) => &cur[i],
                Err(_) => &cur[part],
            };
        }
        assert_eq!(cur, &expected, "JSON at `{path}` in {root}");
        self
    }

    /// Asserts a 422 JSON response with errors for `fields`.
    #[track_caller]
    pub fn assert_json_validation_errors(&self, fields: &[&str]) -> &Self {
        self.assert_status(422);
        let body: Json = self.json();
        for f in fields {
            assert!(
                body["errors"].get(f).is_some(),
                "no validation error for `{f}` in {body}"
            );
        }
        self
    }
}
