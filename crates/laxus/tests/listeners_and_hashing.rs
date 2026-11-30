//! Queued event listeners and bcrypt password hashes.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use laxus::prelude::*;
use laxus::testing::TestApp;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct OrderShipped {
    order_id: i64,
}

struct RecordShipment;

#[async_trait]
impl Listener<OrderShipped> for RecordShipment {
    async fn handle(&self, event: &OrderShipped, app: &Application) -> Result<()> {
        app.cache()
            .increment(&format!("shipped:{}", event.order_id), 1)
            .await?;
        Ok(())
    }
}

struct Boot;

#[async_trait]
impl ServiceProvider for Boot {
    async fn boot(&self, app: &Application) -> Result<()> {
        app.listen_queued::<OrderShipped, _>(RecordShipment);
        Ok(())
    }
}

async fn app(queue: &str) -> TestApp {
    TestApp::new(
        Application::builder()
            .without_env()
            .set("queue.default", queue)
            .provider(Boot),
    )
    .await
}

#[tokio::test]
async fn queued_listeners_run_on_the_worker() {
    let t = app("memory").await;
    let app = t.app().clone();
    app.dispatch(OrderShipped { order_id: 7 }).await.unwrap();
    // nothing ran yet: the event was serialized onto the queue
    assert_eq!(app.cache().get::<i64>("shipped:7").await.unwrap(), None);
    assert_eq!(app.queue().driver().size("default").await.unwrap(), 1);

    let processed = app
        .queue()
        .work(&app, "default", true, Duration::ZERO)
        .await
        .unwrap();
    assert_eq!(processed, 1);
    assert_eq!(app.cache().get::<i64>("shipped:7").await.unwrap(), Some(1));
}

#[tokio::test]
async fn queued_listeners_run_inline_with_the_sync_driver() {
    let t = app("sync").await;
    t.app()
        .dispatch(OrderShipped { order_id: 9 })
        .await
        .unwrap();
    assert_eq!(
        t.app().cache().get::<i64>("shipped:9").await.unwrap(),
        Some(1)
    );
}

#[test]
fn bcrypt_hashes_from_laravel_verify() {
    // Laravel stores `$2y$` bcrypt hashes.
    let laravel = bcrypt::hash_with_result("secret-password", 4)
        .unwrap()
        .format_for_version(bcrypt::Version::TwoY);
    assert!(laravel.starts_with("$2y$"));
    assert!(Hash::check("secret-password", &laravel));
    assert!(!Hash::check("wrong", &laravel));
    assert!(Hash::needs_rehash(&laravel));

    let fresh = Hash::make("secret-password").unwrap();
    assert!(Hash::check("secret-password", &fresh));
    assert!(!Hash::needs_rehash(&fresh));
    assert!(!Hash::check("x", "not a hash"));
}
