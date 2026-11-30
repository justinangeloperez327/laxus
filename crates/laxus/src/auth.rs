//! Authentication (session + API token guards) and authorization (gates/policies).

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use async_trait::async_trait;
use axum::extract::{FromRequestParts, Request};
use axum::http::header;
use axum::http::request::Parts;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

use crate::app::Application;
use crate::crypt::{Hash, random_token, sha256_hex};
use crate::db::{Db, Model, Schema, Value};
use crate::error::{Error, Result};
use crate::http::Middleware;
use crate::session::Session;
use crate::sync::RwLockExt;

const SESSION_KEY: &str = "_auth_id";

/// A model that can log in.
pub trait Authenticatable: Model {
    /// Column used to look users up (`email`).
    const IDENTIFIER: &'static str = "email";
    /// The stored password hash.
    fn password_hash(&self) -> &str;
}

/// Id of the user authenticated by a token guard for this request.
#[derive(Debug, Clone, Copy)]
pub struct AuthenticatedId(pub i64);

fn dummy_hash() -> &'static str {
    static HASH: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    HASH.get_or_init(|| Hash::make("laxus-timing-equaliser").unwrap_or_default())
}

/// The auth guard for the current request.
///
/// ```no_run
/// # use laxus::prelude::*;
/// # #[derive(Debug, Clone, Default, Serialize, Model)] struct User { id: i64, name: String }
/// async fn dashboard(auth: Auth, views: Views) -> Result<Html<String>> {
///     let user: User = auth.user_or_fail().await?;
///     views.render("dashboard", context! { user })
/// }
/// ```
#[derive(Clone)]
pub struct Auth {
    app: Application,
    session: Option<Session>,
    token_user: Option<i64>,
}

impl<S: Send + Sync> FromRequestParts<S> for Auth {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self> {
        let app = parts
            .extensions
            .get::<Application>()
            .cloned()
            .ok_or_else(|| Error::msg("application missing"))?;
        Ok(Auth {
            app,
            session: parts.extensions.get::<Session>().cloned(),
            token_user: parts.extensions.get::<AuthenticatedId>().map(|a| a.0),
        })
    }
}

impl Auth {
    /// Id of the authenticated user.
    pub fn id(&self) -> Option<i64> {
        self.token_user.or_else(|| {
            self.session
                .as_ref()
                .and_then(|s| s.get::<i64>(SESSION_KEY))
        })
    }

    pub fn check(&self) -> bool {
        self.id().is_some()
    }

    pub fn guest(&self) -> bool {
        !self.check()
    }

    /// Loads the authenticated user.
    pub async fn user<U: Model>(&self) -> Result<Option<U>> {
        match self.id() {
            Some(id) => U::find(&self.app.db()?, id).await,
            None => Ok(None),
        }
    }

    /// Loads the authenticated user or fails with `Unauthenticated`.
    pub async fn user_or_fail<U: Model>(&self) -> Result<U> {
        self.user().await?.ok_or(Error::Unauthenticated)
    }

    fn session(&self) -> Result<&Session> {
        self.session
            .as_ref()
            .ok_or_else(|| Error::msg("session login requires the session middleware"))
    }

    /// Logs in a user id (regenerating the session to prevent fixation).
    pub fn login(&self, id: i64) -> Result<()> {
        let s = self.session()?;
        s.regenerate();
        s.put(SESSION_KEY, id);
        Ok(())
    }

    pub fn login_user<U: Model>(&self, user: &U) -> Result<()> {
        let id = user
            .key()
            .as_i64()
            .ok_or_else(|| Error::msg("user has no integer key"))?;
        self.login(id)
    }

    pub fn logout(&self) -> Result<()> {
        let s = self.session()?;
        s.invalidate();
        Ok(())
    }

    /// Checks credentials without logging in.
    pub async fn validate<U: Authenticatable>(
        &self,
        identifier: &str,
        password: &str,
    ) -> Result<Option<U>> {
        let db = self.app.db()?;
        let user = U::query(&db)
            .where_(U::IDENTIFIER, identifier)
            .first()
            .await?;
        match user {
            Some(u) => Ok(Hash::check(password, u.password_hash()).then_some(u)),
            None => {
                // Spend the same time as a real check so response times don't
                // reveal which accounts exist.
                let _ = Hash::check(password, dummy_hash());
                Ok(None)
            }
        }
    }

