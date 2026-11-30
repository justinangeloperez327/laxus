# Laxus — Project Plan

Laxus is a batteries-included web framework for Rust, modeled on Laravel's
developer experience: one opinionated way to structure an app, a service
container, expressive routing, an Eloquent-style ORM, migrations, a code
generator CLI (our `artisan`), and first-party auth, queues, cache, mail and
testing helpers.

The goal isn't to port Laravel line by line. It's to keep what makes Laravel
productive (conventions, generators, readable APIs, everything in one box) and
express it in idiomatic, type-safe, async Rust.

---

## Status (v0.1)

Phases 0–9 are implemented and tested, except where noted below. The test
suite covers the framework end to end on SQLite and PostgreSQL, plus the CLI
and the generated example apps.

**Decisions that differ from the original plan**

- **One framework crate instead of ~18.** `laxus` holds every subsystem as a
  module, plus `laxus-macros` (proc macros must be separate) and `laxus-cli`.
  It's simpler to version and compile. The split can come later if needed.
- **Routes live in `src/routes/`** rather than a top-level `routes/` dir, so
  they're ordinary modules. The app is a library + tiny binary so tests build
  the same app.
- **Migrations are Rust** (open question 1), compiled into the app and run via
  the CLI proxy. `make:migration` keeps `migrations/mod.rs` in sync.
- **ORM uses string columns + generated column constants** (open question 2).
  Relations are explicit method calls; eager loading returns tuples.
- **No global facade** (open question 3): services are reached through
  extractors and `Application` accessors.
- **Controllers are plain async functions** (open question 4).
- **Dev reload is `cargo watch`** when installed (open question 5).
- **Portable types:** sqlx's `Any` driver can't decode dates, decimals or
  SQLite `BOOLEAN`, so the schema builder stores dates as text, decimals as
  doubles and SQLite/MySQL booleans as integers.

**Added after the first release pass:** MySQL/MariaDB verified (and the
test-database override fixed, which exposed and fixed two Postgres bugs),
Redis cache/session/queue drivers, multipart uploads and array form fields,
password reset and email verification (framework + `make:auth`), and an SMTP
transport test.

**Fixed from Gungnir's post-mortem** (`docs/LESSONS_FROM_GUNGNIR.md`, with
regression tests in `crates/laxus/tests/regressions.rs` and `tests/ui`):
soft-delete and relationship scopes now survive `or_where`; table naming
lives in one crate (`laxus-naming`) with a table-driven test; `fill()` is
all-or-nothing; migration defaults reject NaN/infinity, escape per driver,
and identifiers are validated; `#[derive(Model)]` rejects metadata
collisions and unknown `fillable` columns, with `trybuild` tests.

**Hardening pass:** bounded memory (rate limiter, memory stores) and
session/cache garbage collection; a security review that fixed SQL injection
through column names, an open redirect, stored XSS via uploads, login timing
enumeration and X-Forwarded-For spoofing; strict lints (no `unsafe`, no
`unwrap`/`expect` in library code); stable error codes; compiled doc examples;
`docs/src/stability.md` and `docs/decisions/`; every file under 500 lines and
every function under 100, enforced in CI.

**Not done yet** (tracked in `docs/src/limitations.md`): S3 disk, nested form
keys, per-item validation for arrays, bcrypt, queued listeners, benchmarks,
and the crates.io release.

---

## 1. Guiding principles

1. **Convention over configuration.** `laxus new blog` produces a working app
   with a fixed directory layout. Generators put files where the framework
   expects them.
2. **Compile-time safety where it's cheap, ergonomics where it isn't.** Use
   types and macros to catch mistakes (route params, model fields, validation
   rules). Don't make users fight the borrow checker for ordinary CRUD.
3. **Stand on the ecosystem.** Build on `tokio`, `hyper`/`axum`/`tower`, `sqlx`,
   `serde`, `tracing`, and `minijinja` rather than reinventing them. Laxus is the
   cohesive layer on top, not a new HTTP stack.
4. **Everything is a service provider.** Framework features register through the
   same `ServiceProvider` mechanism that user code uses, so any part can be
   swapped out.
5. **Async first.** Every I/O API is `async`. No blocking calls on the runtime.
6. **Testability is a feature.** Every subsystem ships fakes (mail, queue,
   events, storage) and the HTTP layer can be tested without a socket.

### Non-goals for v0.1
- Full Laravel API parity, facades backed by global mutable state, and runtime
  reflection.
