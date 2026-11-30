//! Joins, grouping, ordering and limits.

#[allow(unused_imports)]
use super::*;

impl QueryBuilder {
    // ----- joins, grouping, ordering -----

    pub(super) fn join_kind(
        mut self,
        kind: &str,
        table: &str,
        first: &str,
        op: &str,
        second: &str,
    ) -> Self {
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
}