    /// Checks credentials and logs in on success.
    pub async fn attempt<U: Authenticatable>(
        &self,
        identifier: &str,
        password: &str,
    ) -> Result<Option<U>> {
        let user = self.validate::<U>(identifier, password).await?;
        if let Some(u) = &user {
            self.login_user(u)?;
        }
        Ok(user)
    }
}

fn bearer(req: &Request) -> Option<String> {
    req.headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .map(|t| t.trim().to_string())
}

/// `auth` middleware: requires a logged-in session or a valid API token.
pub struct Authenticate;

#[async_trait]
impl Middleware for Authenticate {
    async fn handle(&self, mut req: Request, next: Next) -> Response {
        let Some(app) = req.extensions().get::<Application>().cloned() else {
            return Error::Unauthenticated.into_response();
        };
        if let Some(token) = bearer(&req) {
            match app.db() {
                Ok(db) => match ApiTokens::find_user_id(&db, &token).await {
                    Ok(Some(id)) => {
                        req.extensions_mut().insert(AuthenticatedId(id));
                        return next.run(req).await;
                    }
                    Ok(None) => return Error::Unauthenticated.into_response(),
                    Err(e) => return e.into_response(),
                },
                Err(e) => return e.into_response(),
            }
        }
        let logged_in = req
            .extensions()
            .get::<Session>()
            .is_some_and(|s| s.has(SESSION_KEY));
        if logged_in {
            next.run(req).await
        } else {
            Error::Unauthenticated.into_response()
        }
    }
}

/// `guest` middleware: redirects authenticated users to `auth.home`.
pub struct RedirectIfAuthenticated;

#[async_trait]
impl Middleware for RedirectIfAuthenticated {
    async fn handle(&self, req: Request, next: Next) -> Response {
        let logged_in = req
            .extensions()
            .get::<Session>()
            .is_some_and(|s| s.has(SESSION_KEY));
        if logged_in {
            let home = req
                .extensions()
                .get::<Application>()
                .map(|a| a.config().string("auth.home", "/"))
                .unwrap_or_else(|| "/".into());
            return axum::response::Redirect::to(&home).into_response();
        }
        next.run(req).await
    }
}

/// Personal API tokens stored hashed in `api_tokens`.
pub struct ApiTokens;

impl ApiTokens {
    /// Creates a token and returns the plain-text value (shown once).
    pub async fn create(db: &Db, user_id: i64, name: &str) -> Result<String> {
        let secret = random_token(32);
        let id = db
            .table("api_tokens")
            .insert_get_id(
                [
                    ("user_id", Value::from(user_id)),
                    ("name", name.into()),
                    ("token", sha256_hex(&secret).into()),
                    ("created_at", crate::db::orm::now_string().into()),
                ],
                "id",
            )
            .await?;
        Ok(format!("{id}|{secret}"))
    }

    pub async fn find_user_id(db: &Db, token: &str) -> Result<Option<i64>> {
        let secret = token.split_once('|').map(|(_, s)| s).unwrap_or(token);
        let row = db
            .table("api_tokens")
            .where_("token", sha256_hex(secret))
            .first()
            .await?;
        let Some(row) = row else { return Ok(None) };
        let id: i64 = row.get("id")?;
        db.table("api_tokens")
            .where_("id", id)
            .update([("last_used_at", crate::db::orm::now_string())])
            .await?;
        Ok(Some(row.get("user_id")?))
    }

    pub async fn revoke_all(db: &Db, user_id: i64) -> Result<u64> {
        db.table("api_tokens")
            .where_("user_id", user_id)
            .delete()
            .await
    }
}

/// Migration for [`ApiTokens`].
pub struct CreateApiTokensTable;

#[async_trait]
impl crate::db::Migration for CreateApiTokensTable {
    fn name(&self) -> &str {
        "0000_00_00_000002_create_api_tokens_table"
    }
    async fn up(&self, schema: &Schema) -> Result<()> {
        schema
            .create("api_tokens", |t| {
                t.id();
                t.big_integer("user_id").index();
                t.string("name");
                t.string_len("token", 64).unique();
                t.timestamp("last_used_at").nullable();
                t.timestamp("created_at").nullable();
            })
            .await
    }
    async fn down(&self, schema: &Schema) -> Result<()> {
        schema.drop_if_exists("api_tokens").await
    }
}

type Check<U, R> = Arc<dyn Fn(&U, &R) -> bool + Send + Sync>;

/// Authorization checks keyed by ability name and (user, resource) types.
type AbilityKey = (String, TypeId, TypeId);

#[derive(Default)]
pub struct Gate {
    checks: RwLock<HashMap<AbilityKey, Box<dyn Any + Send + Sync>>>,
}

