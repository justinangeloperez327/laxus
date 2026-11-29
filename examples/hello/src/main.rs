//! The smallest Laxus app: one file, no config.
//!
//! ```bash
//! cargo run -p hello              # serve on http://127.0.0.1:8000
//! cargo run -p hello -- route:list
//! ```

use laxus::prelude::*;

#[derive(Deserialize, Validate)]
struct Greet {
    #[validate(required, max = 40)]
    name: String,
}

fn app() -> AppBuilder {
    Application::builder()
        .set("app.env", "local")
        .set("session.driver", "none")
        .routes(|r| {
            r.get("/", || async { Html("<h1>Hello from Laxus</h1>") })
                .name("home");
            r.get("/hello/{name}", |Path(name): Path<String>| async move {
                format!("Hello, {name}!")
            })
            .name("hello");
        })
        .api_routes(|r| {
            r.post("/greet", |Valid(g): Valid<Greet>| async move {
                Json(laxus::serde_json::json!({ "message": format!("Hi {}", g.name) }))
            });
        })
}

fn main() {
    laxus::run(app());
}

#[cfg(test)]
mod tests {
    use laxus::testing::TestApp;
    use serde_json::json;

    #[tokio::test]
    async fn routes_work() {
        let t = TestApp::new(super::app()).await;
        t.get("/").await.assert_ok().assert_see("Hello from Laxus");
        t.get("/hello/Ada").await.assert_see("Hello, Ada!");
        t.post_json("/api/greet", json!({ "name": "Ada" }))
            .await
            .assert_json_path("message", json!("Hi Ada"));
        t.post_json("/api/greet", json!({ "name": "" }))
            .await
            .assert_json_validation_errors(&["name"]);
        assert_eq!(
            t.app()
                .route_url("hello", &[("name", "Bo".into())])
                .unwrap(),
            "/hello/Bo"
        );
    }
}
