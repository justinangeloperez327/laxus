# Laxus

A batteries-included, Laravel-inspired web framework for Rust.

Laxus gives you one conventional project layout, a code generator, and
first-party routing, middleware, an ORM with migrations, validation,
templates, sessions, authentication, authorization, cache, events, queues,
scheduling, mail, file storage and testing helpers. It's built on `tokio`,
`axum`, `sqlx` and `minijinja`.

```bash
cargo install --git https://github.com/justinangeloperez327/laxus laxus-cli

laxus new blog && cd blog
laxus make:model Post -mfsc     # model, migration, factory, seeder, controller
laxus make:auth                 # login, registration, dashboard
laxus migrate
laxus serve                     # http://localhost:8000
```

```rust
// src/routes/web.rs
pub fn routes(r: &mut Router) {
    r.get("/", home_controller::index).name("home");
    r.resource("posts", Resource::new().index(posts::index).show(posts::show));
    r.middleware(["auth"]).group(|r| {
        r.resource("posts", Resource::new().create(posts::create).store(posts::store));
    });
}

// src/http/controllers/posts.rs
pub async fn store(db: Db, auth: Auth, Valid(input): Valid<StorePost>) -> Result<Redirect> {
    let user: User = auth.user_or_fail().await?;
    let post = Post::create(&db, Post { user_id: user.id, title: input.title, ..Default::default() }).await?;
    Ok(Redirect::route("posts.show", [("post", post.id)]).with("status", "Post created."))
}

#[derive(Deserialize, Validate)]
pub struct StorePost {
    #[validate(required, min = 3, max = 255)]
    pub title: String,
}
```

## What's in the box

| Area | Highlights |
|---|---|
| HTTP | named routes, groups, resource routes, route model binding, method spoofing, `throttle`/`signed`/`auth`/`guest`/`csrf` middleware, JSON or HTML errors |
| Database | query builder, transactions, schema builder, migrations, seeders; SQLite, PostgreSQL, MySQL/MariaDB |
| ORM | `#[derive(Model)]`, timestamps, soft deletes, scopes, relations, eager loading, pagination, factories |
| Validation | `#[derive(Validate)]` with 25+ rules including `unique`/`exists` and file rules; forms, JSON, multipart uploads, array fields |
| Views | Jinja templates with `route()`, `csrf_field()`, `old()`, `error()`, `session()` |
| Auth | sessions, Argon2 hashing, API tokens, gates and policies, password reset, email verification, `make:auth` scaffolding |
| Services | cache, sessions and queues on memory/file/database/Redis, events (sync or queued), cron scheduler, mail (log/SMTP), notifications (mail/database), storage disks (local/S3), encryption, signed URLs |
| Tooling | `laxus` CLI with 20 generators, `TestApp` HTTP testing with fakes |

## Repository

- `crates/laxus`: the framework
- `crates/laxus-macros`: `#[derive(Model)]` and `#[derive(Validate)]`
- `crates/laxus-cli`: the `laxus` command and project skeleton
- `examples/hello`: a single-file app
- `examples/blog`: a complete app (posts, comments, accounts, policies, queued mail, cache, admin, token API) with feature tests
- `docs/`: the guide (an mdBook: `mdbook serve docs`)

```bash
cargo test --workspace                                              # SQLite
LAXUS_TEST_DATABASE_URL=postgres://… cargo test -p laxus --features postgres --test framework -- --test-threads=1
LAXUS_TEST_DATABASE_URL=mysql://…    cargo test -p laxus --features mysql --test framework -- --test-threads=1
LAXUS_TEST_REDIS_URL=redis://127.0.0.1:6379 cargo test -p laxus --features redis --test redis
cargo test -p laxus --features smtp --test smtp
LAXUS_TEST_S3_URL=http://127.0.0.1:9000 cargo test -p laxus --features s3 --test s3
```

Status: 0.1, not yet on crates.io. See [docs/src/limitations.md](docs/src/limitations.md)
and [PLAN.md](PLAN.md).

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE).
