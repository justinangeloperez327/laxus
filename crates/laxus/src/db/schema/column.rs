//! Column types and column definitions.

#[allow(unused_imports)]
use super::*;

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
pub(super) struct ForeignKey {
    pub(super) columns: Vec<String>,
    pub(super) table: String,
    pub(super) references: Vec<String>,
    pub(super) on_delete: Option<String>,
    pub(super) on_update: Option<String>,
}

/// A column definition. Modifier methods chain: `t.string("email").unique().nullable();`
#[derive(Debug, Clone)]
pub struct ColumnDef {
    pub(super) name: String,
    pub(super) kind: ColumnType,
    pub(super) nullable: bool,
    pub(super) default: Option<String>,
    pub(super) default_value: Option<Value>,
    pub(super) unique: bool,
    pub(super) index: bool,
    pub(super) primary: bool,
    pub(super) foreign: Option<ForeignKey>,
}

impl ColumnDef {
    pub(super) fn new(name: &str, kind: ColumnType) -> Self {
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

    pub(super) fn sql(&self, d: Driver) -> String {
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

pub(super) fn literal(v: &Value, d: Driver) -> String {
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
