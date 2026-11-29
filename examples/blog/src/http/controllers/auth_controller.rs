use laxus::prelude::*;

use crate::http::requests::auth_requests::{LoginRequest, RegisterRequest};
use crate::mail::welcome_mail::WelcomeMail;
use crate::models::{Post, User};

pub async fn show_login(views: Views) -> Result<Html<String>> {
    views.render("auth.login", context! {})
}

pub async fn login(auth: Auth, Valid(input): Valid<LoginRequest>) -> Result<Redirect> {
    if auth
        .attempt::<User>(&input.email, &input.password)
        .await?
        .is_some()
    {
        return Ok(Redirect::to_route("dashboard"));
    }
    let mut errors = ValidationErrors::new();
    errors.add("email", "These credentials do not match our records.");
    Ok(Redirect::back()
        .with_errors(errors)
        .with_input(laxus::serde_json::json!({ "email": input.email })))
}

pub async fn show_register(views: Views) -> Result<Html<String>> {
    views.render("auth.register", context! {})
}

pub async fn register(
    app: Application,
    auth: Auth,
    db: Db,
    Valid(input): Valid<RegisterRequest>,
) -> Result<Redirect> {
    let user = User::create(
        &db,
        User {
            name: input.name,
            email: input.email,
            password: Hash::make(&input.password)?,
            ..Default::default()
        },
    )
    .await?;
    auth.login_user(&user)?;
    app.mail()
        .queue(
            &app,
            &[&user.email],
            &WelcomeMail {
                name: user.name.clone(),
            },
        )
        .await?;
    super::verification_controller::send_verification(&app, &user).await?;
    Ok(Redirect::to_route("dashboard").with("status", "Welcome aboard!"))
}

pub async fn logout(auth: Auth) -> Result<Redirect> {
    auth.logout()?;
    Ok(Redirect::to_route("home"))
}

pub async fn dashboard(db: Db, auth: Auth, views: Views) -> Result<Html<String>> {
    let user: User = auth.user_or_fail().await?;
    let posts = Post::query(&db)
        .where_("user_id", user.id)
        .latest()
        .get()
        .await?;
    views.render("dashboard", context! { user, posts })
}
