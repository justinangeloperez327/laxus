//! Migration and seeding commands.

#[allow(unused_imports)]
use super::*;

pub(super) async fn seed(app: &Application, class: Option<&String>) -> Result<()> {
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

pub(super) fn report(done: Vec<String>, verb: &str) {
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
