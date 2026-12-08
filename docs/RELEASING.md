# Releasing

Crates are published in dependency order. Everything here is checked in CI
except the final `cargo publish`, which needs a crates.io token.

## Checklist

1. `main` is green in CI (lint, MSRV, SQLite, PostgreSQL, MySQL, Redis, S3, generated app, docs).
2. Update `CHANGELOG.md`: move **Unreleased** under the new version and date,
   with a **Breaking** section if anything breaks.
3. Bump `version` in the root `Cargo.toml` (`[workspace.package]` and the
   `laxus`, `laxus-macros`, `laxus-naming` entries in
   `[workspace.dependencies]`).
4. In `crates/laxus-cli/src/new_project.rs`, make sure the default dependency
   for `laxus new` points at the crates.io version (not git).
5. Dry run everything: `cargo package --workspace --exclude blog --exclude hello`.
6. Publish in this order, waiting for each to appear on crates.io:
   ```bash
   cargo publish -p laxus-naming
   cargo publish -p laxus-macros
   cargo publish -p laxus
   cargo publish -p laxus-cli
   ```
7. Tag the release: `git tag v0.x.y && git push origin v0.x.y`.
8. Check `cargo install laxus-cli && laxus new demo && cd demo && cargo test`.
