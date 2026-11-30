# Controllers, requests and validation

Controllers are modules of async functions. Each argument is an extractor:

| Extractor | Gives you |
|---|---|
| `Application` | the app (config, services) |
| `Db` | the default database connection |
| `Views` | template rendering with request data |
| `Session` | the session |
| `Auth` | the current user |
| `Inject<T>` | any service bound in the container |
| `Bound<M>` | route model binding: loads `M` from `{param}`, 404 if missing |
| `Valid<T>` | validated input (form, JSON or query string) |
| `Pagination` | `?page=` and `?per_page=` (max 100) |
| plus every axum extractor | `Path`, `Query`, `Form`, `Json`, headers… |

Return anything that implements `IntoResponse`, usually `Result<…>`:
`Html<String>`, `Json<T>`, `Redirect`, `StatusCode`, `String`.

```rust,ignore
pub async fn update(app: Application, db: Db, auth: Auth,
                    Bound(mut post): Bound<Post>, Valid(input): Valid<UpdatePost>) -> Result<Redirect> {
    let user: User = auth.user_or_fail().await?;
    app.gate().authorize("update", &user, &post)?;
    post.title = input.title;
    post.save(&db).await?;
    Ok(Redirect::route("posts.show", [("post", post.id)]).with("status", "Saved."))
}
```

`Redirect::to(url)`, `Redirect::back()`, `Redirect::route(name, params)` and
`Redirect::to_route(name)` can flash data with `.with(key, value)`,
`.with_errors(errors)` and `.with_input(input)`.

## Errors

Return `Error::NotFound`, `Error::Forbidden`, `Error::Unauthenticated` or
`abort(status, message)`. The kernel renders them as JSON for API clients
(`Accept: application/json`, AJAX, or `/api/*`) and as HTML otherwise, using
`resources/views/errors/<status>.html` when it exists. In debug mode, 500s
include the error details.

## Validation (Form Requests)

```rust,ignore
#[derive(Deserialize, Validate)]
pub struct RegisterRequest {
    #[validate(required, max = 255)]
    pub name: String,
    #[validate(required, email, unique = "users,email")]
    pub email: String,
    #[validate(required, min = 8, confirmed)]
    pub password: String,
    #[validate(in_list = "free,pro")]
    pub plan: Option<String>,
}

pub async fn register(Valid(input): Valid<RegisterRequest>) -> Result<Redirect> { … }
```

On failure a web request is redirected back with `errors` and old input
flashed (passwords are never flashed); an API request gets
`422 {"message": "...", "errors": {"field": ["..."]}}`. Every missing field is
reported, not just the first.

Rules: `required`, `email`, `url`, `min = n`, `max = n` (characters, numeric
value or item count), `numeric`, `integer`, `alpha`, `alpha_num`,
`alpha_dash`, `in_list = "a,b"`, `not_in = "a,b"`, `regex = "..."`,
`confirmed`, `same = "other"`, `accepted`, `date`, `unique = "table,column"`,
`exists = "table,column"`, `file`, `image`, `mimes = "png,jpg"`,
`mimetypes = "image/*,application/pdf"` and `custom = path::to_fn` (a
`fn(&T) -> Result<(), String>`). Fields without `required` are only checked
when present. For files, `min`/`max` are kilobytes.

Override messages in `lang/en/validation.toml`, for example
`required = "Please fill in :attribute."` or
`attributes.email = "email address"`.

`Valid<T>` reads JSON, URL-encoded forms, `multipart/form-data` and (for GET)
the query string. In forms, `Vec<T>` fields take repeated keys or `name[]`,
nested structs take `address[city]`, lists of structs take
`items[0][name]`, empty optional fields become `None`, and checkboxes are
`Option<String>`.

### Nested data and lists

```rust,ignore
#[derive(Deserialize, Validate)]
pub struct StoreOrder {
    #[validate(nested)]                 // runs Address's own rules
    pub address: Address,
    #[validate(nested)]                 // optional: checked only when present
    pub billing: Option<Address>,
    #[validate(required, max = 10, each(nested))]
    pub items: Vec<Item>,               // items[0][name]=…&items[0][qty]=…
    #[validate(each(alpha, max = 20))]  // rules for every element
    pub tags: Vec<String>,
}
```

Errors use dotted keys: `address.city`, `items.1.qty`, `tags.0`. Old input
keeps the same nesting.

## API resources

Shape models for JSON responses separately from the database
(`laxus make:resource PostResource`):

```rust,ignore
impl ApiResource for PostResource {
    type Model = Post;
    fn transform(post: &Post) -> serde_json::Value {
        Fields::new()
            .field("id", post.id)
            .field("title", &post.title)
            .when(user_is_admin, "views", post.views)   // conditional field
            .finish()
    }
}

PostResource::make(&post)                 // {"data": {...}}
PostResource::collection(&posts)          // {"data": [...]}
PostResource::paginate(&page, "/api/posts")  // + "meta" and "links"
```

## File uploads

```rust,ignore
#[derive(Deserialize, Validate)]
pub struct UpdateProfile {
    #[validate(max = 80)]
    pub name: Option<String>,
    #[validate(required, image, mimes = "png,jpg", max = 2048)]
    pub avatar: UploadedFile,
    #[validate(max = 5)]
    pub attachments: Vec<UploadedFile>,      // <input type="file" name="attachments[]" multiple>
}

pub async fn update(app: Application, Valid(input): Valid<UpdateProfile>) -> Result<String> {
    let disk = app.storage().disk("public")?;
    let path = input.avatar.store(&*disk, "avatars").await?;   // random name, keeps the extension
    Ok(disk.url(&path))
}
```

`UploadedFile` has `file_name`, `content_type` (both client-supplied, so
untrusted), `data`, `size()`, `extension()`, `is_image()`, `store()` and
`store_as()`. The request size limit is `app.max_body_size`.
