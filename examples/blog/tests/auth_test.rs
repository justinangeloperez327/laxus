use laxus::testing::TestApp;

#[tokio::test]
async fn users_can_register_log_out_and_log_in() {
    let t = TestApp::with_database(blog::app()).await;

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
