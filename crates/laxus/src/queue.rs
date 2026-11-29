//! Background jobs with sync, memory and database drivers.

use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use async_trait::async_trait;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::app::Application;
use crate::db::{Db, Value};
use crate::error::{Error, Result};

/// A queued job. Its fields are serialized with serde.
///
/// ```ignore
/// #[derive(Serialize, Deserialize)]
/// struct SendWelcomeEmail { user_id: i64 }
///
/// #[async_trait]
/// impl Job for SendWelcomeEmail {
///     const NAME: &'static str = "send_welcome_email";
///     async fn handle(&self, app: &Application) -> Result<()> { ... }
/// }
/// ```
#[async_trait]
pub trait Job: Serialize + DeserializeOwned + Send + Sync + 'static {
    const NAME: &'static str;
    /// Attempts before the job is marked failed.
    fn tries(&self) -> u32 {
        3
    }
    /// Seconds to wait before retrying.
    fn backoff(&self) -> u64 {
        5
    }
    fn queue(&self) -> &str {
        "default"
    }
    async fn handle(&self, app: &Application) -> Result<()>;
}

/// Serialized job envelope.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Payload {
    pub uuid: String,
    pub job: String,
    pub data: serde_json::Value,
    pub attempts: u32,
    pub max_tries: u32,
    pub backoff: u64,
    pub queue: String,
}

/// A job taken from the queue.
#[derive(Debug, Clone)]
pub struct Reserved {
    pub id: String,
    pub payload: Payload,
}

