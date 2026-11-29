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

/// The auth guard for the current request.
///
/// ```ignore
/// async fn dashboard(auth: Auth) -> Result<Html<String>> {
///     let user: User = auth.user_or_fail().await?;
///     ...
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
        Ok(user.filter(|u| Hash::check(password, u.password_hash())))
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
        self.checks.write().unwrap().insert(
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
        let checks = self.checks.read().unwrap();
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