- A custom async runtime or HTTP parser.
- Frontend tooling (Vite or Mix equivalents). We'll document integrating
  existing tools instead.

---

## 2. Laravel → Laxus concept map

| Laravel                       | Laxus                                                     |
|-------------------------------|-----------------------------------------------------------|
| `Illuminate\Foundation\Application` | `laxus::Application` (owns container, config, providers) |
| Service Container / `app()`   | `Container` (type-keyed map of `Arc<T>`); `Inject<T>` extractor |
| Service Providers             | `trait ServiceProvider { register(); boot(); }`           |
| Facades                       | Not global. Typed extractors plus `app.make::<T>()`        |
| `routes/web.php`              | `routes/web.rs` → `fn routes(r: &mut Router)`            |
| Controllers                   | Plain structs + `#[controller]` impl blocks; async handler fns |
| Middleware                    | `tower::Layer`-compatible `Middleware` trait, named and grouped |
| Form Requests                 | `#[derive(Validate)]` structs used as extractors           |
| Eloquent                      | `laxus-orm`: `#[derive(Model)]`, relations, eager loading  |
| Query Builder                 | `laxus-db` fluent builder over `sqlx`                      |
| Migrations / Schema Builder   | Rust migration files + `Schema::create("users", \|t\| …)` |
| Seeders / Factories           | `Seeder` trait, `#[derive(Factory)]` with `fake`           |
| Blade                         | `minijinja` templates with Laxus helpers (`route()`, `csrf_field()`, …) |
| Artisan                       | `laxus` CLI (scaffolding) + app console kernel             |
| `.env` / `config/*.php`       | `.env` (`dotenvy`) + `config/*.toml` → typed `serde` structs |
| Events / Listeners            | Typed event bus: `Event` trait, `Listener<E>`              |
| Queues / Jobs                 | `Job` trait, drivers: sync, database, redis                |
| Cache                         | `Cache` trait, drivers: memory, file, redis                |
| Auth / Guards / Gates         | `laxus-auth`: session + token guards, policies             |
| Mail                          | `Mailable` trait, SMTP/log drivers (via `lettre`)          |
| Storage                       | `Filesystem` trait, local/S3 drivers                       |
| Task Scheduling               | `Schedule` builder driven by `laxus schedule:run`          |
| PHPUnit + HTTP tests          | `laxus-testing`: `TestApp`, `get("/").assert_ok()`, `RefreshDatabase` |

---

## 3. Architecture

### 3.1 Workspace layout

```
laxus/
├── Cargo.toml                 # workspace
├── crates/
│   ├── laxus/                 # facade crate: re-exports + prelude, feature flags
│   ├── laxus-core/            # Application, Container, ServiceProvider, config, env, errors, logging
│   ├── laxus-http/            # Router, Request/Response, middleware, controllers, extractors
│   ├── laxus-macros/          # proc macros: Model, Validate, Factory, controller, command
│   ├── laxus-db/              # connections, query builder, schema builder, migrations, seeders
│   ├── laxus-orm/             # models, relations, eager loading, scopes, soft deletes
│   ├── laxus-view/            # minijinja integration, view helpers
│   ├── laxus-validation/      # rules, messages, Validate trait
│   ├── laxus-session/         # sessions, cookies, CSRF, flash data
│   ├── laxus-auth/            # hashing, guards, users, policies/gates
│   ├── laxus-cache/           # cache trait + drivers
│   ├── laxus-events/          # event bus
│   ├── laxus-queue/           # jobs, workers, drivers
│   ├── laxus-mail/            # mailables, transports
│   ├── laxus-storage/         # filesystem abstraction
│   ├── laxus-console/         # Command trait, console kernel, scheduler
│   ├── laxus-testing/         # TestApp, HTTP assertions, fakes, DB helpers
│   └── laxus-cli/             # the `laxus` binary: new, make:*, serve, proxy to app kernel
├── templates/                 # skeleton app + generator stubs (like Laravel's stubs/)
├── examples/                  # hello, todo-api, blog
└── docs/
```

Users depend only on `laxus` and enable features (`db`, `orm`, `auth`, `queue`,
`redis`, `postgres`, `mysql`, `sqlite`, …). Sub-crates stay internal-facing so
we can refactor them.

### 3.2 Generated application layout

