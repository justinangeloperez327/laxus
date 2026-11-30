//! Fluent query builder.

use serde::Serialize;

use super::{Db, Driver, Row, Value};
use crate::error::{Error, Result};

#[derive(Debug, Clone)]
struct Clause {
    boolean: &'static str,
    sql: String,
    bindings: Vec<Value>,
}

const OPERATORS: &[&str] = &[
    "=", "!=", "<>", "<", ">", "<=", ">=", "like", "not like", "ilike", "LIKE", "NOT LIKE", "ILIKE",
];

/// Builds and runs SQL queries against one table.
///
/// ```no_run
/// # async fn f(db: laxus::db::Db) -> laxus::Result<()> {
/// let rows = db.table("users").where_("active", true).order_by("name", "asc").limit(10).get().await?;
/// # let _ = rows; Ok(()) }
/// ```
#[derive(Debug, Clone)]
pub struct QueryBuilder {
    db: Db,
    table: String,
    columns: Vec<String>,
    raw_columns: Vec<String>,
    distinct: bool,
    joins: Vec<String>,
    wheres: Vec<Clause>,
    groups: Vec<String>,
    havings: Vec<Clause>,
    orders: Vec<String>,
    limit: Option<u64>,
    offset: Option<u64>,
}

impl QueryBuilder {
    pub fn new(db: Db, table: &str) -> Self {
        Self {
            db,
            table: table.to_string(),
            columns: vec![],
            raw_columns: vec![],
            distinct: false,
            joins: vec![],
            wheres: vec![],
            groups: vec![],
            havings: vec![],
            orders: vec![],
            limit: None,
            offset: None,
        }
    }

    pub fn db(&self) -> &Db {
        &self.db
    }

    pub fn table_name(&self) -> &str {
        &self.table
    }

    fn driver(&self) -> Driver {
        self.db.driver()
    }

    fn q(&self, ident: &str) -> String {
        self.driver().quote(ident)
    }

    // ----- select -----

    pub fn select(mut self, columns: &[&str]) -> Self {
        self.columns = columns.iter().map(|c| c.to_string()).collect();
        self
    }

    /// Raw select expression, e.g. `select_raw("COUNT(*) AS total")`.
    /// Never pass user input here.
    pub fn select_raw(mut self, sql: &str) -> Self {
        self.raw_columns.push(sql.to_string());
        self
    }

    pub fn add_select(mut self, column: &str) -> Self {
        self.columns.push(column.to_string());
        self
    }

    pub fn distinct(mut self) -> Self {
        self.distinct = true;
        self
    }

    // ----- where -----

    fn push_where(mut self, boolean: &'static str, sql: String, bindings: Vec<Value>) -> Self {
        self.wheres.push(Clause {
            boolean,
            sql,
            bindings,
        });
        self
    }

    fn basic(self, boolean: &'static str, column: &str, op: &str, value: Value) -> Self {
        assert!(OPERATORS.contains(&op), "invalid SQL operator `{op}`");
        let col = self.q(column);
        if value.is_null() {
            let sql = if op == "=" {
                format!("{col} IS NULL")
            } else {
                format!("{col} IS NOT NULL")
            };
            return self.push_where(boolean, sql, vec![]);
        }
        self.push_where(boolean, format!("{col} {op} ?"), vec![value])
    }

    /// `WHERE column = value` (`NULL` becomes `IS NULL`).
    pub fn where_(self, column: &str, value: impl Into<Value>) -> Self {
        self.basic("AND", column, "=", value.into())
    }

    /// `WHERE column <op> value`.
    pub fn where_op(self, column: &str, op: &str, value: impl Into<Value>) -> Self {
        self.basic("AND", column, op, value.into())
    }

    pub fn or_where(self, column: &str, value: impl Into<Value>) -> Self {
        self.basic("OR", column, "=", value.into())
    }

    pub fn or_where_op(self, column: &str, op: &str, value: impl Into<Value>) -> Self {
        self.basic("OR", column, op, value.into())
    }

