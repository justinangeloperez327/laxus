# Lessons from Gungnir for a Rust web framework

Give this file to the Rust project (as `CLAUDE.md`, `AGENTS.md` or in
`docs/`). It sums up what worked and what hurt in **Gungnir**: a C++23 web
framework with its own `.gnr` app language. Gungnir has about 87k lines,
reached v1.0.3 in about ten weeks, and was then refactored a lot.

---

## 1. File and folder structure (the most important lesson)

### What went wrong in Gungnir
Files grew until somebody had to stop and split them:

| File / function | Size before split |
| --- | --- |
| `src/http/server.cpp` | 6,608 lines |
| `src/language/parser.cpp` | 2,229 lines |
| `src/language/cpp_ir.cpp` | 1,845 lines |
| `class_declaration()` (one function) | 850 lines |
| `contracts()` (one function) | 889 lines |
| `call()` (one function) | 798 lines |
| `reactor_loop()` (one function) | 620 lines |
| `transpile()` / `analyze()` | ~530 lines each |
| `parse_model_members()` | 488 lines |
| `CMakeLists.txt` | ~100 KB in one file |

Each split took a whole commit of moving code without changing it. Files
that are still too big include `mongodb.cpp` (2,040 lines), `redis_driver.cpp`
(1,751), `sqlserver.cpp` (1,380), `http2_session.cpp` (1,378) and
`cli/project.cpp` (1,339).

### The pattern that fixed it: one folder per area, one file per concern
A large function became a short **dispatcher**. Each branch moved to its own
file inside a folder named after the function:

```
cpp_ir/class_declaration/
  class_declaration.cpp   ← 40-line dispatcher: head, fields, relations, ...
  head.cpp  fields.cpp  relations.cpp  constructors.cpp  services.cpp
  metadata.cpp  methods.cpp  listener.cpp  policy.cpp  notification.cpp
  mail.cpp  job.cpp

validated/calls/          ← one file per receiver family
  calls.cpp (dispatcher)  http.cpp  orm.cpp  collections.cpp  routing.cpp
  schema.cpp  validation.cpp  services.cpp  errors.cpp

storage/local_disk/       ← one file per public method
  exists  get  put  remove  move  copy  size  files  cleanup

http/server/              ← one file per area
  lifecycle  reactor  framing  dispatch  io  socket  tls  http2  websocket
  reactor_loop/{reactor_loop, drain, poll}
```

Each folder had an `internal.hpp` holding the shared private types and
helper declarations. It was never installed or made public.

### Do it in Rust from day one

```
src/
  http/
    mod.rs                 ← pub use only, plus a short overview doc comment
    server/
      mod.rs               ← dispatcher / public entry
      lifecycle.rs
      framing.rs
      dispatch.rs
      tls.rs
      reactor_loop/
        mod.rs             ← loop skeleton (< 150 lines)
        drain.rs
        poll.rs
  storage/
    local_disk/
      mod.rs               ← struct LocalDisk + trait impl that delegates
      exists.rs  get.rs  put.rs  remove.rs  copy.rs  files.rs
```

Map the C++ ideas to Rust like this:
- `internal.hpp` becomes **`pub(crate)` / `pub(super)` items in `mod.rs`**, or a
  private `support.rs` module. Don't make anything `pub` just so a sibling
  file can use it.
- Splitting one big `impl` across files is fine in Rust. Write `impl Parser { ... }` in
  `parser/model_members.rs`, `parser/routes.rs` and so on. Each file adds methods
  to the same type.
- The C++ "shared state struct" (`CallSite`, `AnalysisContext`,
  `Lowerings`) becomes a small context struct passed as `&mut ctx`. Don't
  write long closures that capture ten locals.
- Use a **Cargo workspace** instead of one giant build file:
  `crates/{core,http,router,orm,orm-sqlite,orm-postgres,cli,macros,...}`.
  Optional adapters go behind crate features. This is the Rust answer to
  Gungnir's 100 KB `CMakeLists.txt`.

### Hard limits (put them in CI)
- **File:** aim for ≤ 300 lines, hard cap 500 (tests excluded).
- **Function:** aim for ≤ 60 lines, hard cap 100. A `match` with many arms
  should call one function per arm.
- **Nesting:** flatten with early returns, `?`, and `let ... else`. Gungnir's
  relationship parser got much easier to read after its nested `if`s were
  flattened into early returns.
- Turn on `clippy::too_many_lines` (set `too-many-lines-threshold = 100`
  in `clippy.toml`) and `clippy::cognitive_complexity`.
- Add a CI check for file length:

```bash
#!/usr/bin/env bash
# tools/check_file_length.sh — fail if any non-test .rs file exceeds 500 lines
set -euo pipefail
fail=0
while IFS= read -r f; do
  n=$(wc -l < "$f")
  if [ "$n" -gt 500 ]; then echo "too long ($n): $f"; fail=1; fi
done < <(find crates src -name '*.rs' -not -path '*/tests/*' 2>/dev/null)
exit $fail
```

### When you split code
- Move code first without changing it, and change behaviour in a later
  commit. Gungnir kept every split behaviour-identical and verified it on
  two compilers. That made the refactor commits safe to review.
- Name the dispatcher file after the folder (`mod.rs` in Rust) and keep it
  readable top to bottom, like a table of contents.

---

## 2. Warnings and lint policy
Gungnir added `-Werror` late and then had to fix every GCC and Clang warning
at once. In Rust, start strict:

