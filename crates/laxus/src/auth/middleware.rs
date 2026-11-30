//! The `auth` and `guest` middleware.

#[allow(unused_imports)]
use super::*;

pub(super) fn bearer(req: &Request) -> Option<String> {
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
