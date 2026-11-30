//! WHERE clauses.

#[allow(unused_imports)]
use super::*;

impl QueryBuilder {
    // ----- where -----

    pub(super) fn push_where(
        mut self,
        boolean: &'static str,
        sql: String,
        bindings: Vec<Value>,
    ) -> Self {
        self.wheres.push(Clause {
            boolean,
            sql,
            bindings,
        });
        self
    }

    pub(super) fn basic(self, boolean: &'static str, column: &str, op: &str, value: Value) -> Self {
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

    pub(super) fn in_clause<I, V>(
        self,
        boolean: &'static str,
        column: &str,
        values: I,
        not: bool,
    ) -> Self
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

    pub(super) fn group(
        self,
        boolean: &'static str,
        f: impl FnOnce(QueryBuilder) -> QueryBuilder,
    ) -> Self {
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
}
