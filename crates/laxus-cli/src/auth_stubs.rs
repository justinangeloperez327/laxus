//! Files written by `laxus make:auth`.

pub const ROUTES: &str = r#"use laxus::prelude::*;

use crate::http::controllers::{auth_controller, password_controller, verification_controller};

/// Authentication routes (installed by `laxus make:auth`).
pub fn routes(r: &mut Router) {
    r.middleware(["guest"]).group(|r| {
        r.get("/login", auth_controller::show_login).name("login");
        r.post("/login", auth_controller::login).middleware(["throttle:10,1"]);
        r.get("/register", auth_controller::show_register).name("register");
        r.post("/register", auth_controller::register);
        r.get("/forgot-password", password_controller::show_forgot).name("password.request");
        r.post("/forgot-password", password_controller::send_link).name("password.email").middleware(["throttle:6,1"]);
        r.get("/reset-password/{token}", password_controller::show_reset).name("password.reset");
        r.post("/reset-password", password_controller::reset).name("password.store");
    });

    r.middleware(["auth"]).group(|r| {
        r.post("/logout", auth_controller::logout).name("logout");
        r.get("/email/verify", verification_controller::notice).name("verification.notice");
        r.get("/email/verify/{id}/{hash}", verification_controller::verify)
            .name("verification.verify")
            .middleware(["signed", "throttle:6,1"]);
        r.post("/email/verification-notification", verification_controller::resend)
            .name("verification.send")
            .middleware(["throttle:6,1"]);
    });

    r.middleware(["auth", "verified"]).group(|r| {
        r.get("/dashboard", auth_controller::dashboard).name("dashboard");
    });
}
"#;

pub const CONTROLLER: &str = r#"use laxus::prelude::*;

use crate::http::requests::auth_requests::{LoginRequest, RegisterRequest};
use crate::models::User;

pub async fn show_login(views: Views) -> Result<Html<String>> {
    views.render("auth.login", context! {})
}

pub async fn login(auth: Auth, Valid(input): Valid<LoginRequest>) -> Result<Redirect> {
    if auth.attempt::<User>(&input.email, &input.password).await?.is_some() {
        return Ok(Redirect::to_route("dashboard"));
    }
    let mut errors = ValidationErrors::new();
    errors.add("email", "These credentials do not match our records.");
    Ok(Redirect::back().with_errors(errors).with_input(laxus::serde_json::json!({ "email": input.email })))
}

pub async fn show_register(views: Views) -> Result<Html<String>> {
    views.render("auth.register", context! {})
}

pub async fn register(app: Application, auth: Auth, db: Db, Valid(input): Valid<RegisterRequest>) -> Result<Redirect> {
    let user = User::create(
        &db,
        User { name: input.name, email: input.email, password: Hash::make(&input.password)?, ..Default::default() },
    )
    .await?;
    auth.login_user(&user)?;
    super::verification_controller::send_verification(&app, &user).await?;
    Ok(Redirect::to_route("dashboard").with("status", "Welcome aboard!"))
}

pub async fn logout(auth: Auth) -> Result<Redirect> {
    auth.logout()?;
    Ok(Redirect::to_route("home"))
}

pub async fn dashboard(auth: Auth, views: Views) -> Result<Html<String>> {
    let user: User = auth.user_or_fail().await?;
    views.render("dashboard", context! { user })
}
"#;

pub const PASSWORD_CONTROLLER: &str = r#"use laxus::auth::PasswordBroker;
use laxus::prelude::*;

use crate::http::requests::password_requests::{ForgotPasswordRequest, ResetPasswordRequest};
use crate::mail::auth_mail::ResetPasswordMail;
use crate::models::User;

const SENT: &str = "If that email address is registered, we've sent a password reset link.";

pub async fn show_forgot(views: Views) -> Result<Html<String>> {
    views.render("auth.forgot_password", context! {})
}

/// Always answers the same way so the form can't be used to discover accounts.
pub async fn send_link(app: Application, db: Db, Valid(input): Valid<ForgotPasswordRequest>) -> Result<Redirect> {
    if let Some(user) = User::query(&db).where_("email", input.email.as_str()).first().await? {
        let token = PasswordBroker::create_token(&db, &user.email).await?;
        let path = app.route_url("password.reset", &[("token", token), ("email", user.email.clone())])?;
        let mail = ResetPasswordMail { name: user.name.clone(), url: app.url(&path) };
        app.mail().queue(&app, &[&user.email], &mail).await?;
    }
    Ok(Redirect::back().with("status", SENT))
}

#[derive(Deserialize)]
pub struct ResetQuery {
    pub email: Option<String>,
}

