//! Command-line argument parsing.

#[allow(unused_imports)]
use super::*;

/// Flags that take a value (`--model Post` or `--model=Post`).
pub(super) const VALUE_FLAGS: &[&str] = &[
    "model",
    "create",
    "table",
    "event",
    "command",
    "laxus-path",
    "laxus-git",
    "port",
    "host",
];

#[derive(Debug, Default)]
pub(super) struct Args {
    pub(super) positional: Vec<String>,
    pub(super) flags: HashMap<String, Option<String>>,
}

impl Args {
    pub(super) fn parse(raw: &[String]) -> Self {
        let mut a = Args::default();
        let mut i = 0;
        while i < raw.len() {
            let arg = &raw[i];
            if let Some(long) = arg.strip_prefix("--") {
                if let Some((k, v)) = long.split_once('=') {
                    a.flags.insert(k.to_string(), Some(v.to_string()));
                } else if VALUE_FLAGS.contains(&long)
                    && i + 1 < raw.len()
                    && !raw[i + 1].starts_with('-')
                {
                    a.flags.insert(long.to_string(), Some(raw[i + 1].clone()));
                    i += 1;
                } else {
                    a.flags.insert(long.to_string(), None);
                }
            } else if let Some(short) = arg.strip_prefix('-').filter(|s| !s.is_empty()) {
                for c in short.chars() {
                    a.flags.insert(c.to_string(), None);
                }
            } else {
                a.positional.push(arg.clone());
            }
            i += 1;
        }
        a
    }

    pub(super) fn has(&self, names: &[&str]) -> bool {
        names.iter().any(|n| self.flags.contains_key(*n))
    }

    pub(super) fn value(&self, name: &str) -> Option<String> {
        self.flags.get(name).cloned().flatten()
    }

    /// The first positional argument, which must be a plain name: generated
    /// code turns it into Rust identifiers and file names.
    pub(super) fn name(&self, what: &str) -> Res<String> {
        let name = self
            .positional
            .first()
            .cloned()
            .ok_or_else(|| format!("missing {what} name"))?;
        if name.contains('/') {
            return Err(format!(
                "`make:{what}` doesn't support subfolders (`{name}`)"
            ));
        }
        check_segment(what, &name, &name)?;
        Ok(name)
    }

    /// Like [`Args::name`], allowing subfolders: `Admin/Post` → `(["Admin"], "Post")`.
    pub(super) fn nested_name(&self, what: &str) -> Res<(Vec<String>, String)> {
        let name = self
            .positional
            .first()
            .cloned()
            .ok_or_else(|| format!("missing {what} name"))?;
        let mut parts: Vec<String> = name.split('/').map(str::to_string).collect();
        for part in &parts {
            check_segment(what, &name, part)?;
        }
        let leaf = parts.pop().unwrap_or_default();
        Ok((parts, leaf))
    }
}

/// A name part must become a Rust identifier and a file name.
fn check_segment(what: &str, name: &str, part: &str) -> Res {
    let valid = part.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
        && part
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if valid {
        Ok(())
    } else {
        Err(format!(
            "invalid {what} name `{name}`: use letters, digits, `_` and `-`, starting with a letter"
        ))
    }
}
