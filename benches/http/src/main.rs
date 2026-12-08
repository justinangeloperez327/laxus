//! Compares Laxus with a hand-written axum app serving the same endpoints.
//!
//! ```bash
//! cargo run -p laxus-bench --release -- [--duration 10] [--rounds 3] [--connections 64] [--server-threads 2]
//! cargo run -p laxus-bench --release -- --in-process [--duration 5]
//! ```
//!
//! Server and load generator run in one process on separate Tokio runtimes,
//! so the absolute numbers depend on the machine; the ratio column is the
//! useful part. Results are in `docs/src/benchmarks.md`.

mod inprocess;
mod load;
#[cfg(feature = "profile")]
mod profile;
mod servers;

use std::net::SocketAddr;
use std::time::Duration;

struct Options {
    duration: Duration,
    connections: usize,
    server_threads: usize,
    client_threads: usize,
    in_process: bool,
    rounds: usize,
}

fn options() -> Options {
    let mut o = Options {
        duration: Duration::from_secs(10),
        connections: 64,
        server_threads: 2,
        client_threads: 2,
        in_process: false,
        rounds: 3,
    };
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if let Some(i) = args.iter().position(|a| a == "--in-process") {
        args.remove(i);
        o.in_process = true;
    }
    for pair in args.chunks(2) {
        let value = pair.get(1).and_then(|v| v.parse::<u64>().ok()).unwrap_or_else(|| {
            eprintln!("usage: laxus-bench [--in-process] [--duration SECS] [--connections N] [--server-threads N] [--client-threads N] [--rounds N]");
            std::process::exit(2)
        });
        match pair[0].as_str() {
            "--duration" => o.duration = Duration::from_secs(value),
            "--connections" => o.connections = value as usize,
            "--server-threads" => o.server_threads = value as usize,
            "--client-threads" => o.client_threads = value as usize,
            "--rounds" => o.rounds = (value as usize).max(1),
            other => {
                eprintln!("unknown option `{other}`");
                std::process::exit(2)
            }
        }
    }
    o
}

fn runtime(threads: usize, name: &str) -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(threads)
        .thread_name(name)
        .enable_all()
        .build()
        .unwrap_or_else(|e| panic!("tokio runtime: {e}"))
}

/// (scenario, framework, path) triples; the server decides which app answers.
const CASES: &[(&str, &str, &str)] = &[
    ("plaintext", "axum", "/plaintext"),
    ("plaintext", "laxus api", "/api/plaintext"),
    ("plaintext", "laxus web", "/plaintext"),
    ("json", "axum", "/json"),
    ("json", "laxus api", "/api/json"),
    ("db (1 row)", "axum + sqlx", "/db/42"),
    ("db (1 row)", "laxus api", "/api/db/42"),
    (
        "validated JSON",
        "laxus api",
        "/api/validate?name=Ada&age=36",
    ),
];

fn in_process(o: &Options, db_path: &std::path::Path) {
    let rt = runtime(1, "inproc");
    let (axum_app, laxus_app) = rt.block_on(servers::apps(db_path));
    println!(
        "in-process, {} s per case, one task\n",
        o.duration.as_secs()
    );
    println!("| scenario | app | time per request | vs axum | errors |");
    println!("|---|---|---:|---:|---:|");
    let mut baseline = std::collections::HashMap::new();
    for &(scenario, app, path) in CASES {
        let router = if app.starts_with("axum") {
            &axum_app
        } else {
            &laxus_app
        };
        #[cfg(feature = "profile")]
        let profiler = std::env::var("LAXUS_BENCH_PROFILE")
            .is_ok_and(|p| p == format!("{app} {path}"))
            .then(profile::start);
        let (t, errors) = rt.block_on(inprocess::measure(router, path, o.duration));
        #[cfg(feature = "profile")]
        if let Some(p) = profiler {
            p.report("", 70);
        }
        if app.starts_with("axum") {
            baseline.insert(scenario, t);
        }
        let vs = baseline.get(scenario).map_or("–".to_string(), |b| {
            format!("{:.1}×", t.as_secs_f64() / b.as_secs_f64())
        });
        println!(
            "| {scenario} | {app} | {:.1} µs | {vs} | {errors} |",
            t.as_secs_f64() * 1e6
        );
    }
}

fn main() {
    let o = options();
    if o.in_process {
        let db_path =
            std::env::temp_dir().join(format!("laxus-bench-{}.sqlite", std::process::id()));
        in_process(&o, &db_path);
        let _ = std::fs::remove_file(&db_path);
        return;
    }
    let server_rt = runtime(o.server_threads, "server");
    let client_rt = runtime(o.client_threads, "client");
    let db_path = std::env::temp_dir().join(format!("laxus-bench-{}.sqlite", std::process::id()));

    let (axum_addr, laxus_addr): (SocketAddr, SocketAddr) =
        server_rt.block_on(servers::start(&db_path));

    println!(
        "median of {} rounds of {} s per case, {} connections, {} server threads, {} client threads\n",
        o.rounds,
        o.duration.as_secs(),
        o.connections,
        o.server_threads,
        o.client_threads
    );
    println!("| scenario | app | req/s | p50 | p99 | vs axum | errors |");
    println!("|---|---|---:|---:|---:|---:|---:|");
    let mut baseline = std::collections::HashMap::new();
    for &(scenario, app, path) in CASES {
        let addr = if app.starts_with("axum") {
            axum_addr
        } else {
            laxus_addr
        };
        // Warm up pools and caches.
        client_rt.block_on(load::run(
            addr,
            path,
            o.connections,
            Duration::from_millis(500),
        ));
        #[cfg(feature = "profile")]
        let profiling =
            std::env::var("LAXUS_BENCH_PROFILE").is_ok_and(|p| p == format!("{app} {path}"));
        #[cfg(feature = "profile")]
        let profiler = profiling.then(profile::start);
        // Several rounds; the median one is reported (TCP numbers are noisy
        // when client and server share the machine).
        let mut rounds: Vec<load::Report> = (0..o.rounds)
            .map(|_| client_rt.block_on(load::run(addr, path, o.connections, o.duration)))
            .collect();
        rounds.sort_by(|a, b| a.rps().total_cmp(&b.rps()));
        let r = rounds.swap_remove(rounds.len() / 2);
        #[cfg(feature = "profile")]
        if let Some(p) = profiler {
            p.report("server", 60);
        }
        if app.starts_with("axum") {
            baseline.insert(scenario, r.rps());
        }
        let ratio = baseline.get(scenario).map_or("–".to_string(), |b| {
            format!("{:.0}%", 100.0 * r.rps() / b)
        });
        println!(
            "| {scenario} | {app} | {:.0} | {:.2} ms | {:.2} ms | {ratio} | {} |",
            r.rps(),
            r.percentile(0.50).as_secs_f64() * 1000.0,
            r.percentile(0.99).as_secs_f64() * 1000.0,
            r.errors
        );
    }
    let _ = std::fs::remove_file(&db_path);
    server_rt.shutdown_background();
}
