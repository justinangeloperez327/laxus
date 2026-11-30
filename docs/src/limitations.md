# Limitations and roadmap

Laxus 0.1 is young. What's documented is tested: the framework and the
`examples/blog` app run their suites on SQLite, PostgreSQL 16 and MariaDB
10.11, the Redis drivers against a real Redis, and SMTP against a local SMTP
server. These gaps are known:

- **Types:** column types are limited to what sqlx's `Any` driver decodes, so
  dates are text, decimals are doubles and SQLite/MySQL booleans are integers.
- **ORM:** relations are explicit method calls (`has_many`, `belongs_to`, …);
  eager loading returns tuples instead of filling fields. Columns are strings,
  not a typed DSL.
- **Validation:** nested form keys (`address[city]`) aren't parsed; rules on
  `Vec` fields check the count, not each item.
- **Drivers:** no S3 disk; the rate limiter is per process; queued event
  listeners must dispatch a job themselves.
- **Mail:** SMTP STARTTLS and authentication aren't exercised by the tests
  (the test server is plain SMTP).
- **Auth:** hashing is Argon2id only; no two-factor authentication.
- **Generators:** names are plain identifiers; subfolders such as
  `make:controller Admin/Post` aren't supported yet.
- **Dev loop:** reload is a `cargo watch` restart, not hot patching.
- Not published to crates.io yet; depend on the git repository.

Planned next: S3 storage, notifications, WebSockets and broadcasting, API
resources, and OpenAPI generation from routes and `Validate` structs.
