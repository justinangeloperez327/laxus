//! Sessions, flash data and CSRF protection.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use axum::body::Body;
use axum::extract::{FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderValue, Method, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::app::Application;
use crate::db::Db;
use crate::error::{Error, Result, ValidationErrors};
use crate::http::Middleware;

pub type SessionMap = Map<String, Value>;

/// Persists session payloads.
#[async_trait]
pub trait SessionStore: Send + Sync {
    async fn load(&self, id: &str) -> Result<Option<SessionMap>>;
    async fn save(&self, id: &str, data: &SessionMap, lifetime: Duration) -> Result<()>;
    async fn destroy(&self, id: &str) -> Result<()>;
    /// Removes expired sessions; returns how many. Stores with native expiry
    /// (Redis) don't need to do anything.
    async fn gc(&self) -> Result<u64> {
        Ok(0)
    }
}

fn now_secs() -> i64 {
    chrono::Utc::now().timestamp()
}

/// In-process store (development and tests).
#[derive(Default)]
pub struct MemorySessionStore {
    data: Mutex<HashMap<String, (i64, SessionMap)>>,
}

#[async_trait]
impl SessionStore for MemorySessionStore {
    async fn load(&self, id: &str) -> Result<Option<SessionMap>> {
        let data = self.data.lock().unwrap();
        Ok(data
            .get(id)
            .filter(|(exp, _)| *exp > now_secs())
            .map(|(_, m)| m.clone()))
    }
    async fn save(&self, id: &str, data: &SessionMap, lifetime: Duration) -> Result<()> {
        let exp = now_secs() + lifetime.as_secs() as i64;
        let mut map = self.data.lock().unwrap_or_else(|p| p.into_inner());
        // Sweep expired sessions as the table grows so memory stays bounded.
        if map.len() >= 1_024 && map.len().is_power_of_two() {
            let now = now_secs();
            map.retain(|_, (e, _)| *e > now);
        }
        map.insert(id.to_string(), (exp, data.clone()));
        Ok(())
    }
    async fn destroy(&self, id: &str) -> Result<()> {
        self.data
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .remove(id);
        Ok(())
    }
    async fn gc(&self) -> Result<u64> {
        let mut map = self.data.lock().unwrap_or_else(|p| p.into_inner());
        let before = map.len();
        let now = now_secs();
        map.retain(|_, (e, _)| *e > now);
        Ok((before - map.len()) as u64)
    }
}

/// One JSON file per session in `storage/framework/sessions`.
pub struct FileSessionStore {
    dir: PathBuf,
}

impl FileSessionStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    fn path(&self, id: &str) -> Option<PathBuf> {
        id.chars()
            .all(|c| c.is_ascii_alphanumeric())
            .then(|| self.dir.join(id))
    }
}

#[async_trait]
impl SessionStore for FileSessionStore {
    async fn load(&self, id: &str) -> Result<Option<SessionMap>> {
        let Some(path) = self.path(id) else {
            return Ok(None);
        };
        let Ok(text) = tokio::fs::read_to_string(path).await else {
            return Ok(None);
        };
        let v: Value = serde_json::from_str(&text).unwrap_or_default();
        if v["expires"].as_i64().unwrap_or(0) <= now_secs() {
            return Ok(None);
        }
        Ok(v["data"].as_object().cloned())
    }
    async fn save(&self, id: &str, data: &SessionMap, lifetime: Duration) -> Result<()> {
        let Some(path) = self.path(id) else {
            return Ok(());
        };
        tokio::fs::create_dir_all(&self.dir).await?;
        let body =
            serde_json::json!({ "expires": now_secs() + lifetime.as_secs() as i64, "data": data });
        tokio::fs::write(path, body.to_string()).await?;
        Ok(())
    }
    async fn destroy(&self, id: &str) -> Result<()> {
        if let Some(path) = self.path(id) {
            let _ = tokio::fs::remove_file(path).await;
        }
        Ok(())
    }
    async fn gc(&self) -> Result<u64> {
        let mut removed = 0;
        let Ok(mut dir) = tokio::fs::read_dir(&self.dir).await else {
            return Ok(0);
        };
        let now = now_secs();
        while let Some(entry) = dir.next_entry().await? {
            let path = entry.path();
            if path.file_name().is_some_and(|n| n == ".gitignore") {
                continue;
            }
            let text = tokio::fs::read_to_string(&path).await.unwrap_or_default();
            let expires = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| v["expires"].as_i64())
                .unwrap_or(0);
            if expires <= now && tokio::fs::remove_file(&path).await.is_ok() {
                removed += 1;
            }
        }
        Ok(removed)
    }
}

