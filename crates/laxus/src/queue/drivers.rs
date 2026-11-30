//! Queue drivers: sync, memory and database.

#[allow(unused_imports)]
use super::*;

pub(super) fn now() -> i64 {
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
        self.pushed.lock_safe().clone()
    }
    pub fn failed(&self) -> Vec<(Payload, String)> {
        self.failed.lock_safe().clone()
    }
}

#[async_trait]
impl QueueDriver for MemoryDriver {
    async fn push(&self, payload: Payload, delay: Duration) -> Result<()> {
        self.pushed.lock_safe().push(payload.clone());
        self.jobs
            .lock_safe()
            .push_back((now() + delay.as_secs() as i64, payload));
        Ok(())
    }
    async fn pop(&self, queue: &str) -> Result<Option<Reserved>> {
        let mut jobs = self.jobs.lock_safe();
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
            .lock_safe()
            .push_back((now() + delay.as_secs() as i64, job.payload.clone()));
        Ok(())
    }
    async fn fail(&self, job: &Reserved, error: &str) -> Result<()> {
        self.failed
            .lock_safe()
            .push((job.payload.clone(), error.to_string()));
        Ok(())
    }
    async fn size(&self, queue: &str) -> Result<u64> {
        Ok(self
            .jobs
            .lock_safe()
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

pub(super) fn job_id(job: &Reserved) -> Result<i64> {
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