pub async fn show_reset(views: Views, Path(token): Path<String>, Query(q): Query<ResetQuery>) -> Result<Html<String>> {
    views.render("auth.reset_password", context! { token, email => q.email.unwrap_or_default() })
}

pub async fn reset(app: Application, Valid(input): Valid<ResetPasswordRequest>) -> Result<Redirect> {
    if PasswordBroker::reset(&app, &input.email, &input.token, &input.password).await? {
        return Ok(Redirect::to_route("login").with("status", "Your password has been reset. You can log in now."));
    }
    let mut errors = ValidationErrors::new();
    errors.add("email", "This password reset link is invalid or has expired.");
    Ok(Redirect::back().with_errors(errors).with_input(laxus::serde_json::json!({ "email": input.email })))
}
"#;

pub const VERIFICATION_CONTROLLER: &str = r#"use laxus::auth::{email_hash, mark_email_verified, verification_url};
use laxus::prelude::*;

use crate::mail::auth_mail::VerifyEmailMail;
use crate::models::User;

/// Emails a signed verification link to `user`.
pub async fn send_verification(app: &Application, user: &User) -> Result<()> {
    let url = verification_url(app, user.id, &user.email)?;
    app.mail().queue(app, &[&user.email], &VerifyEmailMail { name: user.name.clone(), url }).await
}

pub async fn notice(auth: Auth, views: Views) -> Result<Response> {
    let user: User = auth.user_or_fail().await?;
    if user.email_verified_at.is_some() {
        return Ok(Redirect::to_route("dashboard").into_response());
    }
    Ok(views.render("auth.verify_email", context! { user })?.into_response())
}

pub async fn verify(app: Application, auth: Auth, Path((id, hash)): Path<(i64, String)>) -> Result<Redirect> {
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
    Ok(Redirect::back().with("status", "A new verification link has been sent to your email address."))
}
"#;

pub const REQUESTS: &str = r#"use laxus::prelude::*;

#[derive(Debug, Deserialize, Validate)]
pub struct LoginRequest {
    #[validate(required, email)]
    pub email: String,
    #[validate(required)]
    pub password: String,
}

#[derive(Debug, Deserialize, Validate)]
pub struct RegisterRequest {
    #[validate(required, max = 255)]
    pub name: String,
    #[validate(required, email, max = 255, unique = "users,email")]
    pub email: String,
    #[validate(required, min = 8, confirmed)]
    pub password: String,
}
"#;

pub const PASSWORD_REQUESTS: &str = r#"use laxus::prelude::*;

#[derive(Debug, Deserialize, Validate)]
pub struct ForgotPasswordRequest {
    #[validate(required, email)]
    pub email: String,
}

#[derive(Debug, Deserialize, Validate)]
pub struct ResetPasswordRequest {
    #[validate(required)]
    pub token: String,
    #[validate(required, email)]
    pub email: String,
    #[validate(required, min = 8, confirmed)]
    pub password: String,
}
"#;

pub const MAIL: &str = r#"use laxus::prelude::*;

/// Sent after registration and from "resend verification email".
pub struct VerifyEmailMail {
    pub name: String,
    pub url: String,
}

impl Mailable for VerifyEmailMail {
    fn subject(&self) -> String {
        "Verify your email address".into()
    }

    fn view(&self) -> Option<(&str, laxus::minijinja::Value)> {
        Some(("mail.verify_email", context! { name => self.name.clone(), url => self.url.clone() }))
    }
}

/// Sent from "forgot password".
pub struct ResetPasswordMail {
    pub name: String,
    pub url: String,
}

impl Mailable for ResetPasswordMail {
    fn subject(&self) -> String {
        "Reset your password".into()
    }

    fn view(&self) -> Option<(&str, laxus::minijinja::Value)> {
        Some(("mail.reset_password", context! { name => self.name.clone(), url => self.url.clone() }))
    }
}
"#;

pub const VERIFY_MAIL_VIEW: &str = r#"<p>Hello {{ name }},</p>
<p>Please confirm your email address for {{ config('app.name') }}:</p>
<p><a href="{{ url }}">Verify email address</a></p>
<p>If you didn't create an account, you can ignore this email.</p>
"#;

pub const RESET_MAIL_VIEW: &str = r#"<p>Hello {{ name }},</p>
<p>We received a request to reset your {{ config('app.name') }} password:</p>
<p><a href="{{ url }}">Reset password</a></p>
<p>This link expires in {{ config('auth.passwords.expire') or 60 }} minutes. If you didn't ask for it, you can ignore this email.</p>
"#;

pub const NAV: &str = r#"{% block nav %}
        {% if auth_id %}
            <a href="{{ route('dashboard') }}">Dashboard</a>
            <form method="post" action="{{ route('logout') }}">{{ csrf_field() }}<button class="link" type="submit">Log out</button></form>
        {% else %}
            <a href="{{ route('login') }}">Log in</a>
            <a href="{{ route('register') }}">Register</a>
        {% endif %}
        {% endblock %}"#;