impl Gate {
    /// `gate.define("update-post", |user: &User, post: &Post| post.user_id == user.id)`.
    pub fn define<U: 'static, R: 'static>(
        &self,
        ability: &str,
        f: impl Fn(&U, &R) -> bool + Send + Sync + 'static,
    ) {
        let check: Check<U, R> = Arc::new(f);
        self.checks.write_safe().insert(
            (ability.to_string(), TypeId::of::<U>(), TypeId::of::<R>()),
            Box::new(check),
        );
    }

    /// Registers a [`Policy`]: abilities `view`, `update`, `delete`.
    pub fn policy<U: 'static, R: 'static, P: Policy<U, R> + 'static>(&self, policy: P) {
        let p = Arc::new(policy);
        let (a, b, c) = (p.clone(), p.clone(), p);
        self.define::<U, R>("view", move |u, r| a.view(u, r));
        self.define::<U, R>("update", move |u, r| b.update(u, r));
        self.define::<U, R>("delete", move |u, r| c.delete(u, r));
    }

    /// Whether `user` may perform `ability` on `resource` (undefined → false).
    pub fn allows<U: 'static, R: 'static>(&self, ability: &str, user: &U, resource: &R) -> bool {
        let checks = self.checks.read_safe();
        checks
            .get(&(ability.to_string(), TypeId::of::<U>(), TypeId::of::<R>()))
            .and_then(|b| b.downcast_ref::<Check<U, R>>())
            .is_some_and(|f| f(user, resource))
    }

    pub fn denies<U: 'static, R: 'static>(&self, ability: &str, user: &U, resource: &R) -> bool {
        !self.allows(ability, user, resource)
    }

    /// `Err(Forbidden)` unless allowed.
    pub fn authorize<U: 'static, R: 'static>(
        &self,
        ability: &str,
        user: &U,
        resource: &R,
    ) -> Result<()> {
        if self.allows(ability, user, resource) {
            Ok(())
        } else {
            Err(Error::Forbidden)
        }
    }
}

/// Groups the checks for one resource type. Unimplemented methods deny.
pub trait Policy<U, R>: Send + Sync {
    fn view(&self, _user: &U, _resource: &R) -> bool {
        false
    }
    fn update(&self, _user: &U, _resource: &R) -> bool {
        false
    }
    fn delete(&self, _user: &U, _resource: &R) -> bool {
        false
    }
}

// ---------------------------------------------------------------------------
// Password reset
// ---------------------------------------------------------------------------

/// Password-reset tokens stored (hashed) in `password_reset_tokens`.
pub struct PasswordBroker;

impl PasswordBroker {
    fn now() -> i64 {
        chrono::Utc::now().timestamp()
    }

    /// Creates a reset token for `email` (replacing any previous one) and returns
    /// the plain token to put in the link.
    pub async fn create_token(db: &Db, email: &str) -> Result<String> {
        let token = random_token(32);
        db.table("password_reset_tokens")
            .where_("email", email)
            .delete()
            .await?;
        db.table("password_reset_tokens")
            .insert([
                ("email", Value::from(email)),
                ("token", sha256_hex(&token).into()),
                ("created_at", Value::from(Self::now())),
            ])
            .await?;
        Ok(token)
    }

    /// Whether `token` is valid for `email` and younger than `expire_minutes`.
    pub async fn token_valid(
        db: &Db,
        email: &str,
        token: &str,
        expire_minutes: i64,
    ) -> Result<bool> {
        let Some(row) = db
            .table("password_reset_tokens")
            .where_("email", email)
            .first()
            .await?
        else {
            return Ok(false);
        };
        let stored: String = row.get("token")?;
        let created: i64 = row.get("created_at")?;
        let fresh = Self::now() - created <= expire_minutes * 60;
        Ok(
            fresh
                && crate::crypt::constant_time_eq(stored.as_bytes(), sha256_hex(token).as_bytes()),
        )
    }

    pub async fn delete_token(db: &Db, email: &str) -> Result<()> {
        db.table("password_reset_tokens")
            .where_("email", email)
            .delete()
            .await
            .map(|_| ())
    }

    /// Verifies the token, sets the new password hash on `users.password`
    /// (or `auth.users_table`) and deletes the token. Returns `false` for a bad token.
    pub async fn reset(
        app: &Application,
        email: &str,
        token: &str,
        new_password: &str,
    ) -> Result<bool> {
        let db = app.db()?;
        let expire = app.config().int("auth.passwords.expire", 60);
        if !Self::token_valid(&db, email, token, expire).await? {
            return Ok(false);
        }
        let table = app.config().string("auth.users_table", "users");
        let updated = db
            .table(&table)
            .where_("email", email)
            .update([("password", Hash::make(new_password)?)])
            .await?;
        Self::delete_token(&db, email).await?;
        Ok(updated > 0)
    }
}

