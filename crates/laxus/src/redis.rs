//! Redis drivers for the cache, sessions and queues (feature `redis`).
//!
//! ```toml
//! # config/redis.toml
//! url = "${REDIS_URL:redis://127.0.0.1:6379}"
//! prefix = "myapp:"
//! ```
//! Then set `cache.default`, `session.driver` or `queue.default` to `"redis"`.

use std::time::Duration;

use async_trait::async_trait;
use redis::AsyncCommands;
use redis::aio::ConnectionManager;
use serde_json::Value;
use tokio::sync::OnceCell;

use crate::error::{Error, Result};
use crate::queue::{Payload, QueueDriver, Reserved};
use crate::session::{SessionMap, SessionStore};

fn redis_err(e: redis::RedisError) -> Error {
    Error::msg(format!("redis: {e}"))
}

/// A lazily-established, auto-reconnecting Redis connection with a key prefix.
pub struct RedisConnection {
    client: redis::Client,
    conn: OnceCell<ConnectionManager>,
    prefix: String,
}

impl RedisConnection {
    pub fn new(url: &str, prefix: impl Into<String>) -> Result<Self> {
        Ok(Self {
            client: redis::Client::open(url).map_err(redis_err)?,
            conn: OnceCell::new(),
            prefix: prefix.into(),
        })
    }

    /// The shared connection (cheap to clone).
    pub async fn conn(&self) -> Result<ConnectionManager> {
        let c = self
            .conn
            .get_or_try_init(|| async { ConnectionManager::new(self.client.clone()).await })
            .await
            .map_err(redis_err)?;
        Ok(c.clone())
    }

    /// Prefixed key.
    pub fn key(&self, k: &str) -> String {
        format!("{}{k}", self.prefix)
    }

    /// Deletes every key under `prefix` + `pattern` (uses SCAN, not KEYS).
    pub async fn delete_matching(&self, pattern: &str) -> Result<()> {
        let mut conn = self.conn().await?;
        let mut cursor: u64 = 0;
        let pattern = self.key(pattern);
        loop {
            let (next, keys): (u64, Vec<String>) = redis::cmd("SCAN")
                .arg(cursor)
                .arg("MATCH")
                .arg(&pattern)
                .arg("COUNT")
                .arg(200)
                .query_async(&mut conn)
                .await
                .map_err(redis_err)?;
            if !keys.is_empty() {
                let _: () = conn.del(keys).await.map_err(redis_err)?;
            }
            if next == 0 {
                return Ok(());
            }
            cursor = next;
        }
    }
}

fn seconds(ttl: Duration) -> u64 {
    ttl.as_secs().max(1)
}

/// Cache store (`cache.default = "redis"`).
pub struct RedisStore {
    redis: std::sync::Arc<RedisConnection>,
}

impl RedisStore {
    pub fn new(redis: std::sync::Arc<RedisConnection>) -> Self {
        Self { redis }
    }
}

#[async_trait]
impl crate::cache::Store for RedisStore {
    async fn get(&self, key: &str) -> Result<Option<Value>> {
        let mut c = self.redis.conn().await?;
        let v: Option<String> = c
            .get(self.redis.key(&format!("cache:{key}")))
            .await
            .map_err(redis_err)?;
        Ok(v.and_then(|s| serde_json::from_str(&s).ok()))
    }
    async fn put(&self, key: &str, value: Value, ttl: Option<Duration>) -> Result<()> {
        let mut c = self.redis.conn().await?;
        let k = self.redis.key(&format!("cache:{key}"));
        let body = value.to_string();
        match ttl {
            Some(t) => c.set_ex::<_, _, ()>(k, body, seconds(t)).await,
            None => c.set::<_, _, ()>(k, body).await,
        }
        .map_err(redis_err)
    }
    async fn forget(&self, key: &str) -> Result<bool> {
        let mut c = self.redis.conn().await?;
        let n: u64 = c
            .del(self.redis.key(&format!("cache:{key}")))
            .await
            .map_err(redis_err)?;
        Ok(n > 0)
    }
    async fn flush(&self) -> Result<()> {
        self.redis.delete_matching("cache:*").await
    }
}

/// Session store (`session.driver = "redis"`).
pub struct RedisSessionStore {
    redis: std::sync::Arc<RedisConnection>,
}

impl RedisSessionStore {
    pub fn new(redis: std::sync::Arc<RedisConnection>) -> Self {
        Self { redis }
    }
}

#[async_trait]
impl SessionStore for RedisSessionStore {
    async fn load(&self, id: &str) -> Result<Option<SessionMap>> {
        let mut c = self.redis.conn().await?;
        let v: Option<String> = c
            .get(self.redis.key(&format!("session:{id}")))
            .await
            .map_err(redis_err)?;
        Ok(v.and_then(|s| serde_json::from_str(&s).ok()))
    }
    async fn save(&self, id: &str, data: &SessionMap, lifetime: Duration) -> Result<()> {
        let mut c = self.redis.conn().await?;
        let body = Value::Object(data.clone()).to_string();
        c.set_ex::<_, _, ()>(
            self.redis.key(&format!("session:{id}")),
            body,
            seconds(lifetime),
        )
        .await
        .map_err(redis_err)
    }
    async fn destroy(&self, id: &str) -> Result<()> {
        let mut c = self.redis.conn().await?;
        c.del::<_, ()>(self.redis.key(&format!("session:{id}")))
            .await
            .map_err(redis_err)
    }
}

