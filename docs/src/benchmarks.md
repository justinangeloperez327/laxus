# Benchmarks

`benches/http` (the `laxus-bench` crate) serves the same endpoints from a
hand-written axum app and from a Laxus app, and measures both:

```bash
cargo run -p laxus-bench --release                  # over TCP, median of 3 rounds
cargo run -p laxus-bench --release -- --in-process  # framework cost only, no sockets
cargo run -p laxus-bench --release --features profile -- --in-process  # with a CPU profile
```

(For profiling, set `LAXUS_BENCH_PROFILE="laxus web /plaintext"`, naming the
app and the path of one case.)

The Laxus app runs as a real app would: production config, the full global
middleware pipeline (request id, maintenance check, sessions, error
rendering, security headers, tracing), `csrf` on web routes and the
`throttle` rate limiter on API routes (with a limit the benchmark can't hit).
The database cases read one row from SQLite: axum uses `sqlx::SqlitePool`
directly, Laxus uses `Post::find_or_fail` through its driver-independent
connection.

## Results

Measured on a 4 vCPU Xeon @ 2.30 GHz cloud VM with Rust 1.97, release build.

### Framework cost per request (in-process)

Each app's `tower::Service` called in a loop on one task:

| scenario | app | time per request | vs axum | errors |
|---|---|---:|---:|---:|
| plaintext | axum | 0.8 µs | 1.0× | 0 |
| plaintext | laxus api | 5.4 µs | 6.9× | 0 |
| plaintext | laxus web | 4.4 µs | 5.7× | 0 |
| json | axum | 1.0 µs | 1.0× | 0 |
| json | laxus api | 5.2 µs | 5.1× | 0 |
| db (1 row) | axum + sqlx | 93.3 µs | 1.0× | 0 |
| db (1 row) | laxus api | 100.4 µs | 1.1× | 0 |
| validated JSON | laxus api | 7.0 µs | – | 0 |

Laxus adds roughly **4–5 µs per request**. On a database-backed page that is
noise: the one-row query costs about 1.1× plain sqlx.

### Over TCP

The server has 2 Tokio threads and the load generator has 2 more, on the same machine:

| scenario | app | req/s | p50 | p99 | vs axum | errors |
|---|---|---:|---:|---:|---:|---:|
| plaintext | axum | 216578 | 0.28 ms | 0.57 ms | 100% | 0 |
| plaintext | laxus api | 85401 | 0.72 ms | 1.57 ms | 39% | 0 |
| plaintext | laxus web | 138872 | 0.45 ms | 0.88 ms | 64% | 0 |
| json | axum | 200594 | 0.31 ms | 0.65 ms | 100% | 0 |
| json | laxus api | 82807 | 0.75 ms | 1.57 ms | 41% | 0 |
| db (1 row) | axum + sqlx | 37938 | 1.63 ms | 3.18 ms | 100% | 0 |
| db (1 row) | laxus api | 19067 | 3.07 ms | 6.22 ms | 50% | 0 |
| validated JSON | laxus api | 67673 | 0.92 ms | 1.95 ms | – | 0 |

Read these as rough: on this shared 4-core VM, back-to-back runs of the same case
differ by up to ±30%, which is why each case reports the median of three rounds.

Over TCP the `/api` routes lose more ground than their in-process cost
predicts. Most of the gap comes from the `throttle` middleware under
concurrent load (removing it from the `api` group roughly doubles API
throughput here), and the exact cause is still under investigation. An
internal API that doesn't need rate limiting can drop it:

```rust,ignore
app.middleware().group("api", vec![]);  // in a service provider's register()
```

## What was fixed along the way

Writing the benchmark found several real costs, all fixed:

- Global middleware was seven axum layers. Each one cloned its inner
  service on every request. It is now one pipeline function.
- Every request without a session cookie created a session and stored it.
  That cost time, and anonymous or API traffic could fill the session store.
  Untouched new sessions are now neither stored nor sent as a cookie, and
  their ids are generated only when needed.
- Maintenance mode was checked with a `stat()` call per request. The check
  is now cached for a second, and `laxus down`/`up` clear the cache at once.
- The rate limiter used one global mutex. It now has 16 shards with atomic
  counters, and `client_ip` no longer deserializes config per request.
