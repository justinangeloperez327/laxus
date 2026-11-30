use blog::models::{Comment, Post, User};
use laxus::db::{Factory, Model};
use laxus::testing::TestApp;
use serde_json::json;

async fn user(t: &TestApp, name: &str) -> User {
    let name = name.to_string();
    User::factory()
        .state(move |u| u.name = name.clone())
        .create_one(&t.db())
        .await
        .unwrap()
}

#[tokio::test]
async fn guests_can_read_but_not_write() {
    let t = TestApp::with_database(blog::app()).await;
    let author = user(&t, "Ada").await;
    let id = author.id;
    Post::factory()
        .count(2)
        .state(move |p| p.user_id = id)
        .create(&t.db())
        .await
        .unwrap();
    Post::factory()
        .state(move |p| {
            p.user_id = id;
            p.title = "Secret draft".into();
            p.published = false;
        })
        .create(&t.db())
        .await
        .unwrap();

    let list = t.get("/posts").await;
    list.assert_ok()
        .assert_see("by Ada")
        .assert_dont_see("Secret draft");
    t.get("/posts/1")
        .await
        .assert_ok()
        .assert_see("Log in</a> to comment");
    t.get("/posts/3").await.assert_not_found();
    t.get("/posts/create").await.assert_redirect(Some("/login"));
    t.post("/posts", &[("title", "Nope"), ("body", "Not allowed here")])
        .await
        .assert_redirect(Some("/login"));
}

#[tokio::test]
async fn authors_create_edit_and_delete_posts() {
    let t = TestApp::with_database(blog::app()).await;
    let ada = user(&t, "Ada").await;
    let outbox = t.app().mail().fake();
    t.acting_as(ada.id).await;

    // validation errors are flashed back with old input
    t.post("/posts", &[("title", "Hi"), ("body", "short")])
        .await
        .assert_redirect(Some("/previous"));
    t.assert_session_has_errors(&["title", "body"]).await;
    t.get("/posts/create")
        .await
        .assert_see("value=\"Hi\"")
        .assert_see("must be at least 3 characters");

    // the cached index is invalidated on create
    t.get("/posts").await.assert_see("No posts yet");
    t.post(
        "/posts",
        &[
            ("title", "Hello, World!"),
            ("body", "My very first post."),
            ("published", "on"),
        ],
    )
    .await
    .assert_redirect(Some("/posts/1"));
    let post = Post::find_or_fail(&t.db(), 1).await.unwrap();
    assert_eq!(post.slug.as_deref(), Some("hello-world-1"));
    t.get("/posts/1")
        .await
        .assert_see("Post created.")
        .assert_see("Hello, World!")
        .assert_see("Edit");
    t.get("/posts").await.assert_see("Hello, World!");

    // publishing fired the event → queued (sync) mail to the author
    let sent = outbox.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].to, vec![ada.email.clone()]);
    assert!(sent[0].subject.contains("Hello, World!"));

    // update via method spoofing
    t.post(
        "/posts/1",
        &[
            ("_method", "PUT"),
            ("title", "Hello again"),
            ("body", "Edited body text."),
        ],
    )
    .await
    .assert_redirect(Some("/posts/1"));
    let post = Post::find_or_fail(&t.db(), 1).await.unwrap();
    assert_eq!(
        (post.title.as_str(), post.published),
        ("Hello again", false)
    );

    // another user can't edit or delete
    let bob = user(&t, "Bob").await;
    t.acting_as(bob.id).await;
    t.get("/posts/1/edit").await.assert_forbidden();
    t.get("/posts/1").await.assert_not_found(); // draft, not bob's
    t.delete("/posts/1").await.assert_forbidden();

    t.acting_as(ada.id).await;
    t.get("/dashboard")
        .await
        .assert_see("Hello again")
        .assert_see("(draft)");
    t.delete("/posts/1").await.assert_redirect(Some("/posts"));
    t.assert_database_count("posts", 0).await;
}

