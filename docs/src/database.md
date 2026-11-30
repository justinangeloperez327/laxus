# Database: queries and migrations

Connections come from `config/database.toml`. URLs use sqlx's format:
`sqlite:database/database.sqlite?mode=rwc`, `sqlite::memory:`,
`postgres://user:pass@host/db`, `mysql://user:pass@host/db`. Enable the
`postgres` or `mysql` feature of `laxus` for those drivers (SQLite is on by
default). The test suite runs on SQLite, PostgreSQL 16 and MariaDB 10.11.

```rust,ignore
let db = app.db()?;                  // default connection (or the `Db` extractor)
let other = app.connection("pgsql")?;
```

## Query builder

```rust,ignore
let rows = db.table("users")
    .where_("active", true)
    .where_op("age", ">=", 18)
    .where_group(|q| q.where_("role", "admin").or_where("role", "editor"))
    .where_in("id", [1, 2, 3])
    .order_by("name", "asc")
    .limit(20)
    .get().await?;                   // Vec<Row>; row.get::<String>("name")?

db.table("users").count().await?;
db.table("orders").sum("total").await?;
db.table("users").insert([("name", "Ada"), ("email", "ada@example.com")]).await?;
let id = db.table("users").insert_get_id([("name", "Bo")], "id").await?;
db.table("users").where_("id", id).update([("name", "Bob")]).await?;
db.table("posts").where_("id", 1).increment("views", 1).await?;
db.table("sessions").where_op("expires_at", "<", now).delete().await?;
db.table("posts").paginate(15, page).await?;     // Paginator<Row>

db.transaction(|tx| async move {
    tx.table("accounts").where_("id", 1).decrement("balance", 10).await?;
    tx.table("accounts").where_("id", 2).increment("balance", 10).await?;
    Ok(())
}).await?;                                       // rolls back on Err

db.select("SELECT * FROM users WHERE email = ?", vec!["a@b.c".into()]).await?;
```

Placeholders are always `?`; they're rewritten for Postgres. Operators are
checked against an allow-list, and table and column names are always quoted
as identifiers (embedded quotes escaped), so even a user-chosen sort column
can't inject SQL. `name AS alias` is supported. For real SQL expressions use
the raw methods (`select_raw`, `where_raw`, `order_by_raw`, `having_raw`,
`db.select`), and never put user input in them.

## Migrations

`laxus make:migration create_posts_table` writes
`src/database/migrations/m<timestamp>_create_posts_table.rs` and registers it:

```rust,ignore
#[async_trait]
impl Migration for CreatePostsTable {
    fn name(&self) -> &str { "2026_11_27_120000_create_posts_table" }

    async fn up(&self, schema: &Schema) -> Result<()> {
        schema.create("posts", |t| {
            t.id();
            t.foreign_id("user_id").constrained("users").cascade_on_delete();
            t.string("title");
            t.string("slug").unique();
            t.text("body");
            t.boolean("published").default(false);
            t.timestamps();
            t.soft_deletes();
        }).await
    }

    async fn down(&self, schema: &Schema) -> Result<()> {
        schema.drop_if_exists("posts").await
    }
}
```

Column types: `id`, `increments`, `big_integer`, `integer`, `small_integer`,
`boolean`, `string`, `string_len`, `char`, `text`, `long_text`, `float`,
`double`, `decimal`, `date`, `date_time`, `timestamp`, `time`, `json`,
`binary`, `uuid`, `foreign_id`, plus `timestamps()`, `soft_deletes()` and
`remember_token()`. Modifiers: `nullable`, `default`, `use_current`, `unique`,
`index`, `primary`, `constrained`, `references`, `cascade_on_delete`,
`null_on_delete`. Table commands: `unique(&[..])`, `index(&[..])`,
`primary(&[..])`, `foreign(..)`, `drop_column`, `rename_column`, `drop_index`.
`schema.table("posts", |t| …)` alters a table.

Commands: `laxus migrate [--seed]`, `migrate:rollback [--step N]`,
`migrate:reset`, `migrate:fresh [--seed]`, `migrate:status`. In production they
need `--force`.

## Seeders

`laxus make:seeder PostSeeder`, then `laxus db:seed` (runs `DatabaseSeeder`)
or `laxus db:seed --class PostSeeder`.

## Portability notes

Laxus uses sqlx's driver-independent `Any` layer, which supports booleans,
integers, floats, text and blobs. So dates and timestamps are stored as text
(`YYYY-MM-DD HH:MM:SS`), decimals as doubles, JSON as text, and SQLite/MySQL
booleans as integers. `SUM`/`AVG` are cast to doubles.
