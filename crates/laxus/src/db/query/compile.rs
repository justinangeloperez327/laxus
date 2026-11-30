//! Compiling a builder to SQL.

#[allow(unused_imports)]
use super::*;

impl QueryBuilder {
    // ----- compilation -----

    pub(super) fn compile_wheres(&self) -> (String, Vec<Value>) {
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

    pub(super) fn compile_tail(
        &self,
        sql: &mut String,
        bindings: &mut Vec<Value>,
        with_order: bool,
    ) {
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
}
