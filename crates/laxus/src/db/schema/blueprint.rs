//! `Blueprint`: the columns and commands for one table.

#[allow(unused_imports)]
use super::*;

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
pub(super) enum Command {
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