#[tokio::test]
async fn users_comment_on_published_posts() {
    let t = TestApp::with_database(blog::app()).await;
    let ada = user(&t, "Ada").await;
    let id = ada.id;
    Post::factory()
        .state(move |p| p.user_id = id)
        .create(&t.db())
        .await
        .unwrap();
    let bob = user(&t, "Bob").await;
    t.acting_as(bob.id).await;

    t.post("/posts/1/comments", &[("body", "")])
        .await
        .assert_redirect(None);
    t.assert_session_has_errors(&["body"]).await;
    t.post("/posts/1/comments", &[("body", "Great read!")])
        .await
        .assert_redirect(Some("/posts/1"));
    t.get("/posts/1")
        .await
        .assert_see("Comments (1)")
        .assert_see("Bob")
        .assert_see("Great read!");
    assert_eq!(Comment::query(&t.db()).count().await.unwrap(), 1);
}

#[tokio::test]
async fn json_api_with_tokens() {
    let t = TestApp::with_database(blog::app()).await;
    let ada = user(&t, "Ada").await;

    t.post_json(
        "/api/tokens",
        json!({ "email": ada.email, "password": "wrong" }),
    )
    .await
    .assert_unauthorized();
    t.post_json("/api/tokens", json!({ "email": "not-an-email" }))
        .await
        .assert_json_validation_errors(&["email", "password"]);
    let res = t
        .post_json(
            "/api/tokens",
            json!({ "email": ada.email, "password": "password" }),
        )
        .await;
    res.assert_created();
    let token = res.json::<serde_json::Value>()["token"]
        .as_str()
        .unwrap()
        .to_string();

    let req = |method: &str, uri: &str, body: serde_json::Value| {
        laxus::axum::http::Request::builder()
            .method(method)
            .uri(uri)
            .header("authorization", format!("Bearer {token}"))
            .header("content-type", "application/json")
            .header("accept", "application/json")
            .body(laxus::axum::body::Body::from(body.to_string()))
            .unwrap()
    };
    t.get_json("/api/me").await.assert_unauthorized();
    t.send(req("GET", "/api/me", json!({})))
        .await
        .assert_ok()
        .assert_json_path("name", json!("Ada"));
    assert!(
        t.send(req("GET", "/api/me", json!({})))
            .await
            .json::<serde_json::Value>()
            .get("password")
            .is_none()
    );

    t.send(req("POST", "/api/posts", json!({ "title": "x" })))
        .await
        .assert_json_validation_errors(&["title", "body"]);
    t.send(req(
        "POST",
        "/api/posts",
        json!({ "title": "From the API", "body": "Posted with a token.", "published": true }),
    ))
    .await
    .assert_created()
    .assert_json_path("data.slug", json!("from-the-api-1"));

    t.get_json("/api/posts")
        .await
        .assert_ok()
        .assert_json_path("meta.total", json!(1))
        .assert_json_path("data.0.title", json!("From the API"));
    t.get_json("/api/posts/1").await.assert_ok();
    t.get_json("/api/posts/99").await.assert_not_found();
}

#[tokio::test]
async fn admin_area_and_console() {
    let t = TestApp::with_database(blog::app()).await;
    let admin = user(&t, "Admin").await;
    let other = user(&t, "Other").await;
    t.acting_as(other.id).await;
    t.get("/admin").await.assert_forbidden();
    t.acting_as(admin.id).await;
    t.get("/admin")
        .await
        .assert_ok()
        .assert_see("2 users · 0 posts · 0 comments");

    // seeders and console commands run against the same app
    laxus::console::call(t.app(), "db:seed").await.unwrap();
    assert!(Post::query(&t.db()).count().await.unwrap() >= 9);
    laxus::console::call(t.app(), "digest:send --limit 2")
        .await
        .unwrap();
    let schedule = t.app().schedule();
    assert!(
        schedule
            .tasks()
            .iter()
            .any(|task| task.description == "Daily digest")
    );
}

#[tokio::test]
async fn registration_sends_welcome_mail() {
    let t = TestApp::with_database(blog::app()).await;
    let outbox = t.app().mail().fake();
    t.post(
        "/register",
        &[
            ("name", "Cy"),
            ("email", "cy@example.com"),
            ("password", "password123"),
            ("password_confirmation", "password123"),
        ],
    )
    .await
    .assert_redirect(Some("/dashboard"));
    let sent = outbox.sent();
    assert_eq!(sent[0].subject, "Welcome, Cy!");
    assert!(
        sent[0]
            .html
            .as_ref()
            .unwrap()
            .contains("Thanks for joining")
    );
}
