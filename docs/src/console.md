# Console and the `laxus` CLI

There are two halves:

- The `laxus` binary creates projects and generates code (`new`, `make:*`,
  `stub:publish`). It doesn't need to compile your app.
- Everything else (`laxus migrate`, `laxus route:list`, your own commands)
  runs inside your compiled app: `laxus <cmd>` is `cargo run --quiet -- <cmd>`.
  Migrations and commands are Rust code, so they have to.

`laxus serve` uses `cargo watch` for auto-reload when it's installed (pass
`--no-reload` to skip it).

Built-in app commands: `serve`, `list`, `about`, `route:list [--json]`,
`migrate`, `migrate:rollback`, `migrate:reset`, `migrate:fresh`,
`migrate:status`, `db:seed`, `queue:work`, `schedule:run`, `schedule:work`,
`schedule:list`, `key:generate`, `down`, `up`, `cache:clear`.

## Generators and subfolders

Controllers, middleware, requests, events, listeners, jobs, mail and policies
accept subfolders: `laxus make:controller Admin/PostController --resource`
writes `src/http/controllers/admin/post_controller.rs` and registers
`pub mod admin;` and `pub mod post_controller;`. A listener for a nested event
takes the same path: `make:listener Orders/NotifyBuyer --event Orders/Paid`.
Models, migrations, seeders, factories, providers and commands stay flat.

## Writing commands

`laxus make:command SendDigest --command=digest:send`:

```rust,ignore
#[async_trait]
impl Command for SendDigest {
    fn name(&self) -> &str { "digest:send" }
    fn description(&self) -> &str { "Send the daily digest" }
    fn configure(&self, cmd: clap::Command) -> clap::Command {
        cmd.arg(clap::Arg::new("limit").long("limit").default_value("5"))
    }
    async fn handle(&self, app: &Application, args: &clap::ArgMatches) -> Result<()> { Ok(()) }
}
```

Quick closures (in `src/console/mod.rs`):

```rust,ignore
laxus::console::command("inspire", "Show a quote", |_app, _args| async { println!("…"); Ok(()) })
```

Call commands from code with `laxus::console::call(&app, "cache:clear").await?`.

## Customising generators

`laxus stub:publish` copies the stubs to `stubs/`. The generators use your
edited copies from then on.
