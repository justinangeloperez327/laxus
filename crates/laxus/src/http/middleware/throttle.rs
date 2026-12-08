//! Rate limiting and client IPs.

#[allow(unused_imports)]
use super::*;

// ---------------------------------------------------------------------------
// Built-in route middleware
// ---------------------------------------------------------------------------

/// Entries kept before the limiter sweeps expired windows.
pub(super) const THROTTLE_SWEEP_AT: usize = 1_024;
/// Hard cap on tracked keys; above it the limiter starts over (fail open)
/// rather than grow without bound.
pub(super) const THROTTLE_MAX_KEYS: usize = 100_000;

use std::sync::atomic::{AtomicU64, Ordering};

/// One client's window. Counters are atomics so the hot path only needs a
/// shard's read lock.
pub(super) struct Window {
    /// Milliseconds since the limiter's epoch.
    start: AtomicU64,
    hits: AtomicU64,
    length_ms: AtomicU64,
}

type Shard = RwLock<HashMap<String, Arc<Window>>>;

/// `throttle:<max>,<minutes>`: fixed-window rate limit per client IP and path.
///
/// Keys are spread over 16 shards. Memory is bounded: a shard sweeps expired
/// windows once it holds more than 1,024 / 16 keys (at most once a second per
/// shard), and is reset if it reaches its share of the 100,000-key cap.
pub struct Throttle {
    epoch: Instant,
    shards: Vec<Shard>,
    last_sweep: Vec<AtomicU64>,
    per_shard_max: usize,
}

impl Default for Throttle {
    fn default() -> Self {
        Self::with_max_keys(THROTTLE_MAX_KEYS)
    }
}

impl Throttle {
    /// A limiter that tracks at most `max_keys` clients/paths.
    pub fn with_max_keys(max_keys: usize) -> Self {
        let max_keys = max_keys.max(1);
        let n = max_keys.min(16);
        Self {
            epoch: Instant::now(),
            shards: (0..n).map(|_| RwLock::default()).collect(),
            last_sweep: (0..n).map(|_| AtomicU64::new(0)).collect(),
            per_shard_max: max_keys / n,
        }
    }

    /// Number of keys currently tracked.
    pub fn tracked(&self) -> usize {
        self.shards.iter().map(|s| s.read_safe().len()).sum()
    }

    fn shard_of(&self, key: &str) -> usize {
        use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
        let h = BuildHasherDefault::<DefaultHasher>::default().hash_one(key);
        (h % self.shards.len() as u64) as usize
    }

    fn window(&self, shard: usize, key: String, now: u64, length_ms: u64) -> Arc<Window> {
        if let Some(w) = self.shards[shard].read_safe().get(&key) {
            return w.clone();
        }
        let mut map = self.shards[shard].write_safe();
        let sweep_at = (THROTTLE_SWEEP_AT / self.shards.len()).clamp(1, self.per_shard_max);
        if map.len() >= sweep_at {
            let last = self.last_sweep[shard].load(Ordering::Relaxed);
            if now.saturating_sub(last) >= 1_000 || map.len() >= self.per_shard_max {
                // An expired window is reset on its next hit anyway, so dropping
                // it is safe; windows in use by a request are kept.
                map.retain(|_, w| {
                    Arc::strong_count(w) > 1
                        || now.saturating_sub(w.start.load(Ordering::Relaxed))
                            < w.length_ms.load(Ordering::Relaxed)
                });
                self.last_sweep[shard].store(now, Ordering::Relaxed);
            }
            if map.len() >= self.per_shard_max {
                tracing::warn!("rate limiter shard tracked {} keys; resetting", map.len());
                map.clear();
            }
        }
        map.entry(key)
            .or_insert_with(|| {
                Arc::new(Window {
                    start: AtomicU64::new(now),
                    hits: AtomicU64::new(0),
                    length_ms: AtomicU64::new(length_ms),
                })
            })
            .clone()
    }

    /// Records a hit; returns `(remaining, seconds until reset)`.
    fn hit(&self, key: String, max: u64, length: Duration) -> (i64, u64) {
        let now = u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX);
        let length_ms = u64::try_from(length.as_millis()).unwrap_or(u64::MAX);
        let w = self.window(self.shard_of(&key), key, now, length_ms);
        let mut start = w.start.load(Ordering::Acquire);
        if now.saturating_sub(start) >= length_ms {
            // The first request to see the expired window starts a new one.
            match w
                .start
                .compare_exchange(start, now, Ordering::AcqRel, Ordering::Acquire)
            {
                Ok(_) => {
                    w.hits.store(0, Ordering::Release);
                    w.length_ms.store(length_ms, Ordering::Relaxed);
                    start = now;
                }
                Err(current) => start = current,
            }
        }
        let hits = w.hits.fetch_add(1, Ordering::AcqRel) + 1;
        let retry = length_ms.saturating_sub(now.saturating_sub(start)) / 1_000;
        (max as i64 - hits as i64, retry)
    }
}

#[async_trait]
impl Middleware for Throttle {
    async fn handle(&self, req: Request, next: Next) -> Response {
        let params = req
            .extensions()
            .get::<MiddlewareParams>()
            .cloned()
            .unwrap_or_default();
        let max: u64 = params.0.first().and_then(|p| p.parse().ok()).unwrap_or(60);
        let minutes: u64 = params.0.get(1).and_then(|p| p.parse().ok()).unwrap_or(1);
        let key = format!("{}|{}", client_ip(&req), req.uri().path());
        let (remaining, retry_after) = self.hit(key, max, Duration::from_secs(minutes.max(1) * 60));
        if remaining < 0 {
            let mut res = Error::http(429, "Too Many Attempts.").into_response();
            res.headers_mut()
                .insert("retry-after", HeaderValue::from(retry_after));
            return res;
        }
        let mut res = next.run(req).await;
        res.headers_mut()
            .insert("x-ratelimit-limit", HeaderValue::from(max));
        res.headers_mut().insert(
            "x-ratelimit-remaining",
            HeaderValue::from(remaining.max(0) as u64),
        );
        res
    }
}

/// The client's IP address.
///
/// `X-Forwarded-For` is only believed when the connecting peer is a trusted
/// proxy (`app.trusted_proxies`, a list of IPs, or `["*"]` to trust any peer);
/// then the right-most address that isn't itself a trusted proxy is used, since
/// everything to its left can be forged by the client.
pub fn client_ip(req: &Request) -> String {
    let peer = req
        .extensions()
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .map(|c| c.0.ip().to_string());
    let app = req.extensions().get::<Application>();
    let trusted: Vec<&str> = app
        .and_then(|a| a.config().value("app.trusted_proxies"))
        .and_then(|v| v.as_array())
        .map(|list| list.iter().filter_map(|v| v.as_str()).collect())
        .unwrap_or_default();
    if trusted.is_empty() {
        return peer.unwrap_or_else(|| "unknown".into());
    }
    let trust_all = trusted.contains(&"*");
    let peer_trusted = trust_all || peer.as_deref().is_some_and(|p| trusted.contains(&p));
    if peer_trusted {
        if let Some(chain) = req
            .headers()
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
        {
            let hops: Vec<&str> = chain
                .split(',')
                .map(str::trim)
                .filter(|h| !h.is_empty())
                .collect();
            let client = hops
                .iter()
                .rev()
                .find(|h| trust_all || !trusted.iter().any(|t| t == *h));
            if let Some(ip) = client.or(hops.first()) {
                return ip.to_string();
            }
        }
    }
    peer.unwrap_or_else(|| "unknown".into())
}