```
blog/
├── Cargo.toml
├── .env / .env.example
├── config/            app.toml, database.toml, cache.toml, queue.toml, mail.toml, auth.toml
├── routes/            web.rs, api.rs, console.rs
├── src/
│   ├── main.rs        # laxus::run(bootstrap::app())
│   ├── bootstrap.rs   # builds Application, registers providers
│   ├── http/
│   │   ├── controllers/
│   │   ├── middleware/
│   │   └── requests/  # Validate structs (Form Requests)
│   ├── models/
│   ├── providers/
│   ├── events/ listeners/ jobs/ mail/ policies/
│   └── console/commands/
├── database/
│   ├── migrations/    # 2026_11_27_000000_create_users_table.rs
│   ├── seeders/
│   └── factories/
├── resources/views/
├── storage/           logs/, cache/, app/
└── tests/
```

### 3.3 Application lifecycle

1. `main` calls `laxus::run(app)`. It parses argv: no subcommand or `serve`
   starts HTTP, and anything else goes to the console kernel.
2. **Bootstrap:** load `.env`, then `config/*.toml` (with env overrides), then
   init `tracing`.
3. **Register:** each `ServiceProvider::register(&mut Container)` binds services.
   It must not resolve other services.
4. **Boot:** each `ServiceProvider::boot(&Application)` resolves its dependencies,
   registers routes, listeners and commands.
5. **Serve:** compile the `Router` into an `axum::Router` with a shared
   `Arc<Application>` state, wrap it in global middleware, and bind the socket.
6. **Graceful shutdown:** on SIGTERM, drain in-flight requests and flush the
   queue and logs.

### 3.4 Service container design

- Storage: `HashMap<TypeId, Binding>` where
  `Binding = Singleton(Arc<dyn Any + Send + Sync>) | Factory(Arc<dyn Fn(&Container) -> Arc<dyn Any…>>)`.
- API: `bind::<T>(f)`, `singleton::<T>(f)`, `instance(t)`, `make::<T>() -> Result<Arc<T>>`.
- Trait objects are bound by key type: `container.singleton::<dyn Cache, _>(…)`,
  stored as `Arc<Arc<dyn Cache>>` internally.
- After boot the container is frozen (read-only, lock-free reads). Request-scoped
  values live in request extensions, not in the container.
- HTTP extraction: `Inject<T>` implements `FromRequestParts`, so a handler can be
  written as `async fn index(Inject(repo): Inject<UserRepo>)`.

### 3.5 Routing API sketch

```rust
pub fn routes(r: &mut Router) {
    r.get("/", home::index).name("home");

    r.middleware(["auth"]).prefix("/admin").group(|r| {
        r.resource("posts", PostController);   // index/create/store/show/edit/update/destroy
        r.get("/stats", admin::stats).name("admin.stats");
    });
}
```

- Named routes plus a `route("posts.show", [("post", 1)])` URL generator, also
  available in templates.
- Route model binding: a `Model<Post>` extractor loads the record by the `{post}`
  parameter and returns 404 if it's missing.
- Responses: anything that implements `IntoResponse`, plus helpers such as
  `view("posts.index", ctx!{ posts })`, `redirect().route("home").with("status", "Saved")`,
  and `Json(..)`.

### 3.6 ORM sketch

```rust
#[derive(Model, Serialize)]
#[model(table = "posts", timestamps, soft_deletes)]
pub struct Post {
    pub id: i64,
    pub user_id: i64,
    pub title: String,
    pub body: String,
}

impl Post {
    #[belongs_to] fn author(&self) -> BelongsTo<User> {}
}

let posts = Post::query()
    .where_("published", true)
    .with("author")
    .latest()
    .paginate(15)
    .await?;
```

The derive generates a column enum (`Post::TITLE`) so typed queries are
possible, and string columns still work for convenience. Drivers: Postgres,
MySQL and SQLite through `sqlx`, behind a `Grammar` trait for SQL dialect
differences.

### 3.7 CLI design

- `laxus new <name>` renders `templates/skeleton`.
- `laxus make:{controller,model,migration,middleware,request,seeder,factory,event,listener,job,mail,command,policy,provider}`
  renders stubs. Users can publish stubs to `stubs/` to override them.
- `laxus serve` runs `cargo watch`-style rebuild and restart for development.
- App-aware commands (`migrate`, `migrate:rollback`, `db:seed`, `route:list`,
  `queue:work`, `schedule:run`, user commands) get proxied to the app binary:
  `laxus migrate` becomes `cargo run --quiet -- migrate`. Migrations and
  commands are Rust code, so they have to run inside the compiled app. This is
  the key difference from Artisan.

