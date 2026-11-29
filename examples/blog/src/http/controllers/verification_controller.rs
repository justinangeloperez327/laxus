use laxus::auth::{email_hash, mark_email_verified, verification_url};
use laxus::prelude::*;

use crate::mail::auth_mail::VerifyEmailMail;
use crate::models::User;

/// Emails a signed verification link to `user`.
pub async fn send_verification(app: &Application, user: &User) -> Result<()> {
    let url = verification_url(app, user.id, &user.email)?;
    app.mail()
        .queue(
            app,
            &[&user.email],
            &VerifyEmailMail {
                name: user.name.clone(),
                url,
            },
        )
        .await
}

pub async fn notice(auth: Auth, views: Views) -> Result<Response> {
    let user: User = auth.user_or_fail().await?;
    if user.email_verified_at.is_some() {
        return Ok(Redirect::to_route("dashboard").into_response());
    }
    Ok(views
        .render("auth.verify_email", context! { user })?
        .into_response())
}

pub async fn verify(
    app: Application,
    auth: Auth,
    Path((id, hash)): Path<(i64, String)>,
) -> Result<Redirect> {
    let user: User = auth.user_or_fail().await?;
    if user.id != id || hash != email_hash(&user.email) {
        return Err(Error::Forbidden);
    }
    if user.email_verified_at.is_none() {
        mark_email_verified(&app, user.id).await?;
    }
    Ok(Redirect::to_route("dashboard").with("status", "Your email address is verified."))
}

pub async fn resend(app: Application, auth: Auth) -> Result<Redirect> {
    let user: User = auth.user_or_fail().await?;
    if user.email_verified_at.is_some() {
        return Ok(Redirect::to_route("dashboard"));
    }
    send_verification(&app, &user).await?;
    Ok(Redirect::back().with(
        "status",
        "A new verification link has been sent to your email address.",
    ))
}
