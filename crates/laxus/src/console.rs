//! Console commands (the app side of `laxus <command>`).

use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use clap::{Arg, ArgAction, ArgMatches};

use crate::app::Application;
use crate::error::{Error, Result};
use crate::schedule::Action;

/// A console command. Arguments are declared with clap in `configure`.
///
/// ```no_run
/// use laxus::prelude::*;
/// use laxus::clap::{self, ArgMatches};
///
/// struct SendEmails;
///
/// #[async_trait]
/// impl Command for SendEmails {
///     fn name(&self) -> &str { "emails:send" }
///     fn description(&self) -> &str { "Send queued emails" }
///     fn configure(&self, cmd: clap::Command) -> clap::Command {
///         cmd.arg(clap::Arg::new("user").long("user"))
///     }
///     async fn handle(&self, _app: &Application, args: &ArgMatches) -> Result<()> {
///         println!("sending to {:?}", args.get_one::<String>("user"));
///         Ok(())
///     }
/// }
/// ```
#[async_trait]
pub trait Command: Send + Sync {
    fn name(&self) -> &str;
    fn description(&self) -> &str {
        ""
    }
    fn configure(&self, cmd: clap::Command) -> clap::Command {
        cmd
    }
    async fn handle(&self, app: &Application, args: &ArgMatches) -> Result<()>;
}

type Handler = Arc<
    dyn Fn(Application, ArgMatches) -> Pin<Box<dyn Future<Output = Result<()>> + Send>>
        + Send
        + Sync,
>;

struct ClosureCommand {
    name: String,
    description: String,
    configure: Option<Arc<dyn Fn(clap::Command) -> clap::Command + Send + Sync>>,
    handler: Handler,
}

#[async_trait]
impl Command for ClosureCommand {
    fn name(&self) -> &str {
        &self.name
    }
    fn description(&self) -> &str {
        &self.description
    }
    fn configure(&self, cmd: clap::Command) -> clap::Command {
        match &self.configure {
            Some(f) => f(cmd),
            None => cmd,
        }
    }
    async fn handle(&self, app: &Application, args: &ArgMatches) -> Result<()> {
        (self.handler)(app.clone(), args.clone()).await
    }
}

/// A command from a closure (like Laravel's `Artisan::command`).
pub fn command<F, Fut>(name: &str, description: &str, f: F) -> Arc<dyn Command>
where
    F: Fn(Application, ArgMatches) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<()>> + Send + 'static,
{
    Arc::new(ClosureCommand {
        name: name.into(),
        description: description.into(),
        configure: None,
        handler: Arc::new(move |a, m| Box::pin(f(a, m))),
    })
}

/// Like [`command`] with clap arguments.
pub fn command_with_args<C, F, Fut>(
    name: &str,
    description: &str,
    configure: C,
    f: F,
) -> Arc<dyn Command>
where
    C: Fn(clap::Command) -> clap::Command + Send + Sync + 'static,
    F: Fn(Application, ArgMatches) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<()>> + Send + 'static,
{
    Arc::new(ClosureCommand {
        name: name.into(),
        description: description.into(),
        configure: Some(Arc::new(configure)),
        handler: Arc::new(move |a, m| Box::pin(f(a, m))),
    })
}

fn cli(app: &Application) -> clap::Command {
    let mut cli = clap::Command::new(app.name())
        .bin_name("laxus")
        .about("Laxus application console")
        .disable_help_subcommand(true);
    for c in app.commands() {
        cli = cli.subcommand(c.configure(
            clap::Command::new(c.name().to_string()).about(c.description().to_string()),
        ));
    }
    cli
}