/// Rows in a `sessions` table (see [`CreateSessionsTable`]).
pub struct DatabaseSessionStore {
    db: Db,
}

impl DatabaseSessionStore {
    pub fn new(db: Db) -> Self {
        Self { db }
    }
}

#[async_trait]
impl SessionStore for DatabaseSessionStore {
    async fn load(&self, id: &str) -> Result<Option<SessionMap>> {
        let row = self
            .db
            .table("sessions")
            .where_("id", id)
            .where_op("expires_at", ">", now_secs())
            .first()
            .await?;
        Ok(row
            .and_then(|r| r.get::<String>("payload").ok())
            .and_then(|p| serde_json::from_str(&p).ok()))
    }
    async fn save(&self, id: &str, data: &SessionMap, lifetime: Duration) -> Result<()> {
        let payload = Value::Object(data.clone()).to_string();
        let exp = now_secs() + lifetime.as_secs() as i64;
        let q = self.db.table("sessions").where_("id", id);
        if q.exists().await? {
            q.update([
                ("payload", crate::db::Value::from(payload)),
                ("expires_at", exp.into()),
            ])
            .await?;
        } else {
            self.db
                .table("sessions")
                .insert([
                    ("id", crate::db::Value::from(id)),
                    ("payload", payload.into()),
                    ("expires_at", exp.into()),
                ])
                .await?;
        }
        Ok(())
    }
    async fn destroy(&self, id: &str) -> Result<()> {
        self.db
            .table("sessions")
            .where_("id", id)
            .delete()
            .await
            .map(|_| ())
    }
    async fn gc(&self) -> Result<u64> {
        self.db
            .table("sessions")
            .where_op("expires_at", "<=", now_secs())
            .delete()
            .await
    }
}

/// Migration for the database session driver.
pub struct CreateSessionsTable;

#[async_trait]
impl crate::db::Migration for CreateSessionsTable {
    fn name(&self) -> &str {
        "0000_00_00_000001_create_sessions_table"
    }
    async fn up(&self, schema: &crate::db::Schema) -> Result<()> {
        schema
            .create("sessions", |t| {
                t.string_len("id", 64).primary();
                t.text("payload");
                t.big_integer("expires_at").index();
            })
            .await
    }
    async fn down(&self, schema: &crate::db::Schema) -> Result<()> {
        schema.drop_if_exists("sessions").await
    }
}

/// Session configuration and store.
pub struct SessionManager {
    pub store: Arc<dyn SessionStore>,
    /// Chance per request of running `gc` in the background: `(hits, out_of)`.
    pub lottery: (u32, u32),
    pub cookie: String,
    pub lifetime: Duration,
    pub secure: bool,
    pub same_site: String,
}

struct Inner {
    id: String,
    data: SessionMap,
    regenerate: bool,
    invalidate: bool,
}

/// The current request's session. Cheap to clone; changes are saved after the response.
#[derive(Clone)]
pub struct Session {
    inner: Arc<Mutex<Inner>>,
}

const FLASH_NEW: &str = "_flash.new";
const FLASH_OLD: &str = "_flash.old";

fn new_id() -> String {
    use rand::Rng;
    rand::thread_rng()
        .sample_iter(&rand::distributions::Alphanumeric)
        .take(40)
        .map(char::from)
        .collect()
}

impl Session {
    pub fn new(id: String, data: SessionMap) -> Self {
        Self {
            inner: Arc::new(Mutex::new(Inner {
                id,
                data,
                regenerate: false,
                invalidate: false,
            })),
        }
    }

    pub fn id(&self) -> String {
        self.inner.lock().unwrap().id.clone()
    }

