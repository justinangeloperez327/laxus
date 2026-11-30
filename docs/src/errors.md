# Error codes

Every Laxus error has a stable code. Compile-time errors from
`#[derive(Model)]` and `#[derive(Validate)]` start with it (`error: LAX1013:
...`), and runtime errors expose it as `Error::code()` and as `"code"` in JSON
error responses. A code never changes meaning; new situations get new codes.

## Compile time (macros)

| Code | Meaning | Fix |
|---|---|---|
| LAX1001 | The derive was used on something other than a struct with named fields. | Use a `struct` with named fields. |
| LAX1002 | Unknown `#[model(...)]` attribute. | Use `table`, `primary_key`, `timestamps`, `soft_deletes` or `fillable(...)`. |
| LAX1003 | Unknown field attribute. | The only field attribute is `#[model(skip)]`. |
| LAX1004 | `fillable(...)` contains something that isn't a name. | List column names: `fillable(title, body)`. |
| LAX1010 | A field would generate a constant that collides with model metadata (`table` → `TABLE`). | Rename the field, or mark it `#[model(skip)]`. |
| LAX1011 | `fillable` names a column the struct doesn't have. | Fix the spelling or add the field. |
| LAX1012 | `fillable` names a `#[model(skip)]` field. | Skipped fields aren't columns; remove it from `fillable`. |
| LAX1013 | The primary key field is missing. | Add `id: i64`, or set `primary_key = "..."`. |
| LAX1014 | `timestamps` without `created_at`/`updated_at` fields. | Add both as `Option<String>` (or `Option<NaiveDateTime>`). |
| LAX1015 | `soft_deletes` without a `deleted_at` field. | Add `deleted_at: Option<String>`. |
| LAX1101 | Unknown validation rule. | Check the spelling against the rule list in [Controllers](controllers.md). |
| LAX1102 | A `#[validate(...)]` entry isn't a rule name. | Write rules as `required`, `max = 10`, `in_list = "a,b"`. |
| LAX1103 | A rule needs a string literal. | `in_list = "a,b"`, `unique = "users,email"`. |

## Runtime

| Code | `Error` variant | HTTP status |
|---|---|---|
| LAX2001 | `Container`: a service isn't bound or has the wrong type. | 500 |
| LAX2002 | `Config`: a setting is missing or invalid (unknown driver, bad `APP_KEY`, …). | 500 |
| LAX2003 | `View`: a template failed to load or render. | 500 |
| LAX2004 | `Json`: JSON (de)serialization failed. | 500 |
| LAX2005 | `Io`: a file system or network I/O error. | 500 |
| LAX3001 | `Database`: the database returned an error. | 500 |
| LAX4000 | `Http`: an explicit `abort(status, message)`. | that status |
| LAX4001 | `Unauthenticated` | 401 (web: redirect to login) |
| LAX4003 | `Forbidden` | 403 |
| LAX4004 | `NotFound`, or a database "row not found" | 404 |
| LAX4022 | `Validation` | 422 (web: redirect back with errors) |
| LAX9000 | `Other`: any other error (`Error::msg`, `anyhow`). | 500 |
