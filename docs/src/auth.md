# Authentication and authorization

`laxus make:auth` scaffolds login, registration, logout, forgot/reset
password and email verification, with views, mails and tests. Its routes
live in `src/routes/auth.rs`. Running it on an existing project only adds
what's missing. Underneath it's the `Auth` extractor:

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
`Hash::check` also accepts bcrypt hashes (`$2y$`, as Laravel stores them), so
imported users can log in; `Hash::needs_rehash(&hash)` tells you when to store
a fresh Argon2 hash after a successful login.

Protect routes with `auth` and `guest` middleware. Unauthenticated web
requests are redirected to `auth.login_path`; API requests get 401.

## API tokens

Run `laxus make:tokens-table`, then:

```rust,ignore
let token = laxus::auth::ApiTokens::create(&db, user.id, "cli").await?;   // "id|secret", shown once
```

Clients send `Authorization: Bearer <token>`. The `auth` middleware accepts
either a session or a token. Tokens are stored as SHA-256 hashes.

## Password reset

Needs the `password_reset_tokens` table (added by `make:auth`). Tokens are
random, stored as SHA-256 hashes, single use, and expire after
`auth.passwords.expire` minutes.

```rust,ignore
use laxus::auth::PasswordBroker;

let token = PasswordBroker::create_token(&db, &user.email).await?;   // email it in a link
let ok = PasswordBroker::reset(&app, &email, &token, &new_password).await?;
```

## Email verification

Users need an `email_verified_at` column. Links are signed URLs to the
`verification.verify` route that expire after `auth.verification.expire`
minutes:

```rust,ignore
use laxus::auth::{verification_url, mark_email_verified, email_hash};

let url = verification_url(&app, user.id, &user.email)?;
mark_email_verified(&app, user.id).await?;
```

Add the `verified` middleware to routes that need a confirmed address.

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
