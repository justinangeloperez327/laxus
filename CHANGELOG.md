# Changelog

All notable changes are listed here. Laxus follows [Semantic
Versioning](https://semver.org/); while it is 0.x, a minor release (0.x.0)
may contain breaking changes, always listed under **Breaking**.

## [Unreleased]

The first release. Highlights:

- Application builder, service container and providers; `.env` + TOML config.
- Routing (named routes, groups, resources, route model binding, method
  spoofing), middleware (`csrf`, `auth`, `guest`, `verified`, `throttle`,
  `signed`) and error rendering with stable error codes (`LAX…`).
- Query builder, schema builder, migrations, seeders and an ORM
  (`#[derive(Model)]`) on SQLite, PostgreSQL and MySQL/MariaDB.
- Validation (`#[derive(Validate)]`, `Valid<T>`) for JSON, forms, multipart
  uploads, array fields and nested input (`nested`, `each(...)`).
- Views (Jinja templates), sessions, authentication, API tokens, gates and
  policies, password reset and email verification.
- Cache, sessions and queues on memory, file, database and Redis; events,
  scheduler, mail (log/array/SMTP), storage disks (local and S3), encryption, signed URLs.
- Notifications (mail, queued mail, database inbox) and WebSocket
  broadcasting with private-channel authorization.
- The `laxus` CLI: `new`, 20+ generators, `make:auth`, and app commands.
- A benchmark suite against plain axum (`benches/http`, results in the guide).
  Untouched sessions are no longer stored or sent as cookies.
- `laxus::testing::TestApp` for HTTP and database tests.

Security hardening done before release: identifier quoting (SQL injection
through column names), same-site `back()` redirects, sandboxed uploads,
default security headers, trusted-proxy handling, constant-time login.
