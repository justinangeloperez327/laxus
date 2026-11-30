# 0002: sqlx's `Any` driver and portable column types

**Question.** How does one query builder and ORM support SQLite, PostgreSQL
and MySQL?

**Decision.** All queries run through sqlx's `Any` driver, and rows are
converted to Laxus' own `Value` type. `Any` only decodes booleans, integers,
floats, text and blobs, so the schema builder stores dates and timestamps as
text (`YYYY-MM-DD HH:MM:SS`), decimals as doubles, JSON as text, and SQLite/MySQL
booleans as integers. `SUM`/`AVG` are cast to doubles, and catalog queries cast
names to text.

**Consequences.** One code path and one set of tests for every database.
Native date, decimal and JSON column types aren't available. Every feature
must pass the suite on all three databases (CI runs them).
