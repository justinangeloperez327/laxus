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
`exists = "table,column"` and `custom = path::to_fn` (a
`fn(&T) -> Result<(), String>`). Fields without `required` are only checked
when present.

Override messages in `lang/en/validation.toml`, for example
`required = "Please fill in :attribute."` or
`attributes.email = "email address"`.

Form fields arrive as strings. Use `String`/`Option<String>` for form inputs
(checkboxes are `Option<String>`) and typed fields for JSON.
