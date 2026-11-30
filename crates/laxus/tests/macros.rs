//! Compile-time errors from `#[derive(Model)]` and `#[derive(Validate)]`:
//! each case in `tests/ui` must fail with the message and span in its `.stderr`.
//! Regenerate expectations with `TRYBUILD=overwrite cargo test --test macros`
//! and review the diff.
#![allow(clippy::unwrap_used, clippy::expect_used)]

#[test]
fn ui() {
    let t = trybuild::TestCases::new();
    t.pass("tests/ui/pass_*.rs");
    t.compile_fail("tests/ui/fail_*.rs");
}
