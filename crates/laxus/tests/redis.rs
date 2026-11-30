//! Redis drivers against a real server. Run with:
//! `LAXUS_TEST_REDIS_URL=redis://127.0.0.1:6379 cargo test -p laxus --features redis --test redis`
#![allow(clippy::unwrap_used, clippy::expect_used)]
#![cfg(feature = "redis")]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use laxus::prelude::*;
use laxus::testing::TestApp;

fn redis_url() -> String {
    std::env::var("LAXUS_TEST_REDIS_URL").expect("set LAXUS_TEST_REDIS_URL to run the redis tests")
}

async fn app() -> TestApp {
    let prefix = format!("laxus-test-{}:", uuid_like());
    let builder = Application::builder()
        .without_env()
        .set("redis.url", redis_url())
        .set("redis.prefix", prefix)
        .set("cache.default", "redis")
        .set("session.driver", "redis")
        .set("queue.default", "redis")
        .set("queue.retry_after", 1)
        .routes(|r| {
            r.post(
                "/login/{id}",
                |auth: Auth, Path(id): Path<i64>| async move {
                    auth.login(id)?;
                    Ok::<_, Error>("ok")
                },
            );
            r.get(
                "/whoami",
                |auth: Auth| async move { format!("{:?}", auth.id()) },
            );
        });
    TestApp::new(builder).await
}

fn uuid_like() -> String {
    format!(
        "{:x}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    )
}

#[tokio::test]
async fn cache_store() {
    let t = app().await;
    let cache = t.app().cache();
    assert_eq!(cache.get::<String>("k").await.unwrap(), None);
    cache.put("k", "v", Duration::from_secs(60)).await.unwrap();
    assert_eq!(
        cache.get::<String>("k").await.unwrap().as_deref(),
        Some("v")
    );
    let calls = AtomicUsize::new(0);
    for _ in 0..2 {
        let n: i64 = cache
            .remember("r", Duration::from_secs(60), || async {
                calls.fetch_add(1, Ordering::SeqCst);
                Ok(5)
            })
            .await
            .unwrap();
        assert_eq!(n, 5);
    }
    assert_eq!(calls.load(Ordering::SeqCst), 1);
    cache
        .put("short", &1, Duration::from_secs(1))
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(2100)).await;
    assert!(
        !cache.has("short").await.unwrap(),
        "TTL should expire the key"
    );
    cache.flush().await.unwrap();
    assert!(!cache.has("k").await.unwrap());
}

#[tokio::test]
async fn sessions_persist_across_requests() {
    let t = app().await;
    t.get("/whoami").await.assert_see("None");
    t.post("/login/42", &[]).await.assert_ok();
    t.get("/whoami").await.assert_see("Some(42)");
    assert_eq!(
        t.session().await.get("_auth_id"),
        Some(&serde_json::json!(42))
    );
}

#[derive(Serialize, Deserialize, Clone)]
struct Work {
    fail_times: u32,
    key: String,
}

static RUNS: AtomicUsize = AtomicUsize::new(0);

#[async_trait]
impl Job for Work {
    const NAME: &'static str = "work";
    fn tries(&self) -> u32 {
        2
    }
    fn backoff(&self) -> u64 {
        0
    }
    async fn handle(&self, app: &Application) -> Result<()> {
        RUNS.fetch_add(1, Ordering::SeqCst);
        let attempts = app.cache().increment(&self.key, 1).await?;
        if attempts as u32 <= self.fail_times {
            return Err(Error::msg("try again"));
        }
        Ok(())
    }
}

#[tokio::test]
async fn queue_driver_retries_delays_and_recovers() {
    let t = app().await;
    let app = t.app().clone();
    let q = app.queue();
    q.register::<Work>();

    // succeeds after one retry
    q.dispatch(
        &app,
        Work {
            fail_times: 1,
            key: "a".into(),
        },
    )
    .await
    .unwrap();
    // fails permanently (2 tries)
    q.dispatch(
        &app,
        Work {
            fail_times: 9,
            key: "b".into(),
        },
    )
    .await
    .unwrap();
    // delayed
    q.dispatch_later(
        &app,
        Work {
            fail_times: 0,
            key: "c".into(),
        },
        Duration::from_secs(2),
    )
    .await
    .unwrap();
    assert_eq!(q.driver().size("default").await.unwrap(), 3);

    let processed = q.work(&app, "default", true, Duration::ZERO).await.unwrap();
    assert_eq!(processed, 4, "a twice, b twice; c not yet due");
    assert_eq!(app.cache().get::<i64>("a").await.unwrap(), Some(2));
    assert_eq!(app.cache().get::<i64>("c").await.unwrap(), None);

    tokio::time::sleep(Duration::from_millis(2100)).await;
    assert!(q.work_once(&app, "default").await.unwrap());
    assert_eq!(app.cache().get::<i64>("c").await.unwrap(), Some(1));
    assert_eq!(q.driver().size("default").await.unwrap(), 0);

    // a job whose worker died (popped, never deleted) comes back after retry_after
    let driver = q.driver();
    q.dispatch(
        &app,
        Work {
            fail_times: 0,
            key: "d".into(),
        },
    )
    .await
    .unwrap();
    let crashed = driver.pop("default").await.unwrap().expect("job");
    assert!(
        driver.pop("default").await.unwrap().is_none(),
        "job is reserved"
    );
    tokio::time::sleep(Duration::from_millis(1100)).await;
    let again = driver
        .pop("default")
        .await
        .unwrap()
        .expect("job is released after retry_after");
    assert_eq!(again.payload.uuid, crashed.payload.uuid);
    driver.delete(&again).await.unwrap();
}
