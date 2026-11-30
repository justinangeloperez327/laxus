//! SQL dialect differences between drivers.

use crate::error::{Error, Result};

/// Supported database drivers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Driver {
    Sqlite,
    Postgres,
    MySql,
}

impl Driver {
    pub fn from_url(url: &str) -> Result<Self> {
        let scheme = url.split(':').next().unwrap_or_default();
        match scheme {
            "sqlite" => Ok(Driver::Sqlite),
            "postgres" | "postgresql" => Ok(Driver::Postgres),
            "mysql" | "mariadb" => Ok(Driver::MySql),
            other => Err(Error::Config(format!(
                "unsupported database scheme `{other}`"
            ))),
        }
    }

    /// Quotes an identifier; `table.column` is quoted per part and `*` kept.
    pub fn quote(&self, ident: &str) -> String {
        // `column AS alias` → both parts quoted.
        let lower = ident.to_ascii_lowercase();
        if let Some(pos) = lower.find(" as ") {
            let (expr, alias) = (ident[..pos].trim(), ident[pos + 4..].trim());
            return format!("{} AS {}", self.quote(expr), self.quote_part(alias));
        }
        ident
            .split('.')
            .map(|p| {
                if p == "*" {
                    p.to_string()
                } else {
                    self.quote_part(p)
                }
            })
            .collect::<Vec<_>>()
            .join(".")
    }

    /// Quotes one identifier, escaping embedded quote characters, so any
    /// input stays an identifier. Use the `*_raw` builder methods for SQL.
    fn quote_part(&self, part: &str) -> String {
        let q = if *self == Driver::MySql { '`' } else { '"' };
        let escaped = part.replace(q, &format!("{q}{q}"));
        format!("{q}{escaped}{q}")
    }

    /// Rewrites `?` placeholders as `$1, $2…` for Postgres (outside string literals).
    pub fn placeholders(&self, sql: &str) -> String {
        if *self != Driver::Postgres || !sql.contains('?') {
            return sql.to_string();
        }
        let mut out = String::with_capacity(sql.len() + 8);
        let mut n = 0;
        let mut in_str = false;
        for c in sql.chars() {
            match c {
                '\'' => {
                    in_str = !in_str;
                    out.push(c);
                }
                '?' if !in_str => {
                    n += 1;
                    out.push('$');
                    out.push_str(&n.to_string());
                }
                _ => out.push(c),
            }
        }
        out
    }

    pub fn supports_returning(&self) -> bool {
        matches!(self, Driver::Postgres | Driver::Sqlite)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting_and_placeholders() {
        assert_eq!(Driver::Sqlite.quote("users.id"), "\"users\".\"id\"");
        assert_eq!(Driver::MySql.quote("users.*"), "`users`.*");
        // anything else stays an identifier, never SQL
        assert_eq!(Driver::Postgres.quote("count(*)"), "\"count(*)\"");
        assert_eq!(
            Driver::Sqlite.quote("name = 'x' OR 1"),
            "\"name = 'x' OR 1\""
        );
        assert_eq!(Driver::Sqlite.quote("a\"b"), "\"a\"\"b\"");
        assert_eq!(Driver::MySql.quote("a`b"), "`a``b`");
        assert_eq!(
            Driver::Sqlite.quote("users.name as n"),
            "\"users\".\"name\" AS \"n\""
        );
        assert_eq!(
            Driver::Postgres.placeholders("a = ? AND b = '?' AND c = ?"),
            "a = $1 AND b = '?' AND c = $2"
        );
    }
}
