//! Eloquent-style models. Implement [`Model`] with `#[derive(Model)]`.

use std::collections::HashMap;
use std::future::Future;
use std::marker::PhantomData;

use super::query::Paginator;
use super::{Db, QueryBuilder, Row, Value};
use crate::error::{Error, Result};
use crate::fake::Faker;

mod eager;
mod factory;
mod model_query;

#[allow(unused_imports)]
pub use eager::*;
#[allow(unused_imports)]
pub use factory::*;
#[allow(unused_imports)]
pub use model_query::*;

/// Current timestamp in the format used for timestamp columns.
pub fn now_string() -> String {
    chrono::Utc::now()
        .naive_utc()
        .format("%Y-%m-%d %H:%M:%S")
        .to_string()
}

/// A database-backed model.
///
/// ```no_run
/// # use laxus::prelude::*;
/// #[derive(Debug, Clone, Default, Serialize, Model)]
/// #[model(table = "posts", timestamps, soft_deletes, fillable(title, body))]
/// pub struct Post {
///     pub id: i64,
///     pub title: String,
///     pub body: String,
///     pub created_at: Option<String>,
///     pub updated_at: Option<String>,
///     pub deleted_at: Option<String>,
/// }
/// ```
pub trait Model: Sized + Send + Sync + Unpin + 'static {
    const TABLE: &'static str;
    const PRIMARY_KEY: &'static str = "id";
    const COLUMNS: &'static [&'static str];
    const FILLABLE: &'static [&'static str] = &[];
    const TIMESTAMPS: bool = false;
    const SOFT_DELETES: bool = false;
    /// Route parameter name used by route model binding (`{post}`).
    const ROUTE_PARAM: &'static str;

    fn from_row(row: &Row) -> Result<Self>;
    fn to_values(&self) -> Vec<(&'static str, Value)>;
    fn set_column(&mut self, column: &str, value: Value) -> Result<()>;

    /// Sets several columns, all or nothing: if any value fails to convert,
    /// the model is left unchanged. `#[derive(Model)]` implements this
    /// atomically; the default applies one by one.
    fn set_columns(&mut self, values: Vec<(&str, Value)>) -> Result<()> {
        for (c, v) in values {
            self.set_column(c, v)?;
        }
        Ok(())
    }

    /// Value of one column.
    fn column(&self, name: &str) -> Value {
        self.to_values()
            .into_iter()
            .find(|(c, _)| *c == name)
            .map(|(_, v)| v)
            .unwrap_or(Value::Null)
    }

    /// Primary key value.
    fn key(&self) -> Value {
        self.column(Self::PRIMARY_KEY)
    }

    /// Whether the model has been persisted (non-null, non-zero key).
    fn exists(&self) -> bool {
        !matches!(self.key(), Value::Null | Value::Int(0))
    }

    fn query(db: &Db) -> ModelQuery<Self> {
        ModelQuery::new(db)
    }

    fn all(db: &Db) -> impl Future<Output = Result<Vec<Self>>> + Send {
        let q = Self::query(db);
        async move { q.get().await }
    }

    fn find(db: &Db, id: impl Into<Value>) -> impl Future<Output = Result<Option<Self>>> + Send {
        let q = Self::query(db);
        let id = id.into();
        async move { q.find(id).await }
    }

    fn find_or_fail(db: &Db, id: impl Into<Value>) -> impl Future<Output = Result<Self>> + Send {
        let q = Self::query(db);
        let id = id.into();
        async move { q.find(id).await?.ok_or(Error::NotFound) }
    }

    /// Inserts `model` and returns it with its new key.
    fn create(db: &Db, mut model: Self) -> impl Future<Output = Result<Self>> + Send {
        let db = db.clone();
        async move {
            model.save(&db).await?;
            Ok(model)
        }
    }

    /// Mass-assigns `FILLABLE` columns from JSON input. All or nothing: if any
    /// value can't be converted, no field changes.
    fn fill(&mut self, input: &serde_json::Map<String, serde_json::Value>) -> Result<()> {
        let values: Vec<(&str, Value)> = Self::FILLABLE
            .iter()
            .filter_map(|col| input.get(*col).map(|v| (*col, Value::from_json(v))))
            .collect();
        self.set_columns(values)
    }

    /// Inserts or updates the model (touching timestamps when enabled).
    fn save(&mut self, db: &Db) -> impl Future<Output = Result<()>> + Send {
        let db = db.clone();
        async move {
            let now = Value::Text(now_string());
            if self.exists() {
                if Self::TIMESTAMPS {
                    self.set_column("updated_at", now)?;
                }
                let values: Vec<_> = self
                    .to_values()
                    .into_iter()
                    .filter(|(c, _)| *c != Self::PRIMARY_KEY)
                    .collect();
                db.table(Self::TABLE)
                    .where_(Self::PRIMARY_KEY, self.key())
                    .update(values)
                    .await?;
            } else {
                if Self::TIMESTAMPS {
                    if self.column("created_at").is_null() {
                        self.set_column("created_at", now.clone())?;
                    }
                    self.set_column("updated_at", now)?;
                }
                let values: Vec<_> = self
                    .to_values()
                    .into_iter()
                    .filter(|(c, _)| *c != Self::PRIMARY_KEY)
                    .collect();
                let id = db
                    .table(Self::TABLE)
                    .insert_get_id(values, Self::PRIMARY_KEY)
                    .await?;
                self.set_column(Self::PRIMARY_KEY, Value::Int(id))?;
            }
            Ok(())
        }
    }

    /// Deletes the model (soft-deletes when enabled).
    fn delete(&mut self, db: &Db) -> impl Future<Output = Result<()>> + Send {
        let db = db.clone();
        async move {
            let q = db.table(Self::TABLE).where_(Self::PRIMARY_KEY, self.key());
            if Self::SOFT_DELETES {
                let now = now_string();
                q.update([("deleted_at", Value::from(now.as_str()))])
                    .await?;
                self.set_column("deleted_at", Value::Text(now))?;
            } else {
                q.delete().await?;
            }
            Ok(())
        }
    }

    /// Permanently deletes the model, bypassing soft deletes.
    fn force_delete(&self, db: &Db) -> impl Future<Output = Result<()>> + Send {
        let q = db.table(Self::TABLE).where_(Self::PRIMARY_KEY, self.key());
        async move { q.delete().await.map(|_| ()) }
    }

    /// Restores a soft-deleted model.
    fn restore(&mut self, db: &Db) -> impl Future<Output = Result<()>> + Send {
        let q = db.table(Self::TABLE).where_(Self::PRIMARY_KEY, self.key());
        async move {
            q.update([("deleted_at", Value::Null)]).await?;
            self.set_column("deleted_at", Value::Null)
        }
    }

    fn trashed(&self) -> bool {
        Self::SOFT_DELETES && !self.column("deleted_at").is_null()
    }

    /// Reloads the model from the database.
    fn refresh(&mut self, db: &Db) -> impl Future<Output = Result<()>> + Send {
        let q = Self::query(db).with_trashed();
        let key = self.key();
        async move {
            *self = q.find(key).await?.ok_or(Error::NotFound)?;
            Ok(())
        }
    }

    // ----- relationships -----

    /// `posts.user_id = self.id`
    fn has_many<R: Model>(&self, db: &Db, foreign_key: &str) -> ModelQuery<R> {
        R::query(db)
            .where_(&format!("{}.{foreign_key}", R::TABLE), self.key())
            .constrained()
    }

    fn has_one<R: Model>(&self, db: &Db, foreign_key: &str) -> ModelQuery<R> {
        self.has_many(db, foreign_key)
    }

    /// `users.id = self.user_id`
    fn belongs_to<R: Model>(&self, db: &Db, foreign_key: &str) -> ModelQuery<R> {
        R::query(db)
            .where_(
                &format!("{}.{}", R::TABLE, R::PRIMARY_KEY),
                self.column(foreign_key),
            )
            .constrained()
    }

    /// Many-to-many through `pivot` (`post_tag.post_id`, `post_tag.tag_id`).
    fn belongs_to_many<R: Model>(
        &self,
        db: &Db,
        pivot: &str,
        foreign_key: &str,
        related_key: &str,
    ) -> ModelQuery<R> {
        R::query(db)
            .join(
                pivot,
                &format!("{pivot}.{related_key}"),
                "=",
                &format!("{}.{}", R::TABLE, R::PRIMARY_KEY),
            )
            .where_(&format!("{pivot}.{foreign_key}"), self.key())
            .constrained()
    }

    /// Inserts pivot rows linking this model to `ids`.
    fn attach<I, V>(
        &self,
        db: &Db,
        pivot: &str,
        foreign_key: &str,
        related_key: &str,
        ids: I,
    ) -> impl Future<Output = Result<()>> + Send
    where
        I: IntoIterator<Item = V>,
        V: Into<Value>,
    {
        let rows: Vec<Vec<(String, Value)>> = ids
            .into_iter()
            .map(|id| {
                vec![
                    (foreign_key.to_string(), self.key()),
                    (related_key.to_string(), id.into()),
                ]
            })
            .collect();
        let q = db.table(pivot);
        async move { q.insert_many(rows).await }
    }

    /// Removes pivot rows (all of them when `ids` is empty).
    fn detach<I, V>(
        &self,
        db: &Db,
        pivot: &str,
        foreign_key: &str,
        related_key: &str,
        ids: I,
    ) -> impl Future<Output = Result<u64>> + Send
    where
        I: IntoIterator<Item = V>,
        V: Into<Value>,
    {
        let ids: Vec<Value> = ids.into_iter().map(Into::into).collect();
        let mut q = db.table(pivot).where_(foreign_key, self.key());
        if !ids.is_empty() {
            q = q.where_in(related_key, ids);
        }
        async move { q.delete().await }
    }

    /// Replaces the pivot rows with exactly `ids`.
    fn sync<I, V>(
        &self,
        db: &Db,
        pivot: &str,
        foreign_key: &str,
        related_key: &str,
        ids: I,
    ) -> impl Future<Output = Result<()>> + Send
    where
        I: IntoIterator<Item = V>,
        V: Into<Value>,
    {
        let ids: Vec<Value> = ids.into_iter().map(Into::into).collect();
        let del = db.table(pivot).where_(foreign_key, self.key());
        let rows: Vec<Vec<(String, Value)>> = ids
            .into_iter()
            .map(|id| {
                vec![
                    (foreign_key.to_string(), self.key()),
                    (related_key.to_string(), id),
                ]
            })
            .collect();
        let ins = db.table(pivot);
        async move {
            del.delete().await?;
            ins.insert_many(rows).await
        }
    }
}
