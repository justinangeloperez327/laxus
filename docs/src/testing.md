# Testing

```rust,ignore
use laxus::testing::TestApp;
use serde_json::json;

#[tokio::test]
async fn creating_a_post() {
    let t = TestApp::with_database(blog::app()).await;   // fresh in-memory DB + migrations
    let user = User::factory().create_one(&t.db()).await.unwrap();
    t.acting_as(user.id).await;

    t.post("/posts", &[("title", "Hi")]).await.assert_redirect(None);
    t.assert_session_has_errors(&["title", "body"]).await;

    t.post("/posts", &[("title", "Hello"), ("body", "A real body")]).await.assert_redirect(Some("/posts/1"));
    t.assert_database_has("posts", &[("title", "Hello".into())]).await;

    t.get("/posts/1").await.assert_ok().assert_see("Hello");
    t.post_json("/api/posts", json!({})).await.assert_json_validation_errors(&["title"]);
}
```

`TestApp` applies test settings (in-memory SQLite, memory sessions and cache,
sync queue, array mailer, CSRF off) and keeps a cookie jar between requests.

- Requests: `get`, `get_json`, `post`, `put`, `patch`, `delete` (forms),
  `post_json`, `put_json`, `patch_json`, `delete_json`,
  `post_multipart(uri, fields, files)`, `send(request)`.
- Response assertions: `assert_status`, `assert_ok`, `assert_created`,
  `assert_no_content`, `assert_not_found`, `assert_unauthorized`,
  `assert_forbidden`, `assert_unprocessable`, `assert_redirect`, `assert_see`,
  `assert_dont_see`, `assert_header`, `assert_json_path("data.0.id", json!(1))`,
  `assert_json_validation_errors`; plus `json()`, `text()`, `header()`.
- State: `acting_as(id)`, `session()`, `assert_session_has`,
  `assert_session_has_errors`, `assert_database_has`, `assert_database_missing`,
  `assert_database_count`.
- Fakes: `app.mail().fake()` (then `.sent()`), `app.queue().fake()` (then
  `app.queue().pushed::<Job>()`), `app.events().fake()` (then
  `.assert_dispatched::<Event>()`).

To run against a real database, set `LAXUS_TEST_DATABASE_URL` (for example
`postgres://user:pass@localhost/app_test`), enable the driver feature, and use
`--test-threads=1`. Each `with_database` drops and recreates the tables.
The framework's own Redis tests use `LAXUS_TEST_REDIS_URL`.
