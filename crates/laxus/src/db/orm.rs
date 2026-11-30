//! Eloquent-style models. Implement [`Model`] with `#[derive(Model)]`.

use std::collections::HashMap;
use std::future::Future;
use std::marker::PhantomData;

use super::query::Paginator;
use super::{Db, QueryBuilder, Row, Value};
use crate::error::{Error, Result};
use crate::fake::Faker;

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

#[derive(Debug, Clone, Copy, PartialEq)]
enum Trashed {
    Without,
    With,
    Only,
}

/// Query builder that returns models.
pub struct ModelQuery<M> {
    builder: QueryBuilder,
    trashed: Trashed,
    /// Leading WHERE clauses that belong to the query itself (relation
    /// constraints); the user's clauses after them are grouped in parentheses.
    fixed: usize,
    _m: PhantomData<fn() -> M>,
}

impl<M> Clone for ModelQuery<M> {
    fn clone(&self) -> Self {
        Self {
            builder: self.builder.clone(),
            trashed: self.trashed,
            fixed: self.fixed,
            _m: PhantomData,
        }
    }
}

macro_rules! forward {
    ($( $name:ident ( $($arg:ident : $ty:ty),* ) ; )*) => {$(
        pub fn $name(self, $($arg: $ty),*) -> Self { self.map(|b| b.$name($($arg),*)) }
    )*};
}

impl<M: Model> ModelQuery<M> {
    pub fn new(db: &Db) -> Self {
        let builder = db.table(M::TABLE).select(&[&format!("{}.*", M::TABLE)]);
        Self {
            builder,
            trashed: Trashed::Without,
            fixed: 0,
            _m: PhantomData,
        }
    }

    /// Marks the conditions added so far as fixed constraints (used by
    /// relationships): later `or_where` calls can't widen them.
    pub fn constrained(mut self) -> Self {
        self.fixed = self.builder.where_count();
        self
    }

    fn map(mut self, f: impl FnOnce(QueryBuilder) -> QueryBuilder) -> Self {
        self.builder = f(self.builder);
        self
    }

    /// Escape hatch: modify the underlying [`QueryBuilder`].
    pub fn query(self, f: impl FnOnce(QueryBuilder) -> QueryBuilder) -> Self {
        self.map(f)
    }

    /// Applies a local scope: `.scope(Post::published)`.
    pub fn scope(self, f: impl FnOnce(Self) -> Self) -> Self {
        f(self)
    }

    pub fn where_(self, column: &str, value: impl Into<Value>) -> Self {
        self.map(|b| b.where_(column, value))
    }
    pub fn where_op(self, column: &str, op: &str, value: impl Into<Value>) -> Self {
        self.map(|b| b.where_op(column, op, value))
    }
    pub fn or_where(self, column: &str, value: impl Into<Value>) -> Self {
        self.map(|b| b.or_where(column, value))
    }
    pub fn or_where_op(self, column: &str, op: &str, value: impl Into<Value>) -> Self {
        self.map(|b| b.or_where_op(column, op, value))
    }
    pub fn where_like(self, column: &str, value: impl Into<Value>) -> Self {
        self.map(|b| b.where_like(column, value))
    }
    pub fn where_in<I: IntoIterator<Item = V>, V: Into<Value>>(
        self,
        column: &str,
        values: I,
    ) -> Self {
        self.map(|b| b.where_in(column, values))
    }
    pub fn where_not_in<I: IntoIterator<Item = V>, V: Into<Value>>(
        self,
        column: &str,
        values: I,
    ) -> Self {
        self.map(|b| b.where_not_in(column, values))
    }
    pub fn where_between(self, column: &str, from: impl Into<Value>, to: impl Into<Value>) -> Self {
        self.map(|b| b.where_between(column, from, to))
    }
    pub fn where_group(self, f: impl FnOnce(QueryBuilder) -> QueryBuilder) -> Self {
        self.map(|b| b.where_group(f))
    }
    pub fn or_where_group(self, f: impl FnOnce(QueryBuilder) -> QueryBuilder) -> Self {
        self.map(|b| b.or_where_group(f))
    }
    pub fn when(self, condition: bool, f: impl FnOnce(Self) -> Self) -> Self {
        if condition { f(self) } else { self }
    }
    pub fn where_raw(self, sql: &str, bindings: Vec<Value>) -> Self {
        self.map(|b| b.where_raw(sql, bindings))
    }
    pub fn group_by(self, columns: &[&str]) -> Self {
        self.map(|b| b.group_by(columns))
    }

    forward! {
        where_null(column: &str);
        where_not_null(column: &str);
        where_column(first: &str, op: &str, second: &str);
        join(table: &str, first: &str, op: &str, second: &str);
        left_join(table: &str, first: &str, op: &str, second: &str);
        order_by(column: &str, direction: &str);
        order_by_desc(column: &str);
        in_random_order();
        limit(n: u64);
        take(n: u64);
        offset(n: u64);
        skip(n: u64);
        for_page(page: u64, per_page: u64);
    }