/// Migration for [`PasswordBroker`].
pub struct CreatePasswordResetTokensTable;

#[async_trait]
impl crate::db::Migration for CreatePasswordResetTokensTable {
    fn name(&self) -> &str {
        "0000_00_00_000005_create_password_reset_tokens_table"
    }
    async fn up(&self, schema: &Schema) -> Result<()> {
        schema
            .create("password_reset_tokens", |t| {
                t.string("email").primary();
                t.string_len("token", 64);
                t.big_integer("created_at");
            })
            .await
    }
    async fn down(&self, schema: &Schema) -> Result<()> {
        schema.drop_if_exists("password_reset_tokens").await
    }
}

// ---------------------------------------------------------------------------
// Email verification
// ---------------------------------------------------------------------------

/// Hash put in verification links so they're tied to the address.
pub fn email_hash(email: &str) -> String {
    sha256_hex(&email.trim().to_lowercase())
}

/// Signed link to the `verification.verify` route (`/email/verify/{id}/{hash}`),
/// valid for `auth.verification.expire` minutes (default 60).
pub fn verification_url(app: &Application, user_id: i64, email: &str) -> Result<String> {
    let minutes = app.config().int("auth.verification.expire", 60).max(1) as u64;
    app.signed_route(
        "verification.verify",
        &[("id", user_id.to_string()), ("hash", email_hash(email))],
        Some(std::time::Duration::from_secs(minutes * 60)),
    )
}

/// Marks a user's email as verified (sets `email_verified_at`).
pub async fn mark_email_verified(app: &Application, user_id: i64) -> Result<()> {
    let table = app.config().string("auth.users_table", "users");
    app.db()?
        .table(&table)
        .where_("id", user_id)
        .update([("email_verified_at", crate::db::orm::now_string())])
        .await
        .map(|_| ())
}

/// Whether the user's `email_verified_at` is set.
pub async fn email_verified(app: &Application, user_id: i64) -> Result<bool> {
    let table = app.config().string("auth.users_table", "users");
    let v = app
        .db()?
        .table(&table)
        .where_("id", user_id)
        .value("email_verified_at")
        .await?;
    Ok(v.is_some_and(|v| !v.is_null()))
}

/// `verified` middleware: logged-in users must have verified their email.
/// Web requests go to the `verification.notice` route; API requests get 403.
pub struct EnsureEmailIsVerified;

#[async_trait]
impl Middleware for EnsureEmailIsVerified {
    async fn handle(&self, req: Request, next: Next) -> Response {
        let Some(app) = req.extensions().get::<Application>().cloned() else {
            return Error::Unauthenticated.into_response();
        };
        let id = req
            .extensions()
            .get::<AuthenticatedId>()
            .map(|a| a.0)
            .or_else(|| {
                req.extensions()
                    .get::<Session>()
                    .and_then(|s| s.get::<i64>(SESSION_KEY))
            });
        let Some(id) = id else {
            return Error::Unauthenticated.into_response();
        };
        match email_verified(&app, id).await {
            Ok(true) => next.run(req).await,
            Ok(false) => {
                let json = crate::http::wants_json(req.headers(), req.uri().path());
                match app.route_url("verification.notice", &[]) {
                    Ok(url) if !json => axum::response::Redirect::to(&url).into_response(),
                    _ => Error::http(403, "Your email address is not verified.").into_response(),
                }
            }
            Err(e) => e.into_response(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct User(i64);
    struct Post(i64);
    struct PostPolicy;
    impl Policy<User, Post> for PostPolicy {
        fn update(&self, u: &User, p: &Post) -> bool {
            u.0 == p.0
        }
    }

    #[test]
    fn gates_and_policies() {
        let g = Gate::default();
        g.define("publish", |u: &User, _: &Post| u.0 == 1);
        g.policy(PostPolicy);
        assert!(g.allows("publish", &User(1), &Post(9)));
        assert!(g.denies("publish", &User(2), &Post(9)));
        assert!(g.allows("update", &User(3), &Post(3)));
        assert!(g.denies("delete", &User(3), &Post(3)));
        assert!(g.authorize("unknown", &User(1), &Post(1)).is_err());
    }
}
