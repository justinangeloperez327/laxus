# Limitations and roadmap

Laxus 0.1 is young. What's documented is tested: the framework and the
`examples/blog` app run their suites on SQLite, PostgreSQL 16 and MariaDB
10.11, the Redis drivers against a real Redis, the S3 disk against an
S3-compatible server, and SMTP against a local SMTP
server. These gaps are known:

- **Types:** column types are limited to what sqlx's `Any` driver decodes, so
  dates are text, decimals are doubles and SQLite/MySQL booleans are integers.
- **ORM:** relations are explicit method calls (`has_many`, `belongs_to`, …);
  eager loading returns tuples instead of filling fields. Columns are strings,
  not a typed DSL.
- **Drivers:** the rate limiter and broadcasting are per process.
- **Mail:** SMTP STARTTLS and authentication aren't exercised by the tests
  (the test server is plain SMTP).
- **Performance:** Laxus adds about 4–5 µs per request over plain axum, and
  the `throttle` middleware costs more than it should under concurrent load
  (see [Benchmarks](benchmarks.md)).
- **Auth:** no two-factor authentication.
- **Dev loop:** reload is a `cargo watch` restart, not hot patching.
- Not published to crates.io yet; depend on the git repository.

Planned next: a shared bus for multi-instance
broadcasting, and OpenAPI generation from routes and `Validate` structs.
