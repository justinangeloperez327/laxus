use laxus::testing::TestApp;

/// The link (path + query) from the most recent email.
fn last_link(outbox: &laxus::mail::ArrayTransport) -> String {
    let html = outbox
        .sent()
        .last()
        .expect("an email")
        .html
        .clone()
        .unwrap_or_default();
    let href = html
        .split("href=\"")
        .nth(1)
        .expect("a link")
        .split('"')
        .next()
        .unwrap()
        .replace("&#x2f;", "/")
        .replace("&amp;", "&");
    let start = href.find("://").map(|i| i + 3).unwrap_or(0);
    href[start..]
        .find('/')
        .map(|i| href[start + i..].to_string())
        .unwrap_or(href)
}

#[tokio::test]
async fn register_verify_log_out_and_log_in() {
    let t = TestApp::with_database(blog::app()).await;
    let outbox = t.app().mail().fake();

    t.get("/dashboard").await.assert_redirect(Some("/login"));

    t.post(
        "/register",
        &[
            ("name", "Ada"),
            ("email", "ada@example.com"),
            ("password", "short"),
            ("password_confirmation", "short"),
        ],
    )
    .await
    .assert_redirect(None);
    t.assert_session_has_errors(&["password"]).await;

    t.post(
        "/register",
        &[
            ("name", "Ada"),
            ("email", "ada@example.com"),
            ("password", "password123"),
            ("password_confirmation", "password123"),
        ],
    )
    .await
    .assert_redirect(Some("/dashboard"));

    // unverified users are sent to the notice page
    t.get("/dashboard")
        .await
        .assert_redirect(Some("/email/verify"));
    t.get("/email/verify")
        .await
        .assert_ok()
        .assert_see("ada@example.com");
    assert!(
        outbox
            .sent()
            .iter()
            .any(|m| m.subject == "Verify your email address")
    );

    // a tampered link is rejected; the real one verifies
    let link = last_link(&outbox);
    t.get(&link.replace("signature=", "signature=0"))
        .await
        .assert_forbidden();
    t.get(&link).await.assert_redirect(Some("/dashboard"));
    t.get("/dashboard").await.assert_ok().assert_see("Ada");

    t.post("/logout", &[]).await.assert_redirect(Some("/"));
    t.get("/dashboard").await.assert_redirect(Some("/login"));

    t.post(
        "/login",
        &[("email", "ada@example.com"), ("password", "wrong-password")],
    )
    .await
    .assert_redirect(None);
    t.assert_session_has_errors(&["email"]).await;
    t.post(
        "/login",
        &[("email", "ada@example.com"), ("password", "password123")],
    )
    .await
    .assert_redirect(Some("/dashboard"));
}

#[tokio::test]
async fn reset_a_forgotten_password() {
    let t = TestApp::with_database(blog::app()).await;
    let outbox = t.app().mail().fake();
    t.post(
        "/register",
        &[
            ("name", "Bo"),
            ("email", "bo@example.com"),
            ("password", "password123"),
            ("password_confirmation", "password123"),
        ],
    )
    .await
    .assert_redirect(None);
    t.post("/logout", &[]).await;

    // unknown addresses get the same answer and no email
    let before = outbox.sent().len();
    t.post("/forgot-password", &[("email", "nobody@example.com")])
        .await
        .assert_redirect(None);
    t.assert_session_has("status").await;
    assert_eq!(outbox.sent().len(), before);

    t.post("/forgot-password", &[("email", "bo@example.com")])
        .await
        .assert_redirect(None);
    assert_eq!(outbox.sent().last().unwrap().subject, "Reset your password");
    let link = last_link(&outbox);
    let token = link
        .trim_start_matches("/reset-password/")
        .split('?')
        .next()
        .unwrap()
        .to_string();
    t.get(&link)
        .await
        .assert_ok()
        .assert_see("value=\"bo@example.com\"");

    t.post(
        "/reset-password",
        &[
            ("token", "bogus"),
            ("email", "bo@example.com"),
            ("password", "new-password1"),
            ("password_confirmation", "new-password1"),
        ],
    )
    .await
    .assert_redirect(None);
    t.assert_session_has_errors(&["email"]).await;

    t.post(
        "/reset-password",
        &[
            ("token", &token),
            ("email", "bo@example.com"),
            ("password", "new-password1"),
            ("password_confirmation", "new-password1"),
        ],
    )
    .await
    .assert_redirect(Some("/login"));
    t.post(
        "/login",
        &[("email", "bo@example.com"), ("password", "password123")],
    )
    .await
    .assert_redirect(None);
    t.assert_session_has_errors(&["email"]).await;
    t.post(
        "/login",
        &[("email", "bo@example.com"), ("password", "new-password1")],
    )
    .await
    .assert_redirect(Some("/dashboard"));

    // tokens are single use
    t.post("/logout", &[]).await;
    t.post(
        "/reset-password",
        &[
            ("token", &token),
            ("email", "bo@example.com"),
            ("password", "another-pass1"),
            ("password_confirmation", "another-pass1"),
        ],
    )
    .await
    .assert_redirect(None);
    t.assert_session_has_errors(&["email"]).await;
}
