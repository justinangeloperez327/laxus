//! Session stores: memory, file and database.

#[allow(unused_imports)]
use super::*;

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

pub(super) fn now_secs() -> i64 {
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
        let data = self.data.lock_safe();
        Ok(data
            .get(id)
            .filter(|(exp, _)| *exp > now_secs())
            .map(|(_, m)| m.clone()))
    }
    async fn save(&self, id: &str, data: &SessionMap, lifetime: Duration) -> Result<()> {
        let exp = now_secs() + lifetime.as_secs() as i64;
        let mut map = self.data.lock_safe();
        // Sweep expired sessions as the table grows so memory stays bounded.
        if map.len() >= 1_024 && map.len().is_power_of_two() {
            let now = now_secs();
            map.retain(|_, (e, _)| *e > now);
        }
        map.insert(id.to_string(), (exp, data.clone()));
        Ok(())
    }
    async fn destroy(&self, id: &str) -> Result<()> {
        self.data.lock_safe().remove(id);
        Ok(())
    }
    async fn gc(&self) -> Result<u64> {
        let mut map = self.data.lock_safe();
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
