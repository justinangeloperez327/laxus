# 0004: No `unwrap`/`expect` in library code

**Question.** When may library code panic?

**Decision.** A panic in a request handler or background task can take down
work that has nothing to do with the bug, so library crates deny
`clippy::unwrap_used` and `clippy::expect_used` (workspace lints).

**Rules.**
- Return `Result` for anything that depends on input, configuration or I/O.
- Locks use the poison-tolerant helpers in `laxus::sync` (crate-internal).
- Core services are resolved during `build()`, so misconfiguration fails at
  startup, not inside a request.
- A genuine invariant may use `expect` with `#[allow(clippy::expect_used)]`
  and a comment saying why it can't fail.
- Tests and `laxus::testing` helpers may panic: that is how they report failure.
