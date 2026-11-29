use laxus::auth::PasswordBroker;
use laxus::prelude::*;

use crate::http::requests::password_requests::{ForgotPasswordRequest, ResetPasswordRequest};
use crate::mail::auth_mail::ResetPasswordMail;
use crate::models::User;

const SENT: &str = "If that email address is registered, we've sent a password reset link.";

pub async fn show_forgot(views: Views) -> Result<Html<String>> {
    views.render("auth.forgot_password", context! {})
}

/// Always answers the same way so the form can't be used to discover accounts.
pub async fn send_link(
    app: Application,
    db: Db,
    Valid(input): Valid<ForgotPasswordRequest>,
) -> Result<Redirect> {
    if let Some(user) = User::query(&db)
        .where_("email", input.email.as_str())
        .first()
        .await?
    {
        let token = PasswordBroker::create_token(&db, &user.email).await?;
        let path = app.route_url(
            "password.reset",
            &[("token", token), ("email", user.email.clone())],
        )?;
        let mail = ResetPasswordMail {
            name: user.name.clone(),
            url: app.url(&path),
        };
        app.mail().queue(&app, &[&user.email], &mail).await?;
    }
    Ok(Redirect::back().with("status", SENT))
}

#[derive(Deserialize)]
pub struct ResetQuery {
    pub email: Option<String>,
}

pub async fn show_reset(
    views: Views,
    Path(token): Path<String>,
    Query(q): Query<ResetQuery>,
) -> Result<Html<String>> {
    views.render(
        "auth.reset_password",
        context! { token, email => q.email.unwrap_or_default() },
    )
}

pub async fn reset(
    app: Application,
    Valid(input): Valid<ResetPasswordRequest>,
) -> Result<Redirect> {
    if PasswordBroker::reset(&app, &input.email, &input.token, &input.password).await? {
        return Ok(Redirect::to_route("login").with(
            "status",
            "Your password has been reset. You can log in now.",
        ));
    }
    let mut errors = ValidationErrors::new();
    errors.add(
        "email",
        "This password reset link is invalid or has expired.",
    );
    Ok(Redirect::back()
        .with_errors(errors)
        .with_input(laxus::serde_json::json!({ "email": input.email })))
}
