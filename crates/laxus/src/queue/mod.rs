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
use crate::sync::{MutexExt, RwLockExt};

mod drivers;

#[allow(unused_imports)]
pub use drivers::*;

/// A queued job. Its fields are serialized with serde.
///
/// ```no_run
/// use laxus::prelude::*;
///
/// #[derive(Serialize, Deserialize)]
/// struct SendWelcomeEmail { user_id: i64 }
///
/// #[async_trait]
/// impl Job for SendWelcomeEmail {
///     const NAME: &'static str = "send_welcome_email";
///     async fn handle(&self, app: &Application) -> Result<()> {
///         let _db = app.db()?;
///         Ok(())
///     }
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

pub(crate) type Runner = Arc<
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
        self.driver.read_safe().clone()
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
            .write_safe()
            .insert(J::NAME.to_string(), runner);
    }

    /// Registers a runner under a name chosen at runtime (queued listeners).
    pub(crate) fn register_runner(&self, name: &str, runner: Runner) {
        self.runners.write_safe().insert(name.to_string(), runner);
    }

    /// Queues data for a runner registered with [`Queue::register_runner`]
    /// (runs it now with the sync driver).
    pub(crate) async fn dispatch_named(
        &self,
        app: &Application,
        name: &str,
        data: serde_json::Value,
    ) -> Result<()> {
        let driver = self.driver();
        if driver.is_sync() {
            let runner = self.runners.read_safe().get(name).cloned();
            return match runner {
                Some(run) => run(data, app.clone()).await,
                None => Err(Error::msg(format!("job `{name}` is not registered"))),
            };
        }
        let payload = Payload {
            uuid: uuid::Uuid::new_v4().to_string(),
            job: name.to_string(),
            data,
            attempts: 0,
            max_tries: 3,
            backoff: 5,
            queue: "default".to_string(),
        };
        driver.push(payload, Duration::ZERO).await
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
        if !self.runners.read_safe().contains_key(J::NAME) {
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
        let runner = self.runners.read_safe().get(&job.payload.job).cloned();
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
        *self.driver.write_safe() = fake.clone();
        *self.fake.write_safe() = Some(fake.clone());
        fake
    }

    /// Jobs of type `J` pushed while faked.
    pub fn pushed<J: Job>(&self) -> Vec<J> {
        self.fake
            .read_safe()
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
