//! The `make:*` generators.

#[allow(unused_imports)]
use super::*;

// ------------------------------------------------------------- generators

/// Creates the folders for `Admin/Post`-style names, registering `pub mod`
/// at each level, and returns `(directory, leaf name)`.
fn nested_dir(p: &Project, base: &str, args: &Args, what: &str) -> Res<(String, String)> {
    let (dirs, leaf) = args.nested_name(what)?;
    let mut dir = base.to_string();
    for d in dirs {
        let module = snake(&d);
        p.register(&format!("{dir}/mod.rs"), &format!("pub mod {module};"))?;
        dir = format!("{dir}/{module}");
    }
    Ok((dir, leaf))
}

pub(super) fn make_controller(p: &Project, args: &Args) -> Res {
    let (dir, name) = nested_dir(p, "src/http/controllers", args, "controller")?;
    let base = strip_suffix(&name, "Controller");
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
    p.create(&format!("{dir}/{module}.rs"), &src)?;
    p.register(&format!("{dir}/mod.rs"), &format!("pub mod {module};"))
}

pub(super) fn make_model(p: &Project, args: &Args) -> Res {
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

pub(super) fn migration_kind(name: &str, args: &Args) -> (&'static str, Option<String>) {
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

pub(super) fn make_migration_named(p: &Project, name: &str, kind: Option<(&str, String)>) -> Res {
    let name = snake(name);
    let (kind, table) = match kind {
        Some((k, t)) => (if k == "create" { "create" } else { "update" }, Some(t)),
        None => migration_kind(&name, &Args::default()),
    };
    write_migration(p, &name, kind, table.as_deref().unwrap_or(""), None)
}

pub(super) fn write_migration(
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
pub(super) fn next_timestamp(dir: &Path) -> String {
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

pub(super) fn make_migration(p: &Project, args: &Args) -> Res {
    let name = snake(&args.name("migration")?);
    let (kind, table) = migration_kind(&name, args);
    write_migration(p, &name, kind, table.as_deref().unwrap_or(""), None)
}

pub(super) fn make_framework_table(p: &Project, name: &str, path: &str) -> Res {
    write_migration(p, name, "framework", "", Some(path))
}

pub(super) fn make_seeder_named(p: &Project, name: &str) -> Res {
    let class = format!("{}Seeder", strip_suffix(name, "Seeder"));
    let module = snake(&class);
    p.create(
        &format!("src/database/seeders/{module}.rs"),
        &p.stub("seeder", &[("class", &class)]),
    )?;
    regenerate_seeders(p)
}

pub(super) fn make_factory_named(p: &Project, name: &str, model: &str) -> Res {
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
pub(super) fn make_simple(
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

pub(super) fn generate(kind: &str, args: &Args) -> Res {
    let p = Project::find(args.has(&["force"]))?;
    let simple = |base: &str, stub: &str, what: &str| -> Res {
        let (dir, name) = nested_dir(&p, base, args, what)?;
        make_simple(&p, &dir, stub, &studly(&name), &[]).map(|_| ())
    };
    match kind {
        "controller" => make_controller(&p, args),
        "model" => make_model(&p, args),
        "migration" => make_migration(&p, args),
        "seeder" => make_seeder_named(&p, &args.name("seeder")?),
        "factory" => make_factory(&p, args),
        "middleware" => make_middleware(&p, args),
        "request" => simple("src/http/requests", "request", "request"),
        "event" => simple("src/events", "event", "event"),
        "listener" => make_listener(&p, args),
        "job" => simple("src/jobs", "job", "job"),
        "mail" => make_mail(&p, args),
        "policy" => make_policy(&p, args),
        "provider" => make_provider(&p, args),
        "command" => make_command(&p, args),
        "test" => make_test(&p, args),
        "notification" => {
            let (dir, name) = nested_dir(&p, "src/notifications", args, "notification")?;
            let class = studly(&name);
            let t = title(&class);
            p.register("src/lib.rs", "pub mod notifications;")?;
            make_simple(&p, &dir, "notification", &class, &[("title", &t)]).map(|_| ())
        }
        "resource" => {
            let (dir, name) = nested_dir(&p, "src/http/resources", args, "resource")?;
            let class = format!("{}Resource", strip_suffix(&name, "Resource"));
            let model = args
                .value("model")
                .map(|m| studly(&m))
                .unwrap_or_else(|| strip_suffix(&name, "Resource"));
            p.register("src/http/mod.rs", "pub mod resources;")?;
            make_simple(&p, &dir, "resource", &class, &[("model", &model)]).map(|_| ())
        }
        "notifications-table" => make_framework_table(
            &p,
            "create_notifications_table",
            "laxus::notification::CreateNotificationsTable",
        ),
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

fn make_factory(p: &Project, args: &Args) -> Res {
    let name = args.name("factory")?;
    let model = args
        .value("model")
        .map(|m| studly(&m))
        .unwrap_or_else(|| strip_suffix(&name, "Factory"));
    make_factory_named(p, &name, &model)
}

fn make_middleware(p: &Project, args: &Args) -> Res {
    let (dir, name) = nested_dir(p, "src/http/middleware", args, "middleware")?;
    let class = studly(&name);
    let alias = snake(&class).replace('_', "-");
    make_simple(p, &dir, "middleware", &class, &[("alias", &alias)]).map(|_| ())
}

fn make_listener(p: &Project, args: &Args) -> Res {
    let (dir, name) = nested_dir(p, "src/listeners", args, "listener")?;
    let class = studly(&name);
    // `--event Orders/Paid` → `Paid` in `crate::events::orders::paid`
    let event_arg = args
        .value("event")
        .ok_or("make:listener needs --event=<EventName>")?;
    let mut parts: Vec<String> = event_arg.split('/').map(snake).collect();
    let event = studly(event_arg.rsplit('/').next().unwrap_or(&event_arg));
    if let Some(last) = parts.last_mut() {
        *last = snake(&event);
    }
    let event_module = parts.join("::");
    make_simple(
        p,
        &dir,
        "listener",
        &class,
        &[("event", &event), ("event_module", &event_module)],
    )
    .map(|_| ())
}

fn make_mail(p: &Project, args: &Args) -> Res {
    let (dir, name) = nested_dir(p, "src/mail", args, "mail")?;
    let class = studly(&name);
    let t = title(&class);
    let module = make_simple(p, &dir, "mail", &class, &[("title", &t)])?;
    let view = p.stub("mail.view", &[("title", &t)]);
    p.create(&format!("resources/views/mail/{module}.html"), &view)
}

fn make_policy(p: &Project, args: &Args) -> Res {
    let (dir, name) = nested_dir(p, "src/policies", args, "policy")?;
    let class = format!("{}Policy", strip_suffix(&name, "Policy"));
    let model = args
        .value("model")
        .map(|m| studly(&m))
        .unwrap_or_else(|| strip_suffix(&name, "Policy"));
    let var = snake(&model);
    make_simple(
        p,
        &dir,
        "policy",
        &class,
        &[("model", &model), ("model_var", &var)],
    )
    .map(|_| ())
}

fn make_provider(p: &Project, args: &Args) -> Res {
    let class = studly(&args.name("provider")?);
    let module = make_simple(p, "src/providers", "provider", &class, &[])?;
    p.register(
        "src/providers/mod.rs",
        &format!("pub use {module}::{class};"),
    )?;
    println!("\nRegister it in src/lib.rs: .provider(providers::{class})");
    Ok(())
}

fn make_command(p: &Project, args: &Args) -> Res {
    let class = studly(&args.name("command")?);
    let signature = args
        .value("command")
        .unwrap_or_else(|| format!("app:{}", snake(&class).replace('_', "-")));
    let module = snake(&class);
    p.create(
        &format!("src/console/commands/{module}.rs"),
        &p.stub("command", &[("class", &class), ("signature", &signature)]),
    )?;
    regenerate_commands(p)
}

fn make_test(p: &Project, args: &Args) -> Res {
    let module = snake(&args.name("test")?);
    p.create(
        &format!("tests/{module}.rs"),
        &p.stub("test", &[("snake", &module)]),
    )
}

pub(super) fn stub_publish(args: &Args) -> Res {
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