/// Queue storage backend.
#[async_trait]
pub trait QueueDriver: Send + Sync {
    async fn push(&self, payload: Payload, delay: Duration) -> Result<()>;
    async fn pop(&self, queue: &str) -> Result<Option<Reserved>>;
    async fn delete(&self, job: &Reserved) -> Result<()>;
    async fn release(&self, job: &Reserved, delay: Duration) -> Result<()>;
    async fn fail(&self, job: &Reserved, error: &str) -> Result<()>;
    async fn size(&self, queue: &str) -> Result<u64>;
    /// Whether pushing runs the job immediately.
    fn is_sync(&self) -> bool {
        false
    }
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Runs jobs immediately in `dispatch`.
pub struct SyncDriver;

#[async_trait]
impl QueueDriver for SyncDriver {
    async fn push(&self, _: Payload, _: Duration) -> Result<()> {
        Ok(())
    }
    async fn pop(&self, _: &str) -> Result<Option<Reserved>> {
        Ok(None)
    }
    async fn delete(&self, _: &Reserved) -> Result<()> {
        Ok(())
    }
    async fn release(&self, _: &Reserved, _: Duration) -> Result<()> {
        Ok(())
    }
    async fn fail(&self, _: &Reserved, _: &str) -> Result<()> {
        Ok(())
    }
    async fn size(&self, _: &str) -> Result<u64> {
        Ok(0)
    }
    fn is_sync(&self) -> bool {
        true
    }
}

/// In-process queue; also used as the test fake.
#[derive(Default)]
pub struct MemoryDriver {
    jobs: Mutex<VecDeque<(i64, Payload)>>,
    pushed: Mutex<Vec<Payload>>,
    failed: Mutex<Vec<(Payload, String)>>,
}

impl MemoryDriver {
    /// Every payload ever pushed.
    pub fn pushed(&self) -> Vec<Payload> {
        self.pushed.lock().unwrap().clone()
    }
    pub fn failed(&self) -> Vec<(Payload, String)> {
        self.failed.lock().unwrap().clone()
    }
}

#[async_trait]
impl QueueDriver for MemoryDriver {
    async fn push(&self, payload: Payload, delay: Duration) -> Result<()> {
        self.pushed.lock().unwrap().push(payload.clone());
        self.jobs
            .lock()
            .unwrap()
            .push_back((now() + delay.as_secs() as i64, payload));
        Ok(())
    }
    async fn pop(&self, queue: &str) -> Result<Option<Reserved>> {
        let mut jobs = self.jobs.lock().unwrap();
        let t = now();
        let idx = jobs.iter().position(|(at, p)| *at <= t && p.queue == queue);
        Ok(idx.and_then(|i| jobs.remove(i)).map(|(_, p)| Reserved {
            id: p.uuid.clone(),
            payload: p,
        }))
    }
    async fn delete(&self, _: &Reserved) -> Result<()> {
        Ok(())
    }
    async fn release(&self, job: &Reserved, delay: Duration) -> Result<()> {
        self.jobs
            .lock()
            .unwrap()
            .push_back((now() + delay.as_secs() as i64, job.payload.clone()));
        Ok(())
    }
    async fn fail(&self, job: &Reserved, error: &str) -> Result<()> {
        self.failed
            .lock()
            .unwrap()
            .push((job.payload.clone(), error.to_string()));
        Ok(())
    }
    async fn size(&self, queue: &str) -> Result<u64> {
        Ok(self
            .jobs
            .lock()
            .unwrap()
            .iter()
            .filter(|(_, p)| p.queue == queue)
            .count() as u64)
    }
}

/// `jobs` / `failed_jobs` tables (see [`CreateJobsTables`]).
pub struct DatabaseDriver {
    db: Db,
}

impl DatabaseDriver {
    pub fn new(db: Db) -> Self {
        Self { db }
    }
}

#[async_trait]
impl QueueDriver for DatabaseDriver {
    async fn push(&self, payload: Payload, delay: Duration) -> Result<()> {
        self.db
            .table("jobs")
            .insert([
                ("queue", Value::from(payload.queue.as_str())),
                ("payload", serde_json::to_string(&payload)?.into()),
                ("attempts", Value::from(payload.attempts)),
                ("available_at", Value::from(now() + delay.as_secs() as i64)),
                ("created_at", Value::from(now())),
            ])
            .await
    }
    async fn pop(&self, queue: &str) -> Result<Option<Reserved>> {
        for _ in 0..5 {
            let row = self
                .db
                .table("jobs")
                .where_("queue", queue)
                .where_null("reserved_at")
                .where_op("available_at", "<=", now())
                .order_by("id", "asc")
                .first()
                .await?;
            let Some(row) = row else { return Ok(None) };
            let id: i64 = row.get("id")?;
            let claimed = self
                .db
                .table("jobs")
                .where_("id", id)
                .where_null("reserved_at")
                .update([("reserved_at", now())])
                .await?;
            if claimed == 1 {
                let mut payload: Payload = serde_json::from_str(&row.get::<String>("payload")?)?;
                payload.attempts = row.get::<u32>("attempts")?;
                return Ok(Some(Reserved {
                    id: id.to_string(),
                    payload,
                }));
            }
        }
        Ok(None)
    }
    async fn delete(&self, job: &Reserved) -> Result<()> {
        self.db
            .table("jobs")
            .where_("id", job_id(job)?)
            .delete()
            .await
            .map(|_| ())
    }
    async fn release(&self, job: &Reserved, delay: Duration) -> Result<()> {
        self.db
            .table("jobs")
            .where_("id", job_id(job)?)
            .update([
                ("reserved_at", Value::Null),
                ("attempts", Value::from(job.payload.attempts)),
                ("available_at", Value::from(now() + delay.as_secs() as i64)),
            ])
            .await
            .map(|_| ())
    }
    async fn fail(&self, job: &Reserved, error: &str) -> Result<()> {
        self.delete(job).await?;
        self.db
            .table("failed_jobs")
            .insert([
                ("uuid", Value::from(job.payload.uuid.as_str())),
                ("queue", Value::from(job.payload.queue.as_str())),
                ("payload", serde_json::to_string(&job.payload)?.into()),
                ("exception", error.into()),
                ("failed_at", crate::db::orm::now_string().into()),
            ])
            .await
    }
    async fn size(&self, queue: &str) -> Result<u64> {
        Ok(self.db.table("jobs").where_("queue", queue).count().await? as u64)
    }
}

fn job_id(job: &Reserved) -> Result<i64> {
    job.id
        .parse()
        .map_err(|_| Error::msg(format!("invalid job id `{}`", job.id)))
}

/// Migration for the database queue driver.
pub struct CreateJobsTables;

#[async_trait]
impl crate::db::Migration for CreateJobsTables {
    fn name(&self) -> &str {
        "0000_00_00_000004_create_jobs_tables"
    }
    async fn up(&self, schema: &crate::db::Schema) -> Result<()> {
        schema
            .create("jobs", |t| {
                t.id();
                t.string("queue").index();
                t.long_text("payload");
                t.integer("attempts").default(0);
                t.big_integer("reserved_at").nullable();
                t.big_integer("available_at");
                t.big_integer("created_at");
            })
            .await?;
        schema
            .create("failed_jobs", |t| {
                t.id();
                t.string("uuid").unique();
                t.string("queue");
                t.long_text("payload");
                t.long_text("exception");
                t.timestamp("failed_at").nullable();
            })
            .await
    }
    async fn down(&self, schema: &crate::db::Schema) -> Result<()> {
        schema.drop_if_exists("jobs").await?;
        schema.drop_if_exists("failed_jobs").await
    }
}

type Runner = Arc<
    dyn Fn(serde_json::Value, Application) -> Pin<Box<dyn Future<Output = Result<()>> + Send>>
        + Send
        + Sync,
>;

/// Dispatches jobs and runs workers.
pub struct Queue {
    driver: RwLock<Arc<dyn QueueDriver>>,
    runners: RwLock<HashMap<String, Runner>>,
    fake: RwLock<Option<Arc<MemoryDriver>>>,
}

impl Queue {
    pub fn new(driver: Arc<dyn QueueDriver>) -> Self {
        Self {
            driver: RwLock::new(driver),
            runners: RwLock::default(),
            fake: RwLock::default(),
        }
    }