    /// Newest first (`created_at DESC`).
    pub fn latest(self) -> Self {
        let col = format!("{}.created_at", M::TABLE);
        self.map(|b| b.order_by(&col, "desc"))
    }

    pub fn oldest(self) -> Self {
        let col = format!("{}.created_at", M::TABLE);
        self.map(|b| b.order_by(&col, "asc"))
    }

    /// Include soft-deleted rows.
    pub fn with_trashed(mut self) -> Self {
        self.trashed = Trashed::With;
        self
    }

    /// Only soft-deleted rows.
    pub fn only_trashed(mut self) -> Self {
        self.trashed = Trashed::Only;
        self
    }

    /// The builder with global scopes (soft deletes) applied.
    pub fn to_builder(&self) -> QueryBuilder {
        let col = format!("{}.deleted_at", M::TABLE);
        let scoped = M::SOFT_DELETES && self.trashed != Trashed::With;
        let builder = if scoped || self.fixed > 0 {
            self.builder.clone().group_wheres_from(self.fixed)
        } else {
            self.builder.clone()
        };
        match (M::SOFT_DELETES, self.trashed) {
            (true, Trashed::Without) => builder.where_null(&col),
            (true, Trashed::Only) => builder.where_not_null(&col),
            _ => builder,
        }
    }

    pub fn to_sql(&self) -> (String, Vec<Value>) {
        self.to_builder().to_sql()
    }

    pub async fn get(&self) -> Result<Vec<M>> {
        self.to_builder()
            .get()
            .await?
            .iter()
            .map(M::from_row)
            .collect()
    }

    pub async fn first(&self) -> Result<Option<M>> {
        self.to_builder()
            .first()
            .await?
            .as_ref()
            .map(M::from_row)
            .transpose()
    }

    pub async fn first_or_fail(&self) -> Result<M> {
        self.first().await?.ok_or(Error::NotFound)
    }

    pub async fn find(&self, id: impl Into<Value>) -> Result<Option<M>> {
        let col = format!("{}.{}", M::TABLE, M::PRIMARY_KEY);
        self.clone().where_(&col, id).first().await
    }

    pub async fn find_or_fail(&self, id: impl Into<Value>) -> Result<M> {
        self.find(id).await?.ok_or(Error::NotFound)
    }

    pub async fn find_many<I: IntoIterator<Item = V>, V: Into<Value>>(
        &self,
        ids: I,
    ) -> Result<Vec<M>> {
        let col = format!("{}.{}", M::TABLE, M::PRIMARY_KEY);
        self.clone().where_in(&col, ids).get().await
    }

    pub async fn count(&self) -> Result<i64> {
        self.to_builder().select(&["*"]).count().await
    }

    pub async fn exists(&self) -> Result<bool> {
        Ok(self.count().await? > 0)
    }

    pub async fn pluck(&self, column: &str) -> Result<Vec<Value>> {
        self.to_builder().pluck(column).await
    }

    /// Length-aware pagination.
    pub async fn paginate(&self, per_page: u64, page: u64) -> Result<Paginator<M>> {
        let total = self.count().await? as u64;
        let page = page.max(1);
        let data = self.clone().for_page(page, per_page).get().await?;
        Ok(Paginator::new(data, total, per_page, page))
    }

    /// Keyset pagination by primary key: rows with key greater than `after`.
    pub async fn cursor_paginate(
        &self,
        per_page: u64,
        after: Option<i64>,
    ) -> Result<CursorPage<M>> {
        let pk = format!("{}.{}", M::TABLE, M::PRIMARY_KEY);
        let mut q = self
            .clone()
            .map(|b| b.order_by(&pk, "asc"))
            .limit(per_page + 1);
        if let Some(a) = after {
            q = q.where_op(&pk, ">", a);
        }
        let mut data = q.get().await?;
        let more = data.len() as u64 > per_page;
        data.truncate(per_page as usize);
        let next_cursor = if more {
            data.last().and_then(|m| m.key().as_i64())
        } else {
            None
        };
        Ok(CursorPage { data, next_cursor })
    }

    /// Processes results `size` rows at a time.
    pub async fn chunk(
        &self,
        size: u64,
        mut f: impl FnMut(Vec<M>) -> Result<()> + Send,
    ) -> Result<()> {
        let mut page = 1;
        loop {
            let rows = self.clone().for_page(page, size).get().await?;
            let n = rows.len() as u64;
            if n == 0 {
                break;
            }
            f(rows)?;
            if n < size {
                break;
            }
            page += 1;
        }
        Ok(())
    }

    /// Mass update (touches `updated_at` when timestamps are enabled).
    pub async fn update<I, K, V>(&self, values: I) -> Result<u64>
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<str>,
        V: Into<Value>,
    {
        let mut v: Vec<(String, Value)> = values
            .into_iter()
            .map(|(k, v)| (k.as_ref().to_string(), v.into()))
            .collect();
        if M::TIMESTAMPS && !v.iter().any(|(k, _)| k == "updated_at") {
            v.push(("updated_at".into(), Value::Text(now_string())));
        }
        self.to_builder().update(v).await
    }

