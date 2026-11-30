//! Email verification.

#[allow(unused_imports)]
use super::*;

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