pub const LOGIN_VIEW: &str = r#"{% extends "layouts/app.html" %}

{% block title %}Log in{% endblock %}

{% block content %}
<div class="card">
    <h1>Log in</h1>
    <form method="post" action="{{ route('login') }}">
        {{ csrf_field() }}
        <label for="email">Email</label>
        <input id="email" name="email" type="email" value="{{ old('email') }}" autocomplete="email" required>
        {% if error('email') %}<div class="error">{{ error('email') }}</div>{% endif %}

        <label for="password">Password</label>
        <input id="password" name="password" type="password" autocomplete="current-password" required>
        {% if error('password') %}<div class="error">{{ error('password') }}</div>{% endif %}

        <button type="submit">Log in</button>
    </form>
    <p><a href="{{ route('password.request') }}">Forgot your password?</a></p>
    <p>No account? <a href="{{ route('register') }}">Register</a></p>
</div>
{% endblock %}
"#;

pub const REGISTER_VIEW: &str = r#"{% extends "layouts/app.html" %}

{% block title %}Register{% endblock %}

{% block content %}
<div class="card">
    <h1>Create an account</h1>
    <form method="post" action="{{ route('register') }}">
        {{ csrf_field() }}
        <label for="name">Name</label>
        <input id="name" name="name" value="{{ old('name') }}" autocomplete="name" required>
        {% if error('name') %}<div class="error">{{ error('name') }}</div>{% endif %}

        <label for="email">Email</label>
        <input id="email" name="email" type="email" value="{{ old('email') }}" autocomplete="email" required>
        {% if error('email') %}<div class="error">{{ error('email') }}</div>{% endif %}

        <label for="password">Password</label>
        <input id="password" name="password" type="password" autocomplete="new-password" required>
        {% if error('password') %}<div class="error">{{ error('password') }}</div>{% endif %}

        <label for="password_confirmation">Confirm password</label>
        <input id="password_confirmation" name="password_confirmation" type="password" autocomplete="new-password" required>

        <button type="submit">Register</button>
    </form>
    <p>Already registered? <a href="{{ route('login') }}">Log in</a></p>
</div>
{% endblock %}
"#;

pub const FORGOT_VIEW: &str = r#"{% extends "layouts/app.html" %}

{% block title %}Forgot password{% endblock %}

{% block content %}
<div class="card">
    <h1>Forgot your password?</h1>
    <p>Enter your email address and we'll send you a link to choose a new one.</p>
    <form method="post" action="{{ route('password.email') }}">
        {{ csrf_field() }}
        <label for="email">Email</label>
        <input id="email" name="email" type="email" value="{{ old('email') }}" autocomplete="email" required>
        {% if error('email') %}<div class="error">{{ error('email') }}</div>{% endif %}
        <button type="submit">Email reset link</button>
    </form>
</div>
{% endblock %}
"#;

pub const RESET_VIEW: &str = r#"{% extends "layouts/app.html" %}

{% block title %}Reset password{% endblock %}

{% block content %}
<div class="card">
    <h1>Choose a new password</h1>
    <form method="post" action="{{ route('password.store') }}">
        {{ csrf_field() }}
        <input type="hidden" name="token" value="{{ token }}">
        <label for="email">Email</label>
        <input id="email" name="email" type="email" value="{{ old('email', email) }}" autocomplete="email" required>
        {% if error('email') %}<div class="error">{{ error('email') }}</div>{% endif %}

        <label for="password">New password</label>
        <input id="password" name="password" type="password" autocomplete="new-password" required>
        {% if error('password') %}<div class="error">{{ error('password') }}</div>{% endif %}

        <label for="password_confirmation">Confirm password</label>
        <input id="password_confirmation" name="password_confirmation" type="password" autocomplete="new-password" required>

        <button type="submit">Reset password</button>
    </form>
</div>
{% endblock %}
"#;

pub const VERIFY_VIEW: &str = r#"{% extends "layouts/app.html" %}

{% block title %}Verify your email{% endblock %}

{% block content %}
<div class="card">
    <h1>Verify your email address</h1>
    <p>We sent a verification link to <strong>{{ user.email }}</strong>. Click it to finish setting up your account.</p>
    <form method="post" action="{{ route('verification.send') }}">
        {{ csrf_field() }}
        <button type="submit">Resend verification email</button>
    </form>
</div>
{% endblock %}
"#;

pub const DASHBOARD_VIEW: &str = r#"{% extends "layouts/app.html" %}

{% block title %}Dashboard{% endblock %}

