//! `make:auth`.

#[allow(unused_imports)]
use super::*;

pub(super) fn make_auth(p: &Project) -> Res {
    let created = |rel: &str, text: &str| -> Res {
        if p.path(rel).exists() && !p.force {
            println!("  skipped  {rel} (exists)");
            return Ok(());
        }
        p.create(rel, text)
    };
    let crate_vars = [("app_crate", p.crate_name.as_str())];
    for (module, text) in [
        ("auth_controller", auth_stubs::CONTROLLER),
        ("password_controller", auth_stubs::PASSWORD_CONTROLLER),
        (
            "verification_controller",
            auth_stubs::VERIFICATION_CONTROLLER,
        ),
    ] {
        created(&format!("src/http/controllers/{module}.rs"), text)?;
        p.register("src/http/controllers/mod.rs", &format!("pub mod {module};"))?;
    }
    created("src/http/requests/auth_requests.rs", auth_stubs::REQUESTS)?;
    p.register("src/http/requests/mod.rs", "pub mod auth_requests;")?;
    created(
        "src/http/requests/password_requests.rs",
        auth_stubs::PASSWORD_REQUESTS,
    )?;
    p.register("src/http/requests/mod.rs", "pub mod password_requests;")?;
    created("src/mail/auth_mail.rs", auth_stubs::MAIL)?;
    p.register("src/mail/mod.rs", "pub mod auth_mail;")?;
    created("src/routes/auth.rs", auth_stubs::ROUTES)?;
    p.register("src/routes/mod.rs", "pub mod auth;")?;
    for (rel, text) in [
        ("resources/views/auth/login.html", auth_stubs::LOGIN_VIEW),
        (
            "resources/views/auth/register.html",
            auth_stubs::REGISTER_VIEW,
        ),
        (
            "resources/views/auth/forgot_password.html",
            auth_stubs::FORGOT_VIEW,
        ),
        (
            "resources/views/auth/reset_password.html",
            auth_stubs::RESET_VIEW,
        ),
        (
            "resources/views/auth/verify_email.html",
            auth_stubs::VERIFY_VIEW,
        ),
        ("resources/views/dashboard.html", auth_stubs::DASHBOARD_VIEW),
        (
            "resources/views/mail/verify_email.html",
            auth_stubs::VERIFY_MAIL_VIEW,
        ),
        (
            "resources/views/mail/reset_password.html",
            auth_stubs::RESET_MAIL_VIEW,
        ),
    ] {
        created(rel, text)?;
    }
    created("tests/auth_test.rs", &render(auth_stubs::TEST, &crate_vars))?;

    wire_routes_and_layout(p)?;
    add_auth_schema(p)?;

    println!(
        "\nAuthentication installed: login, registration, logout, password reset and email verification.\n\
         Run `laxus migrate`. Emails use the configured mailer (`log` by default)."
    );
    Ok(())
}

/// Routes in `web.rs` and the navigation in the layout.
fn wire_routes_and_layout(p: &Project) -> Res {
    // Routes: one call in web.rs.
    let routes_path = p.path("src/routes/web.rs");
    let routes = std::fs::read_to_string(&routes_path).map_err(|e| e.to_string())?;
    if routes.contains("routes::auth::routes") {
        println!("  skipped  src/routes/web.rs (auth routes present)");
    } else if routes.contains("// laxus:auth-routes") {
        write(
            &routes_path,
            &routes.replace("// laxus:auth-routes", "crate::routes::auth::routes(r);"),
        )?;
        println!("  updated  src/routes/web.rs");
    } else {
        println!(
            "\nAdd this line to the routes function in src/routes/web.rs:\n\n    crate::routes::auth::routes(r);\n"
        );
    }

    let layout_path = p.path("resources/views/layouts/app.html");
    if let Ok(layout) = std::fs::read_to_string(&layout_path) {
        if layout.contains("{% block nav %}{% endblock %}") {
            write(
                &layout_path,
                &layout.replace("{% block nav %}{% endblock %}", auth_stubs::NAV),
            )?;
            println!("  updated  resources/views/layouts/app.html");
        }
    }
    Ok(())
}

/// The reset-tokens table, `users.email_verified_at`, and the model field.
fn add_auth_schema(p: &Project) -> Res {
    // Database: reset tokens table and users.email_verified_at.
    let migrations = modules_in(&p.path("src/database/migrations"));
    if !migrations
        .iter()
        .any(|(m, _)| m.ends_with("_create_password_reset_tokens_table"))
    {
        make_framework_table(
            p,
            "create_password_reset_tokens_table",
            "laxus::auth::CreatePasswordResetTokensTable",
        )?;
    }
    let users_has_column = migrations.iter().any(|(m, _)| {
        std::fs::read_to_string(p.path(&format!("src/database/migrations/{m}.rs")))
            .is_ok_and(|t| t.contains("\"users\"") && t.contains("email_verified_at"))
    });
    if !users_has_column {
        write_migration(
            p,
            "add_email_verified_at_to_users_table",
            "update",
            "users",
            None,
        )?;
        let newest = modules_in(&p.path("src/database/migrations"))
            .into_iter()
            .map(|(m, _)| m)
            .filter(|m| m.ends_with("_add_email_verified_at_to_users_table"))
            .max();
        if let Some(m) = newest {
            let path = p.path(&format!("src/database/migrations/{m}.rs"));
            let text = std::fs::read_to_string(&path).map_err(|e| e.to_string())?;
            let text = text
                .replacen(
                    "// t.string(\"column\").nullable();\n                let _ = t;",
                    "t.timestamp(\"email_verified_at\").nullable();",
                    1,
                )
                .replacen(
                    "// t.drop_column(\"column\");\n                let _ = t;",
                    "t.drop_column(\"email_verified_at\");",
                    1,
                );
            write(&path, &text)?;
        }
    }
    let model_path = p.path("src/models/user.rs");
    if let Ok(model) = std::fs::read_to_string(&model_path) {
        if !model.contains("email_verified_at") {
            if model.contains("    pub password: String,\n") {
                write(
                    &model_path,
                    &model.replacen(
                        "    pub password: String,\n",
                        "    pub password: String,\n    pub email_verified_at: Option<String>,\n",
                        1,
                    ),
                )?;
                println!("  updated  src/models/user.rs");
            } else {
                println!("\nAdd `pub email_verified_at: Option<String>,` to your User model.");
            }
        }
    }
    Ok(())
}
