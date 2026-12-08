//! Queue, scheduler, maintenance, cache and info commands.

#[allow(unused_imports)]
use super::*;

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

pub(super) async fn run_due(app: &Application, now: chrono::NaiveDateTime) -> Result<usize> {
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
        app.forget_maintenance_state();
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
        app.forget_maintenance_state();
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
