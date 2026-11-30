//! Queries that write: insert, update, delete.

#[allow(unused_imports)]
use super::*;

impl QueryBuilder {
    // ----- writes -----

    pub(super) fn insert_sql<I, K, V>(&self, values: I) -> (String, Vec<Value>)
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