---

## 4. Roadmap

Each phase ends with a demo-able result and passing CI.

### Phase 0: Foundations (week 1)
- [ ] Cargo workspace, crate stubs, `laxus` facade with feature flags
- [ ] Toolchain policy: edition 2024, MSRV pinned in `rust-toolchain.toml`
- [ ] CI: `fmt`, `clippy -D warnings`, `test`, `doc`, a matrix over sqlite/postgres/mysql (later)
- [ ] `CONTRIBUTING.md`, license (MIT/Apache-2.0 dual), issue templates
- **Exit:** `cargo test --workspace` is green in CI.

### Phase 1: Core kernel (weeks 2–3)
- [ ] `Container` (bind/singleton/instance/make, trait-object bindings, freeze)
- [ ] `ServiceProvider` trait, register/boot ordering, deferred providers (later)
- [ ] Config loader: `.env` + `config/*.toml` + env overrides into typed structs (`config::<AppConfig>()`)
- [ ] Error type (`laxus::Error`), `Result`, and a pretty debug error page in `APP_DEBUG`
- [ ] Logging via `tracing` with `config/logging.toml` channels
- **Exit:** a unit-tested `Application::builder().provider(..).build()`.

### Phase 2: HTTP layer (weeks 3–5)
- [ ] `Router` with get/post/put/patch/delete/any, params, groups, prefixes, names
- [ ] Compile to `axum::Router`, with `laxus::run` serving it
- [ ] `Request` helpers (input, query, json, files, `wants_json`), response helpers
- [ ] Middleware trait, named middleware, groups (`web`, `api`), global stack
- [ ] Controllers plus `resource()` routes; the `Inject<T>` extractor
- [ ] Built-in middleware: request ID, trace, CORS, body limit, maintenance mode
- **Exit:** `examples/hello` serves JSON and HTML routes and `route:list` prints them.

### Phase 3: Console and CLI (weeks 5–6)
- [ ] `Command` trait (backed by `clap`), console kernel, `routes/console.rs`
- [ ] `laxus` binary: `new`, `make:controller`, `make:middleware`, `make:command`, `serve`
- [ ] Skeleton app template, stub rendering engine (minijinja), publishable stubs
- **Exit:** `laxus new demo && cd demo && laxus serve` shows a welcome page.

### Phase 4: Database (weeks 6–9)
- [ ] Connection manager (multiple named connections, pools) on `sqlx::Any` and per-driver pools
- [ ] Fluid query builder: select/where/join/order/group/limit, insert/update/delete, transactions, raw
- [ ] `Grammar` trait for Postgres/MySQL/SQLite
- [ ] Schema builder (`Schema::create/table/drop`, column types, indexes, foreign keys)
- [ ] Migrations: `Migration` trait, `migrations` table, batches, `migrate`, `rollback`, `fresh`, `status`, `make:migration`
- [ ] Seeders plus `db:seed`
- **Exit:** the `todo-api` example migrates, seeds and serves CRUD with the query builder.

### Phase 5: ORM (weeks 9–13)
- [ ] `#[derive(Model)]`: table and key config, `find`, `all`, `create`, `save`, `delete`, `update`
- [ ] Timestamps, soft deletes, mass-assignment guard (`fillable`), casts, accessors
- [ ] Relations: has_one, has_many, belongs_to, belongs_to_many (pivot), has_many_through
- [ ] Eager loading (`with`) that avoids N+1 queries, plus lazy loading
- [ ] Local scopes, pagination (length-aware and cursor), `chunk`, JSON serialization
- [ ] Route model binding extractor
- [ ] Factories (`#[derive(Factory)]` + `fake`), `make:model -mfs`
- **Exit:** the `blog` example has users, posts, comments and tags with eager loading.

### Phase 6: Views and validation (weeks 13–15)
- [ ] `laxus-view`: minijinja env, layouts and components, `view()` helper, auto-reload in dev
- [ ] Template helpers: `route`, `url`, `asset`, `old`, `errors`, `csrf_field`, `config`
- [ ] `laxus-validation`: `#[derive(Validate)]` with rules (`required`, `email`, `min`, `max`, `unique:users,email`, `confirmed`, …)
- [ ] Form Request extractor that redirects back with errors (web) or returns 422 JSON (api)
- [ ] Localization of messages (`lang/en/validation.toml`)
- **Exit:** the blog has create/edit forms with server-side validation and old input.

