# Decision records

Short records of design decisions: the question, the options and their
costs, what was decided, and the rules that follow. Read these before
reopening a settled question; write a new record to change one.

| # | Decision |
|---|---|
| [0001](0001-single-framework-crate.md) | One framework crate with modules, not a crate per subsystem |
| [0002](0002-portable-any-driver.md) | Use sqlx's `Any` driver and portable column types |
| [0003](0003-macros-are-optional.md) | Derive macros are a convenience over plain traits |
| [0004](0004-no-panics-in-library-code.md) | No `unwrap`/`expect` in library code |
