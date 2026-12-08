//! `--in-process`: calls each app's `tower::Service` directly (no sockets, one
//! task) and reports the mean time per request. This isolates framework
//! overhead from the network stack and the load generator.

use std::time::{Duration, Instant};

use tower::ServiceExt;

async fn call(router: &axum::Router, path: &str) -> bool {
    let req = axum::http::Request::get(path)
        .header("host", "localhost")
        .header("accept", "application/json")
        .body(axum::body::Body::empty())
        .unwrap_or_default();
    match router.clone().oneshot(req).await {
        Ok(res) => {
            let ok = res.status().is_success();
            let _ = axum::body::to_bytes(res.into_body(), usize::MAX).await;
            ok
        }
        Err(e) => match e {},
    }
}

/// Mean time per request over `duration` (after a short warm-up).
pub async fn measure(router: &axum::Router, path: &str, duration: Duration) -> (Duration, u64) {
    let warm = Instant::now();
    while warm.elapsed() < Duration::from_millis(300) {
        call(router, path).await;
    }
    let (start, mut n, mut errors) = (Instant::now(), 0u64, 0u64);
    while start.elapsed() < duration {
        for _ in 0..100 {
            if !call(router, path).await {
                errors += 1;
            }
            n += 1;
        }
    }
    (start.elapsed() / n.max(1) as u32, errors)
}
