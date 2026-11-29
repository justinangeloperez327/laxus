use laxus::testing::TestApp;
use serde_json::json;

#[tokio::test]
async fn home_page_loads() {
    let t = TestApp::with_database(blog::app()).await;
    t.get("/")
        .await
        .assert_ok()
        .assert_see("Your Laxus application is ready.");
}

#[tokio::test]
async fn health_check() {
    let t = TestApp::new(blog::app()).await;
    t.get_json("/api/health")
        .await
        .assert_ok()
        .assert_json_path("status", json!("ok"));
}

#[tokio::test]
async fn missing_pages_return_404() {
    let t = TestApp::new(blog::app()).await;
    t.get("/does-not-exist")
        .await
        .assert_not_found()
        .assert_see("could not be found");
}