    pub fn where_like(self, column: &str, pattern: impl Into<Value>) -> Self {
        self.basic("AND", column, "LIKE", pattern.into())
    }

    fn in_clause<I, V>(self, boolean: &'static str, column: &str, values: I, not: bool) -> Self
    where
        I: IntoIterator<Item = V>,
        V: Into<Value>,
    {
        let values: Vec<Value> = values.into_iter().map(Into::into).collect();
        if values.is_empty() {
            let sql = if not { "1 = 1" } else { "1 = 0" };
            return self.push_where(boolean, sql.to_string(), vec![]);
        }
        let marks = vec!["?"; values.len()].join(", ");
        let kw = if not { "NOT IN" } else { "IN" };
        let sql = format!("{} {kw} ({marks})", self.q(column));
        self.push_where(boolean, sql, values)
    }

    pub fn where_in<I: IntoIterator<Item = V>, V: Into<Value>>(
        self,
        column: &str,
        values: I,
    ) -> Self {
        self.in_clause("AND", column, values, false)
    }

    pub fn where_not_in<I: IntoIterator<Item = V>, V: Into<Value>>(
        self,
        column: &str,
        values: I,
    ) -> Self {
        self.in_clause("AND", column, values, true)
    }

    pub fn or_where_in<I: IntoIterator<Item = V>, V: Into<Value>>(
        self,
        column: &str,
        values: I,
    ) -> Self {
        self.in_clause("OR", column, values, false)
    }

    pub fn where_null(self, column: &str) -> Self {
        let sql = format!("{} IS NULL", self.q(column));
        self.push_where("AND", sql, vec![])
    }

    pub fn where_not_null(self, column: &str) -> Self {
        let sql = format!("{} IS NOT NULL", self.q(column));
        self.push_where("AND", sql, vec![])
    }

    pub fn or_where_null(self, column: &str) -> Self {
        let sql = format!("{} IS NULL", self.q(column));
        self.push_where("OR", sql, vec![])
    }

    pub fn where_between(self, column: &str, from: impl Into<Value>, to: impl Into<Value>) -> Self {
        let sql = format!("{} BETWEEN ? AND ?", self.q(column));
        self.push_where("AND", sql, vec![from.into(), to.into()])
    }

    /// `WHERE column1 <op> column2`.
    pub fn where_column(self, first: &str, op: &str, second: &str) -> Self {
        assert!(OPERATORS.contains(&op), "invalid SQL operator `{op}`");
        let sql = format!("{} {op} {}", self.q(first), self.q(second));
        self.push_where("AND", sql, vec![])
    }

    /// Raw SQL fragment with `?` bindings.
    pub fn where_raw(self, sql: &str, bindings: Vec<Value>) -> Self {
        self.push_where("AND", sql.to_string(), bindings)
    }

    pub fn or_where_raw(self, sql: &str, bindings: Vec<Value>) -> Self {
        self.push_where("OR", sql.to_string(), bindings)
    }

    fn group(self, boolean: &'static str, f: impl FnOnce(QueryBuilder) -> QueryBuilder) -> Self {
        let inner = f(QueryBuilder::new(self.db.clone(), &self.table));
        if inner.wheres.is_empty() {
            return self;
        }
        let (sql, bindings) = inner.compile_wheres();
        self.push_where(boolean, format!("({sql})"), bindings)
    }

    /// Parenthesised group: `WHERE (a = ? OR b = ?)`.
    pub fn where_group(self, f: impl FnOnce(QueryBuilder) -> QueryBuilder) -> Self {
        self.group("AND", f)
    }

    pub fn or_where_group(self, f: impl FnOnce(QueryBuilder) -> QueryBuilder) -> Self {
        self.group("OR", f)
    }

    /// Number of WHERE clauses so far.
    pub(crate) fn where_count(&self) -> usize {
        self.wheres.len()
    }

    /// Wraps the clauses added after the first `start` in one parenthesised
    /// group, so a user's `OR` can't escape constraints added before or after.
    pub(crate) fn group_wheres_from(mut self, start: usize) -> Self {
        if self.wheres.len() <= start {
            return self;
        }
        let user = self.wheres.split_off(start);
        let mut group = QueryBuilder::new(self.db.clone(), &self.table);
        group.wheres = user;
        let (sql, bindings) = group.compile_wheres();
        self.wheres.push(Clause {
            boolean: "AND",
            sql: format!("({sql})"),
            bindings,
        });
        self
    }

    /// Applies `f` only when `condition` is true.
    pub fn when(self, condition: bool, f: impl FnOnce(QueryBuilder) -> QueryBuilder) -> Self {
        if condition { f(self) } else { self }
    }

    // ----- joins, grouping, ordering -----

    fn join_kind(mut self, kind: &str, table: &str, first: &str, op: &str, second: &str) -> Self {
        assert!(OPERATORS.contains(&op), "invalid SQL operator `{op}`");
        let sql = format!(
            "{kind} JOIN {} ON {} {op} {}",
            self.q(table),
            self.q(first),
            self.q(second)
        );
        self.joins.push(sql);
        self
    }

    pub fn join(self, table: &str, first: &str, op: &str, second: &str) -> Self {
        self.join_kind("INNER", table, first, op, second)
    }

    pub fn left_join(self, table: &str, first: &str, op: &str, second: &str) -> Self {
        self.join_kind("LEFT", table, first, op, second)
    }

    pub fn group_by(mut self, columns: &[&str]) -> Self {
        let cols: Vec<String> = columns.iter().map(|c| self.q(c)).collect();
        self.groups.extend(cols);
        self
    }

    pub fn having_raw(mut self, sql: &str, bindings: Vec<Value>) -> Self {
        self.havings.push(Clause {
            boolean: "AND",
            sql: sql.to_string(),
            bindings,
        });
        self
    }

    /// `ORDER BY column asc|desc`.
    pub fn order_by(mut self, column: &str, direction: &str) -> Self {
        let dir = if direction.eq_ignore_ascii_case("desc") {
            "DESC"
        } else {
            "ASC"
        };
        let col = self.q(column);
        self.orders.push(format!("{col} {dir}"));
        self
    }

    /// Raw ORDER BY expression. Never pass user input here.
    pub fn order_by_raw(mut self, sql: &str) -> Self {
        self.orders.push(sql.to_string());
        self
    }

    pub fn order_by_desc(self, column: &str) -> Self {
        self.order_by(column, "desc")
    }

    /// Newest first by `created_at`.
    pub fn latest(self) -> Self {
        self.order_by("created_at", "desc")
    }

    pub fn oldest(self) -> Self {
        self.order_by("created_at", "asc")
    }

    pub fn in_random_order(mut self) -> Self {
        let f = if self.driver() == Driver::MySql {
            "RAND()"
        } else {
            "RANDOM()"
        };
        self.orders.push(f.to_string());
        self
    }

    pub fn limit(mut self, n: u64) -> Self {
        self.limit = Some(n);
        self
    }

    pub fn take(self, n: u64) -> Self {
        self.limit(n)
    }

    pub fn offset(mut self, n: u64) -> Self {
        self.offset = Some(n);
        self
    }

    pub fn skip(self, n: u64) -> Self {
        self.offset(n)
    }

    /// Limit/offset for a 1-based page.
    pub fn for_page(self, page: u64, per_page: u64) -> Self {
        let page = page.max(1);
        self.offset((page - 1) * per_page).limit(per_page)
    }

    // ----- compilation -----

    fn compile_wheres(&self) -> (String, Vec<Value>) {
        let mut sql = String::new();
        let mut bindings = vec![];
        for (i, w) in self.wheres.iter().enumerate() {
            if i > 0 {
                sql.push(' ');
                sql.push_str(w.boolean);
                sql.push(' ');
            }
            sql.push_str(&w.sql);
            bindings.extend(w.bindings.iter().cloned());
        }
        (sql, bindings)
    }

    fn compile_tail(&self, sql: &mut String, bindings: &mut Vec<Value>, with_order: bool) {
        for j in &self.joins {
            sql.push(' ');
            sql.push_str(j);
        }
        if !self.wheres.is_empty() {
            let (w, b) = self.compile_wheres();
            sql.push_str(" WHERE ");
            sql.push_str(&w);
            bindings.extend(b);
        }
        if !self.groups.is_empty() {
            sql.push_str(" GROUP BY ");
            sql.push_str(&self.groups.join(", "));
        }
        if !self.havings.is_empty() {
            sql.push_str(" HAVING ");
            let parts: Vec<_> = self.havings.iter().map(|h| h.sql.clone()).collect();
            sql.push_str(&parts.join(" AND "));
            for h in &self.havings {
                bindings.extend(h.bindings.iter().cloned());
            }
        }
        if with_order {
            if !self.orders.is_empty() {
                sql.push_str(" ORDER BY ");
                sql.push_str(&self.orders.join(", "));
            }
            match (self.limit, self.offset) {
                (Some(l), Some(o)) => sql.push_str(&format!(" LIMIT {l} OFFSET {o}")),
                (Some(l), None) => sql.push_str(&format!(" LIMIT {l}")),
                (None, Some(o)) => {
                    let max = if self.driver() == Driver::Postgres {
                        "ALL".to_string()
                    } else {
                        u64::MAX.to_string()
                    };
                    if self.driver() == Driver::Sqlite {
                        sql.push_str(&format!(" LIMIT -1 OFFSET {o}"));
                    } else {
                        sql.push_str(&format!(" LIMIT {max} OFFSET {o}"));
                    }
                }
                (None, None) => {}
            }
        }
    }

    /// SELECT SQL with `?` placeholders and its bindings.
    pub fn to_sql(&self) -> (String, Vec<Value>) {
        let mut parts: Vec<String> = self.columns.iter().map(|c| self.q(c)).collect();
        parts.extend(self.raw_columns.iter().cloned());
        let cols = if parts.is_empty() {
            "*".to_string()
        } else {
            parts.join(", ")
        };
        let mut sql = format!(
            "SELECT {}{cols} FROM {}",
            if self.distinct { "DISTINCT " } else { "" },
            self.q(&self.table)
        );
        let mut bindings = vec![];
        self.compile_tail(&mut sql, &mut bindings, true);
        (sql, bindings)
    }

    // ----- reads -----

    pub async fn get(&self) -> Result<Vec<Row>> {
        let (sql, b) = self.to_sql();
        self.db.select(&sql, b).await
    }

    pub async fn first(&self) -> Result<Option<Row>> {
        let (sql, b) = self.clone().limit(1).to_sql();
        self.db.select_one(&sql, b).await
    }

    /// Finds a row by `id`.
    pub async fn find(&self, id: impl Into<Value>) -> Result<Option<Row>> {
        self.clone().where_("id", id).first().await
    }

    /// Single column of the first row.
    pub async fn value(&self, column: &str) -> Result<Option<Value>> {
        let row = self.clone().select(&[column]).first().await?;
        Ok(row.and_then(|r| r.into_inner().into_iter().next().map(|(_, v)| v)))
    }

    /// One column from every row.
    pub async fn pluck(&self, column: &str) -> Result<Vec<Value>> {
        let rows = self.clone().select(&[column]).get().await?;
        Ok(rows
            .into_iter()
            .filter_map(|r| r.into_inner().into_iter().next().map(|(_, v)| v))
            .collect())
    }

    async fn aggregate(&self, function: &str, column: &str) -> Result<Value> {
        let col = if column == "*" {
            "*".to_string()
        } else {
            self.q(column)
        };
        // SUM/AVG return NUMERIC on Postgres and MySQL, which the `Any` driver cannot decode.
        let wrap = |expr: String| match (function, self.driver()) {
            ("SUM" | "AVG", Driver::Postgres) => format!("CAST({expr} AS DOUBLE PRECISION)"),
            ("SUM" | "AVG", Driver::MySql) => format!("CAST({expr} AS DOUBLE)"),
            _ => expr,
        };
        let mut bindings = vec![];
        let sql = if self.groups.is_empty() && !self.distinct {
            let mut sql = format!(
                "SELECT {} AS aggregate FROM {}",
                wrap(format!("{function}({col})")),
                self.q(&self.table)
            );
            self.compile_tail(&mut sql, &mut bindings, false);
            sql
        } else {
            let (inner, b) = {
                let mut q = self.clone();
                q.orders.clear();
                q.limit = None;
                q.offset = None;
                q.to_sql()
            };
            bindings = b;
            format!(
                "SELECT {} AS aggregate FROM ({inner}) AS laxus_sub",
                wrap(format!("{function}({col})"))
            )
        };
        let row = self.db.select_one(&sql, bindings).await?;
        Ok(row
            .and_then(|r| r.value("aggregate").cloned())
            .unwrap_or(Value::Null))
    }

    pub async fn count(&self) -> Result<i64> {
        Ok(self.aggregate("COUNT", "*").await?.as_i64().unwrap_or(0))
    }

    pub async fn exists(&self) -> Result<bool> {
        Ok(self.count().await? > 0)
    }

    pub async fn sum(&self, column: &str) -> Result<f64> {
        Ok(number(&self.aggregate("SUM", column).await?))
    }

    pub async fn avg(&self, column: &str) -> Result<Option<f64>> {
        let v = self.aggregate("AVG", column).await?;
        Ok((!v.is_null()).then(|| number(&v)))
    }

    pub async fn max(&self, column: &str) -> Result<Value> {
        self.aggregate("MAX", column).await
    }

    pub async fn min(&self, column: &str) -> Result<Value> {
        self.aggregate("MIN", column).await
    }

    /// Length-aware pagination (1-based `page`).
    pub async fn paginate(&self, per_page: u64, page: u64) -> Result<Paginator<Row>> {
        let total = self.count().await? as u64;
        let page = page.max(1);
        let data = self.clone().for_page(page, per_page).get().await?;
        Ok(Paginator::new(data, total, per_page, page))
    }

    // ----- writes -----

    fn insert_sql<I, K, V>(&self, values: I) -> (String, Vec<Value>)
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<str>,
        V: Into<Value>,
    {
        let mut cols = vec![];
        let mut marks = vec![];
        let mut bindings = vec![];
        for (k, v) in values {
            cols.push(self.q(k.as_ref()));
            let v = v.into();
            if v.is_null() {
                marks.push("NULL");
            } else {
                marks.push("?");
                bindings.push(v);
            }
        }
        let sql = format!(
            "INSERT INTO {} ({}) VALUES ({})",
            self.q(&self.table),
            cols.join(", "),
            marks.join(", ")
        );
        (sql, bindings)
    }

    /// Inserts one row.
    pub async fn insert<I, K, V>(&self, values: I) -> Result<()>
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<str>,
        V: Into<Value>,
    {
        let (sql, b) = self.insert_sql(values);
        self.db.execute(&sql, b).await.map(|_| ())
    }

    /// Inserts several rows; each must have the same columns.
    pub async fn insert_many<I, K, V>(&self, rows: Vec<I>) -> Result<()>
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<str>,
        V: Into<Value>,
    {
        for row in rows {
            self.insert(row).await?;
        }
        Ok(())
    }

    /// Inserts a row and returns the new primary key.
    pub async fn insert_get_id<I, K, V>(&self, values: I, key: &str) -> Result<i64>
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<str>,
        V: Into<Value>,
    {
        let (mut sql, b) = self.insert_sql(values);
        if self.driver().supports_returning() {
            sql.push_str(&format!(" RETURNING {}", self.q(key)));
            let row = self
                .db
                .select_one(&sql, b)
                .await?
                .ok_or_else(|| Error::msg("insert returned no id"))?;
            return row.get::<i64>(key);
        }
        let (_, id) = self.db.execute_raw(&sql, b).await?;
        id.ok_or_else(|| Error::msg("driver did not report last insert id"))
    }

    /// Updates matching rows; returns the number affected.
    pub async fn update<I, K, V>(&self, values: I) -> Result<u64>
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<str>,
        V: Into<Value>,
    {
        let mut sets = vec![];
        let mut bindings = vec![];
        for (k, v) in values {
            let v = v.into();
            if v.is_null() {
                sets.push(format!("{} = NULL", self.q(k.as_ref())));
            } else {
                sets.push(format!("{} = ?", self.q(k.as_ref())));
                bindings.push(v);
            }
        }
        if sets.is_empty() {
            return Ok(0);
        }
        let mut sql = format!("UPDATE {} SET {}", self.q(&self.table), sets.join(", "));
        if !self.wheres.is_empty() {
            let (w, b) = self.compile_wheres();
            sql.push_str(" WHERE ");
            sql.push_str(&w);
            bindings.extend(b);
        }
        self.db.execute(&sql, bindings).await
    }

    pub async fn increment(&self, column: &str, amount: i64) -> Result<u64> {
        let col = self.q(column);
        let mut sql = format!("UPDATE {} SET {col} = {col} + ?", self.q(&self.table));
        let mut bindings = vec![Value::Int(amount)];
        if !self.wheres.is_empty() {
            let (w, b) = self.compile_wheres();
            sql.push_str(" WHERE ");
            sql.push_str(&w);
            bindings.extend(b);
        }
        self.db.execute(&sql, bindings).await
    }

    pub async fn decrement(&self, column: &str, amount: i64) -> Result<u64> {
        self.increment(column, -amount).await
    }

    /// Deletes matching rows; returns the number affected.
    pub async fn delete(&self) -> Result<u64> {
        let mut sql = format!("DELETE FROM {}", self.q(&self.table));
        let mut bindings = vec![];
        if !self.wheres.is_empty() {
            let (w, b) = self.compile_wheres();
            sql.push_str(" WHERE ");
            sql.push_str(&w);
            bindings = b;
        }
        self.db.execute(&sql, bindings).await
    }

    /// Removes every row.
    pub async fn truncate(&self) -> Result<()> {
        let sql = match self.driver() {
            Driver::Sqlite => format!("DELETE FROM {}", self.q(&self.table)),
            _ => format!("TRUNCATE TABLE {}", self.q(&self.table)),
        };
        self.db.statement(&sql).await
    }
}

fn number(v: &Value) -> f64 {
    match v {
        Value::Int(i) => *i as f64,
        Value::Float(f) => *f,
        Value::Text(s) => s.parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

/// A page of results plus pagination metadata (serializes like Laravel's paginator).
#[derive(Debug, Clone, Serialize, serde::Deserialize)]
pub struct Paginator<T> {
    pub data: Vec<T>,
    pub total: u64,
    pub per_page: u64,
    pub current_page: u64,
    pub last_page: u64,
    pub from: Option<u64>,
    pub to: Option<u64>,
}

impl<T> Paginator<T> {
    pub fn new(data: Vec<T>, total: u64, per_page: u64, current_page: u64) -> Self {
        let last_page = if per_page == 0 {
            1
        } else {
            total.div_ceil(per_page).max(1)
        };
        let from = (!data.is_empty()).then(|| (current_page - 1) * per_page + 1);
        let to = from.map(|f| f + data.len() as u64 - 1);
        Self {
            data,
            total,
            per_page,
            current_page,
            last_page,
            from,
            to,
        }
    }

    pub fn has_more_pages(&self) -> bool {
        self.current_page < self.last_page
    }

    pub fn map<U>(self, f: impl FnMut(T) -> U) -> Paginator<U> {
        Paginator {
            data: self.data.into_iter().map(f).collect(),
            total: self.total,
            per_page: self.per_page,
            current_page: self.current_page,
            last_page: self.last_page,
            from: self.from,
            to: self.to,
        }
    }
}
