# Authentication and authorization

`laxus make:auth` scaffolds login, registration, a dashboard and logout, with
a test. Underneath it's the `Auth` extractor:

```rust,ignore
impl Authenticatable for User {
    fn password_hash(&self) -> &str { &self.password }   // IDENTIFIER defaults to "email"
}

pub async fn login(auth: Auth, Valid(input): Valid<LoginRequest>) -> Result<Redirect> {
    match auth.attempt::<User>(&input.email, &input.password).await? {
        Some(_) => Ok(Redirect::to_route("dashboard")),
        None => Ok(Redirect::back().with_errors(/* … */)),
    }
}

auth.check();                                // logged in?
auth.id();                                   // Option<i64>
let user: User = auth.user_or_fail().await?;
auth.login_user(&user)?;                     // regenerates the session id
auth.logout()?;
```

Passwords are hashed with Argon2id: `Hash::make(pw)?`, `Hash::check(pw, &hash)`.

Protect routes with `auth` and `guest` middleware. Unauthenticated web
requests are redirected to `auth.login_path`; API requests get 401.

## API tokens

Run `laxus make:tokens-table`, then:

```rust,ignore
let token = laxus::auth::ApiTokens::create(&db, user.id, "cli").await?;   // "id|secret", shown once
```

Clients send `Authorization: Bearer <token>`. The `auth` middleware accepts
either a session or a token. Tokens are stored as SHA-256 hashes.

## Gates and policies

```rust,ignore
app.gate().define("publish", |user: &User, post: &Post| user.is_editor);

pub struct PostPolicy;
impl Policy<User, Post> for PostPolicy {
    fn update(&self, user: &User, post: &Post) -> bool { user.id == post.user_id }
    fn delete(&self, user: &User, post: &Post) -> bool { user.id == post.user_id }
}
app.gate().policy(PostPolicy);              // in a provider's boot()

app.gate().authorize("update", &user, &post)?;   // Err(Forbidden) → 403
app.gate().allows("delete", &user, &post);
```

Undefined abilities deny.
