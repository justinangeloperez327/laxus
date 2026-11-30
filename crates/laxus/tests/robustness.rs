//! Bounded memory, garbage collection and client-IP handling.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::time::Duration;

use laxus::cache::{CreateCacheTable, FileStore, MemoryStore, Store};
use laxus::http::middleware::{Throttle, client_ip};
use laxus::prelude::*;
use laxus::session::{
    CreateSessionsTable, FileSessionStore, MemorySessionStore, SessionMap, SessionStore,
};
use laxus::testing::TestApp;

fn req(uri: &str, xff: Option<&str>) -> laxus::axum::http::Request<laxus::axum::body::Body> {
    let mut b = laxus::axum::http::Request::builder().uri(uri);
    if let Some(x) = xff {
        b = b.header("x-forwarded-for", x);
    }
    b.body(laxus::axum::body::Body::empty()).unwrap()
}

#[tokio::test]
async fn throttle_memory_is_bounded() {
    let limiter = Arc::new(Throttle::with_max_keys(50));
    let t = TestApp::new(
        Application::builder()
            .without_env()
            .middleware_arc("tight", limiter.clone())
            .routes(|r| {
                r.get("/p/{n}", || async { "ok" })
                    .middleware(["tight:1000,1"]);
            }),
    )
    .await;
    for n in 0..300 {
        t.get(&format!("/p/{n}")).await.assert_ok();
    }
    assert!(
        limiter.tracked() <= 50,
        "tracked {} keys",
        limiter.tracked()
    );
}

#[tokio::test]
async fn forwarded_for_is_ignored_unless_proxy_is_trusted() {
    let routes = |r: &mut Router| {
        r.get("/ip", |req: Request| async move { client_ip(&req) });
        r.get("/limited", || async { "ok" })
            .middleware(["throttle:2,1"]);
    };
    // default: no trusted proxies → the header is ignored
    let t = TestApp::new(Application::builder().without_env().routes(routes)).await;
    t.send(req("/ip", Some("6.6.6.6")))
        .await
        .assert_see("unknown");
    // and rotating it can't reset the rate limit
    for (i, ip) in ["1.1.1.1", "2.2.2.2", "3.3.3.3"].iter().enumerate() {
        let r = t.send(req("/limited", Some(ip))).await;
        assert_eq!(r.status(), if i < 2 { 200 } else { 429 }, "request {i}");
    }

    // trusted: the right-most hop (added by our proxy) is the client
    let t = TestApp::new(
        Application::builder()
            .without_env()
            .set("app.trusted_proxies", vec!["*"])
            .routes(routes),
    )
    .await;
    t.send(req("/ip", Some("6.6.6.6, 203.0.113.9")))
        .await
        .assert_see("203.0.113.9");

    // a specific proxy list only trusts those peers (tests have no socket peer)
    let t = TestApp::new(
        Application::builder()
            .without_env()
            .set("app.trusted_proxies", vec!["10.0.0.1"])
            .routes(routes),
    )
    .await;
    t.send(req("/ip", Some("6.6.6.6")))
        .await
        .assert_see("unknown");
}

#[tokio::test]
async fn memory_and_file_stores_collect_garbage() {
    let dir = tempfile::tempdir().unwrap();
    let data = SessionMap::new();
    let stores: Vec<Box<dyn SessionStore>> = vec![
        Box::new(MemorySessionStore::default()),
        Box::new(FileSessionStore::new(dir.path().join("s"))),
    ];
    for store in stores {
        store.save("old1", &data, Duration::ZERO).await.unwrap();
        store.save("old2", &data, Duration::ZERO).await.unwrap();
        store
            .save("live", &data, Duration::from_secs(600))
            .await
            .unwrap();
        assert_eq!(store.gc().await.unwrap(), 2);
        assert!(store.load("live").await.unwrap().is_some());
        assert_eq!(store.gc().await.unwrap(), 0);
    }

    let caches: Vec<Box<dyn Store>> = vec![
        Box::new(MemoryStore::default()),
        Box::new(FileStore::new(dir.path().join("c"))),
    ];
    for store in caches {
        store
            .put("gone", serde_json::json!(1), Some(Duration::ZERO))
            .await
            .unwrap();
        store
            .put("ttl", serde_json::json!(2), Some(Duration::from_secs(600)))
            .await
            .unwrap();
        store
            .put("forever", serde_json::json!(3), None)
            .await
            .unwrap();
        assert_eq!(store.prune().await.unwrap(), 1);
        assert!(
            store.get("ttl").await.unwrap().is_some()
                && store.get("forever").await.unwrap().is_some()
        );
    }

    // the memory session store also sweeps on its own as it grows
    let store = MemorySessionStore::default();
    for i in 0..5_000 {
        store
            .save(&format!("s{i}"), &data, Duration::ZERO)
            .await
            .unwrap();
    }
    assert!(
        store.gc().await.unwrap() < 5_000,
        "expired sessions were never swept automatically"
    );
}

#[tokio::test]
async fn database_stores_collect_garbage_and_lottery_runs() {
    let t = TestApp::with_database(
        Application::builder()
            .without_env()
            .migration(CreateSessionsTable)
            .migration(CreateCacheTable)
            .set("session.driver", "database")
            .set("cache.default", "database")
            .set("session.lottery", vec![1, 1])
            .routes(|r| {
                r.get("/", || async { "ok" });
            }),
    )
    .await;
    let app = t.app().clone();
    let cache = app.cache();
    cache.put("gone", &1, Duration::ZERO).await.unwrap();
    cache
        .put("kept", &2, Duration::from_secs(600))
        .await
        .unwrap();
    cache.forever("always", &3).await.unwrap();
    laxus::console::call(&app, "cache:prune").await.unwrap();
    assert_eq!(t.db().table("cache").count().await.unwrap(), 2);

    let store = app.sessions().unwrap().store.clone();
    store
        .save("expired1", &SessionMap::new(), Duration::ZERO)
        .await
        .unwrap();
    store
        .save("expired2", &SessionMap::new(), Duration::ZERO)
        .await
        .unwrap();
    assert_eq!(t.db().table("sessions").count().await.unwrap(), 2);
    // lottery = [1, 1]: every request schedules a gc
    t.get("/").await.assert_ok();
    for _ in 0..50 {
        if t.db()
            .table("sessions")
            .where_op("expires_at", "<=", chrono::Utc::now().timestamp())
            .count()
            .await
            .unwrap()
            == 0
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(
        t.db()
            .table("sessions")
            .where_op("expires_at", "<=", chrono::Utc::now().timestamp())
            .count()
            .await
            .unwrap(),
        0,
        "lottery gc did not run"
    );
    laxus::console::call(&app, "session:gc").await.unwrap();
}
