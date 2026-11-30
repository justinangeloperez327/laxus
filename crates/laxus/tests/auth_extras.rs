//! Password reset tokens and email verification.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use laxus::auth::{
    CreatePasswordResetTokensTable, PasswordBroker, email_hash, mark_email_verified,
    verification_url,
};
use laxus::prelude::*;
use laxus::testing::TestApp;

struct Users;

#[async_trait]
impl Migration for Users {
    fn name(&self) -> &str {
        "0001_users"
    }
    async fn up(&self, s: &Schema) -> Result<()> {
        s.create("users", |t| {
            t.id();
            t.string("email").unique();
            t.string("password");
            t.timestamp("email_verified_at").nullable();
        })
        .await
    }
    async fn down(&self, s: &Schema) -> Result<()> {
        s.drop_if_exists("users").await
    }
}

async fn app() -> TestApp {
    let builder = Application::builder()
        .without_env()
        .set("app.url", "http://localhost")
        .migration(Users)
        .migration(CreatePasswordResetTokensTable)
        .routes(|r| {
            r.get("/email/verify", || async { "please verify" })
                .name("verification.notice");
            r.get(
                "/email/verify/{id}/{hash}",
                |app: Application, auth: Auth, Path((id, hash)): Path<(i64, String)>| async move {
                    let db = app.db()?;
                    let email: String = db
                        .table("users")
                        .where_("id", id)
                        .value("email")
                        .await?
                        .map(|v| v.to_string())
                        .unwrap_or_default();
                    if auth.id() != Some(id) || hash != email_hash(&email) {
                        return Err(Error::Forbidden);
                    }
                    mark_email_verified(&app, id).await?;
                    Ok("verified")
                },
            )
            .name("verification.verify")
            .middleware(["auth", "signed"]);
            r.get("/secret", || async { "secret" })
                .middleware(["auth", "verified"]);
        })
        .api_routes(|r| {
            r.get("/secret", || async { "secret" })
                .middleware(["auth", "verified"]);
        });
    TestApp::with_database(builder).await
}

#[tokio::test]
async fn reset_tokens() {
    let t = app().await;
    let db = t.db();
    db.table("users")
        .insert([
            ("email", "a@example.com"),
            ("password", &Hash::make("old").unwrap()),
        ])
        .await
        .unwrap();

    let token = PasswordBroker::create_token(&db, "a@example.com")
        .await
        .unwrap();
    assert!(
        PasswordBroker::token_valid(&db, "a@example.com", &token, 60)
            .await
            .unwrap()
    );
    assert!(
        !PasswordBroker::token_valid(&db, "a@example.com", "wrong", 60)
            .await
            .unwrap()
    );
    assert!(
        !PasswordBroker::token_valid(&db, "b@example.com", &token, 60)
            .await
            .unwrap()
    );
    // tokens are stored hashed
    let stored = db
        .table("password_reset_tokens")
        .value("token")
        .await
        .unwrap()
        .unwrap()
        .to_string();
    assert_ne!(stored, token);

    // a new token replaces the old one
    let token2 = PasswordBroker::create_token(&db, "a@example.com")
        .await
        .unwrap();
    assert!(
        !PasswordBroker::token_valid(&db, "a@example.com", &token, 60)
            .await
            .unwrap()
    );

    // expiry
    db.table("password_reset_tokens")
        .update([("created_at", 0)])
        .await
        .unwrap();
    assert!(
        !PasswordBroker::reset(t.app(), "a@example.com", &token2, "new-password")
            .await
            .unwrap()
    );

    let token3 = PasswordBroker::create_token(&db, "a@example.com")
        .await
        .unwrap();
    assert!(
        PasswordBroker::reset(t.app(), "a@example.com", &token3, "new-password")
            .await
            .unwrap()
    );
    let hash = db
        .table("users")
        .value("password")
        .await
        .unwrap()
        .unwrap()
        .to_string();
    assert!(Hash::check("new-password", &hash));
    // single use
    assert!(
        !PasswordBroker::reset(t.app(), "a@example.com", &token3, "again")
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn email_verification() {
    let t = app().await;
    let db = t.db();
    let id = db
        .table("users")
        .insert_get_id([("email", "a@example.com"), ("password", "x")], "id")
        .await
        .unwrap();
    t.acting_as(id).await;

    t.get("/secret")
        .await
        .assert_redirect(Some("/email/verify"));
    t.get_json("/api/secret").await.assert_forbidden();

    let url = verification_url(t.app(), id, "a@example.com").unwrap();
    let path = url.trim_start_matches("http://localhost");
    t.get(&path.replace("signature=", "signature=x"))
        .await
        .assert_forbidden(); // tampered
    t.get(path).await.assert_ok().assert_see("verified");
    t.get("/secret").await.assert_ok().assert_see("secret");
}
