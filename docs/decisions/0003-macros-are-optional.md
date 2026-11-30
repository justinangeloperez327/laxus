# 0003: Derive macros are a convenience, not a requirement

**Question.** Should features depend on `#[derive(Model)]` and
`#[derive(Validate)]`?

**Decision.** No. Each derive implements an ordinary public trait (`Model`,
`Validate`) that can be written by hand. The macros only save typing.

**Rules.**
- New capabilities land in the trait or a plain API first.
- Macro errors carry a stable `LAX1xxx` code and point at the user's code;
  an error that can't be mapped to user source is a bug.
- Macro syntax is frozen per minor version; additions only.
- `trybuild` tests in `crates/laxus/tests/ui` pin every error message.