/// Runs a command line (`argv[0]` is ignored). With no command, `serve` runs.
pub async fn run(app: &Application, args: Vec<String>) -> Result<()> {
    let mut args = args;
    if args.len() <= 1 {
        args = vec!["laxus".into(), "serve".into()];
    }
    let matches = match cli(app).try_get_matches_from(&args) {
        Ok(m) => m,
        Err(e) => {
            let fatal = e.use_stderr();
            e.print().ok();
            return if fatal {
                Err(Error::msg("invalid command"))
            } else {
                Ok(())
            };
        }
    };
    let Some((name, sub)) = matches.subcommand() else {
        return Ok(());
    };
    let command = app
        .commands()
        .into_iter()
        .find(|c| c.name() == name)
        .ok_or_else(|| Error::msg(format!("command `{name}` not found")))?;
    command.handle(app, sub).await
}

/// Runs a command from a string: `call(&app, "migrate --seed")`.
pub async fn call(app: &Application, line: &str) -> Result<()> {
    let mut args = vec!["laxus".to_string()];
    args.extend(line.split_whitespace().map(str::to_string));
    run(app, args).await
}

fn force_arg() -> Arg {
    Arg::new("force")
        .long("force")
        .action(ArgAction::SetTrue)
        .help("Run in production without asking")
}

fn guard_production(app: &Application, args: &ArgMatches) -> Result<()> {
    if app.is_production() && !args.get_flag("force") {
        return Err(Error::msg(
            "application is in production; re-run with --force",
        ));
    }
    Ok(())
}

fn print_table(headers: &[&str], rows: Vec<Vec<String>>) {
    let mut widths: Vec<usize> = headers.iter().map(|h| h.len()).collect();
    for r in &rows {
        for (i, c) in r.iter().enumerate() {
            widths[i] = widths[i].max(c.len());
        }
    }
    let line = |cells: Vec<String>| {
        cells
            .iter()
            .enumerate()
            .map(|(i, c)| format!("{c:<w$}", w = widths[i]))
            .collect::<Vec<_>>()
            .join("  ")
    };
    println!("{}", line(headers.iter().map(|s| s.to_string()).collect()));
    for r in rows {
        println!("{}", line(r));
    }
}

macro_rules! builtin {
    ($ty:ident, $name:expr, $desc:expr, |$cmd:ident| $configure:expr, |$app:ident, $args:ident| $body:expr) => {
        struct $ty;
        #[async_trait]
        impl Command for $ty {
            fn name(&self) -> &str {
                $name
            }
            fn description(&self) -> &str {
                $desc
            }
            fn configure(&self, $cmd: clap::Command) -> clap::Command {
                $configure
            }
            async fn handle(&self, $app: &Application, $args: &ArgMatches) -> Result<()> {
                $body
            }
        }
    };
}

async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
        {
            s.recv().await;
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = term => {} }
    tracing::info!("shutting down");
}