    pub fn driver(&self) -> Arc<dyn QueueDriver> {
        self.driver.read().unwrap().clone()
    }

    /// Makes `J` runnable by workers. Call in a provider's `boot`.
    pub fn register<J: Job>(&self) {
        let runner: Runner = Arc::new(|data, app| {
            Box::pin(async move {
                let job: J = serde_json::from_value(data)?;
                job.handle(&app).await
            })
        });
        self.runners
            .write()
            .unwrap()
            .insert(J::NAME.to_string(), runner);
    }

    fn payload<J: Job>(job: &J) -> Result<Payload> {
        Ok(Payload {
            uuid: uuid::Uuid::new_v4().to_string(),
            job: J::NAME.to_string(),
            data: serde_json::to_value(job)?,
            attempts: 0,
            max_tries: job.tries().max(1),
            backoff: job.backoff(),
            queue: job.queue().to_string(),
        })
    }

    /// Queues a job (runs it now with the sync driver).
    pub async fn dispatch<J: Job>(&self, app: &Application, job: J) -> Result<()> {
        self.dispatch_later(app, job, Duration::ZERO).await
    }

    pub async fn dispatch_later<J: Job>(
        &self,
        app: &Application,
        job: J,
        delay: Duration,
    ) -> Result<()> {
        if !self.runners.read().unwrap().contains_key(J::NAME) {
            self.register::<J>();
        }
        let driver = self.driver();
        if driver.is_sync() {
            return job.handle(app).await;
        }
        driver.push(Self::payload(&job)?, delay).await
    }

    /// Runs one job from `queue`. Returns `false` when the queue was empty.
    pub async fn work_once(&self, app: &Application, queue: &str) -> Result<bool> {
        let driver = self.driver();
        let Some(mut job) = driver.pop(queue).await? else {
            return Ok(false);
        };
        job.payload.attempts += 1;
        let runner = self.runners.read().unwrap().get(&job.payload.job).cloned();
        let result = match runner {
            Some(run) => run(job.payload.data.clone(), app.clone()).await,
            None => Err(Error::msg(format!(
                "job `{}` is not registered",
                job.payload.job
            ))),
        };
        match result {
            Ok(()) => {
                tracing::info!(job = %job.payload.job, "processed");
                driver.delete(&job).await?;
            }
            Err(e) if job.payload.attempts < job.payload.max_tries => {
                tracing::warn!(job = %job.payload.job, attempt = job.payload.attempts, "failed, retrying: {e}");
                driver
                    .release(&job, Duration::from_secs(job.payload.backoff))
                    .await?;
            }
            Err(e) => {
                tracing::error!(job = %job.payload.job, "failed permanently: {e}");
                driver.fail(&job, &e.to_string()).await?;
            }
        }
        Ok(true)
    }

    /// Processes jobs until `stop_when_empty` and the queue is empty (or forever).
    pub async fn work(
        &self,
        app: &Application,
        queue: &str,
        stop_when_empty: bool,
        sleep: Duration,
    ) -> Result<u64> {
        let mut processed = 0;
        loop {
            if self.work_once(app, queue).await? {
                processed += 1;
                continue;
            }
            if stop_when_empty {
                return Ok(processed);
            }
            tokio::time::sleep(sleep).await;
        }
    }

    /// Swaps in an in-memory driver and records pushed jobs (for tests).
    pub fn fake(&self) -> Arc<MemoryDriver> {
        let fake = Arc::new(MemoryDriver::default());
        *self.driver.write().unwrap() = fake.clone();
        *self.fake.write().unwrap() = Some(fake.clone());
        fake
    }

    /// Jobs of type `J` pushed while faked.
    pub fn pushed<J: Job>(&self) -> Vec<J> {
        self.fake
            .read()
            .unwrap()
            .as_ref()
            .map(|f| {
                f.pushed()
                    .into_iter()
                    .filter(|p| p.job == J::NAME)
                    .filter_map(|p| serde_json::from_value(p.data).ok())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn assert_pushed<J: Job>(&self) {
        assert!(
            !self.pushed::<J>().is_empty(),
            "expected job `{}` to be pushed",
            J::NAME
        );
    }
}
