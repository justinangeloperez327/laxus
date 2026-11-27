//! Migrations and seeders.

use std::sync::Arc;

use async_trait::async_trait;

use super::{Db, Schema, Value};
use crate::app::Application;
use crate::error::Result;

/// A schema migration. `name()` must be unique and sortable (the file stem).
#[async_trait]
pub trait Migration: Send + Sync {
    fn name(&self) -> &str;
    async fn up(&self, schema: &Schema) -> Result<()>;
    async fn down(&self, schema: &Schema) -> Result<()>;
}

/// Populates the database with data (`db:seed`).
#[async_trait]
pub trait Seeder: Send + Sync {
    /// Name used by `db:seed --class <name>`; defaults to the type name.
    fn name(&self) -> &str {
        let full = std::any::type_name::<Self>();
        full.rsplit("::").next().unwrap_or(full)
    }
    async fn run(&self, app: &Application) -> Result<()>;
}

/// Status line for `migrate:status`.
#[derive(Debug, Clone, PartialEq)]
pub struct MigrationStatus {
    pub name: String,
    pub batch: Option<i64>,
}

/// Runs migrations and records them in the `migrations` table.
pub struct Migrator {
    db: Db,
    migrations: Vec<Arc<dyn Migration>>,
    table: String,
}

impl Migrator {
    pub fn new(db: Db, mut migrations: Vec<Arc<dyn Migration>>) -> Self {
        migrations.sort_by(|a, b| a.name().cmp(b.name()));
        Self {
            db,
            migrations,
            table: "migrations".into(),
        }
    }

    fn schema(&self) -> Schema {
        self.db.schema()
    }

    async fn ensure_table(&self) -> Result<()> {
        if !self.schema().has_table(&self.table).await? {
            self.schema()
                .create(&self.table, |t| {
                    t.increments("id");
                    t.string("migration");
                    t.integer("batch");
                })
                .await?;
        }
        Ok(())
    }

    async fn ran(&self) -> Result<Vec<(String, i64)>> {
        self.ensure_table().await?;
        let rows = self
            .db
            .table(&self.table)
            .order_by("batch", "asc")
            .order_by("migration", "asc")
            .get()
            .await?;
        rows.iter()
            .map(|r| Ok((r.get::<String>("migration")?, r.get::<i64>("batch")?)))
            .collect()
    }

    /// Runs pending migrations in a new batch; returns their names.
    pub async fn run(&self) -> Result<Vec<String>> {
        let ran = self.ran().await?;
        let batch = ran.iter().map(|(_, b)| *b).max().unwrap_or(0) + 1;
        let mut done = vec![];
        for m in &self.migrations {
            if ran.iter().any(|(n, _)| n == m.name()) {
                continue;
            }
            tracing::info!("migrating {}", m.name());
            m.up(&self.schema()).await?;
            self.db
                .table(&self.table)
                .insert([
                    ("migration", Value::from(m.name())),
                    ("batch", Value::from(batch)),
                ])
                .await?;
            done.push(m.name().to_string());
        }
        Ok(done)
    }

    /// Rolls back the last `steps` batches.
    pub async fn rollback(&self, steps: usize) -> Result<Vec<String>> {
        let ran = self.ran().await?;
        let mut batches: Vec<i64> = ran.iter().map(|(_, b)| *b).collect();
        batches.sort_unstable();
        batches.dedup();
        let targets: Vec<i64> = batches.into_iter().rev().take(steps.max(1)).collect();
        let mut names: Vec<&String> = ran
            .iter()
            .filter(|(_, b)| targets.contains(b))
            .map(|(n, _)| n)
            .collect();
        names.sort();
        names.reverse();
        self.down_all(names.into_iter().cloned().collect()).await
    }

    /// Rolls back every migration.
    pub async fn reset(&self) -> Result<Vec<String>> {
        let ran = self.ran().await?;
        let mut names: Vec<String> = ran.into_iter().map(|(n, _)| n).collect();
        names.sort();
        names.reverse();
        self.down_all(names).await
    }

    async fn down_all(&self, names: Vec<String>) -> Result<Vec<String>> {
        let mut done = vec![];
        for name in names {
            let Some(m) = self.migrations.iter().find(|m| m.name() == name) else {
                tracing::warn!("migration {name} not found; skipping");
                continue;
            };
            tracing::info!("rolling back {name}");
            m.down(&self.schema()).await?;
            self.db
                .table(&self.table)
                .where_("migration", name.as_str())
                .delete()
                .await?;
            done.push(name);
        }
        Ok(done)
    }

    /// Drops every table and runs all migrations.
    pub async fn fresh(&self) -> Result<Vec<String>> {
        self.schema().drop_all_tables().await?;
        self.run().await
    }

    pub async fn status(&self) -> Result<Vec<MigrationStatus>> {
        let ran = self.ran().await?;
        Ok(self
            .migrations
            .iter()
            .map(|m| MigrationStatus {
                name: m.name().to_string(),
                batch: ran.iter().find(|(n, _)| n == m.name()).map(|(_, b)| *b),
            })
            .collect())
    }
}