builtin!(
    Serve,
    "serve",
    "Serve the application over HTTP",
    |cmd| cmd
        .arg(Arg::new("host").long("host"))
        .arg(Arg::new("port").long("port").short('p')),
    |app, args| {
        let host = args
            .get_one::<String>("host")
            .cloned()
            .unwrap_or_else(|| app.config().string("app.host", "127.0.0.1"));
        let port = args
            .get_one::<String>("port")
            .cloned()
            .unwrap_or_else(|| app.config().int("app.port", 8000).to_string());
        let addr: SocketAddr = format!("{host}:{port}")
            .parse()
            .map_err(|e| Error::msg(format!("bad address: {e}")))?;
        let listener = tokio::net::TcpListener::bind(addr).await?;
        println!(
            "\n  {} running on http://{addr}  (Ctrl+C to stop)\n",
            app.name()
        );
        axum::serve(
            listener,
            app.http()
                .into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown(shutdown_signal())
        .await?;
        Ok(())
    }
);

builtin!(
    RouteList,
    "route:list",
    "List all registered routes",
    |cmd| cmd.arg(Arg::new("json").long("json").action(ArgAction::SetTrue)),
    |app, args| {
        let routes = app.routes().map(|t| t.routes.clone()).unwrap_or_default();
        if args.get_flag("json") {
            println!("{}", serde_json::to_string_pretty(&routes)?);
            return Ok(());
        }
        let rows = routes
            .into_iter()
            .map(|r| {
                vec![
                    r.method,
                    r.path,
                    r.name.unwrap_or_default(),
                    r.middleware.join(","),
                ]
            })
            .collect();
        print_table(&["METHOD", "URI", "NAME", "MIDDLEWARE"], rows);
        Ok(())
    }
);

async fn seed(app: &Application, class: Option<&String>) -> Result<()> {
    let seeders = app.seeders();
    let chosen: Vec<_> = match class {
        Some(c) => seeders.iter().filter(|s| s.name() == c).cloned().collect(),
        None => seeders.first().cloned().into_iter().collect(),
    };
    if chosen.is_empty() {
        return Err(Error::msg(match class {
            Some(c) => format!("seeder `{c}` is not registered"),
            None => "no seeders registered".to_string(),
        }));
    }
    for s in chosen {
        println!("Seeding: {}", s.name());
        s.run(app).await?;
    }
    Ok(())
}

fn report(done: Vec<String>, verb: &str) {
    if done.is_empty() {
        println!("Nothing to {verb}.");
    }
    for n in done {
        println!("{verb}: {n}");
    }
}

builtin!(
    Migrate,
    "migrate",
    "Run pending database migrations",
    |cmd| cmd
        .arg(force_arg())
        .arg(Arg::new("seed").long("seed").action(ArgAction::SetTrue)),
    |app, args| {
        guard_production(app, args)?;
        report(app.migrator()?.run().await?, "Migrated");
        if args.get_flag("seed") {
            seed(app, None).await?;
        }
        Ok(())
    }
);

builtin!(
    MigrateRollback,
    "migrate:rollback",
    "Roll back the last migration batch",
    |cmd| cmd
        .arg(force_arg())
        .arg(Arg::new("step").long("step").default_value("1")),
    |app, args| {
        guard_production(app, args)?;
        let steps: usize = args
            .get_one::<String>("step")
            .and_then(|s| s.parse().ok())
            .unwrap_or(1);
        report(app.migrator()?.rollback(steps).await?, "Rolled back");
        Ok(())
    }
);

builtin!(
    MigrateReset,
    "migrate:reset",
    "Roll back all migrations",
    |cmd| cmd.arg(force_arg()),
    |app, args| {
        guard_production(app, args)?;
        report(app.migrator()?.reset().await?, "Rolled back");
        Ok(())
    }
);

builtin!(
    MigrateFresh,
    "migrate:fresh",
    "Drop all tables and re-run all migrations",
    |cmd| cmd
        .arg(force_arg())
        .arg(Arg::new("seed").long("seed").action(ArgAction::SetTrue)),
    |app, args| {
        guard_production(app, args)?;
        println!("Dropped all tables.");
        report(app.migrator()?.fresh().await?, "Migrated");
        if args.get_flag("seed") {
            seed(app, None).await?;
        }
        Ok(())
    }
);

builtin!(
    MigrateStatus,
    "migrate:status",
    "Show the status of each migration",
    |cmd| cmd,
    |app, _args| {
        let rows = app
            .migrator()?
            .status()
            .await?
            .into_iter()
            .map(|s| {
                vec![
                    s.name,
                    s.batch
                        .map(|b| format!("Ran (batch {b})"))
                        .unwrap_or_else(|| "Pending".into()),
                ]
            })
            .collect();
        print_table(&["MIGRATION", "STATUS"], rows);
        Ok(())
    }
);

builtin!(
    DbSeed,
    "db:seed",
    "Seed the database",
    |cmd| cmd.arg(force_arg()).arg(Arg::new("class").long("class")),
    |app, args| {
        guard_production(app, args)?;
        seed(app, args.get_one::<String>("class")).await
    }
);

builtin!(
    QueueWork,
    "queue:work",
    "Process jobs on the queue",
    |cmd| cmd
        .arg(Arg::new("queue").long("queue").default_value("default"))
        .arg(Arg::new("once").long("once").action(ArgAction::SetTrue))
        .arg(
            Arg::new("stop-when-empty")
                .long("stop-when-empty")
                .action(ArgAction::SetTrue)
        )
        .arg(Arg::new("sleep").long("sleep").default_value("3")),
    |app, args| {
        let queue = args
            .get_one::<String>("queue")
            .cloned()
            .unwrap_or_else(|| "default".into());
        let q = app.queue();
        if args.get_flag("once") {
            q.work_once(app, &queue).await?;
            return Ok(());
        }
        let sleep: u64 = args
            .get_one::<String>("sleep")
            .and_then(|s| s.parse().ok())
            .unwrap_or(3);
        println!("Processing jobs from the [{queue}] queue.");
        let stop = args.get_flag("stop-when-empty");
        tokio::select! {
            r = q.work(app, &queue, stop, Duration::from_secs(sleep)) => { r?; }
            _ = shutdown_signal() => {}
        }
        Ok(())
    }
);

async fn run_due(app: &Application, now: chrono::NaiveDateTime) -> Result<usize> {
    let due = app.schedule().due(now);
    let n = due.len();
    for task in due {
        println!("Running scheduled task: {}", task.description);
        let r = match &task.action {
            Action::Command(line) => call(app, line).await,
            Action::Call(f) => f(app.clone()).await,
        };
        if let Err(e) = r {
            tracing::error!("scheduled task `{}` failed: {e}", task.description);
        }
    }
    Ok(n)
}

builtin!(
    ScheduleRun,
    "schedule:run",
    "Run the scheduled tasks that are due (call every minute)",
    |cmd| cmd,
    |app, _args| {
        let n = run_due(app, chrono::Local::now().naive_local()).await?;
        if n == 0 {
            println!("No scheduled tasks are ready to run.");
        }
        Ok(())
    }
);

builtin!(
    ScheduleWork,
    "schedule:work",
    "Run the scheduler in the foreground",
    |cmd| cmd,
    |app, _args| {
        println!("Running the scheduler. Press Ctrl+C to stop.");
        let worker = async {
            loop {
                use chrono::Timelike;
                let now = chrono::Local::now();
                let wait = 60 - now.second() as u64;
                tokio::time::sleep(Duration::from_secs(wait)).await;
                let _ = run_due(app, chrono::Local::now().naive_local()).await;
            }
        };
        tokio::select! { _ = worker => {}, _ = shutdown_signal() => {} }
        Ok(())
    }
);

builtin!(
    ScheduleList,
    "schedule:list",
    "List scheduled tasks",
    |cmd| cmd,
    |app, _args| {
        let rows = app
            .schedule()
            .tasks()
            .iter()
            .map(|t| vec![t.expression.clone(), t.description.clone()])
            .collect();
        print_table(&["CRON", "TASK"], rows);
        Ok(())
    }
);

builtin!(
    KeyGenerate,
    "key:generate",
    "Set the APP_KEY in .env",
    |cmd| cmd
        .arg(Arg::new("show").long("show").action(ArgAction::SetTrue))
        .arg(force_arg()),
    |app, args| {
        let key = crate::crypt::generate_key();
        if args.get_flag("show") {
            println!("{key}");
            return Ok(());
        }
        guard_production(app, args)?;
        let path = app.path(".env");
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let mut found = false;
        let mut lines: Vec<String> = text
            .lines()
            .map(|l| {
                if l.starts_with("APP_KEY=") {
                    found = true;
                    format!("APP_KEY={key}")
                } else {
                    l.to_string()
                }
            })
            .collect();
        if !found {
            lines.push(format!("APP_KEY={key}"));
        }
        std::fs::write(&path, lines.join("\n") + "\n")?;
        println!("Application key set.");
        Ok(())
    }
);

builtin!(
    Down,
    "down",
    "Put the application into maintenance mode",
    |cmd| cmd.arg(
        Arg::new("secret")
            .long("secret")
            .help("Bypass with ?secret=<value>")
    ),
    |app, args| {
        let path = app.storage_path("framework/down");
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(
            &path,
            args.get_one::<String>("secret")
                .cloned()
                .unwrap_or_default(),
        )?;
        println!("Application is now in maintenance mode.");
        Ok(())
    }
);

builtin!(
    Up,
    "up",
    "Bring the application out of maintenance mode",
    |cmd| cmd,
    |app, _args| {
        let _ = std::fs::remove_file(app.storage_path("framework/down"));
        println!("Application is now live.");
        Ok(())
    }
);

builtin!(
    CacheClear,
    "cache:clear",
    "Flush the application cache",
    |cmd| cmd,
    |app, _args| {
        app.cache().flush().await?;
        println!("Application cache cleared.");
        Ok(())
    }
);

builtin!(
    CachePrune,
    "cache:prune",
    "Remove expired entries from the cache store",
    |cmd| cmd,
    |app, _args| {
        let n = app.cache().prune().await?;
        println!("Removed {n} expired cache entries.");
        Ok(())
    }
);

builtin!(
    SessionGc,
    "session:gc",
    "Remove expired sessions",
    |cmd| cmd,
    |app, _args| {
        let n = match app.sessions() {
            Some(mgr) => mgr.store.gc().await?,
            None => 0,
        };
        println!("Removed {n} expired sessions.");
        Ok(())
    }
);

builtin!(
    About,
    "about",
    "Show information about the application",
    |cmd| cmd,
    |app, _args| {
        let c = app.config();
        let rows = vec![
            vec!["Application name".into(), app.name()],
            vec!["Laxus version".into(), env!("CARGO_PKG_VERSION").into()],
            vec!["Environment".into(), app.environment()],
            vec!["Debug mode".into(), app.is_debug().to_string()],
            vec!["URL".into(), c.string("app.url", "")],
            vec!["Database".into(), c.string("database.default", "")],
            vec!["Cache".into(), c.string("cache.default", "memory")],
            vec!["Session".into(), c.string("session.driver", "memory")],
            vec!["Queue".into(), c.string("queue.default", "sync")],
            vec!["Mail".into(), c.string("mail.default", "log")],
            vec![
                "Routes".into(),
                app.routes()
                    .map(|r| r.routes.len())
                    .unwrap_or(0)
                    .to_string(),
            ],
        ];
        print_table(&["KEY", "VALUE"], rows);
        Ok(())
    }
);

builtin!(List, "list", "List commands", |cmd| cmd, |app, _args| {
    let mut rows: Vec<Vec<String>> = app
        .commands()
        .iter()
        .map(|c| vec![c.name().to_string(), c.description().to_string()])
        .collect();
    rows.sort();
    print_table(&["COMMAND", "DESCRIPTION"], rows);
    Ok(())
});

pub(crate) fn builtin_commands() -> Vec<Arc<dyn Command>> {
    vec![
        Arc::new(About),
        Arc::new(CacheClear),
        Arc::new(CachePrune),
        Arc::new(SessionGc),
        Arc::new(DbSeed),
        Arc::new(Down),
        Arc::new(KeyGenerate),
        Arc::new(List),
        Arc::new(Migrate),
        Arc::new(MigrateFresh),
        Arc::new(MigrateReset),
        Arc::new(MigrateRollback),
        Arc::new(MigrateStatus),
        Arc::new(QueueWork),
        Arc::new(RouteList),
        Arc::new(ScheduleList),
        Arc::new(ScheduleRun),
        Arc::new(ScheduleWork),
        Arc::new(Serve),
        Arc::new(Up),
    ]
}