### Phase 7: Sessions, security and auth (weeks 15–18)
- [ ] Cookies (signed and encrypted), sessions (cookie, file, database, redis drivers), flash data
- [ ] CSRF middleware, `Encrypter` (AES-256-GCM, `APP_KEY`), `key:generate`
- [ ] Hashing (argon2 default, bcrypt)
- [ ] Auth: `Authenticatable` trait, session guard, API token guard, `auth` and `guest` middleware
- [ ] Gates and policies (`#[policy]`, `authorize()` in controllers and templates)
- [ ] Starter scaffolding: `laxus make:auth` (login, register, logout, password reset)
- **Exit:** the blog has login, registration, and owners-only edit permissions.

### Phase 8: Application services (weeks 18–23)
- [ ] Events and listeners (sync and queued), `make:event`, `make:listener`
- [ ] Cache: memory, file and redis drivers, `remember`, tags (redis)
- [ ] Queues: `Job` trait (serde-serialized), sync, database and redis drivers, retries, backoff, failed jobs, `queue:work`
- [ ] Scheduler: `schedule.command("emails:send").daily_at("08:00")`, `schedule:run`
- [ ] Mail: `Mailable`, templates, SMTP and log transports, queued mail
- [ ] Storage: local and S3 disks, `put`, `get`, `url`, `temporary_url`
- **Exit:** the blog sends a queued welcome email and caches the home page query.

### Phase 9: Testing, docs and release (weeks 23–26)
- [ ] `laxus-testing`: `TestApp`, `.get().assert_ok().assert_see()`, `acting_as(user)`, JSON assertions
- [ ] `RefreshDatabase` (transaction-per-test), fakes for mail, queue, events and storage
- [ ] Documentation site (mdBook): getting started, each subsystem, upgrade notes
- [ ] Benchmarks against plain axum (overhead budget: <10% on hello-world)
- [ ] Publish `0.1.0` to crates.io
- **Exit:** a new user can follow the docs from `laxus new` to a deployed blog.

### Post-0.1 ideas
WebSockets and broadcasting, notifications (mail, database, slack), API
resources and transformers, rate limiting, full-text search integration, an
admin panel generator, OpenAPI generation from routes and Validate structs,
hot reload via dylib, and a Horizon-like queue dashboard.

---

## 5. Key technical decisions

| Area            | Choice                       | Why |
|-----------------|------------------------------|-----|
| Runtime         | `tokio`                      | De facto standard; required by axum and sqlx |
| HTTP            | `axum` + `tower` + `hyper`   | Mature, extractor model maps well to DI and Form Requests; tower middleware ecosystem |
| DB driver       | `sqlx`                       | Async, multi-database, no codegen step required |
| Templates       | `minijinja`                  | Jinja syntax (close to Blade), runtime-loadable for dev reload, small dependency |
| CLI             | `clap` (derive)              | Standard; fits the `Command` trait |
| Config          | `serde` + `toml` + `dotenvy` | Typed config with env overrides |
| Logging         | `tracing`                    | Structured, async-aware, ecosystem support |
| Errors          | `thiserror` internally, `anyhow`-friendly for users | Precise library errors, easy app code |
| Hashing         | `argon2`                     | Modern default |
| Mail            | `lettre`                     | Mature SMTP client |

---

## 6. Open questions

1. **Migrations: Rust or SQL files?** The plan is Rust files with a schema
   builder, compiled into the app and run via the proxy. An alternative is
   plain `.sql` files plus an optional builder. Decide in Phase 4.
2. **ORM typing depth.** Should the query builder be fully typed (Diesel-like)
   or string columns with typed results (Eloquent-like)? Start with string
   columns plus generated column constants, and revisit after the blog example.
3. **Facade-style global access.** Should we offer an opt-in `app()` via a
   `OnceLock<Arc<Application>>` for non-request code (jobs, commands)? It's
   leaning yes, read-only after boot.
4. **Controllers.** Choose between free functions only and `#[controller]` impl
   blocks with constructor injection. Prototype both in Phase 2.
5. **Dev reload speed.** Rust compile times are the biggest DX gap against
   Laravel. Investigate `cargo-watch` versus a `subsecond`/dylib hot-patch for
   handlers and templates.

---

## 7. Immediate next steps

1. Scaffold the Phase 0 workspace (`Cargo.toml`, `crates/*` stubs, CI workflow).
2. Implement `Container` and `ServiceProvider` with tests (Phase 1).
3. Write `examples/hello` early to drive the API design from real usage.
