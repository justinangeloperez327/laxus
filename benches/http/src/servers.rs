//! The two apps under test. Both serve the same responses.

use std::net::SocketAddr;
use std::path::Path as FsPath;

use laxus::prelude::*;

#[derive(Debug, Clone, Default, Serialize, Deserialize, Model)]
#[model(table = "posts")]
struct Post {
    id: i64,
    title: String,
    body: String,
}

#[derive(Serialize, sqlx::FromRow)]
struct PlainPost {
    id: i64,
    title: String,
    body: String,
}

#[derive(Deserialize, Validate)]
struct Person {
    #[validate(required, min = 2, max = 40)]
    name: String,
    #[validate(required, min = 0, max = 150)]
    age: i64,
}

async fn seed(url: &str) {
    let pool = sqlx::SqlitePool::connect(url)
        .await
        .unwrap_or_else(|e| panic!("sqlite: {e}"));
    sqlx::query("CREATE TABLE IF NOT EXISTS posts (id INTEGER PRIMARY KEY, title TEXT NOT NULL, body TEXT NOT NULL)")
        .execute(&pool)
        .await
        .unwrap_or_else(|e| panic!("create: {e}"));
    for i in 1..=100 {
        sqlx::query("INSERT OR REPLACE INTO posts (id, title, body) VALUES (?, ?, ?)")
            .bind(i)
            .bind(format!("Post {i}"))
            .bind("Lorem ipsum dolor sit amet, consectetur adipiscing elit.")
            .execute(&pool)
            .await
            .unwrap_or_else(|e| panic!("seed: {e}"));
    }
    pool.close().await;
}

async fn serve(router: axum::Router) -> SocketAddr {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap_or_else(|e| panic!("bind: {e}"));
    let addr = listener
        .local_addr()
        .unwrap_or_else(|e| panic!("addr: {e}"));
    tokio::spawn(async move { axum::serve(listener, router).await });
    addr
}

fn axum_app(pool: sqlx::SqlitePool) -> axum::Router {
    use axum::extract::{Path, State};
    use axum::routing::get;
    axum::Router::new()
        .route("/plaintext", get(|| async { "Hello, World!" }))
        .route(
            "/json",
            get(|| async { axum::Json(serde_json::json!({ "message": "Hello, World!" })) }),
        )
        .route(
            "/db/{id}",
            get(
                |State(pool): State<sqlx::SqlitePool>, Path(id): Path<i64>| async move {
                    sqlx::query_as::<_, PlainPost>("SELECT id, title, body FROM posts WHERE id = ?")
                        .bind(id)
                        .fetch_one(&pool)
                        .await
                        .map(axum::Json)
                        .map_err(|_| axum::http::StatusCode::NOT_FOUND)
                },
            ),
        )
        .with_state(pool)
}

/// Keeps the `api` group's throttle middleware (it runs on every request,
/// as in a real app) but with a limit the benchmark can't reach.
struct BenchLimits;

impl ServiceProvider for BenchLimits {
    fn register(&self, app: &Application) -> Result<()> {
        app.middleware()
            .group("api", vec!["throttle:100000000,1".into()]);
        Ok(())
    }
}

fn laxus_app(url: &str) -> AppBuilder {
    Application::builder()
        .without_env()
        .set("app.env", "production")
        .set("app.debug", false)
        .set("app.key", laxus::crypt::generate_key())
        .set("session.driver", "memory")
        .set("database.default", "bench")
        .set("database.connections.bench.url", url)
        .provider(BenchLimits)
        .routes(|r| {
            r.get("/plaintext", || async { "Hello, World!" });
        })
        .api_routes(|r| {
            r.get("/plaintext", || async { "Hello, World!" });
            r.get("/json", || async {
                Json(laxus::serde_json::json!({ "message": "Hello, World!" }))
            });
            r.get("/db/{id}", |db: Db, Path(id): Path<i64>| async move {
                Ok::<_, Error>(Json(Post::find_or_fail(&db, id).await?))
            });
            r.get("/validate", |Valid(p): Valid<Person>| async move {
                Json(laxus::serde_json::json!({ "name": p.name, "age": p.age }))
            });
        })
}

/// Seeds the database and builds both apps: (axum, laxus).
pub async fn apps(db_path: &FsPath) -> (axum::Router, axum::Router) {
    let url = format!("sqlite:{}?mode=rwc", db_path.display());
    seed(&url).await;
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(10)
        .connect(&url)
        .await
        .unwrap_or_else(|e| panic!("pool: {e}"));
    let app = laxus_app(&url)
        .build()
        .await
        .unwrap_or_else(|e| panic!("laxus: {e}"));
    (axum_app(pool), app.http())
}

/// Seeds the database and starts both servers; returns (axum, laxus) addresses.
pub async fn start(db_path: &FsPath) -> (SocketAddr, SocketAddr) {
    let url = format!("sqlite:{}?mode=rwc", db_path.display());
    seed(&url).await;
    let pool = sqlx::sqlite::SqlitePoolOptions::new()
        .max_connections(10)
        .connect(&url)
        .await
        .unwrap_or_else(|e| panic!("pool: {e}"));
    let axum_addr = serve(axum_app(pool)).await;
    let app = laxus_app(&url)
        .build()
        .await
        .unwrap_or_else(|e| panic!("laxus: {e}"));
    let laxus_addr = serve(app.http()).await;
    (axum_addr, laxus_addr)
}