{% block content %}
<div class="card">
    <h1>Dashboard</h1>
    <p>You're logged in as <strong>{{ user.name }}</strong> ({{ user.email }}).</p>
</div>
{% endblock %}
"#;

pub const TEST: &str = r#"use laxus::testing::TestApp;

/// The link (path + query) from the most recent email.
fn last_link(outbox: &laxus::mail::ArrayTransport) -> String {
    let html = outbox.sent().last().expect("an email").html.clone().unwrap_or_default();
    let href = html.split("href=\"").nth(1).expect("a link").split('"').next().unwrap().replace("&#x2f;", "/").replace("&amp;", "&");
    let start = href.find("://").map(|i| i + 3).unwrap_or(0);
    href[start..].find('/').map(|i| href[start + i..].to_string()).unwrap_or(href)
}

#[tokio::test]
async fn register_verify_log_out_and_log_in() {
    let t = TestApp::with_database({{app_crate}}::app()).await;
    let outbox = t.app().mail().fake();

    t.get("/dashboard").await.assert_redirect(Some("/login"));

    t.post("/register", &[("name", "Ada"), ("email", "ada@example.com"), ("password", "short"), ("password_confirmation", "short")])
        .await
        .assert_redirect(None);
    t.assert_session_has_errors(&["password"]).await;

    t.post(
        "/register",
        &[("name", "Ada"), ("email", "ada@example.com"), ("password", "password123"), ("password_confirmation", "password123")],
    )
    .await
    .assert_redirect(Some("/dashboard"));

    // unverified users are sent to the notice page
    t.get("/dashboard").await.assert_redirect(Some("/email/verify"));
    t.get("/email/verify").await.assert_ok().assert_see("ada@example.com");
    assert!(outbox.sent().iter().any(|m| m.subject == "Verify your email address"));

    // a tampered link is rejected; the real one verifies
    let link = last_link(&outbox);
    t.get(&link.replace("signature=", "signature=0")).await.assert_forbidden();
    t.get(&link).await.assert_redirect(Some("/dashboard"));
    t.get("/dashboard").await.assert_ok().assert_see("Ada");

    t.post("/logout", &[]).await.assert_redirect(Some("/"));
    t.get("/dashboard").await.assert_redirect(Some("/login"));

    t.post("/login", &[("email", "ada@example.com"), ("password", "wrong-password")]).await.assert_redirect(None);
    t.assert_session_has_errors(&["email"]).await;
    t.post("/login", &[("email", "ada@example.com"), ("password", "password123")]).await.assert_redirect(Some("/dashboard"));
}

#[tokio::test]
async fn reset_a_forgotten_password() {
    let t = TestApp::with_database({{app_crate}}::app()).await;
    let outbox = t.app().mail().fake();
    t.post("/register", &[("name", "Bo"), ("email", "bo@example.com"), ("password", "password123"), ("password_confirmation", "password123")])
        .await
        .assert_redirect(None);
    t.post("/logout", &[]).await;

    // unknown addresses get the same answer and no email
    let before = outbox.sent().len();
    t.post("/forgot-password", &[("email", "nobody@example.com")]).await.assert_redirect(None);
    t.assert_session_has("status").await;
    assert_eq!(outbox.sent().len(), before);

    t.post("/forgot-password", &[("email", "bo@example.com")]).await.assert_redirect(None);
    assert_eq!(outbox.sent().last().unwrap().subject, "Reset your password");
    let link = last_link(&outbox);
    let token = link.trim_start_matches("/reset-password/").split('?').next().unwrap().to_string();
    t.get(&link).await.assert_ok().assert_see("value=\"bo@example.com\"");

    t.post("/reset-password", &[("token", "bogus"), ("email", "bo@example.com"), ("password", "new-password1"), ("password_confirmation", "new-password1")])
        .await
        .assert_redirect(None);
    t.assert_session_has_errors(&["email"]).await;

    t.post("/reset-password", &[("token", &token), ("email", "bo@example.com"), ("password", "new-password1"), ("password_confirmation", "new-password1")])
        .await
        .assert_redirect(Some("/login"));
    t.post("/login", &[("email", "bo@example.com"), ("password", "password123")]).await.assert_redirect(None);
    t.assert_session_has_errors(&["email"]).await;
    t.post("/login", &[("email", "bo@example.com"), ("password", "new-password1")]).await.assert_redirect(Some("/dashboard"));

    // tokens are single use
    t.post("/logout", &[]).await;
    t.post("/reset-password", &[("token", &token), ("email", "bo@example.com"), ("password", "another-pass1"), ("password_confirmation", "another-pass1")])
        .await
        .assert_redirect(None);
    t.assert_session_has_errors(&["email"]).await;
}
"#;