    /// Mass delete (soft when enabled).
    pub async fn delete(&self) -> Result<u64> {
        if M::SOFT_DELETES {
            self.to_builder()
                .update([("deleted_at", Value::Text(now_string()))])
                .await
        } else {
            self.to_builder().delete().await
        }
    }

    /// Eager-loads a has-many relation in one extra query.
    pub async fn get_with_many<C: Model>(&self, foreign_key: &str) -> Result<Vec<(M, Vec<C>)>> {
        let parents = self.get().await?;
        let children = load_many::<M, C>(self.builder.db(), &parents, foreign_key).await?;
        Ok(parents.into_iter().zip(children).collect())
    }

    /// Eager-loads a belongs-to relation in one extra query.
    pub async fn get_with_one<O: Model + Clone>(
        &self,
        foreign_key: &str,
    ) -> Result<Vec<(M, Option<O>)>> {
        let children = self.get().await?;
        let owners = load_belongs_to::<M, O>(self.builder.db(), &children, foreign_key).await?;
        Ok(children.into_iter().zip(owners).collect())
    }
}

/// Result of [`ModelQuery::cursor_paginate`].
#[derive(Debug, Clone, serde::Serialize)]
pub struct CursorPage<T> {
    pub data: Vec<T>,
    pub next_cursor: Option<i64>,
}

/// Loads children for many parents with a single `WHERE fk IN (...)` query.
/// Returns one `Vec` per parent, in order.
pub async fn load_many<P: Model, C: Model>(
    db: &Db,
    parents: &[P],
    foreign_key: &str,
) -> Result<Vec<Vec<C>>> {
    if parents.is_empty() {
        return Ok(vec![]);
    }
    let keys: Vec<Value> = parents.iter().map(|p| p.key()).collect();
    let children = C::query(db)
        .where_in(&format!("{}.{foreign_key}", C::TABLE), keys)
        .get()
        .await?;
    let mut by_key: HashMap<String, Vec<C>> = HashMap::new();
    for c in children {
        by_key
            .entry(c.column(foreign_key).key_string())
            .or_default()
            .push(c);
    }
    Ok(parents
        .iter()
        .map(|p| by_key.remove(&p.key().key_string()).unwrap_or_default())
        .collect())
}

/// Loads the owner of each child with a single query. Returns one `Option` per child.
pub async fn load_belongs_to<C: Model, O: Model + Clone>(
    db: &Db,
    children: &[C],
    foreign_key: &str,
) -> Result<Vec<Option<O>>> {
    if children.is_empty() {
        return Ok(vec![]);
    }
    let mut keys: Vec<Value> = children
        .iter()
        .map(|c| c.column(foreign_key))
        .filter(|v| !v.is_null())
        .collect();
    keys.dedup();
    let owners = O::query(db).find_many(keys).await?;
    let by_key: HashMap<String, O> = owners
        .into_iter()
        .map(|o| (o.key().key_string(), o))
        .collect();
    Ok(children
        .iter()
        .map(|c| by_key.get(&c.column(foreign_key).key_string()).cloned())
        .collect())
}

/// Builds fake model instances for tests and seeders.
pub trait Factory: Model {
    fn definition(faker: &mut Faker) -> Self;

    fn factory() -> FactoryBuilder<Self> {
        FactoryBuilder {
            count: 1,
            states: vec![],
        }
    }
}

type State<M> = Box<dyn Fn(&mut M, usize) + Send + Sync>;

/// Configures how many models to build and how to customise them.
pub struct FactoryBuilder<M> {
    count: usize,
    states: Vec<State<M>>,
}

impl<M: Factory> FactoryBuilder<M> {
    pub fn count(mut self, n: usize) -> Self {
        self.count = n;
        self
    }

    /// Overrides attributes: `.state(|p| p.published = true)`.
    pub fn state(mut self, f: impl Fn(&mut M) + Send + Sync + 'static) -> Self {
        self.states.push(Box::new(move |m, _| f(m)));
        self
    }

    /// Like `state`, also receiving the model's index.
    pub fn sequence(mut self, f: impl Fn(&mut M, usize) + Send + Sync + 'static) -> Self {
        self.states.push(Box::new(f));
        self
    }

    /// Builds models without saving them.
    pub fn make(&self) -> Vec<M> {
        let mut faker = Faker::new();
        (0..self.count)
            .map(|i| {
                let mut m = M::definition(&mut faker);
                for s in &self.states {
                    s(&mut m, i);
                }
                m
            })
            .collect()
    }

    /// Builds and saves models.
    pub async fn create(&self, db: &Db) -> Result<Vec<M>> {
        let mut out = vec![];
        for mut m in self.make() {
            m.save(db).await?;
            out.push(m);
        }
        Ok(out)
    }

    /// Builds and saves a single model.
    pub async fn create_one(&self, db: &Db) -> Result<M> {
        let mut m = self
            .make()
            .into_iter()
            .next()
            .ok_or_else(|| Error::msg("factory count is 0"))?;
        m.save(db).await?;
        Ok(m)
    }
}
