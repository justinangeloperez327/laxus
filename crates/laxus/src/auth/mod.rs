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

mod gate;
mod middleware;
mod passwords;
mod tokens;
mod verification;

#[allow(unused_imports)]
pub use gate::*;
#[allow(unused_imports)]
pub use middleware::*;
#[allow(unused_imports)]
pub use passwords::*;
#[allow(unused_imports)]
pub use tokens::*;
#[allow(unused_imports)]
pub use verification::*;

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
