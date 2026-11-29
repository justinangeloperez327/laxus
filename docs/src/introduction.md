# Introduction

Laxus is a web framework for Rust modelled on Laravel. It gives you one
conventional project layout, a code generator, and first-party pieces for the
things most web apps need: routing, middleware, an ORM with migrations,
validation, templates, sessions, authentication, authorization, cache, events,
queues, a scheduler, mail and file storage, plus helpers for testing all of it.

It is built on `tokio`, `axum`/`tower`, `sqlx` and `minijinja`. Handlers are
ordinary axum handlers, so the axum ecosystem keeps working.

| Laravel | Laxus |
|---|---|
| `php artisan` | `laxus` (generators) + your app's console kernel |
| `routes/web.php` | `src/routes/web.rs` |
| Eloquent | `#[derive(Model)]` |
| Form Requests | `#[derive(Validate)]` + `Valid<T>` |
| Blade | Jinja templates (`minijinja`) with `route()`, `csrf_field()`, `old()`… |
| Service providers | `impl ServiceProvider` |
| Facades | extractors (`Db`, `Auth`, `Session`, `Inject<T>`) and `app.cache()`, `app.queue()`… |
| PHPUnit HTTP tests | `laxus::testing::TestApp` |
