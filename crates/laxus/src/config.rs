//! Configuration: `.env` + `config/*.toml` with `${VAR:default}` interpolation.

use std::path::Path;
use std::sync::Arc;

use serde::de::DeserializeOwned;
use toml::{Table, Value};

use crate::error::{Error, Result};

/// Read-only configuration tree. Keys use dot notation: `database.default`.
#[derive(Clone, Debug, Default)]
pub struct Config {
    root: Arc<Table>,
}

impl Config {
    /// Loads every `*.toml` file in `dir`; `app.toml` becomes the `app` key.
    pub fn load(dir: &Path) -> Result<Self> {
        let mut root = Table::new();
        if dir.is_dir() {
            let mut entries: Vec<_> = std::fs::read_dir(dir)?
                .flatten()
                .map(|e| e.path())
                .collect();
            entries.sort();
            for path in entries {
                if path.extension().and_then(|e| e.to_str()) != Some("toml") {
                    continue;
                }
                let Some(name) = path.file_stem().map(|n| n.to_string_lossy().to_string()) else {
                    continue;
                };
                let text = std::fs::read_to_string(&path)?;
                let table: Table = text
                    .parse()
                    .map_err(|e| Error::Config(format!("{}: {e}", path.display())))?;
                root.insert(name, Value::Table(table));
            }
        }
        let mut value = Value::Table(root);
        interpolate(&mut value, &env_lookup);
        let Value::Table(root) = value else {
            unreachable!()
        };
        Ok(Self {
            root: Arc::new(root),
        })
    }

    /// Builds a config from a TOML string, reading `${VAR}` from the environment.
    pub fn from_toml(text: &str) -> Result<Self> {
        Self::from_toml_with(text, &env_lookup)
    }

    /// Like [`Config::from_toml`] with a custom variable lookup.
    pub fn from_toml_with(text: &str, lookup: &dyn Fn(&str) -> Option<String>) -> Result<Self> {
        let mut value = Value::Table(text.parse().map_err(|e| Error::Config(format!("{e}")))?);
        interpolate(&mut value, lookup);
        let Value::Table(root) = value else {
            unreachable!("parsed as a table")
        };
        Ok(Self {
            root: Arc::new(root),
        })
    }

    /// Raw value at a dotted key.
    pub fn value(&self, key: &str) -> Option<&Value> {
        let mut parts = key.split('.');
        let mut cur = self.root.get(parts.next()?)?;
        for p in parts {
            cur = cur.as_table()?.get(p)?;
        }
        Some(cur)
    }

    /// Deserializes the value at `key`.
    pub fn get<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        self.value(key).and_then(|v| v.clone().try_into().ok())
    }

    pub fn get_or<T: DeserializeOwned>(&self, key: &str, default: T) -> T {
        self.get(key).unwrap_or(default)
    }

    pub fn string(&self, key: &str, default: &str) -> String {
        match self.value(key) {
            Some(Value::String(s)) => s.clone(),
            Some(v) => v.to_string(),
            None => default.to_string(),
        }
    }

    pub fn bool(&self, key: &str, default: bool) -> bool {
        match self.value(key) {
            Some(Value::Boolean(b)) => *b,
            Some(Value::String(s)) => matches!(s.as_str(), "true" | "1" | "yes" | "on"),
            Some(Value::Integer(i)) => *i != 0,
            _ => default,
        }
    }

    pub fn int(&self, key: &str, default: i64) -> i64 {
        match self.value(key) {
            Some(Value::Integer(i)) => *i,
            Some(Value::String(s)) => s.parse().unwrap_or(default),
            _ => default,
        }
    }

    /// Returns a copy with `key` set to `value` (creating tables as needed).
    pub fn with(&self, key: &str, value: impl Into<Value>) -> Self {
        let mut root = (*self.root).clone();
        let parts: Vec<&str> = key.split('.').collect();
        let mut cur = &mut root;
        for p in &parts[..parts.len() - 1] {
            let entry = cur
                .entry(p.to_string())
                .or_insert_with(|| Value::Table(Table::new()));
            if !entry.is_table() {
                *entry = Value::Table(Table::new());
            }
            let Value::Table(table) = entry else {
                unreachable!("replaced with a table above")
            };
            cur = table;
        }
        cur.insert(parts[parts.len() - 1].to_string(), value.into());
        Self {
            root: Arc::new(root),
        }
    }

    pub fn as_table(&self) -> &Table {
        &self.root
    }
}

/// Reads an environment variable.
pub fn env(key: &str) -> Option<String> {
    std::env::var(key).ok()
}

/// Reads an environment variable with a default.
pub fn env_or(key: &str, default: &str) -> String {
    env(key).unwrap_or_else(|| default.to_string())
}

fn env_lookup(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

fn interpolate(v: &mut Value, lookup: &dyn Fn(&str) -> Option<String>) {
    match v {
        Value::String(s) => {
            if let Some(new) = interpolate_str(s, lookup) {
                *v = new;
            }
        }
        Value::Array(a) => a.iter_mut().for_each(|v| interpolate(v, lookup)),
        Value::Table(t) => t.iter_mut().for_each(|(_, v)| interpolate(v, lookup)),
        _ => {}
    }
}

/// Expands `${VAR}` / `${VAR:default}`. If the whole string is one placeholder the
/// result is typed (bool / integer / float) when it parses as one.
fn interpolate_str(s: &str, lookup: &dyn Fn(&str) -> Option<String>) -> Option<Value> {
    if !s.contains("${") {
        return None;
    }
    let whole = s.starts_with("${") && s.ends_with('}') && s.matches("${").count() == 1;
    let mut out = String::new();
    let mut rest = s;
    while let Some(start) = rest.find("${") {
        out.push_str(&rest[..start]);
        let after = &rest[start + 2..];
        let Some(end) = after.find('}') else {
            out.push_str(&rest[start..]);
            rest = "";
            break;
        };
        let expr = &after[..end];
        let (name, default) = match expr.split_once(':') {
            Some((n, d)) => (n, Some(d)),
            None => (expr, None),
        };
        let val = lookup(name)
            .or(default.map(str::to_string))
            .unwrap_or_default();
        out.push_str(&val);
        rest = &after[end + 1..];
    }
    out.push_str(rest);
    if whole {
        if let Ok(b) = out.parse::<bool>() {
            return Some(Value::Boolean(b));
        }
        if let Ok(i) = out.parse::<i64>() {
            return Some(Value::Integer(i));
        }
        if out.contains('.') {
            if let Ok(f) = out.parse::<f64>() {
                return Some(Value::Float(f));
            }
        }
    }
    Some(Value::String(out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dotted_access_and_interpolation() {
        let env = |name: &str| (name == "LAXUS_TEST_PORT").then(|| "8080".to_string());
        let c = Config::from_toml_with(
            r#"
            [app]
            name = "${LAXUS_TEST_MISSING:Laxus}"
            port = "${LAXUS_TEST_PORT}"
            debug = "${LAXUS_TEST_DEBUG:true}"
            url = "http://localhost:${LAXUS_TEST_PORT}"
            "#,
            &env,
        )
        .unwrap();
        assert_eq!(c.string("app.name", ""), "Laxus");
        assert_eq!(c.int("app.port", 0), 8080);
        assert!(c.bool("app.debug", false));
        assert_eq!(c.string("app.url", ""), "http://localhost:8080");
        assert_eq!(c.get::<i64>("app.port"), Some(8080));
        let c2 = c.with("database.default", "sqlite");
        assert_eq!(c2.string("database.default", ""), "sqlite");
        assert_eq!(c2.string("app.name", ""), "Laxus");
    }
}
