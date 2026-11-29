# Getting started

## Install the CLI

```bash
cargo install --git https://github.com/justinangeloperez327/laxus laxus-cli
```

## Create an app

```bash
laxus new blog
cd blog
laxus migrate
laxus serve        # http://localhost:8000
```

`laxus new` writes a `.env` with a fresh `APP_KEY`. Use `--laxus-path ../laxus`
to depend on a local checkout of the framework instead of git.

## Project layout

```
blog/
├── config/              app.toml, database.toml, session.toml, …
├── resources/views/     templates ("posts.index" → posts/index.html)
├── public/              static files, served at /
├── storage/             logs, sessions, cache, uploaded files
├── database/            the SQLite file (by default)
├── src/
│   ├── lib.rs           app(): builds the application
│   ├── main.rs          laxus::run(blog::app())
│   ├── routes/          web.rs, api.rs, console.rs (schedule)
│   ├── http/            controllers/, middleware/, requests/
│   ├── models/
│   ├── database/        migrations/, seeders/, factories/
│   ├── providers/
│   ├── console/commands/
│   └── events/ listeners/ jobs/ mail/ policies/
└── tests/
```

The app is a library (`src/lib.rs`) plus a tiny binary, so integration tests
in `tests/` can build the exact same application.

## Scaffold a feature

```bash
laxus make:model Post -mfsc     # model + migration + factory + seeder + resource controller
laxus make:auth                 # login, registration, dashboard, logout (+ a test)
laxus migrate
cargo test
```

Generators register new modules for you (they edit the relevant `mod.rs`).
Run `laxus help` for the full list.

## The smallest app

You don't need the skeleton. This is a complete program:

```rust,ignore
use laxus::prelude::*;

fn main() {
    laxus::run(Application::builder().set("app.env", "local").routes(|r| {
        r.get("/", || async { "Hello from Laxus" }).name("home");
    }));
}
```

`cargo run` serves it. `cargo run -- route:list` lists its routes.