/// Moves due delayed jobs and expired reservations back onto the list, then pops
/// one job and reserves it until `now + retry_after`.
const POP_SCRIPT: &str = r#"
local now = tonumber(ARGV[1])
local function migrate(from)
  local due = redis.call('zrangebyscore', from, '-inf', now)
  if #due > 0 then
    redis.call('zremrangebyscore', from, '-inf', now)
    for _, v in ipairs(due) do redis.call('rpush', KEYS[1], v) end
  end
end
migrate(KEYS[2])
migrate(KEYS[3])
local job = redis.call('lpop', KEYS[1])
if job then redis.call('zadd', KEYS[3], now + tonumber(ARGV[2]), job) end
return job
"#;

/// Queue driver (`queue.default = "redis"`). A job that crashes its worker is
/// retried after `queue.retry_after` seconds (default 90).
pub struct RedisQueueDriver {
    redis: std::sync::Arc<RedisConnection>,
    retry_after: u64,
    script: redis::Script,
}

impl RedisQueueDriver {
    pub fn new(redis: std::sync::Arc<RedisConnection>, retry_after: u64) -> Self {
        Self {
            redis,
            retry_after,
            script: redis::Script::new(POP_SCRIPT),
        }
    }

    fn keys(&self, queue: &str) -> (String, String, String) {
        let base = self.redis.key(&format!("queues:{queue}"));
        (
            base.clone(),
            format!("{base}:delayed"),
            format!("{base}:reserved"),
        )
    }

    /// Failed jobs as `(payload, error)`, newest last.
    pub async fn failed(&self) -> Result<Vec<(Payload, String)>> {
        let mut c = self.redis.conn().await?;
        let rows: Vec<String> = c
            .lrange(self.redis.key("failed_jobs"), 0, -1)
            .await
            .map_err(redis_err)?;
        Ok(rows
            .into_iter()
            .filter_map(|r| serde_json::from_str::<Value>(&r).ok())
            .filter_map(|v| {
                Some((
                    serde_json::from_value(v["payload"].clone()).ok()?,
                    v["exception"].as_str()?.to_string(),
                ))
            })
            .collect())
    }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

#[async_trait]
impl QueueDriver for RedisQueueDriver {
    async fn push(&self, payload: Payload, delay: Duration) -> Result<()> {
        let mut c = self.redis.conn().await?;
        let (list, delayed, _) = self.keys(&payload.queue);
        let body = serde_json::to_string(&payload)?;
        if delay.is_zero() {
            c.rpush::<_, _, ()>(list, body).await.map_err(redis_err)
        } else {
            c.zadd::<_, _, _, ()>(delayed, body, now() + delay.as_secs() as i64)
                .await
                .map_err(redis_err)
        }
    }
    async fn pop(&self, queue: &str) -> Result<Option<Reserved>> {
        let mut c = self.redis.conn().await?;
        let (list, delayed, reserved) = self.keys(queue);
        let raw: Option<String> = self
            .script
            .key(list)
            .key(delayed)
            .key(reserved)
            .arg(now())
            .arg(self.retry_after)
            .invoke_async(&mut c)
            .await
            .map_err(redis_err)?;
        let Some(raw) = raw else { return Ok(None) };
        let payload: Payload = serde_json::from_str(&raw)?;
        Ok(Some(Reserved { id: raw, payload }))
    }
    async fn delete(&self, job: &Reserved) -> Result<()> {
        let mut c = self.redis.conn().await?;
        let (_, _, reserved) = self.keys(&job.payload.queue);
        c.zrem::<_, _, ()>(reserved, &job.id)
            .await
            .map_err(redis_err)
    }
    async fn release(&self, job: &Reserved, delay: Duration) -> Result<()> {
        self.delete(job).await?;
        let mut c = self.redis.conn().await?;
        let (_, delayed, _) = self.keys(&job.payload.queue);
        let body = serde_json::to_string(&job.payload)?;
        c.zadd::<_, _, _, ()>(delayed, body, now() + delay.as_secs() as i64)
            .await
            .map_err(redis_err)
    }
    async fn fail(&self, job: &Reserved, error: &str) -> Result<()> {
        self.delete(job).await?;
        let mut c = self.redis.conn().await?;
        let row =
            serde_json::json!({ "payload": job.payload, "exception": error, "failed_at": now() });
        c.rpush::<_, _, ()>(self.redis.key("failed_jobs"), row.to_string())
            .await
            .map_err(redis_err)
    }
    async fn size(&self, queue: &str) -> Result<u64> {
        let mut c = self.redis.conn().await?;
        let (list, delayed, _) = self.keys(queue);
        let a: u64 = c.llen(list).await.map_err(redis_err)?;
        let b: u64 = c.zcard(delayed).await.map_err(redis_err)?;
        Ok(a + b)
    }
}