```toml
# Cargo.toml (workspace)
[workspace.lints.rust]
unsafe_code = "deny"          # allow per-module with a justification comment
missing_docs = "warn"
[workspace.lints.clippy]
all = "deny"
pedantic = "warn"
unwrap_used = "deny"          # in library crates
```
In CI, run `cargo clippy --all-targets --all-features -- -D warnings` and
`cargo fmt --check`.

---

## 3. Framework design lessons

### Compile-time checking is the selling point
Gungnir kept its custom language (Decision 0001) because it allowed checks
that a plain library could not: routes, models, validation rules, middleware
and policies are checked at build time, and error messages point at the
user's own line. In Rust you get most of this **without a custom language**:
- Use **proc macros / derive macros** (`#[derive(Model)]`, `#[controller]`,
  `#[route(get, "/")]`) to generate ORM metadata, relationships and
  serialization. That's what Gungnir's compiler did because C++ has no
  reflection.
- Emit errors from macros with correct spans (`syn::Error::new_spanned`)
  so they point at user code. Gungnir's rule: **if an error can't be mapped
  to user source, that is a bug.**
- Keep the macro layer thin. Anything the macros can do must also be possible
  with plain Rust traits and builders (Gungnir rule: "the native API is a
  complete alternative").
- If you add a DSL or macros, **freeze the syntax** per major version. New
  features arrive as plain Rust APIs first.

### Give every error a stable code
Gungnir uses `GNRxxxx` codes (for example `GNR2004` for nesting that is too
deep and `GNR2308` for metadata collisions). Do the same: an error enum with
stable codes, a docs page per code, and tests that check the codes.

### Stability tiers
Gungnir split itself into a **stable core** and **preview extensions**:
- Stable: language/macros, HTTP/1.1, routing, middleware, validation,
  sessions, auth, ORM and migrations on SQLite, views, CLI.
- Preview: Postgres, MySQL, SQL Server and MongoDB adapters, Redis, queues,
  mail, S3, HTTP/2, WebSocket, TLS, OTLP.

Only the stable core is covered by the version number. In Rust, put preview
features in separate crates or behind `unstable-*` features, and document
the tiers in `docs/stability.md`.

### Write decision records
`docs/decisions/0001-*.md` records the question, the costs (in measured
lines), the benefits, the decision and the rules that follow from it. This
is cheap and stops the same argument from coming back.

---

## 4. Correctness bugs Gungnir hit (avoid them up front)
1. **Two HTTP header parsers.** Request framing and dispatch parsed headers
   separately, so `Content-Length` / `Transfer-Encoding` could be read
   differently by each (a request-smuggling risk). **Use one header parser,
   shared everywhere.**
2. **Parser recursion blew the stack** on Windows with deeply nested
   expressions. Add a portable depth limit (Gungnir uses 48) to recursive
   parsing and analysis, and return an error with a code.
3. **Mass assignment partly changed models.** If one field failed,
   earlier fields were already written. **Check every key and conversion
   first, then apply.** Make updates all-or-nothing.
4. **`replicate()` copied the primary key, timestamps and soft-delete state.**
   Write a test for every "copy" operation that checks which fields are reset.
5. **Default table names were inconsistent** for acronyms and names
   ending in `z`. Put table naming in one function with a table-driven test,
   and let an explicit `table = "..."` override it.
6. **Duplicate or conflicting model metadata** (casts against typed fields,
   generated members colliding with user fields) needs a dedicated error
   code.
7. **Migration defaults:** float defaults must be written in shortest
   round-trip form, non-finite values (NaN, infinity) rejected, and string
   escaping done per database (MySQL backslashes). Validate migration
   identifiers with the **same** rules as ORM identifiers.
8. **Soft-delete scoping with `OR`** has to wrap the user's condition in
   parentheses.
9. **Test output depended on where the repo was checked out.** Make test
   fixtures independent of the checkout path.
10. **Code generation must be deterministic.** The same input gives the same
    output, byte for byte, and a test checks it.

---

## 5. Testing and CI
- Have conformance tests for the compile-time layer: input source, expected
  error code and span. In Rust, use `trybuild` for macro errors.
- Run integration tests against real Redis and databases in CI (Gungnir uses
  Python drivers plus service containers). Keep them in separate CI jobs so
  the core stays fast.
- **Run every registered test in CI.** Gungnir found tests that weren't
  running.
- Use separate workflows for CI, docs link check, ABI/API compatibility
  (`cargo-semver-checks` in Rust), benchmarks, and release.
- Check docs in CI: relative links, the docs index, and that the hello
  example builds.

---

## 6. Developer experience worth copying
- CLI: `new`, `build`, `run`, `dev` (rebuild on change), `make:model`,
  `make:controller`, `make:migration`, `make:middleware`, `make:request`.
- `--check` validates a project without building a binary.
- `--version` and `--print-contract` report the package version and the
  API contract version separately.
- Configure through `.env` (for example `APP_PORT`, default 8000).
- Ship a language server / editor tooling early. If you use macros,
  rust-analyzer already gives you most of this.

---

## Checklist for the Rust project
- [ ] Cargo workspace with one crate per subsystem; adapters behind features
- [ ] Folder per module, `mod.rs` as a short dispatcher, one file per concern
- [ ] CI: file ≤ 500 lines, function ≤ 100 lines, `clippy -D warnings`, `fmt`
- [ ] One shared HTTP header parser
- [ ] Recursion depth limits with error codes
- [ ] All-or-nothing model mutation
- [ ] Stable error codes plus a docs page per code
- [ ] `docs/stability.md` (stable vs preview) and `docs/decisions/`
- [ ] Deterministic codegen and macro output, with `trybuild` tests
- [ ] Every test runs in CI; integration tests against real services
