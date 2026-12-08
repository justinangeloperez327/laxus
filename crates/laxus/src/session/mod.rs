//! Sessions, flash data and CSRF protection.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use axum::body::Body;
use axum::extract::{FromRequestParts, Request};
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
use crate::sync::MutexExt;

mod middleware;
mod stores;

#[allow(unused_imports)]
pub use middleware::*;
#[allow(unused_imports)]
pub use stores::*;

pub type SessionMap = Map<String, Value>;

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

    /// The session id. A new session gets one on first use.
    pub fn id(&self) -> String {
        let mut inner = self.inner.lock_safe();
        if inner.id.is_empty() {
            inner.id = new_id();
        }
        inner.id.clone()
    }

    pub fn get_value(&self, key: &str) -> Option<Value> {
        self.inner.lock_safe().data.get(key).cloned()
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
        self.inner.lock_safe().data.insert(key.to_string(), v);
    }

    pub fn forget(&self, key: &str) {
        self.inner.lock_safe().data.remove(key);
    }

    /// Gets and removes a value.
    pub fn pull<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        let v = self.inner.lock_safe().data.remove(key);
        v.and_then(|v| serde_json::from_value(v).ok())
    }

    /// All non-internal values.
    pub fn all(&self) -> SessionMap {
        self.inner
            .lock_safe()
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
        let mut inner = self.inner.lock_safe();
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
        let mut inner = self.inner.lock_safe();
        let mut new = Self::list(&inner.data, FLASH_NEW);
        new.extend(Self::list(&inner.data, FLASH_OLD));
        inner.data.insert(FLASH_NEW.into(), serde_json::json!(new));
        inner.data.insert(FLASH_OLD.into(), serde_json::json!([]));
    }

    /// Removes last request's flash data and marks this request's flash as old.
    /// Whether `data` holds nothing but empty flash bookkeeping.
    pub(crate) fn is_blank(data: &SessionMap) -> bool {
        data.iter().all(|(k, v)| {
            (k == FLASH_OLD || k == FLASH_NEW) && v.as_array().is_some_and(Vec::is_empty)
        })
    }

    pub(crate) fn age_flash(&self) {
        let mut inner = self.inner.lock_safe();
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
        self.inner.lock_safe().regenerate = true;
        self.regenerate_token();
    }

    /// Clears all data and issues a new id (call on logout).
    pub fn invalidate(&self) {
        let mut inner = self.inner.lock_safe();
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
