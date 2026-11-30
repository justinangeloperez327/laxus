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
        pub(super) struct $ty;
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

// Command modules come after `builtin!` so they can use it.
mod db_commands;
mod http_commands;
mod ops_commands;

#[allow(unused_imports)]
pub use db_commands::*;
#[allow(unused_imports)]
pub use http_commands::*;
#[allow(unused_imports)]
pub use ops_commands::*;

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
