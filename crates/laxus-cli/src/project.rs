//! Locating a project and writing generated files.

#[allow(unused_imports)]
use super::*;

/// A Laxus application on disk.
pub(super) struct Project {
    pub(super) root: PathBuf,
    pub(super) crate_name: String,
    pub(super) force: bool,
}

impl Project {
    pub(super) fn find(force: bool) -> Res<Self> {
        let mut dir = std::env::current_dir().map_err(|e| e.to_string())?;
        loop {
            let manifest = dir.join("Cargo.toml");
            if let Ok(text) = std::fs::read_to_string(&manifest) {
                if text.contains("laxus")
                    && text.contains("[package]")
                    && dir.join("src/lib.rs").exists()
                {
                    let name = package_name(&text)
                        .ok_or("could not read the package name from Cargo.toml")?;
                    return Ok(Project {
                        root: dir,
                        crate_name: name.replace('-', "_"),
                        force,
                    });
                }
            }
            if !dir.pop() {
                return Err(
                    "not inside a Laxus project (no Cargo.toml depending on laxus found)".into(),
                );
            }
        }
    }

    pub(super) fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    /// Renders a stub, preferring the project's `stubs/<name>.stub`.
    pub(super) fn stub(&self, name: &str, vars: &[(&str, &str)]) -> String {
        let custom = self.path(&format!("stubs/{name}.stub"));
        let text =
            std::fs::read_to_string(custom).unwrap_or_else(|_| stubs::builtin(name).to_string());
        let mut vars = vars.to_vec();
        vars.push(("app_crate", &self.crate_name));
        render(&text, &vars)
    }

    pub(super) fn create(&self, rel: &str, contents: &str) -> Res {
        let path = self.path(rel);
        if path.exists() && !self.force {
            return Err(format!("{rel} already exists (use --force to overwrite)"));
        }
        write(&path, contents)?;
        println!("  created  {rel}");
        Ok(())
    }

    /// Appends `line` to a `mod.rs` unless already present.
    pub(super) fn register(&self, rel: &str, line: &str) -> Res {
        let path = self.path(rel);
        let mut text = std::fs::read_to_string(&path).unwrap_or_default();
        if text.lines().any(|l| l.trim() == line.trim()) {
            return Ok(());
        }
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(line);
        text.push('\n');
        write(&path, &text)?;
        println!("  updated  {rel}");
        Ok(())
    }
}

pub(super) fn package_name(manifest: &str) -> Option<String> {
    let mut in_package = false;
    for line in manifest.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_package = l == "[package]";
        } else if in_package && l.starts_with("name") {
            return l
                .split('=')
                .nth(1)
                .map(|v| v.trim().trim_matches('"').to_string());
        }
    }
    None
}

pub(super) fn render(text: &str, vars: &[(&str, &str)]) -> String {
    let mut out = text.to_string();
    for (k, v) in vars {
        out = out.replace(&format!("{{{{{k}}}}}"), v);
    }
    out
}

pub(super) fn write(path: &Path, contents: &str) -> Res {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(path, contents).map_err(|e| format!("{}: {e}", path.display()))
}

/// First `pub struct Name` in a file.
pub(super) fn struct_name(source: &str) -> Option<String> {
    let rest = source.split("pub struct ").nth(1)?;
    Some(
        rest.chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect(),
    )
}

/// `(module, struct)` for every `.rs` file in `dir` except `mod.rs`, sorted.
pub(super) fn modules_in(dir: &Path) -> Vec<(String, String)> {
    let mut out = vec![];
    if let Ok(entries) = std::fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            let stem = p
                .file_stem()
                .map(|s| s.to_string_lossy().to_string())
                .unwrap_or_default();
            if p.extension().and_then(|x| x.to_str()) != Some("rs") || stem == "mod" {
                continue;
            }
            if let Some(s) = std::fs::read_to_string(&p)
                .ok()
                .as_deref()
                .and_then(struct_name)
            {
                out.push((stem, s));
            }
        }
    }
    out.sort();
    out
}

pub(super) fn regenerate_migrations(p: &Project) -> Res {
    let mods = modules_in(&p.path("src/database/migrations"));
    let mut s = String::from(
        "//! Maintained by `laxus make:migration`: every migration in this folder is listed below.\n\nuse laxus::db::Migration;\n\n",
    );
    for (m, _) in &mods {
        s.push_str(&format!("mod {m};\n"));
    }
    s.push_str("\npub fn all() -> Vec<Box<dyn Migration>> {\n    vec![\n");
    for (m, st) in &mods {
        s.push_str(&format!("        Box::new({m}::{st}),\n"));
    }
    s.push_str("    ]\n}\n");
    write(&p.path("src/database/migrations/mod.rs"), &s)?;
    println!("  updated  src/database/migrations/mod.rs");
    Ok(())
}

pub(super) fn regenerate_seeders(p: &Project) -> Res {
    let mut mods = modules_in(&p.path("src/database/seeders"));
    mods.sort_by_key(|(m, _)| (m != "database_seeder", m.clone()));
    let mut s = String::from(
        "//! Maintained by `laxus make:seeder`: every seeder in this folder is listed below.\n\nuse laxus::db::Seeder;\n\n",
    );
    for (m, _) in &mods {
        s.push_str(&format!("pub mod {m};\n"));
    }
    s.push_str("\npub fn all() -> Vec<Box<dyn Seeder>> {\n    vec![\n");
    for (m, st) in &mods {
        s.push_str(&format!("        Box::new({m}::{st}),\n"));
    }
    s.push_str("    ]\n}\n");
    write(&p.path("src/database/seeders/mod.rs"), &s)?;
    println!("  updated  src/database/seeders/mod.rs");
    Ok(())
}

pub(super) fn regenerate_commands(p: &Project) -> Res {
    let mods = modules_in(&p.path("src/console/commands"));
    let mut s = String::from(
        "//! Maintained by `laxus make:command`: every command in this folder is listed below.\n\n#[allow(unused_imports)]\nuse laxus::prelude::*;\n\n",
    );
    for (m, _) in &mods {
        s.push_str(&format!("pub mod {m};\n"));
    }
    s.push_str("\npub fn all() -> Vec<Arc<dyn laxus::console::Command>> {\n    vec![\n");
    for (m, st) in &mods {
        s.push_str(&format!("        Arc::new({m}::{st}),\n"));
    }
    s.push_str("    ]\n}\n");
    write(&p.path("src/console/commands/mod.rs"), &s)?;
    println!("  updated  src/console/commands/mod.rs");
    Ok(())
}