    pub fn get_value(&self, key: &str) -> Option<Value> {
        self.inner.lock().unwrap().data.get(key).cloned()
    }

    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        self.get_value(key)
            .and_then(|v| serde_json::from_value(v).ok())
    }

    pub fn has(&self, key: &str) -> bool {
        self.get_value(key).is_some_and(|v| !v.is_null())
    }

    pub fn put(&self, key: &str, value: impl Serialize) {
        let v = serde_json::to_value(value).unwrap_or_default();
        self.inner.lock().unwrap().data.insert(key.to_string(), v);
    }

    pub fn forget(&self, key: &str) {
        self.inner.lock().unwrap().data.remove(key);
    }

    /// Gets and removes a value.
    pub fn pull<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        let v = self.inner.lock().unwrap().data.remove(key);
        v.and_then(|v| serde_json::from_value(v).ok())
    }

    /// All non-internal values.
    pub fn all(&self) -> SessionMap {
        self.inner
            .lock()
            .unwrap()
            .data
            .iter()
            .filter(|(k, _)| !k.starts_with('_'))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    fn list(data: &SessionMap, key: &str) -> Vec<String> {
        data.get(key)
            .and_then(|v| serde_json::from_value(v.clone()).ok())
            .unwrap_or_default()
    }

    /// Stores `value` for the next request only.
    pub fn flash(&self, key: &str, value: impl Serialize) {
        let v = serde_json::to_value(value).unwrap_or_default();
        let mut inner = self.inner.lock().unwrap();
        inner.data.insert(key.to_string(), v);
        let mut new = Self::list(&inner.data, FLASH_NEW);
        if !new.iter().any(|k| k == key) {
            new.push(key.to_string());
        }
        let old: Vec<String> = Self::list(&inner.data, FLASH_OLD)
            .into_iter()
            .filter(|k| k != key)
            .collect();
        inner.data.insert(FLASH_NEW.into(), serde_json::json!(new));
        inner.data.insert(FLASH_OLD.into(), serde_json::json!(old));
    }

    /// Keeps the current flash data for one more request.
    pub fn reflash(&self) {
        let mut inner = self.inner.lock().unwrap();
        let mut new = Self::list(&inner.data, FLASH_NEW);
        new.extend(Self::list(&inner.data, FLASH_OLD));
        inner.data.insert(FLASH_NEW.into(), serde_json::json!(new));
        inner.data.insert(FLASH_OLD.into(), serde_json::json!([]));
    }

    /// Removes last request's flash data and marks this request's flash as old.
    pub(crate) fn age_flash(&self) {
        let mut inner = self.inner.lock().unwrap();
        for k in Self::list(&inner.data, FLASH_OLD) {
            inner.data.remove(&k);
        }
        let new = Self::list(&inner.data, FLASH_NEW);
        inner.data.insert(FLASH_OLD.into(), serde_json::json!(new));
        inner.data.insert(FLASH_NEW.into(), serde_json::json!([]));
    }

    /// The CSRF token, created on first use.
    pub fn token(&self) -> String {
        if let Some(t) = self.get::<String>("_token") {
            return t;
        }
        let t = new_id();
        self.put("_token", &t);
        t
    }

    pub fn regenerate_token(&self) {
        self.put("_token", new_id());
    }

    /// New session id, same data (call after login).
    pub fn regenerate(&self) {
        self.inner.lock().unwrap().regenerate = true;
        self.regenerate_token();
    }

    /// Clears all data and issues a new id (call on logout).
    pub fn invalidate(&self) {
        let mut inner = self.inner.lock().unwrap();
        inner.data.clear();
        inner.invalidate = true;
    }

    /// Validation errors flashed by the previous request.
    pub fn errors(&self) -> ValidationErrors {
        self.get("errors").unwrap_or_default()
    }

    /// Old input value flashed after a failed validation.
    pub fn old(&self, key: &str) -> Option<Value> {
        self.get_value("_old_input")
            .and_then(|v| v.get(key).cloned())
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Session {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self> {
        parts
            .extensions
            .get::<Session>()
            .cloned()
            .ok_or_else(|| Error::msg("sessions are disabled (session.driver = \"none\")"))
    }
}

pub(crate) fn read_cookie(headers: &axum::http::HeaderMap, name: &str) -> Option<String> {
    for h in headers.get_all(header::COOKIE) {
        let Ok(s) = h.to_str() else { continue };
        for pair in s.split(';') {
            if let Some((k, v)) = pair.trim().split_once('=') {
                if k == name {
                    return Some(v.to_string());
                }
            }
        }
    }
    None
}

/// Signed cookie value for a session id.
pub(crate) fn cookie_value(app: &Application, id: &str) -> Result<String> {
    Ok(format!("{id}.{}", app.encrypter()?.sign(id)))
}

/// Starts the session, runs the request, then saves the session and sets the cookie.
pub(crate) async fn start_session(
    State(app): State<Application>,
    mut req: Request,
    next: Next,
) -> Response {
    let Some(mgr) = app.sessions() else {
        return next.run(req).await;
    };
    let enc = match app.encrypter() {
        Ok(e) => e,
        Err(e) => return e.into_response(),
    };
    let incoming = read_cookie(req.headers(), &mgr.cookie).and_then(|v| {
        let (id, sig) = v.rsplit_once('.')?;
        enc.verify(id, sig).then(|| id.to_string())
    });
    let loaded = match &incoming {
        Some(id) => mgr
            .store
            .load(id)
            .await
            .ok()
            .flatten()
            .map(|d| (id.clone(), d)),
        None => None,
    };
    let (id, data) = loaded.unwrap_or_else(|| (new_id(), SessionMap::new()));
    let session = Session::new(id, data);
    session.age_flash();
    req.extensions_mut().insert(session.clone());

    let mut res = next.run(req).await;

    let (id, data) = {
        let mut inner = session.inner.lock().unwrap();
        if inner.invalidate || inner.regenerate {
            let old = std::mem::replace(&mut inner.id, new_id());
            let store = mgr.store.clone();
            tokio::spawn(async move {
                let _ = store.destroy(&old).await;
            });
        }
        (inner.id.clone(), inner.data.clone())
    };
    let (hits, out_of) = mgr.lottery;
    if out_of > 0 && rand::Rng::gen_range(&mut rand::thread_rng(), 0..out_of) < hits {
        let store = mgr.store.clone();
        tokio::spawn(async move {
            match store.gc().await {
                Ok(n) if n > 0 => tracing::debug!("session gc removed {n} expired sessions"),
                Ok(_) => {}
                Err(e) => tracing::warn!("session gc failed: {e}"),
            }
        });
    }
    if let Err(e) = mgr.store.save(&id, &data, mgr.lifetime).await {
        tracing::error!("failed to save session: {e}");
    }
    let mut cookie = format!(
        "{}={}.{}; Path=/; HttpOnly; SameSite={}; Max-Age={}",
        mgr.cookie,
        id,
        enc.sign(&id),
        mgr.same_site,
        mgr.lifetime.as_secs()
    );
    if mgr.secure {
        cookie.push_str("; Secure");
    }
    if let Ok(v) = HeaderValue::from_str(&cookie) {
        res.headers_mut().append(header::SET_COOKIE, v);
    }
    res
}

/// `csrf` middleware: requires `_token` (form field) or `X-CSRF-TOKEN` on unsafe methods.
/// Skipped in the `testing` environment and for paths listed in `session.csrf_except`.
pub struct VerifyCsrfToken;

#[async_trait]
impl Middleware for VerifyCsrfToken {
    async fn handle(&self, req: Request, next: Next) -> Response {
        if matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS) {
            return next.run(req).await;
        }
        let Some(app) = req.extensions().get::<Application>().cloned() else {
            return next.run(req).await;
        };
        if app.environment() == "testing" && !app.config().bool("session.csrf_in_tests", false) {
            return next.run(req).await;
        }
        let except: Vec<String> = app.config().get_or("session.csrf_except", vec![]);
        let path = req.uri().path().to_string();
        if except
            .iter()
            .any(|e| e == &path || (e.ends_with('*') && path.starts_with(e.trim_end_matches('*'))))
        {
            return next.run(req).await;
        }
        let Some(session) = req.extensions().get::<Session>().cloned() else {
            return next.run(req).await;
        };
        let mut token = req
            .headers()
            .get("x-csrf-token")
            .or_else(|| req.headers().get("x-xsrf-token"))
            .and_then(|v| v.to_str().ok())
            .map(str::to_string);
        let mut req = req;
        if token.is_none() {
            let is_form = req
                .headers()
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .is_some_and(|ct| ct.starts_with("application/x-www-form-urlencoded"));
            if is_form {
                let (parts, body) = req.into_parts();
                let bytes = match axum::body::to_bytes(body, 16 * 1024 * 1024).await {
                    Ok(b) => b,
                    Err(_) => return Error::http(413, "Payload Too Large").into_response(),
                };
                token = form_urlencoded::parse(&bytes)
                    .find(|(k, _)| k == "_token")
                    .map(|(_, v)| v.into_owned());
                req = Request::from_parts(parts, Body::from(bytes));
            }
        }
        let expected = session.token();
        match token {
            Some(t) if constant_eq(t.as_bytes(), expected.as_bytes()) => next.run(req).await,
            _ => Error::http(419, "CSRF token mismatch.").into_response(),
        }
    }
}

fn constant_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flash_lives_for_one_request() {
        let s = Session::new("a".into(), SessionMap::new());
        s.flash("status", "saved");
        // next request
        s.age_flash();
        assert_eq!(s.get::<String>("status").as_deref(), Some("saved"));
        // request after that
        s.age_flash();
        assert!(!s.has("status"));
    }
}
