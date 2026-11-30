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

pub(super) struct Window {
    start: Instant,
    length: Duration,
    hits: u64,
}

/// `throttle:<max>,<minutes>`: fixed-window rate limit per client IP and path.
///
/// Memory is bounded: expired windows are swept once more than 1,024 keys are
/// tracked (at most once a second), and the table is reset above 100,000 keys.
pub struct Throttle {
    windows: Mutex<HashMap<String, Window>>,
    last_sweep: Mutex<Instant>,
    max_keys: usize,
}

impl Default for Throttle {
    fn default() -> Self {
        Self::with_max_keys(THROTTLE_MAX_KEYS)
    }
}

impl Throttle {
    /// A limiter that tracks at most `max_keys` clients/paths.
    pub fn with_max_keys(max_keys: usize) -> Self {
        Self {
            windows: Mutex::default(),
            last_sweep: Mutex::new(Instant::now()),
            max_keys: max_keys.max(1),
        }
    }

    /// Number of keys currently tracked.
    pub fn tracked(&self) -> usize {
        self.windows.lock().map(|w| w.len()).unwrap_or(0)
    }

    /// Records a hit; returns `(remaining, seconds until reset)`.
    fn hit(&self, key: String, max: u64, length: Duration) -> (i64, u64) {
        let now = Instant::now();
        let mut windows = match self.windows.lock() {
            Ok(w) => w,
            Err(poisoned) => poisoned.into_inner(),
        };
        if windows.len() >= THROTTLE_SWEEP_AT.min(self.max_keys) {
            let mut last = self.last_sweep.lock_safe();
            if now.duration_since(*last) >= Duration::from_secs(1) || windows.len() >= self.max_keys
            {
                windows.retain(|_, w| now.duration_since(w.start) < w.length);
                *last = now;
            }
            if windows.len() >= self.max_keys {
                tracing::warn!("rate limiter tracked {} keys; resetting", windows.len());
                windows.clear();
            }
        }
        let w = windows.entry(key).or_insert(Window {
            start: now,
            length,
            hits: 0,
        });
        if now.duration_since(w.start) >= w.length {
            *w = Window {
                start: now,
                length,
                hits: 0,
            };
        }
        w.hits += 1;
        let retry = w
            .length
            .saturating_sub(now.duration_since(w.start))
            .as_secs();
        (max as i64 - w.hits as i64, retry)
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
    let trusted: Vec<String> = req
        .extensions()
        .get::<Application>()
        .map(|a| a.config().get_or("app.trusted_proxies", vec![]))
        .unwrap_or_default();
    let trust_all = trusted.iter().any(|t| t == "*");
    let peer_trusted = trust_all || peer.as_ref().is_some_and(|p| trusted.contains(p));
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
