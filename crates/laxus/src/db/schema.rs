//! Schema builder used by migrations.

use super::{Db, Driver, Value};
use crate::error::{Error, Result};

#[derive(Debug, Clone, PartialEq)]
pub enum ColumnType {
    Id,
    Increments,
    BigInteger,
    Integer,
    SmallInteger,
    Boolean,
    String(u32),
    Char(u32),
    Text,
    LongText,
    Float,
    Double,
    Decimal(u8, u8),
    Date,
    DateTime,
    Timestamp,
    Time,
    Json,
    Binary,
    Uuid,
}

#[derive(Debug, Clone)]
struct ForeignKey {
    columns: Vec<String>,
    table: String,
    references: Vec<String>,
    on_delete: Option<String>,
    on_update: Option<String>,
}

/// A column definition. Modifier methods chain: `t.string("email").unique().nullable();`
#[derive(Debug, Clone)]
pub struct ColumnDef {
    name: String,
    kind: ColumnType,
    nullable: bool,
    default: Option<String>,
    default_value: Option<Value>,
    unique: bool,
    index: bool,
    primary: bool,
    foreign: Option<ForeignKey>,
}

impl ColumnDef {
    fn new(name: &str, kind: ColumnType) -> Self {
        Self {
            name: name.to_string(),
            kind,
            nullable: false,
            default: None,
            default_value: None,
            unique: false,
            index: false,
            primary: false,
            foreign: None,
        }
    }

    pub fn nullable(&mut self) -> &mut Self {
        self.nullable = true;
        self
    }

    /// Default value (rendered as a SQL literal).
    pub fn default(&mut self, value: impl Into<Value>) -> &mut Self {
        self.default_value = Some(value.into());
        self
    }

    /// `DEFAULT CURRENT_TIMESTAMP`.
    pub fn use_current(&mut self) -> &mut Self {
        self.default = Some("CURRENT_TIMESTAMP".into());
        self
    }

    pub fn unique(&mut self) -> &mut Self {
        self.unique = true;
        self
    }

    pub fn index(&mut self) -> &mut Self {
        self.index = true;
        self
    }

    pub fn primary(&mut self) -> &mut Self {
        self.primary = true;
        self
    }

    /// Foreign key to `table.id` (`foreign_id("user_id").constrained("users")`).
    pub fn constrained(&mut self, table: &str) -> &mut Self {
        self.references("id", table)
    }

    /// Foreign key to `table.column`.
    pub fn references(&mut self, column: &str, table: &str) -> &mut Self {
        self.foreign = Some(ForeignKey {
            columns: vec![self.name.clone()],
            table: table.to_string(),
            references: vec![column.to_string()],
            on_delete: None,
            on_update: None,
        });
        self
    }

    pub fn cascade_on_delete(&mut self) -> &mut Self {
        if let Some(f) = &mut self.foreign {
            f.on_delete = Some("CASCADE".into());
        }
        self
    }

    pub fn null_on_delete(&mut self) -> &mut Self {
        if let Some(f) = &mut self.foreign {
            f.on_delete = Some("SET NULL".into());
        }
        self
    }

    pub fn cascade_on_update(&mut self) -> &mut Self {
        if let Some(f) = &mut self.foreign {
            f.on_update = Some("CASCADE".into());
        }
        self
    }

