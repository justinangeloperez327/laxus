# Limitations and roadmap

Laxus 0.1 is young. What works is tested (see the workspace test suite and
`examples/blog`), but these gaps are known:

- **Databases:** SQLite and PostgreSQL are tested in CI. MySQL compiles but
  hasn't been run against a server yet. Column types are limited to what
  sqlx's `Any` driver decodes (dates as text, decimals as doubles).
- **ORM:** relations are explicit method calls (`has_many`, `belongs_to`, …);
  eager loading returns tuples instead of filling fields. Columns are strings,
  not a typed DSL.
- **Validation:** form input is URL-encoded only; no multipart uploads or
  array fields (`tags[]`).
- **Drivers:** no Redis for cache, queue or sessions; no S3 disk; rate limiting
  is per process; queued event listeners must dispatch a job themselves.
- **Mail:** SMTP is behind the `smtp` feature and untested against a real server.
- **Auth:** no password reset or email verification scaffolding yet; hashing is
  Argon2id only.
- **Dev loop:** reload is `cargo watch` restart, not hot patching.
- Not yet published to crates.io; depend on the git repository.

Planned next: password reset and email verification, Redis drivers, S3
storage, multipart uploads, notifications, WebSockets and broadcasting, API
resources, OpenAPI generation from routes and `Validate` structs.
