//! Database layer: connections, query builder, schema builder, migrations, seeders and the ORM.

mod grammar;
pub mod migrate;
pub mod orm;
pub mod query;
pub mod schema;
mod value;

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Once};

use sqlx::any::{AnyArguments, AnyPoolOptions};
use sqlx::{Any, AnyPool, Arguments, Transaction};
use tokio::sync::Mutex;

pub use grammar::Driver;
pub use migrate::{Migration, Migrator, Seeder};
pub use orm::{Factory, FactoryBuilder, Model, ModelQuery};
pub use query::{Paginator, QueryBuilder};
pub use schema::{Blueprint, Schema};
pub use value::{FromValue, Json, Row, Value};

use crate::config::Config;
use crate::error::{Error, Result};

static DRIVERS: Once = Once::new();

type Tx = Arc<Mutex<Option<Transaction<'static, Any>>>>;

struct DbInner {
    pool: AnyPool,
    driver: Driver,
    name: String,
}

/// A database connection (pool). Cheap to clone.
#[derive(Clone)]
pub struct Db {
    inner: Arc<DbInner>,
    tx: Option<Tx>,
}

impl std::fmt::Debug for Db {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Db")
            .field("name", &self.inner.name)
            .field("driver", &self.inner.driver)
            .field("in_transaction", &self.tx.is_some())
            .finish()
    }
}

impl Db {
    /// Creates a lazily-connecting pool for `url`.
    pub fn connect_lazy(name: &str, url: &str, max_connections: u32) -> Result<Self> {
        DRIVERS.call_once(sqlx::any::install_default_drivers);
        let driver = Driver::from_url(url)?;
        let memory = url.contains(":memory:") || url.contains("mode=memory");
        let mut opts =
            AnyPoolOptions::new().max_connections(if memory { 1 } else { max_connections });
        if memory {
            // An in-memory SQLite database lives only as long as its connection.
            opts = opts.idle_timeout(None).max_lifetime(None);
        }
        let pool = opts.connect_lazy(url)?;
        Ok(Self {
            inner: Arc::new(DbInner {
                pool,
                driver,
                name: name.to_string(),
            }),
            tx: None,
        })
    }

    /// Connects eagerly (verifies the connection).
    pub async fn connect(url: &str) -> Result<Self> {
        let db = Self::connect_lazy("default", url, 10)?;
        db.select("SELECT 1", vec![]).await?;
        Ok(db)
    }

    pub fn driver(&self) -> Driver {
        self.inner.driver
    }

    pub fn name(&self) -> &str {
        &self.inner.name
    }

    pub fn pool(&self) -> &AnyPool {
        &self.inner.pool
    }

    /// Starts a fluent query against `table`.
    pub fn table(&self, table: &str) -> QueryBuilder {
        QueryBuilder::new(self.clone(), table)
    }

    /// Schema builder for DDL.
    pub fn schema(&self) -> Schema {
        Schema::new(self.clone())
    }

    /// Runs a raw SELECT. Use `?` placeholders on every driver.
    pub async fn select(&self, sql: &str, bindings: Vec<Value>) -> Result<Vec<Row>> {
        let sql = self.inner.driver.placeholders(sql);
        tracing::debug!(target: "laxus::db", %sql, ?bindings);
        let args = bind_args(bindings)?;
        let rows = match &self.tx {
            Some(tx) => {
                let mut guard = tx.lock().await;
                let tx = guard
                    .as_mut()
                    .ok_or_else(|| Error::msg("transaction already finished"))?;
                sqlx::query_with(&sql, args).fetch_all(&mut **tx).await?
            }
            None => {
                sqlx::query_with(&sql, args)
                    .fetch_all(&self.inner.pool)
                    .await?
            }
        };
        rows.iter().map(Row::from_any).collect()
    }

    /// Runs a raw SELECT and returns the first row.
    pub async fn select_one(&self, sql: &str, bindings: Vec<Value>) -> Result<Option<Row>> {
        Ok(self.select(sql, bindings).await?.into_iter().next())
    }