    fn sql(&self, d: Driver) -> String {
        use ColumnType::*;
        let ty = match (&self.kind, d) {
            (Id, Driver::Sqlite) | (Increments, Driver::Sqlite) => {
                "INTEGER PRIMARY KEY AUTOINCREMENT".to_string()
            }
            (Id, Driver::Postgres) => "BIGSERIAL PRIMARY KEY".into(),
            (Increments, Driver::Postgres) => "SERIAL PRIMARY KEY".into(),
            (Id, Driver::MySql) => "BIGINT AUTO_INCREMENT PRIMARY KEY".into(),
            (Increments, Driver::MySql) => "INT AUTO_INCREMENT PRIMARY KEY".into(),
            (BigInteger, Driver::Sqlite)
            | (Integer, Driver::Sqlite)
            | (SmallInteger, Driver::Sqlite) => "INTEGER".into(),
            (BigInteger, _) => "BIGINT".into(),
            (Integer, _) => "INTEGER".into(),
            (SmallInteger, _) => "SMALLINT".into(),
            // SQLite's BOOLEAN and MySQL's TINYINT are not supported by the portable `Any` driver.
            (Boolean, Driver::Sqlite) => "INTEGER".into(),
            (Boolean, Driver::MySql) => "SMALLINT".into(),
            (Boolean, Driver::Postgres) => "BOOLEAN".into(),
            (String(n), _) => format!("VARCHAR({n})"),
            (Char(n), _) => format!("CHAR({n})"),
            (Text, _) => "TEXT".into(),
            (LongText, Driver::MySql) => "LONGTEXT".into(),
            (LongText, _) => "TEXT".into(),
            (Float, Driver::Sqlite) => "REAL".into(),
            (Float, _) => "REAL".into(),
            (Double, Driver::Postgres) => "DOUBLE PRECISION".into(),
            (Double, _) => "DOUBLE".into(),
            // Decimals are stored as doubles: the portable `Any` driver cannot decode NUMERIC.
            (Decimal(..), Driver::Postgres) => "DOUBLE PRECISION".into(),
            (Decimal(..), Driver::Sqlite) => "REAL".into(),
            (Decimal(..), Driver::MySql) => "DOUBLE".into(),
            // Dates are stored as text (`YYYY-MM-DD HH:MM:SS`) so every driver decodes them.
            (Date, Driver::MySql)
            | (DateTime, Driver::MySql)
            | (Timestamp, Driver::MySql)
            | (Time, Driver::MySql) => "VARCHAR(32)".into(),
            (Date | DateTime | Timestamp | Time, _) => "TEXT".into(),
            (Json, Driver::MySql) => "LONGTEXT".into(),
            (Json, _) => "TEXT".into(),
            (Binary, Driver::Postgres) => "BYTEA".into(),
            (Binary, _) => "BLOB".into(),
            (Uuid, _) => "VARCHAR(36)".into(),
        };
        let mut sql = format!("{} {ty}", d.quote(&self.name));
        if matches!(self.kind, Id | Increments) {
            return sql;
        }
        if self.primary {
            sql.push_str(" PRIMARY KEY");
        }
        sql.push_str(if self.nullable { " NULL" } else { " NOT NULL" });
        if let Some(def) = &self.default {
            sql.push_str(&format!(" DEFAULT {def}"));
        } else if let Some(v) = &self.default_value {
            sql.push_str(&format!(" DEFAULT {}", literal(v, d)));
        }
        sql
    }
}

fn literal(v: &Value, d: Driver) -> String {
    match v {
        Value::Null => "NULL".into(),
        Value::Bool(b) => match d {
            Driver::Postgres => if *b { "TRUE" } else { "FALSE" }.into(),
            _ => if *b { "1" } else { "0" }.into(),
        },
        Value::Int(i) => i.to_string(),
        // `validate` rejects non-finite floats; Display is the shortest round-trip form.
        Value::Float(f) => f.to_string(),
        Value::Text(s) => match d {
            // MySQL treats backslash as an escape character inside string literals.
            Driver::MySql => format!("'{}'", s.replace('\\', "\\\\").replace('\'', "''")),
            _ => format!("'{}'", s.replace('\'', "''")),
        },
        Value::Bytes(_) => "NULL".into(),
    }
}

/// Identifiers in migrations follow the same rule as model columns:
/// ASCII letters, digits and `_`, not starting with a digit, at most 64 chars.
pub fn check_ident(kind: &str, name: &str) -> Result<()> {
    let ok = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if ok {
        Ok(())
    } else {
        Err(Error::msg(format!("invalid {kind} name `{name}`")))
    }
}

#[derive(Debug, Clone)]
enum Command {
    Unique(Vec<String>),
    Index(Vec<String>),
    Primary(Vec<String>),
    Foreign(ForeignKey),
    DropColumn(String),
    RenameColumn(String, String),
    DropIndex(String),
}

/// Collects columns and commands for one table.
#[derive(Debug, Clone)]
pub struct Blueprint {
    table: String,
    columns: Vec<ColumnDef>,
    commands: Vec<Command>,
}

macro_rules! column_fns {
    ($($fn:ident => $kind:expr),* $(,)?) => {$(
        pub fn $fn(&mut self, name: &str) -> &mut ColumnDef { self.add(name, $kind) }
    )*};
}

impl Blueprint {
    pub fn new(table: &str) -> Self {
        Self {
            table: table.to_string(),
            columns: vec![],
            commands: vec![],
        }
    }

    fn add(&mut self, name: &str, kind: ColumnType) -> &mut ColumnDef {
        self.columns.push(ColumnDef::new(name, kind));
        let last = self.columns.len() - 1;
        &mut self.columns[last]
    }

    /// Auto-incrementing big integer primary key named `id`.
    pub fn id(&mut self) -> &mut ColumnDef {
        self.add("id", ColumnType::Id)
    }

