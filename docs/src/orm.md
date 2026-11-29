# Models (ORM)

```rust,ignore
#[derive(Debug, Clone, Default, Serialize, Deserialize, Model)]
#[model(table = "posts", timestamps, soft_deletes, fillable(title, body))]
pub struct Post {
    pub id: i64,
    pub user_id: i64,
    pub title: String,
    pub body: String,
    pub published: bool,
    pub meta: laxus::db::Json<serde_json::Value>,   // JSON column
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
    pub deleted_at: Option<String>,
    #[model(skip)]
    pub cached_score: u32,                            // not a column
}
```

The table defaults to the snake-case plural (`Post` → `posts`) and the key to
`id`. The derive also adds column constants (`Post::TITLE == "title"`).
Timestamp fields can be `Option<String>` or `Option<chrono::NaiveDateTime>`.

```rust,ignore
let post = Post::find(&db, 1).await?;                 // Option<Post>
let post = Post::find_or_fail(&db, 1).await?;         // Error::NotFound → 404
let all = Post::all(&db).await?;
let recent = Post::query(&db).where_("published", true).latest().limit(5).get().await?;
let page = Post::query(&db).paginate(15, 2).await?;   // Paginator<Post>, serializes like Laravel's
let next = Post::query(&db).cursor_paginate(15, after_id).await?;

let mut post = Post::create(&db, Post { title: "Hi".into(), ..Default::default() }).await?;
post.title = "Hello".into();
post.save(&db).await?;                                 // touches updated_at
post.delete(&db).await?;                               // soft delete (sets deleted_at)
post.restore(&db).await?;
post.force_delete(&db).await?;
Post::query(&db).with_trashed().count().await?;
post.fill(&json_object)?;                              // only `fillable` columns
```

## Scopes

```rust,ignore
impl Post {
    pub fn published(q: ModelQuery<Post>) -> ModelQuery<Post> { q.where_("posts.published", true) }
}
Post::query(&db).scope(Post::published).get().await?;
```

## Relationships

```rust,ignore
let posts: Vec<Post> = user.has_many::<Post>(&db, "user_id").get().await?;
let author: User = post.belongs_to::<User>(&db, "user_id").first_or_fail().await?;
let tags: Vec<Tag> = post.belongs_to_many::<Tag>(&db, "post_tag", "post_id", "tag_id").get().await?;
post.attach(&db, "post_tag", "post_id", "tag_id", [1, 2]).await?;
post.sync(&db, "post_tag", "post_id", "tag_id", [2, 3]).await?;
```

Eager loading (one extra query per relation, no N+1):

```rust,ignore
let users_with_posts: Vec<(User, Vec<Post>)> = User::query(&db).get_with_many::<Post>("user_id").await?;
let posts_with_author: Vec<(Post, Option<User>)> = Post::query(&db).get_with_one::<User>("user_id").await?;
// or on loaded models:
let authors = laxus::db::orm::load_belongs_to::<Post, User>(&db, &posts, "user_id").await?;
```

## Factories

```rust,ignore
impl Factory for User {
    fn definition(f: &mut Faker) -> Self {
        User { name: f.name(), email: f.email(), password: Hash::make("password").unwrap(), ..Default::default() }
    }
}

let users = User::factory().count(10).create(&db).await?;
let admin = User::factory().state(|u| u.name = "Admin".into()).create_one(&db).await?;
```

`Faker` has `name`, `first_name`, `last_name`, `email` (unique), `word`,
`words`, `sentence`, `paragraph`, `number`, `boolean`, `uuid`, `slug` and
`element`.
