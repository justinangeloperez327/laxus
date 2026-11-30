//! Cache with memory, file and database stores.

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::db::Db;
use crate::error::Result;

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Backend for [`Cache`]. Values are JSON; `ttl = None` means forever.
#[async_trait]
pub trait Store: Send + Sync {
    async fn get(&self, key: &str) -> Result<Option<Value>>;
    async fn put(&self, key: &str, value: Value, ttl: Option<Duration>) -> Result<()>;
    async fn forget(&self, key: &str) -> Result<bool>;
    async fn flush(&self) -> Result<()>;
    /// Removes expired entries; returns how many. Stores with native expiry
    /// (Redis) don't need to do anything.
    async fn prune(&self) -> Result<u64> {
        Ok(0)
    }
}

/// In-process store.
#[derive(Default)]
pub struct MemoryStore {
    data: Mutex<HashMap<String, (Option<i64>, Value)>>,
}

#[async_trait]
impl Store for MemoryStore {
    async fn get(&self, key: &str) -> Result<Option<Value>> {
        let mut data = self.data.lock().unwrap();
        match data.get(key) {
            Some((Some(exp), _)) if *exp <= now() => {
                data.remove(key);
                Ok(None)
            }
            Some((_, v)) => Ok(Some(v.clone())),
            None => Ok(None),
        }
    }
    async fn put(&self, key: &str, value: Value, ttl: Option<Duration>) -> Result<()> {
        let exp = ttl.map(|t| now() + t.as_secs() as i64);
        let mut data = self.data.lock().unwrap_or_else(|p| p.into_inner());
        // Sweep expired entries as the map grows so memory stays bounded.
        if data.len() >= 1_024 && data.len().is_power_of_two() {
            let t = now();
            data.retain(|_, (e, _)| e.is_none_or(|e| e > t));
        }
        data.insert(key.to_string(), (exp, value));
        Ok(())
    }
    async fn prune(&self) -> Result<u64> {
        let mut data = self.data.lock().unwrap_or_else(|p| p.into_inner());
        let before = data.len();
        let t = now();
        data.retain(|_, (e, _)| e.is_none_or(|e| e > t));
        Ok((before - data.len()) as u64)
    }
    async fn forget(&self, key: &str) -> Result<bool> {
        Ok(self.data.lock().unwrap().remove(key).is_some())
    }
    async fn flush(&self) -> Result<()> {
        self.data.lock().unwrap().clear();
        Ok(())
    }
}

/// One file per key under `storage/framework/cache`.
pub struct FileStore {
    dir: PathBuf,
}

impl FileStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }
    fn path(&self, key: &str) -> PathBuf {
        self.dir.join(crate::crypt::sha256_hex(key))
    }
}

#[async_trait]
impl Store for FileStore {
    async fn get(&self, key: &str) -> Result<Option<Value>> {
        let Ok(text) = tokio::fs::read_to_string(self.path(key)).await else {
            return Ok(None);
        };
        let entry: Value = serde_json::from_str(&text).unwrap_or_default();
        if let Some(exp) = entry["expires"].as_i64() {
            if exp <= now() {
                let _ = tokio::fs::remove_file(self.path(key)).await;
                return Ok(None);
            }
        }
        Ok(entry.get("value").cloned())
    }
    async fn put(&self, key: &str, value: Value, ttl: Option<Duration>) -> Result<()> {
        tokio::fs::create_dir_all(&self.dir).await?;
        let exp = ttl.map(|t| now() + t.as_secs() as i64);
        let body = serde_json::json!({ "expires": exp, "value": value });
        tokio::fs::write(self.path(key), body.to_string()).await?;
        Ok(())
    }
    async fn forget(&self, key: &str) -> Result<bool> {
        Ok(tokio::fs::remove_file(self.path(key)).await.is_ok())
    }
    async fn flush(&self) -> Result<()> {
        if self.dir.is_dir() {
            let mut rd = tokio::fs::read_dir(&self.dir).await?;
            while let Some(e) = rd.next_entry().await? {
                if e.file_name() != ".gitignore" {
                    let _ = tokio::fs::remove_file(e.path()).await;
                }
            }
        }
        Ok(())
    }
    async fn prune(&self) -> Result<u64> {
        let mut removed = 0;
        let Ok(mut dir) = tokio::fs::read_dir(&self.dir).await else {
            return Ok(0);
        };
        let t = now();
        while let Some(entry) = dir.next_entry().await? {
            let path = entry.path();
            if path.file_name().is_some_and(|n| n == ".gitignore") {
                continue;
            }
            let text = tokio::fs::read_to_string(&path).await.unwrap_or_default();
            let expires = serde_json::from_str::<Value>(&text)
                .ok()
                .and_then(|v| v["expires"].as_i64());
            if expires.is_some_and(|e| e <= t) && tokio::fs::remove_file(&path).await.is_ok() {
                removed += 1;
            }
        }
        Ok(removed)
    }
}

/// Rows in a `cache` table (see [`CreateCacheTable`]).
pub struct DatabaseStore {
    db: Db,
}

impl DatabaseStore {
    pub fn new(db: Db) -> Self {
        Self { db }
    }
}