    column_fns! {
        increments => ColumnType::Increments,
        big_integer => ColumnType::BigInteger,
        integer => ColumnType::Integer,
        small_integer => ColumnType::SmallInteger,
        boolean => ColumnType::Boolean,
        text => ColumnType::Text,
        long_text => ColumnType::LongText,
        float => ColumnType::Float,
        double => ColumnType::Double,
        date => ColumnType::Date,
        date_time => ColumnType::DateTime,
        timestamp => ColumnType::Timestamp,
        time => ColumnType::Time,
        json => ColumnType::Json,
        binary => ColumnType::Binary,
        uuid => ColumnType::Uuid,
    }

    /// `VARCHAR(255)`.
    pub fn string(&mut self, name: &str) -> &mut ColumnDef {
        self.add(name, ColumnType::String(255))
    }

    pub fn string_len(&mut self, name: &str, len: u32) -> &mut ColumnDef {
        self.add(name, ColumnType::String(len))
    }

    pub fn char(&mut self, name: &str, len: u32) -> &mut ColumnDef {
        self.add(name, ColumnType::Char(len))
    }

    pub fn decimal(&mut self, name: &str, precision: u8, scale: u8) -> &mut ColumnDef {
        self.add(name, ColumnType::Decimal(precision, scale))
    }

    /// Big integer intended as a foreign key; chain `.constrained("users")`.
    pub fn foreign_id(&mut self, name: &str) -> &mut ColumnDef {
        self.add(name, ColumnType::BigInteger)
    }

    /// Nullable `created_at` and `updated_at`.
    pub fn timestamps(&mut self) {
        self.timestamp("created_at").nullable();
        self.timestamp("updated_at").nullable();
    }

    /// Nullable `deleted_at` for soft deletes.
    pub fn soft_deletes(&mut self) {
        self.timestamp("deleted_at").nullable();
    }

    /// Nullable `remember_token` (used by auth).
    pub fn remember_token(&mut self) {
        self.string_len("remember_token", 100).nullable();
    }

    pub fn unique(&mut self, columns: &[&str]) {
        self.commands.push(Command::Unique(
            columns.iter().map(|s| s.to_string()).collect(),
        ));
    }

    pub fn index(&mut self, columns: &[&str]) {
        self.commands.push(Command::Index(
            columns.iter().map(|s| s.to_string()).collect(),
        ));
    }

    /// Composite primary key.
    pub fn primary(&mut self, columns: &[&str]) {
        self.commands.push(Command::Primary(
            columns.iter().map(|s| s.to_string()).collect(),
        ));
    }

    /// Table-level foreign key.
    pub fn foreign(
        &mut self,
        column: &str,
        table: &str,
        references: &str,
        on_delete: Option<&str>,
    ) {
        self.commands.push(Command::Foreign(ForeignKey {
            columns: vec![column.to_string()],
            table: table.to_string(),
            references: vec![references.to_string()],
            on_delete: on_delete.map(str::to_string),
            on_update: None,
        }));
    }

    pub fn drop_column(&mut self, name: &str) {
        self.commands.push(Command::DropColumn(name.to_string()));
    }

    pub fn rename_column(&mut self, from: &str, to: &str) {
        self.commands
            .push(Command::RenameColumn(from.to_string(), to.to_string()));
    }

    pub fn drop_index(&mut self, name: &str) {
        self.commands.push(Command::DropIndex(name.to_string()));
    }

    fn index_name(&self, columns: &[String], suffix: &str) -> String {
        format!("{}_{}_{suffix}", self.table, columns.join("_"))
    }

    fn foreign_sql(&self, f: &ForeignKey, d: Driver) -> String {
        let cols: Vec<_> = f.columns.iter().map(|c| d.quote(c)).collect();
        let refs: Vec<_> = f.references.iter().map(|c| d.quote(c)).collect();
        let mut sql = format!(
            "FOREIGN KEY ({}) REFERENCES {} ({})",
            cols.join(", "),
            d.quote(&f.table),
            refs.join(", ")
        );
        if let Some(a) = &f.on_delete {
            sql.push_str(&format!(" ON DELETE {a}"));
        }
        if let Some(a) = &f.on_update {
            sql.push_str(&format!(" ON UPDATE {a}"));
        }
        sql
    }

    fn index_statements(&self, d: Driver) -> Vec<String> {
        let mut out = vec![];
        let mut idx = |cols: Vec<String>, unique: bool| {
            let name = self.index_name(&cols, if unique { "unique" } else { "index" });
            let quoted: Vec<_> = cols.iter().map(|c| d.quote(c)).collect();
            out.push(format!(
                "CREATE {}INDEX {} ON {} ({})",
                if unique { "UNIQUE " } else { "" },
                d.quote(&name),
                d.quote(&self.table),
                quoted.join(", ")
            ));
        };
        for c in &self.columns {
            if c.unique {
                idx(vec![c.name.clone()], true);
            }
            if c.index {
                idx(vec![c.name.clone()], false);
            }
        }
        for cmd in &self.commands {
            match cmd {
                Command::Unique(cols) => idx(cols.clone(), true),
                Command::Index(cols) => idx(cols.clone(), false),
                _ => {}
            }
        }
        out
    }

