use laxus::testing::TestApp;

#[tokio::test]
async fn post_test() {
    let t = TestApp::with_database(blog::app()).await;
    t.get("/").await.assert_ok();
}
