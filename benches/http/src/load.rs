//! A minimal closed-loop HTTP/1.1 load generator: `connections` keep-alive
//! connections, each sending one request after another for `duration`.

use std::net::SocketAddr;
use std::time::{Duration, Instant};

use http_body_util::{BodyExt, Empty};
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;

pub struct Report {
    pub requests: u64,
    pub errors: u64,
    pub elapsed: Duration,
    /// Sorted latencies in microseconds.
    pub latencies: Vec<u32>,
}

impl Report {
    pub fn rps(&self) -> f64 {
        self.requests as f64 / self.elapsed.as_secs_f64()
    }
    pub fn percentile(&self, p: f64) -> Duration {
        if self.latencies.is_empty() {
            return Duration::ZERO;
        }
        let i = ((self.latencies.len() as f64 - 1.0) * p).round() as usize;
        Duration::from_micros(u64::from(self.latencies[i]))
    }
}

pub async fn run(addr: SocketAddr, path: &str, connections: usize, duration: Duration) -> Report {
    let start = Instant::now();
    let deadline = start + duration;
    let mut tasks = Vec::new();
    for _ in 0..connections {
        let path = path.to_string();
        tasks.push(tokio::spawn(async move {
            connection(addr, &path, deadline).await
        }));
    }
    let mut report = Report {
        requests: 0,
        errors: 0,
        elapsed: Duration::ZERO,
        latencies: Vec::new(),
    };
    for t in tasks {
        let (ok, errors, lat) = t.await.unwrap_or_default();
        report.requests += ok;
        report.errors += errors;
        report.latencies.extend(lat);
    }
    report.elapsed = start.elapsed();
    report.latencies.sort_unstable();
    report
}

async fn connection(addr: SocketAddr, path: &str, deadline: Instant) -> (u64, u64, Vec<u32>) {
    let (mut ok, mut errors, mut lat) = (0u64, 0u64, Vec::new());
    'outer: while Instant::now() < deadline {
        let Ok(stream) = tokio::net::TcpStream::connect(addr).await else {
            errors += 1;
            continue;
        };
        let _ = stream.set_nodelay(true);
        let Ok((mut sender, conn)) =
            hyper::client::conn::http1::handshake(TokioIo::new(stream)).await
        else {
            errors += 1;
            continue;
        };
        tokio::spawn(conn);
        while Instant::now() < deadline {
            let req = hyper::Request::get(path)
                .header("host", addr.to_string())
                .header("accept", "application/json")
                .body(Empty::<Bytes>::new())
                .unwrap_or_default();
            let t = Instant::now();
            let result = async {
                sender.ready().await?;
                let res = sender.send_request(req).await?;
                let status = res.status();
                res.into_body().collect().await?;
                Ok::<_, hyper::Error>(status)
            }
            .await;
            match result {
                Ok(s) if s.is_success() => {
                    ok += 1;
                    lat.push(u32::try_from(t.elapsed().as_micros()).unwrap_or(u32::MAX));
                }
                Ok(_) => errors += 1,
                Err(_) => {
                    errors += 1;
                    continue 'outer;
                }
            }
        }
    }
    (ok, errors, lat)
}