    fn foreign_keys(&self) -> Vec<ForeignKey> {
        let mut fks: Vec<ForeignKey> = self
            .columns
            .iter()
            .filter_map(|c| c.foreign.clone())
            .collect();
        for cmd in &self.commands {
            if let Command::Foreign(f) = cmd {
                fks.push(f.clone());
            }
        }
        fks
    }

    /// Checks identifiers and default values before any SQL is generated.
    pub fn validate(&self) -> Result<()> {
        check_ident("table", &self.table)?;
        for c in &self.columns {
            check_ident("column", &c.name)?;
            if let Some(Value::Float(f)) = &c.default_value {
                if !f.is_finite() {
                    return Err(Error::msg(format!(
                        "column `{}.{}`: default {f} is not a finite number",
                        self.table, c.name
                    )));
                }
            }
            if matches!(c.default_value, Some(Value::Bytes(_))) {
                return Err(Error::msg(format!(
                    "column `{}.{}`: binary defaults are not supported",
                    self.table, c.name
                )));
            }
        }
        for f in self.foreign_keys() {
            check_ident("table", &f.table)?;
            for c in f.columns.iter().chain(&f.references) {
                check_ident("column", c)?;
            }
        }
        for cmd in &self.commands {
            match cmd {
                Command::Unique(cols) | Command::Index(cols) | Command::Primary(cols) => {
                    for c in cols {
                        check_ident("column", c)?;
                    }
                }
                Command::DropColumn(c) => check_ident("column", c)?,
                Command::RenameColumn(a, b) => {
                    check_ident("column", a)?;
                    check_ident("column", b)?;
                }
                Command::DropIndex(i) => check_ident("index", i)?,
                Command::Foreign(_) => {}
            }
        }
        Ok(())
    }

    /// SQL statements for `CREATE TABLE`.
    pub fn create_sql(&self, d: Driver) -> Result<Vec<String>> {
        self.validate()?;
        let mut defs: Vec<String> = self.columns.iter().map(|c| c.sql(d)).collect();
        for cmd in &self.commands {
            if let Command::Primary(cols) = cmd {
                let quoted: Vec<_> = cols.iter().map(|c| d.quote(c)).collect();
                defs.push(format!("PRIMARY KEY ({})", quoted.join(", ")));
            }
        }
        for f in self.foreign_keys() {
            defs.push(self.foreign_sql(&f, d));
        }
        let mut out = vec![format!(
            "CREATE TABLE {} ({})",
            d.quote(&self.table),
            defs.join(", ")
        )];
        out.extend(self.index_statements(d));
        Ok(out)
    }

    /// SQL statements for `ALTER TABLE`.
    pub fn alter_sql(&self, d: Driver) -> Result<Vec<String>> {
        self.validate()?;
        let t = d.quote(&self.table);
        let mut out: Vec<String> = self
            .columns
            .iter()
            .map(|c| format!("ALTER TABLE {t} ADD COLUMN {}", c.sql(d)))
            .collect();
        for cmd in &self.commands {
            match cmd {
                Command::DropColumn(c) => {
                    out.push(format!("ALTER TABLE {t} DROP COLUMN {}", d.quote(c)))
                }
                Command::RenameColumn(a, b) => out.push(format!(
                    "ALTER TABLE {t} RENAME COLUMN {} TO {}",
                    d.quote(a),
                    d.quote(b)
                )),
                Command::DropIndex(name) => match d {
                    Driver::MySql => out.push(format!("DROP INDEX {} ON {t}", d.quote(name))),
                    _ => out.push(format!("DROP INDEX {}", d.quote(name))),
                },
                _ => {}
            }
        }
        if d != Driver::Sqlite {
            for (i, f) in self.foreign_keys().iter().enumerate() {
                let name = format!("{}_{}_{i}_foreign", self.table, f.columns.join("_"));
                out.push(format!(
                    "ALTER TABLE {t} ADD CONSTRAINT {} {}",
                    d.quote(&name),
                    self.foreign_sql(f, d)
                ));
            }
        } else if !self.foreign_keys().is_empty() {
            tracing::warn!(
                "SQLite cannot add foreign keys to an existing table; skipped for `{}`",
                self.table
            );
        }
        out.extend(self.index_statements(d));
        Ok(out)
    }
}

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
