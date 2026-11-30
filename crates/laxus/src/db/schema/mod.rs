//! Schema builder used by migrations.

use super::{Db, Driver, Value};
use crate::error::{Error, Result};

mod blueprint;
mod column;

#[allow(unused_imports)]
pub use blueprint::*;
#[allow(unused_imports)]
pub use column::*;

/// Entry point for DDL: `schema.create("posts", |t| { t.id(); ... }).await?`.
#[derive(Clone)]
pub struct Schema {
    db: Db,
}

impl Schema {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    pub fn db(&self) -> &Db {
        &self.db
    }

    pub async fn create(&self, table: &str, f: impl FnOnce(&mut Blueprint)) -> Result<()> {
        let mut bp = Blueprint::new(table);
        f(&mut bp);
        for sql in bp.create_sql(self.db.driver())? {
            self.db.statement(&sql).await?;
        }
        Ok(())
    }

    /// Alters an existing table.
    pub async fn table(&self, table: &str, f: impl FnOnce(&mut Blueprint)) -> Result<()> {
        let mut bp = Blueprint::new(table);
        f(&mut bp);
        for sql in bp.alter_sql(self.db.driver())? {
            self.db.statement(&sql).await?;
        }
        Ok(())
    }

    pub async fn drop(&self, table: &str) -> Result<()> {
        self.db
            .statement(&format!("DROP TABLE {}", self.db.driver().quote(table)))
            .await
    }

    pub async fn drop_if_exists(&self, table: &str) -> Result<()> {
        self.db
            .statement(&format!(
                "DROP TABLE IF EXISTS {}",
                self.db.driver().quote(table)
            ))
            .await
    }

    pub async fn rename(&self, from: &str, to: &str) -> Result<()> {
        let d = self.db.driver();
        self.db
            .statement(&format!(
                "ALTER TABLE {} RENAME TO {}",
                d.quote(from),
                d.quote(to)
            ))
            .await
    }

    /// Names of all tables in the current database.
    pub async fn tables(&self) -> Result<Vec<String>> {
        let sql = match self.db.driver() {
            Driver::Sqlite => {
                "SELECT name AS name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'"
            }
            Driver::Postgres => {
                "SELECT CAST(tablename AS TEXT) AS name FROM pg_tables WHERE schemaname = current_schema()"
            }
            Driver::MySql => {
                "SELECT CAST(table_name AS CHAR) AS name FROM information_schema.tables WHERE table_schema = DATABASE()"
            }
        };
        let rows = self.db.select(sql, vec![]).await?;
        rows.iter().map(|r| r.get::<String>("name")).collect()
    }

    pub async fn has_table(&self, table: &str) -> Result<bool> {
        Ok(self.tables().await?.iter().any(|t| t == table))
    }

    pub async fn has_column(&self, table: &str, column: &str) -> Result<bool> {
        let (sql, b) = match self.db.driver() {
            Driver::Sqlite => ("SELECT name AS name FROM pragma_table_info(?)".to_string(), vec![Value::from(table)]),
            Driver::Postgres => (
                "SELECT CAST(column_name AS TEXT) AS name FROM information_schema.columns WHERE table_schema = current_schema() AND table_name = ?".into(),
                vec![Value::from(table)],
            ),
            Driver::MySql => (
                "SELECT CAST(column_name AS CHAR) AS name FROM information_schema.columns WHERE table_schema = DATABASE() AND table_name = ?".into(),
                vec![Value::from(table)],
            ),
        };
        let rows = self.db.select(&sql, b).await?;
        Ok(rows.iter().any(|r| {
            r.get::<String>("name")
                .map(|n| n == column)
                .unwrap_or(false)
        }))
    }

    /// Drops every table (used by `migrate:fresh`). Retries to satisfy foreign keys.
    pub async fn drop_all_tables(&self) -> Result<()> {
        let mut tables = self.tables().await?;
        for _ in 0..10 {
            if tables.is_empty() {
                return Ok(());
            }
            let mut remaining = vec![];
            for t in tables {
                let sql = match self.db.driver() {
                    Driver::Postgres => format!(
                        "DROP TABLE IF EXISTS {} CASCADE",
                        self.db.driver().quote(&t)
                    ),
                    _ => format!("DROP TABLE IF EXISTS {}", self.db.driver().quote(&t)),
                };
                if self.db.statement(&sql).await.is_err() {
                    remaining.push(t);
                }
            }
            tables = remaining;
        }
        Err(crate::Error::msg(format!(
            "could not drop tables: {tables:?}"
        )))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn create_table_sql() {
        let mut t = Blueprint::new("posts");
        t.id();
        t.foreign_id("user_id")
            .constrained("users")
            .cascade_on_delete();
        t.string("title").unique();
        t.boolean("published").default(false);
        t.timestamps();
        let sql = t.create_sql(Driver::Sqlite).unwrap();
        assert_eq!(
            sql[0],
            "CREATE TABLE \"posts\" (\"id\" INTEGER PRIMARY KEY AUTOINCREMENT, \"user_id\" INTEGER NOT NULL, \
             \"title\" VARCHAR(255) NOT NULL, \"published\" INTEGER NOT NULL DEFAULT 0, \"created_at\" TEXT NULL, \
             \"updated_at\" TEXT NULL, FOREIGN KEY (\"user_id\") REFERENCES \"users\" (\"id\") ON DELETE CASCADE)"
        );
        assert_eq!(
            sql[1],
            "CREATE UNIQUE INDEX \"posts_title_unique\" ON \"posts\" (\"title\")"
        );
        let pg = t.create_sql(Driver::Postgres).unwrap();
        assert!(pg[0].contains("\"id\" BIGSERIAL PRIMARY KEY"));
        assert!(pg[0].contains("DEFAULT FALSE"));
    }
}
