# 0001: One framework crate with modules

**Question.** Split Laxus into a crate per subsystem (http, orm, queue, …), as
Gungnir's lessons suggest, or keep one `laxus` crate?

**Options.**
- *Crate per subsystem.* Clear boundaries and parallel builds. Costs: about 15
  crates to version and publish together, cross-crate traits for every
  integration point (the ORM needs the container, validation needs the
  database, views need routes), and slower iteration while APIs still move.
- *One crate, a module per subsystem.* One version, one dependency for users,
  cheap refactors. Cost: boundaries rely on discipline, and one compile unit.

**Decision.** One `laxus` crate with feature-gated drivers, plus separate
crates only where Rust requires it (`laxus-macros`) or where two crates must
share code (`laxus-naming`, used by the macros and the CLI).

**Rules.**
- Each subsystem is a module (`db/`, `http/`, …); keep files under 500 lines
  and functions under 100 (checked in CI).
- Optional backends go behind features (`postgres`, `mysql`, `redis`, `smtp`).
- Revisit when a subsystem has a stable API and outside users who want it alone.
