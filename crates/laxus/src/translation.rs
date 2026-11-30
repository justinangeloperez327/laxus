//! Translation strings from `lang/<locale>/*.toml` (`validation.toml` → `validation.*`).

use std::collections::HashMap;
use std::path::Path;

/// Looks up translated lines with `:placeholder` replacement.
#[derive(Debug, Default)]
pub struct Translator {
    locale: String,
    lines: HashMap<String, String>,
}

fn flatten(prefix: &str, v: &toml::Value, out: &mut HashMap<String, String>) {
    match v {
        toml::Value::Table(t) => {
            for (k, v) in t {
                flatten(&format!("{prefix}.{k}"), v, out);
            }
        }
        toml::Value::String(s) => {
            out.insert(prefix.to_string(), s.clone());
        }
        other => {
            out.insert(prefix.to_string(), other.to_string());
        }
    }
}

impl Translator {
    pub fn load(lang_dir: &Path, locale: &str, fallback: &str) -> Self {
        let mut lines = HashMap::new();
        for loc in [fallback, locale] {
            let dir = lang_dir.join(loc);
            let Ok(entries) = std::fs::read_dir(&dir) else {
                continue;
            };
            for e in entries.flatten() {
                let p = e.path();
                if p.extension().and_then(|x| x.to_str()) != Some("toml") {
                    continue;
                }
                let Some(group) = p.file_stem().map(|g| g.to_string_lossy().to_string()) else {
                    continue;
                };
                if let Ok(table) = std::fs::read_to_string(&p)
                    .unwrap_or_default()
                    .parse::<toml::Table>()
                {
                    flatten(&group, &toml::Value::Table(table), &mut lines);
                }
            }
        }
        Self {
            locale: locale.to_string(),
            lines,
        }
    }

    pub fn locale(&self) -> &str {
        &self.locale
    }

    pub fn has(&self, key: &str) -> bool {
        self.lines.contains_key(key)
    }

    /// Translated line (or the key itself) with `:name` placeholders replaced.
    pub fn get(&self, key: &str, replace: &[(&str, &str)]) -> String {
        let line = self
            .lines
            .get(key)
            .cloned()
            .unwrap_or_else(|| key.to_string());
        replace_placeholders(&line, replace)
    }

    pub fn get_opt(&self, key: &str, replace: &[(&str, &str)]) -> Option<String> {
        self.lines
            .get(key)
            .map(|l| replace_placeholders(l, replace))
    }
}

/// Replaces `:name` tokens, longest names first.
pub fn replace_placeholders(line: &str, replace: &[(&str, &str)]) -> String {
    let mut pairs: Vec<_> = replace.to_vec();
    pairs.sort_by_key(|(k, _)| std::cmp::Reverse(k.len()));
    let mut out = line.to_string();
    for (k, v) in pairs {
        out = out.replace(&format!(":{k}"), v);
    }
    out
}
