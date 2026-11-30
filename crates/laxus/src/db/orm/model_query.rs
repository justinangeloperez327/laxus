//! `ModelQuery`: a query builder that returns models.

#[allow(unused_imports)]
use super::*;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Trashed {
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
