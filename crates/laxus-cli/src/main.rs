//! `laxus`: create projects, generate code and run application commands.

mod auth_stubs;
mod names;
mod stubs;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use names::{plural, snake, strip_suffix, studly, title};

type Res<T = ()> = Result<T, String>;

const DEFAULT_GIT: &str = "https://github.com/justinangeloperez327/laxus";

/// Skeleton files for `laxus new` (path relative to the project root, contents).
const SKELETON: &[(&str, &str)] = &[
    (
        "Cargo.toml.stub",
        include_str!("../templates/skeleton/Cargo.toml.stub"),
    ),
    (
        "README.md.stub",
        include_str!("../templates/skeleton/README.md.stub"),
    ),
    (
        "config/app.toml",
        include_str!("../templates/skeleton/config/app.toml"),
    ),
    (
        "config/auth.toml",
        include_str!("../templates/skeleton/config/auth.toml"),
    ),
    (
        "config/cache.toml",
        include_str!("../templates/skeleton/config/cache.toml"),
    ),
    (
        "config/cors.toml",
        include_str!("../templates/skeleton/config/cors.toml"),
    ),
    (
        "config/database.toml",
        include_str!("../templates/skeleton/config/database.toml"),
    ),
    (
        "config/filesystems.toml",
        include_str!("../templates/skeleton/config/filesystems.toml"),
    ),
    (
        "config/logging.toml",
        include_str!("../templates/skeleton/config/logging.toml"),
    ),
    (
        "config/mail.toml",
        include_str!("../templates/skeleton/config/mail.toml"),
    ),
    (
        "config/redis.toml",
        include_str!("../templates/skeleton/config/redis.toml"),
    ),
    (
        "config/queue.toml",
        include_str!("../templates/skeleton/config/queue.toml"),
    ),
    (
        "config/session.toml",
        include_str!("../templates/skeleton/config/session.toml"),
    ),
    ("env.stub", include_str!("../templates/skeleton/env.stub")),
    (
        "gitignore.stub",
        include_str!("../templates/skeleton/gitignore.stub"),
    ),
    (
        "public/css/app.css",
        include_str!("../templates/skeleton/public/css/app.css"),
    ),
    (
        "resources/views/errors/404.html",
        include_str!("../templates/skeleton/resources/views/errors/404.html"),
    ),
    (
        "resources/views/layouts/app.html",
        include_str!("../templates/skeleton/resources/views/layouts/app.html"),
    ),
    (
        "resources/views/welcome.html",
        include_str!("../templates/skeleton/resources/views/welcome.html"),
    ),
    (
        "src/console/commands/mod.rs",
        include_str!("../templates/skeleton/src/console/commands/mod.rs"),
    ),
    (
        "src/console/mod.rs",
        include_str!("../templates/skeleton/src/console/mod.rs"),
    ),
    (
        "src/database/factories/mod.rs",
        include_str!("../templates/skeleton/src/database/factories/mod.rs"),
    ),
    (
        "src/database/factories/user_factory.rs",
        include_str!("../templates/skeleton/src/database/factories/user_factory.rs"),
    ),
    (
        "src/database/migrations/m0001_01_01_000000_create_users_table.rs",
        include_str!(
            "../templates/skeleton/src/database/migrations/m0001_01_01_000000_create_users_table.rs"
        ),
    ),
    (
        "src/database/migrations/mod.rs",
        include_str!("../templates/skeleton/src/database/migrations/mod.rs"),
    ),
    (
        "src/database/mod.rs",
        include_str!("../templates/skeleton/src/database/mod.rs"),
    ),
    (
        "src/database/seeders/database_seeder.rs",
        include_str!("../templates/skeleton/src/database/seeders/database_seeder.rs"),
    ),
    (
        "src/database/seeders/mod.rs",
        include_str!("../templates/skeleton/src/database/seeders/mod.rs"),
    ),
    (
        "src/events/mod.rs",
        include_str!("../templates/skeleton/src/events/mod.rs"),
    ),
    (
        "src/http/controllers/home_controller.rs",
        include_str!("../templates/skeleton/src/http/controllers/home_controller.rs"),
    ),
    (
        "src/http/controllers/mod.rs",
        include_str!("../templates/skeleton/src/http/controllers/mod.rs"),
    ),
    (
        "src/http/middleware/mod.rs",
        include_str!("../templates/skeleton/src/http/middleware/mod.rs"),
    ),
    (
        "src/http/mod.rs",
        include_str!("../templates/skeleton/src/http/mod.rs"),
    ),
    (
        "src/http/requests/mod.rs",
        include_str!("../templates/skeleton/src/http/requests/mod.rs"),
    ),
    (
        "src/jobs/mod.rs",
        include_str!("../templates/skeleton/src/jobs/mod.rs"),
    ),
    (
        "src/lib.rs",
        include_str!("../templates/skeleton/src/lib.rs"),
    ),
    (
        "src/listeners/mod.rs",
        include_str!("../templates/skeleton/src/listeners/mod.rs"),
    ),
    (
        "src/mail/mod.rs",
        include_str!("../templates/skeleton/src/mail/mod.rs"),
    ),
    (
        "src/main.rs",
        include_str!("../templates/skeleton/src/main.rs"),
    ),
    (
        "src/models/mod.rs",
        include_str!("../templates/skeleton/src/models/mod.rs"),
    ),
    (
        "src/models/user.rs",
        include_str!("../templates/skeleton/src/models/user.rs"),
    ),
    (
        "src/policies/mod.rs",
        include_str!("../templates/skeleton/src/policies/mod.rs"),
    ),
    (
        "src/providers/app_service_provider.rs",
        include_str!("../templates/skeleton/src/providers/app_service_provider.rs"),
    ),
    (
        "src/providers/mod.rs",
        include_str!("../templates/skeleton/src/providers/mod.rs"),
    ),
    (
        "src/routes/api.rs",
        include_str!("../templates/skeleton/src/routes/api.rs"),
    ),
    (
        "src/routes/console.rs",
        include_str!("../templates/skeleton/src/routes/console.rs"),
    ),
    (
        "src/routes/mod.rs",
        include_str!("../templates/skeleton/src/routes/mod.rs"),
    ),
    (
        "src/routes/web.rs",
        include_str!("../templates/skeleton/src/routes/web.rs"),
    ),
    (
        "tests/app_test.rs",
        include_str!("../templates/skeleton/tests/app_test.rs"),
    ),
];

