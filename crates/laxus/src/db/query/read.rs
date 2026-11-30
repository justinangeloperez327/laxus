//! Queries that read: get, first, aggregates, pagination.

#[allow(unused_imports)]
use super::*;

impl QueryBuilder {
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

    pub(super) async fn aggregate(&self, function: &str, column: &str) -> Result<Value> {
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
}
