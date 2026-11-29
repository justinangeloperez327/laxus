//! Files written by `laxus make:auth`.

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

pub async fn register(auth: Auth, db: Db, Valid(input): Valid<RegisterRequest>) -> Result<Redirect> {
    let user = User::create(
        &db,
        User { name: input.name, email: input.email, password: Hash::make(&input.password)?, ..Default::default() },
    )
    .await?;
    auth.login_user(&user)?;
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

pub const ROUTES: &str = r#"    r.middleware(["guest"]).group(|r| {
        r.get("/login", crate::http::controllers::auth_controller::show_login).name("login");
        r.post("/login", crate::http::controllers::auth_controller::login).middleware(["throttle:10,1"]);
        r.get("/register", crate::http::controllers::auth_controller::show_register).name("register");
        r.post("/register", crate::http::controllers::auth_controller::register);
    });
    r.middleware(["auth"]).group(|r| {
        r.get("/dashboard", crate::http::controllers::auth_controller::dashboard).name("dashboard");
        r.post("/logout", crate::http::controllers::auth_controller::logout).name("logout");
    });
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

#[tokio::test]
async fn users_can_register_log_out_and_log_in() {
    let t = TestApp::with_database({{app_crate}}::app()).await;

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
    t.get("/dashboard").await.assert_ok().assert_see("Ada");

    t.post("/logout", &[]).await.assert_redirect(Some("/"));
    t.get("/dashboard").await.assert_redirect(Some("/login"));

    t.post("/login", &[("email", "ada@example.com"), ("password", "wrong-password")]).await.assert_redirect(None);
    t.assert_session_has_errors(&["email"]).await;
    t.post("/login", &[("email", "ada@example.com"), ("password", "password123")]).await.assert_redirect(Some("/dashboard"));
}
"#;