    /// Runs a statement and returns `(rows_affected, last_insert_id)`.
    pub async fn execute_raw(&self, sql: &str, bindings: Vec<Value>) -> Result<(u64, Option<i64>)> {
        let sql = self.inner.driver.placeholders(sql);
        tracing::debug!(target: "laxus::db", %sql, ?bindings);
        let args = bind_args(bindings)?;
        let res = match &self.tx {
            Some(tx) => {
                let mut guard = tx.lock().await;
                let tx = guard
                    .as_mut()
                    .ok_or_else(|| Error::msg("transaction already finished"))?;
                sqlx::query_with(&sql, args).execute(&mut **tx).await?
            }
            None => {
                sqlx::query_with(&sql, args)
                    .execute(&self.inner.pool)
                    .await?
            }
        };
        Ok((res.rows_affected(), res.last_insert_id()))
    }

    /// Runs a statement and returns the number of affected rows.
    pub async fn execute(&self, sql: &str, bindings: Vec<Value>) -> Result<u64> {
        Ok(self.execute_raw(sql, bindings).await?.0)
    }

    /// Runs a statement without bindings (DDL).
    pub async fn statement(&self, sql: &str) -> Result<()> {
        self.execute(sql, vec![]).await.map(|_| ())
    }

    /// Runs `f` inside a transaction; commits on `Ok`, rolls back on `Err`.
    ///
    /// ```no_run
    /// # async fn f(db: laxus::db::Db) -> laxus::Result<()> {
    /// db.transaction(|db| async move {
    ///     db.table("accounts").where_("id", 1).decrement("balance", 10).await?;
    ///     db.table("accounts").where_("id", 2).increment("balance", 10).await?;
    ///     Ok(())
    /// }).await?;
    /// # Ok(()) }
    /// ```
    pub async fn transaction<T, F, Fut>(&self, f: F) -> Result<T>
    where
        F: FnOnce(Db) -> Fut,
        Fut: Future<Output = Result<T>>,
    {
        if self.tx.is_some() {
            // Nested transactions run inside the outer one.
            return f(self.clone()).await;
        }
        let tx = self.inner.pool.begin().await?;
        let handle: Tx = Arc::new(Mutex::new(Some(tx)));
        let db = Db {
            inner: self.inner.clone(),
            tx: Some(handle.clone()),
        };
        let result = f(db).await;
        let tx = handle.lock().await.take();
        if let Some(tx) = tx {
            match &result {
                Ok(_) => tx.commit().await?,
                Err(_) => tx.rollback().await?,
            }
        }
        result
    }
}

fn bind_args(bindings: Vec<Value>) -> Result<AnyArguments<'static>> {
    let mut args = AnyArguments::default();
    for v in bindings {
        let r = match v {
            Value::Null => args.add(None::<String>),
            Value::Bool(b) => args.add(b),
            Value::Int(i) => args.add(i),
            Value::Float(f) => args.add(f),
            Value::Text(s) => args.add(s),
            Value::Bytes(b) => args.add(b),
        };
        r.map_err(|e| Error::msg(format!("bind error: {e}")))?;
    }
    Ok(args)
}

/// Named connections built from `config/database.toml`.
///
/// ```toml
/// default = "sqlite"
/// [connections.sqlite]
/// url = "sqlite:database/database.sqlite?mode=rwc"
/// max_connections = 5
/// ```
#[derive(Clone, Default)]
pub struct DatabaseManager {
    default: String,
    connections: HashMap<String, Db>,
}

impl DatabaseManager {
    pub fn from_config(config: &Config) -> Result<Self> {
        let default = config.string("database.default", "sqlite");
        let mut connections = HashMap::new();
        if let Some(table) = config
            .value("database.connections")
            .and_then(|v| v.as_table())
        {
            for (name, conn) in table {
                let Some(url) = conn.get("url").and_then(|u| u.as_str()) else {
                    continue;
                };
                if url.is_empty() {
                    continue;
                }
                let max = conn
                    .get("max_connections")
                    .and_then(|m| m.as_integer())
                    .unwrap_or(10);
                connections.insert(name.clone(), Db::connect_lazy(name, url, max as u32)?);
            }
        }
        Ok(Self {
            default,
            connections,
        })
    }

    pub fn default_connection(&self) -> Result<Db> {
        self.connection(&self.default)
    }

    pub fn connection(&self, name: &str) -> Result<Db> {
        self.connections
            .get(name)
            .cloned()
            .ok_or_else(|| Error::Config(format!("database connection `{name}` is not configured")))
    }
}
