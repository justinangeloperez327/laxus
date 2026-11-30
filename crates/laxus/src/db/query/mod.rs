//! Fluent query builder.

use serde::Serialize;

use super::{Db, Driver, Row, Value};
use crate::error::{Error, Result};

mod clauses;
mod compile;
mod paginator;
mod read;
mod wheres;
mod write;

#[allow(unused_imports)]
pub use clauses::*;
#[allow(unused_imports)]
pub use compile::*;
#[allow(unused_imports)]
pub use paginator::*;
#[allow(unused_imports)]
pub use read::*;
#[allow(unused_imports)]
pub use wheres::*;
#[allow(unused_imports)]
pub use write::*;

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
}

fn number(v: &Value) -> f64 {
    match v {
        Value::Int(i) => *i as f64,
        Value::Float(f) => *f,
        Value::Text(s) => s.parse().unwrap_or(0.0),
        _ => 0.0,
    }
}