#[async_trait]
impl Store for DatabaseStore {
    async fn get(&self, key: &str) -> Result<Option<Value>> {
        let Some(row) = self.db.table("cache").where_("key", key).first().await? else {
            return Ok(None);
        };
        let exp: Option<i64> = row.get("expires_at")?;
        if exp.is_some_and(|e| e <= now()) {
            self.forget(key).await?;
            return Ok(None);
        }
        let v: String = row.get("value")?;
        Ok(serde_json::from_str(&v).ok())
    }
    async fn put(&self, key: &str, value: Value, ttl: Option<Duration>) -> Result<()> {
        let exp = ttl.map(|t| now() + t.as_secs() as i64);
        self.forget(key).await?;
        self.db
            .table("cache")
            .insert([
                ("key", crate::db::Value::from(key)),
                ("value", value.to_string().into()),
                ("expires_at", exp.into()),
            ])
            .await
    }
    async fn forget(&self, key: &str) -> Result<bool> {
        Ok(self.db.table("cache").where_("key", key).delete().await? > 0)
    }
    async fn flush(&self) -> Result<()> {
        self.db.table("cache").delete().await.map(|_| ())
    }
    async fn prune(&self) -> Result<u64> {
        self.db
            .table("cache")
            .where_not_null("expires_at")
            .where_op("expires_at", "<=", now())
            .delete()
            .await
    }
}

/// Migration for the database cache store.
pub struct CreateCacheTable;

#[async_trait]
impl crate::db::Migration for CreateCacheTable {
    fn name(&self) -> &str {
        "0000_00_00_000003_create_cache_table"
    }
    async fn up(&self, schema: &crate::db::Schema) -> Result<()> {
        schema
            .create("cache", |t| {
                t.string("key").primary();
                t.text("value");
                t.big_integer("expires_at").nullable();
            })
            .await
    }
    async fn down(&self, schema: &crate::db::Schema) -> Result<()> {
        schema.drop_if_exists("cache").await
    }
}

/// Typed cache facade over a [`Store`].
#[derive(Clone)]
pub struct Cache {
    store: Arc<dyn Store>,
    prefix: String,
}

impl Cache {
    pub fn new(store: Arc<dyn Store>, prefix: impl Into<String>) -> Self {
        Self {
            store,
            prefix: prefix.into(),
        }
    }

    pub fn memory() -> Self {
        Self::new(Arc::new(MemoryStore::default()), "")
    }

    fn k(&self, key: &str) -> String {
        format!("{}{key}", self.prefix)
    }

    pub async fn get<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        Ok(self
            .store
            .get(&self.k(key))
            .await?
            .and_then(|v| serde_json::from_value(v).ok()))
    }

    pub async fn has(&self, key: &str) -> Result<bool> {
        Ok(self.store.get(&self.k(key)).await?.is_some())
    }

    pub async fn put<T: Serialize + ?Sized>(
        &self,
        key: &str,
        value: &T,
        ttl: Duration,
    ) -> Result<()> {
        self.store
            .put(&self.k(key), serde_json::to_value(value)?, Some(ttl))
            .await
    }

    pub async fn forever<T: Serialize + ?Sized>(&self, key: &str, value: &T) -> Result<()> {
        self.store
            .put(&self.k(key), serde_json::to_value(value)?, None)
            .await
    }

    /// Returns the cached value or computes, stores and returns it.
    pub async fn remember<T, F, Fut>(&self, key: &str, ttl: Duration, f: F) -> Result<T>
    where
        T: Serialize + DeserializeOwned,
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<T>>,
    {
        if let Some(v) = self.get(key).await? {
            return Ok(v);
        }
        let v = f().await?;
        self.put(key, &v, ttl).await?;
        Ok(v)
    }

    pub async fn pull<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>> {
        let v = self.get(key).await?;
        self.forget(key).await?;
        Ok(v)
    }

    /// Adds `by` to a numeric value (not atomic across processes).
    pub async fn increment(&self, key: &str, by: i64) -> Result<i64> {
        let n = self.get::<i64>(key).await?.unwrap_or(0) + by;
        self.store.put(&self.k(key), Value::from(n), None).await?;
        Ok(n)
    }

    pub async fn forget(&self, key: &str) -> Result<bool> {
        self.store.forget(&self.k(key)).await
    }

    pub async fn flush(&self) -> Result<()> {
        self.store.flush().await
    }

    /// Removes expired entries from the store.
    pub async fn prune(&self) -> Result<u64> {
        self.store.prune().await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn memory_and_file_stores() {
        let dir = tempfile::tempdir().unwrap();
        for cache in [
            Cache::memory(),
            Cache::new(Arc::new(FileStore::new(dir.path())), "app:"),
        ] {
            assert_eq!(cache.get::<String>("a").await.unwrap(), None);
            cache.put("a", "x", Duration::from_secs(60)).await.unwrap();
            assert_eq!(
                cache.get::<String>("a").await.unwrap().as_deref(),
                Some("x")
            );
            let mut calls = 0;
            let v: i32 = cache
                .remember("r", Duration::from_secs(60), || {
                    calls += 1;
                    async { Ok(7) }
                })
                .await
                .unwrap();
            let v2: i32 = cache
                .remember("r", Duration::from_secs(60), || async { Ok(8) })
                .await
                .unwrap();
            assert_eq!((v, v2, calls), (7, 7, 1));
            assert_eq!(cache.increment("n", 2).await.unwrap(), 2);
            assert!(cache.forget("a").await.unwrap());
            cache.flush().await.unwrap();
            assert!(!cache.has("r").await.unwrap());
        }
    }
}