/// Flags that take a value (`--model Post` or `--model=Post`).
const VALUE_FLAGS: &[&str] = &[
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
struct Args {
    positional: Vec<String>,
    flags: HashMap<String, Option<String>>,
}

impl Args {
    fn parse(raw: &[String]) -> Self {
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

    fn has(&self, names: &[&str]) -> bool {
        names.iter().any(|n| self.flags.contains_key(*n))
    }

    fn value(&self, name: &str) -> Option<String> {
        self.flags.get(name).cloned().flatten()
    }

    fn name(&self, what: &str) -> Res<String> {
        self.positional
            .first()
            .cloned()
            .ok_or_else(|| format!("missing {what} name"))
    }
}

/// A Laxus application on disk.
struct Project {
    root: PathBuf,
    crate_name: String,
    force: bool,
}

impl Project {
    fn find(force: bool) -> Res<Self> {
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

    fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    /// Renders a stub, preferring the project's `stubs/<name>.stub`.
    fn stub(&self, name: &str, vars: &[(&str, &str)]) -> String {
        let custom = self.path(&format!("stubs/{name}.stub"));
        let text =
            std::fs::read_to_string(custom).unwrap_or_else(|_| stubs::builtin(name).to_string());
        let mut vars = vars.to_vec();
        vars.push(("app_crate", &self.crate_name));
        render(&text, &vars)
    }

    fn create(&self, rel: &str, contents: &str) -> Res {
        let path = self.path(rel);
        if path.exists() && !self.force {
            return Err(format!("{rel} already exists (use --force to overwrite)"));
        }
        write(&path, contents)?;
        println!("  created  {rel}");
        Ok(())
    }

    /// Appends `line` to a `mod.rs` unless already present.
    fn register(&self, rel: &str, line: &str) -> Res {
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

fn package_name(manifest: &str) -> Option<String> {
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

fn render(text: &str, vars: &[(&str, &str)]) -> String {
    let mut out = text.to_string();
    for (k, v) in vars {
        out = out.replace(&format!("{{{{{k}}}}}"), v);
    }
    out
}

fn write(path: &Path, contents: &str) -> Res {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(path, contents).map_err(|e| format!("{}: {e}", path.display()))
}

/// First `pub struct Name` in a file.
fn struct_name(source: &str) -> Option<String> {
    let rest = source.split("pub struct ").nth(1)?;
    Some(
        rest.chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect(),
    )
}

/// `(module, struct)` for every `.rs` file in `dir` except `mod.rs`, sorted.
fn modules_in(dir: &Path) -> Vec<(String, String)> {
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

fn regenerate_migrations(p: &Project) -> Res {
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

fn regenerate_seeders(p: &Project) -> Res {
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

fn regenerate_commands(p: &Project) -> Res {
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

// --------------------------------------------------------------------- new

fn app_key() -> String {
    use base64::Engine;
    use rand::RngCore;
    let mut key = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut key);
    format!(
        "base64:{}",
        base64::engine::general_purpose::STANDARD.encode(key)
    )
}

fn laxus_dependency(args: &Args) -> Res<String> {
    if let Some(path) = args
        .value("laxus-path")
        .or_else(|| std::env::var("LAXUS_PATH").ok())
    {
        let mut p = PathBuf::from(&path);
        if p.join("crates/laxus/Cargo.toml").exists() {
            p = p.join("crates/laxus");
        }
        let p = std::fs::canonicalize(&p).map_err(|e| format!("--laxus-path {path}: {e}"))?;
        return Ok(format!(
            "{{ path = \"{}\" }}",
            p.display().to_string().replace('\\', "/")
        ));
    }
    let git = args
        .value("laxus-git")
        .unwrap_or_else(|| DEFAULT_GIT.to_string());
    Ok(format!("{{ git = \"{git}\" }}"))
}

fn cmd_new(args: &Args) -> Res {
    let name = args.name("project")?;
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        || name.starts_with(|c: char| c.is_ascii_digit())
    {
        return Err(format!(
            "`{name}` is not a valid package name (use letters, digits, - and _)"
        ));
    }
    let root = std::env::current_dir()
        .map_err(|e| e.to_string())?
        .join(&name);
    if root.exists()
        && std::fs::read_dir(&root)
            .map(|mut d| d.next().is_some())
            .unwrap_or(false)
        && !args.has(&["force"])
    {
        return Err(format!(
            "directory `{name}` already exists and is not empty"
        ));
    }
    let app_name = name.to_lowercase();
    let app_crate = app_name.replace('-', "_");
    let app_title = title(&name);
    let dep = laxus_dependency(args)?;
    let key = app_key();
    let vars = [
        ("app_name", app_name.as_str()),
        ("app_crate", app_crate.as_str()),
        ("app_title", app_title.as_str()),
        ("laxus_dep", dep.as_str()),
        ("app_key", key.as_str()),
    ];
    println!("Creating Laxus application `{name}`");
    for (rel, contents) in SKELETON {
        let rel = match *rel {
            "Cargo.toml.stub" => "Cargo.toml",
            "README.md.stub" => "README.md",
            "gitignore.stub" => ".gitignore",
            "env.stub" => ".env",
            other => other,
        };
        let text = render(contents, &vars);
        write(&root.join(rel), &text)?;
        if rel == ".env" {
            write(&root.join(".env.example"), &text.replace(&key, ""))?;
        }
    }
    for dir in [
        "storage/app/public",
        "storage/framework/sessions",
        "storage/framework/cache",
        "storage/logs",
    ] {
        write(&root.join(dir).join(".gitignore"), "*\n!.gitignore\n")?;
    }
    write(
        &root.join("storage/app/.gitignore"),
        "*\n!public/\n!.gitignore\n",
    )?;
    write(&root.join("database/.gitignore"), "*.sqlite*\n")?;
    println!(
        "\n  Application ready!\n\n    cd {name}\n    laxus migrate\n    laxus serve\n\n  Then open http://localhost:8000\n"
    );
    Ok(())
}

// ------------------------------------------------------------- generators

fn make_controller(p: &Project, args: &Args) -> Res {
    let base = strip_suffix(&args.name("controller")?, "Controller");
    let module = format!("{}_controller", snake(&base));
    let route = plural(&snake(&base));
    let param = snake(&base);
    let model = args
        .value("model")
        .map(|m| studly(&m))
        .unwrap_or_else(|| studly(&base));
    let stub = if args.has(&["api"]) {
        "controller.api"
    } else if args.has(&["resource", "r"]) {
        "controller.resource"
    } else {
        "controller"
    };
    let src = p.stub(
        stub,
        &[
            ("module", &module),
            ("route", &route),
            ("param", &param),
            ("model", &model),
            ("view", "welcome"),
        ],
    );
    p.create(&format!("src/http/controllers/{module}.rs"), &src)?;
    p.register("src/http/controllers/mod.rs", &format!("pub mod {module};"))
}

fn make_model(p: &Project, args: &Args) -> Res {
    let model = studly(&args.name("model")?);
    let module = snake(&model);
    let table = plural(&module);
    p.create(
        &format!("src/models/{module}.rs"),
        &p.stub("model", &[("model", &model), ("table", &table)]),
    )?;
    p.register("src/models/mod.rs", &format!("pub mod {module};"))?;
    p.register("src/models/mod.rs", &format!("pub use {module}::{model};"))?;
    let all = args.has(&["all", "a"]);
    if all || args.has(&["migration", "m"]) {
        make_migration_named(
            p,
            &format!("create_{table}_table"),
            Some(("create", table.clone())),
        )?;
    }
    if all || args.has(&["factory", "f"]) {
        make_factory_named(p, &format!("{model}Factory"), &model)?;
    }
    if all || args.has(&["seed", "s"]) {
        make_seeder_named(p, &format!("{model}Seeder"))?;
    }
    if all || args.has(&["controller", "c"]) {
        let mut a = Args {
            positional: vec![format!("{model}Controller")],
            ..Default::default()
        };
        a.flags.insert(
            if args.has(&["api"]) {
                "api"
            } else {
                "resource"
            }
            .into(),
            None,
        );
        a.flags.insert("model".into(), Some(model.clone()));
        make_controller(p, &a)?;
    }
    Ok(())
}

fn migration_kind(name: &str, args: &Args) -> (&'static str, Option<String>) {
    if let Some(t) = args.value("create") {
        return ("create", Some(t));
    }
    if let Some(t) = args.value("table") {
        return ("update", Some(t));
    }
    if let Some(t) = name
        .strip_prefix("create_")
        .and_then(|r| r.strip_suffix("_table"))
    {
        return ("create", Some(t.to_string()));
    }
    for sep in ["_to_", "_from_", "_in_"] {
        if let Some(t) = name
            .rsplit_once(sep)
            .and_then(|(_, r)| r.strip_suffix("_table"))
        {
            return ("update", Some(t.to_string()));
        }
    }
    ("blank", None)
}

fn make_migration_named(p: &Project, name: &str, kind: Option<(&str, String)>) -> Res {
    let name = snake(name);
    let (kind, table) = match kind {
        Some((k, t)) => (if k == "create" { "create" } else { "update" }, Some(t)),
        None => migration_kind(&name, &Args::default()),
    };
    write_migration(p, &name, kind, table.as_deref().unwrap_or(""), None)
}

fn write_migration(
    p: &Project,
    name: &str,
    kind: &str,
    table: &str,
    framework: Option<&str>,
) -> Res {
    let dir = p.path("src/database/migrations");
    if modules_in(&dir)
        .iter()
        .any(|(m, _)| m.ends_with(&format!("_{name}")))
        && !p.force
    {
        return Err(format!("a migration named `{name}` already exists"));
    }
    let ts = next_timestamp(&dir);
    let stem = format!("{ts}_{name}");
    let class = studly(name);
    let stub = match (framework, kind) {
        (Some(_), _) => "migration.framework",
        (None, "create") => "migration.create",
        (None, "update") => "migration.update",
        _ => "migration.blank",
    };
    let src = p.stub(
        stub,
        &[
            ("class", &class),
            ("name", &stem),
            ("table", table),
            ("framework", framework.unwrap_or("")),
        ],
    );
    p.create(&format!("src/database/migrations/m{stem}.rs"), &src)?;
    regenerate_migrations(p)
}

/// Current UTC timestamp, bumped past the newest existing migration so files
/// generated in the same second still run in creation order.
fn next_timestamp(dir: &Path) -> String {
    const FMT: &str = "%Y_%m_%d_%H%M%S";
    let now = chrono::Utc::now().naive_utc();
    let mut ts = now - chrono::Duration::nanoseconds(now.and_utc().timestamp_subsec_nanos() as i64);
    let newest = modules_in(dir)
        .into_iter()
        .filter_map(|(m, _)| {
            m.strip_prefix('m')
                .and_then(|r| r.get(..17))
                .map(str::to_string)
        })
        .filter_map(|t| chrono::NaiveDateTime::parse_from_str(&t, FMT).ok())
        .max();
    if let Some(n) = newest {
        if ts <= n {
            ts = n + chrono::Duration::seconds(1);
        }
    }
    ts.format(FMT).to_string()
}

fn make_migration(p: &Project, args: &Args) -> Res {
    let name = snake(&args.name("migration")?);
    let (kind, table) = migration_kind(&name, args);
    write_migration(p, &name, kind, table.as_deref().unwrap_or(""), None)
}

fn make_framework_table(p: &Project, name: &str, path: &str) -> Res {
    write_migration(p, name, "framework", "", Some(path))
}

fn make_seeder_named(p: &Project, name: &str) -> Res {
    let class = format!("{}Seeder", strip_suffix(name, "Seeder"));
    let module = snake(&class);
    p.create(
        &format!("src/database/seeders/{module}.rs"),
        &p.stub("seeder", &[("class", &class)]),
    )?;
    regenerate_seeders(p)
}

fn make_factory_named(p: &Project, name: &str, model: &str) -> Res {
    let class = format!("{}Factory", strip_suffix(name, "Factory"));
    let module = snake(&class);
    p.create(
        &format!("src/database/factories/{module}.rs"),
        &p.stub("factory", &[("model", model)]),
    )?;
    p.register(
        "src/database/factories/mod.rs",
        &format!("pub mod {module};"),
    )
}

/// Generic single-file generator registered with `pub mod` in `dir/mod.rs`.
fn make_simple(
    p: &Project,
    dir: &str,
    stub: &str,
    class: &str,
    extra: &[(&str, &str)],
) -> Res<String> {
    let module = snake(class);
    let mut vars = vec![
        ("class", class),
        ("module", module.as_str()),
        ("snake", module.as_str()),
    ];
    vars.extend_from_slice(extra);
    let src = p.stub(stub, &vars);
    p.create(&format!("{dir}/{module}.rs"), &src)?;
    p.register(&format!("{dir}/mod.rs"), &format!("pub mod {module};"))?;
    Ok(module)
}

fn make_auth(p: &Project) -> Res {
    let created = |rel: &str, text: &str| -> Res {
        if p.path(rel).exists() && !p.force {
            println!("  skipped  {rel} (exists)");
            return Ok(());
        }
        p.create(rel, text)
    };
    let crate_vars = [("app_crate", p.crate_name.as_str())];
    for (module, text) in [
        ("auth_controller", auth_stubs::CONTROLLER),
        ("password_controller", auth_stubs::PASSWORD_CONTROLLER),
        (
            "verification_controller",
            auth_stubs::VERIFICATION_CONTROLLER,
        ),
    ] {
        created(&format!("src/http/controllers/{module}.rs"), text)?;
        p.register("src/http/controllers/mod.rs", &format!("pub mod {module};"))?;
    }
    created("src/http/requests/auth_requests.rs", auth_stubs::REQUESTS)?;
    p.register("src/http/requests/mod.rs", "pub mod auth_requests;")?;
    created(
        "src/http/requests/password_requests.rs",
        auth_stubs::PASSWORD_REQUESTS,
    )?;
    p.register("src/http/requests/mod.rs", "pub mod password_requests;")?;
    created("src/mail/auth_mail.rs", auth_stubs::MAIL)?;
    p.register("src/mail/mod.rs", "pub mod auth_mail;")?;
    created("src/routes/auth.rs", auth_stubs::ROUTES)?;
    p.register("src/routes/mod.rs", "pub mod auth;")?;
    for (rel, text) in [
        ("resources/views/auth/login.html", auth_stubs::LOGIN_VIEW),
        (
            "resources/views/auth/register.html",
            auth_stubs::REGISTER_VIEW,
        ),
        (
            "resources/views/auth/forgot_password.html",
            auth_stubs::FORGOT_VIEW,
        ),
        (
            "resources/views/auth/reset_password.html",
            auth_stubs::RESET_VIEW,
        ),
        (
            "resources/views/auth/verify_email.html",
            auth_stubs::VERIFY_VIEW,
        ),
        ("resources/views/dashboard.html", auth_stubs::DASHBOARD_VIEW),
        (
            "resources/views/mail/verify_email.html",
            auth_stubs::VERIFY_MAIL_VIEW,
        ),
        (
            "resources/views/mail/reset_password.html",
            auth_stubs::RESET_MAIL_VIEW,
        ),
    ] {
        created(rel, text)?;
    }
    created("tests/auth_test.rs", &render(auth_stubs::TEST, &crate_vars))?;

    // Routes: one call in web.rs.
    let routes_path = p.path("src/routes/web.rs");
    let routes = std::fs::read_to_string(&routes_path).map_err(|e| e.to_string())?;
    if routes.contains("routes::auth::routes") {
        println!("  skipped  src/routes/web.rs (auth routes present)");
    } else if routes.contains("// laxus:auth-routes") {
        write(
            &routes_path,
            &routes.replace("// laxus:auth-routes", "crate::routes::auth::routes(r);"),
        )?;
        println!("  updated  src/routes/web.rs");
    } else {
        println!(
            "\nAdd this line to the routes function in src/routes/web.rs:\n\n    crate::routes::auth::routes(r);\n"
        );
    }

    // Database: reset tokens table and users.email_verified_at.
    let migrations = modules_in(&p.path("src/database/migrations"));
    if !migrations
        .iter()
        .any(|(m, _)| m.ends_with("_create_password_reset_tokens_table"))
    {
        make_framework_table(
            p,
            "create_password_reset_tokens_table",
            "laxus::auth::CreatePasswordResetTokensTable",
        )?;
    }
    let users_has_column = migrations.iter().any(|(m, _)| {
        std::fs::read_to_string(p.path(&format!("src/database/migrations/{m}.rs")))
            .is_ok_and(|t| t.contains("\"users\"") && t.contains("email_verified_at"))
    });
    if !users_has_column {
        write_migration(
            p,
            "add_email_verified_at_to_users_table",
            "update",
            "users",
            None,
        )?;
        let newest = modules_in(&p.path("src/database/migrations"))
            .into_iter()
            .map(|(m, _)| m)
            .filter(|m| m.ends_with("_add_email_verified_at_to_users_table"))
            .max();
        if let Some(m) = newest {
            let path = p.path(&format!("src/database/migrations/{m}.rs"));
            let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
            let text = text
                .replacen(
                    "// t.string(\"column\").nullable();\n                let _ = t;",
                    "t.timestamp(\"email_verified_at\").nullable();",
                    1,
                )
                .replacen(
                    "// t.drop_column(\"column\");\n                let _ = t;",
                    "t.drop_column(\"email_verified_at\");",
                    1,
                );
            write(&path, &text)?;
        }
    }
    let model_path = p.path("src/models/user.rs");
    if let Ok(model) = std::fs::read_to_string(&model_path) {
        if !model.contains("email_verified_at") {
            if model.contains("    pub password: String,\n") {
                write(
                    &model_path,
                    &model.replacen(
                        "    pub password: String,\n",
                        "    pub password: String,\n    pub email_verified_at: Option<String>,\n",
                        1,
                    ),
                )?;
                println!("  updated  src/models/user.rs");
            } else {
                println!("\nAdd `pub email_verified_at: Option<String>,` to your User model.");
            }
        }
    }

    let layout_path = p.path("resources/views/layouts/app.html");
    if let Ok(layout) = std::fs::read_to_string(&layout_path) {
        if layout.contains("{% block nav %}{% endblock %}") {
            write(
                &layout_path,
                &layout.replace("{% block nav %}{% endblock %}", auth_stubs::NAV),
            )?;
            println!("  updated  resources/views/layouts/app.html");
        }
    }
    println!(
        "\nAuthentication installed: login, registration, logout, password reset and email verification.\n\
         Run `laxus migrate`. Emails use the configured mailer (`log` by default)."
    );
    Ok(())
}

fn generate(kind: &str, args: &Args) -> Res {
    let p = Project::find(args.has(&["force"]))?;
    match kind {
        "controller" => make_controller(&p, args),
        "model" => make_model(&p, args),
        "migration" => make_migration(&p, args),
        "seeder" => make_seeder_named(&p, &args.name("seeder")?),
        "factory" => {
            let name = args.name("factory")?;
            let model = args
                .value("model")
                .map(|m| studly(&m))
                .unwrap_or_else(|| strip_suffix(&name, "Factory"));
            make_factory_named(&p, &name, &model)
        }
        "middleware" => {
            let class = studly(&args.name("middleware")?);
            let alias = snake(&class).replace('_', "-");
            make_simple(
                &p,
                "src/http/middleware",
                "middleware",
                &class,
                &[("alias", &alias)],
            )
            .map(|_| ())
        }
        "request" => make_simple(
            &p,
            "src/http/requests",
            "request",
            &studly(&args.name("request")?),
            &[],
        )
        .map(|_| ()),
        "event" => make_simple(
            &p,
            "src/events",
            "event",
            &studly(&args.name("event")?),
            &[],
        )
        .map(|_| ()),
        "listener" => {
            let class = studly(&args.name("listener")?);
            let event = studly(
                &args
                    .value("event")
                    .ok_or("make:listener needs --event=<EventName>")?,
            );
            let event_module = snake(&event);
            make_simple(
                &p,
                "src/listeners",
                "listener",
                &class,
                &[("event", &event), ("event_module", &event_module)],
            )
            .map(|_| ())
        }
        "job" => make_simple(&p, "src/jobs", "job", &studly(&args.name("job")?), &[]).map(|_| ()),
        "mail" => {
            let class = studly(&args.name("mail")?);
            let t = title(&class);
            let module = make_simple(&p, "src/mail", "mail", &class, &[("title", &t)])?;
            let view = p.stub("mail.view", &[("title", &t)]);
            p.create(&format!("resources/views/mail/{module}.html"), &view)
        }
        "policy" => {
            let name = args.name("policy")?;
            let class = format!("{}Policy", strip_suffix(&name, "Policy"));
            let model = args
                .value("model")
                .map(|m| studly(&m))
                .unwrap_or_else(|| strip_suffix(&name, "Policy"));
            let var = snake(&model);
            make_simple(
                &p,
                "src/policies",
                "policy",
                &class,
                &[("model", &model), ("model_var", &var)],
            )
            .map(|_| ())
        }
        "provider" => {
            let class = studly(&args.name("provider")?);
            let module = make_simple(&p, "src/providers", "provider", &class, &[])?;
            p.register(
                "src/providers/mod.rs",
                &format!("pub use {module}::{class};"),
            )?;
            println!("\nRegister it in src/lib.rs: .provider(providers::{class})");
            Ok(())
        }
        "command" => {
            let class = studly(&args.name("command")?);
            let signature = args
                .value("command")
                .unwrap_or_else(|| format!("app:{}", snake(&class).replace('_', "-")));
            let module = snake(&class);
            p.create(
                &format!("src/console/commands/{module}.rs"),
                &p.stub("command", &[("class", &class), ("signature", &signature)]),
            )?;
            regenerate_commands(&p)
        }
        "test" => {
            let module = snake(&args.name("test")?);
            p.create(
                &format!("tests/{module}.rs"),
                &p.stub("test", &[("snake", &module)]),
            )
        }
        "auth" => make_auth(&p),
        "session-table" => make_framework_table(
            &p,
            "create_sessions_table",
            "laxus::session::CreateSessionsTable",
        ),
        "cache-table" => {
            make_framework_table(&p, "create_cache_table", "laxus::cache::CreateCacheTable")
        }
        "queue-table" => {
            make_framework_table(&p, "create_jobs_tables", "laxus::queue::CreateJobsTables")
        }
        "tokens-table" => make_framework_table(
            &p,
            "create_api_tokens_table",
            "laxus::auth::CreateApiTokensTable",
        ),
        other => Err(format!(
            "unknown generator `make:{other}` (run `laxus help`)"
        )),
    }
}

fn stub_publish(args: &Args) -> Res {
    let p = Project::find(args.has(&["force"]))?;
    for (name, text) in stubs::STUBS {
        let rel = format!("stubs/{name}.stub");
        if p.path(&rel).exists() && !p.force {
            continue;
        }
        p.create(&rel, text)?;
    }
    Ok(())
}

// ----------------------------------------------------------------- running

fn cargo(root: &Path, args: &[String]) -> Res<ExitCode> {
    let status = Command::new("cargo")
        .args(args)
        .current_dir(root)
        .status()
        .map_err(|e| format!("failed to run cargo: {e}"))?;
    Ok(if status.success() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(status.code().unwrap_or(1) as u8)
    })
}

fn has_cargo_watch() -> bool {
    Command::new("cargo")
        .args(["watch", "--version"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn serve(raw: &[String]) -> Res<ExitCode> {
    let p = Project::find(false)?;
    let no_reload = raw.iter().any(|a| a == "--no-reload");
    let rest: Vec<String> = raw
        .iter()
        .filter(|a| *a != "--no-reload")
        .cloned()
        .collect();
    if !no_reload && has_cargo_watch() {
        let cmd = format!("run --quiet -- serve {}", rest.join(" "));
        return cargo(
            &p.root,
            &[
                "watch".into(),
                "-q".into(),
                "-x".into(),
                cmd.trim().to_string(),
            ],
        );
    }
    let mut args = vec!["run".into(), "--quiet".into(), "--".into(), "serve".into()];
    args.extend(rest);
    cargo(&p.root, &args)
}

/// Runs an application command: `cargo run --quiet -- <args>`.
fn proxy(raw: &[String]) -> Res<ExitCode> {
    let p = Project::find(false)?;
    let mut args = vec!["run".into(), "--quiet".into(), "--".into()];
    args.extend(raw.iter().cloned());
    cargo(&p.root, &args)
}

const HELP: &str = "\
Laxus — a Laravel-inspired framework for Rust

USAGE:
    laxus <command> [arguments] [options]

PROJECT
    new <name>               Create a new application
                               --laxus-path <dir>  use a local laxus checkout
                               --laxus-git <url>   use a git repository
    serve [--port N]         Run the dev server (auto-reloads with cargo-watch; --no-reload to disable)

GENERATORS (run inside a project; --force overwrites)
    make:model <Name>        -m migration, -f factory, -s seeder, -c controller, -a all, --api
    make:controller <Name>   --resource, --api [--model Post]
    make:migration <name>    --create=<table>, --table=<table> (inferred from create_x_table / add_y_to_x_table)
    make:seeder <Name>
    make:factory <Name>      [--model Post]
    make:middleware <Name>
    make:request <Name>
    make:event <Name>
    make:listener <Name>     --event=<Event>
    make:job <Name>
    make:mail <Name>
    make:policy <Name>       [--model Post]
    make:provider <Name>
    make:command <Name>      [--command=signature]
    make:test <Name>
    make:auth                Login, registration, dashboard and logout
    make:session-table       Migration for the database session driver
    make:cache-table         Migration for the database cache store
    make:queue-table         Migration for the database queue driver
    make:tokens-table        Migration for API tokens
    stub:publish             Copy generator stubs to stubs/ for customisation

APPLICATION COMMANDS (compiled into your app; run `laxus list` for all)
    migrate, migrate:rollback, migrate:fresh, migrate:status, db:seed,
    route:list, queue:work, schedule:run, schedule:work, key:generate,
    down, up, cache:clear, about, …
";

fn main() -> ExitCode {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    let Some(cmd) = raw.first().cloned() else {
        print!("{HELP}");
        return ExitCode::SUCCESS;
    };
    let rest = &raw[1..];
    let args = Args::parse(rest);
    let result: Res<ExitCode> = match cmd.as_str() {
        "help" | "--help" | "-h" => {
            print!("{HELP}");
            Ok(ExitCode::SUCCESS)
        }
        "--version" | "-V" | "version" => {
            println!("laxus {}", env!("CARGO_PKG_VERSION"));
            Ok(ExitCode::SUCCESS)
        }
        "new" => cmd_new(&args).map(|_| ExitCode::SUCCESS),
        "stub:publish" => stub_publish(&args).map(|_| ExitCode::SUCCESS),
        "serve" => serve(rest),
        c if c.starts_with("make:") => {
            generate(&c["make:".len()..], &args).map(|_| ExitCode::SUCCESS)
        }
        _ => proxy(&raw),
    };
    match result {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_args() {
        let raw: Vec<String> = [
            "Post",
            "-mfs",
            "--api",
            "--model",
            "Article",
            "--create=posts",
        ]
        .iter()
        .map(|s| s.to_string())
        .collect();
        let a = Args::parse(&raw);
        assert_eq!(a.positional, vec!["Post"]);
        assert!(a.has(&["m"]) && a.has(&["f"]) && a.has(&["s"]) && a.has(&["api"]));
        assert_eq!(a.value("model").as_deref(), Some("Article"));
        assert_eq!(a.value("create").as_deref(), Some("posts"));
    }

    #[test]
    fn infers_migration_kind() {
        let a = Args::default();
        assert_eq!(
            migration_kind("create_posts_table", &a),
            ("create", Some("posts".into()))
        );
        assert_eq!(
            migration_kind("add_slug_to_posts_table", &a),
            ("update", Some("posts".into()))
        );
        assert_eq!(migration_kind("backfill_things", &a), ("blank", None));
    }

    #[test]
    fn struct_and_package_names() {
        assert_eq!(
            struct_name("use x;\npub struct CreatePosts;\n").as_deref(),
            Some("CreatePosts")
        );
        assert_eq!(
            package_name("[package]\nname = \"my-app\"\n").as_deref(),
            Some("my-app")
        );
        assert_eq!(
            render("a {{x}} {{ y }}", &[("x", "1"), ("y", "2")]),
            "a 1 {{ y }}"
        );
    }
}
