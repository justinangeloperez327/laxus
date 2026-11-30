# Stability

Laxus is 0.x, so any release may contain breaking changes, but they are
listed in the changelog. Not every part is equally mature, so each part has a
tier.

## Stable core

Covered by the version number: breaking changes only in a new minor version
(0.x), and only with a migration note.

- Application builder, service container, providers, configuration
- Routing, middleware, extractors, responses, error rendering and error codes
- Validation (`#[derive(Validate)]`, `Valid<T>`), including uploads
- Sessions (memory, file, database), CSRF, authentication, gates and policies,
  password reset and email verification
- Query builder, schema builder, migrations, seeders, ORM (`#[derive(Model)]`)
  on SQLite
- Views, console commands, the `laxus` CLI and its generators
- `laxus::testing`

## Preview

Usable and tested in CI, but APIs may still change in any release.

- PostgreSQL and MySQL/MariaDB drivers (features `postgres`, `mysql`)
- Redis cache, session and queue drivers (feature `redis`)
- Queues and the scheduler
- Mail transports, including SMTP (feature `smtp`)
- Notifications
- WebSockets and broadcasting
- Storage disks
- Cache stores

## Not yet available

S3 storage, notifications, WebSockets, HTTP/2 configuration, API resources,
OpenAPI generation. See [Limitations](limitations.md).
