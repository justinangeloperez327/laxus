//! Nested form keys and per-item validation.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use laxus::prelude::*;
use laxus::testing::TestApp;
use serde_json::json;

#[derive(Debug, Serialize, Deserialize, Validate)]
struct Address {
    #[validate(required, max = 20)]
    city: String,
    zip: Option<i64>,
}

#[derive(Debug, Serialize, Deserialize, Validate)]
struct Item {
    #[validate(required)]
    name: String,
    #[validate(min = 1)]
    qty: i64,
}

#[derive(Debug, Serialize, Deserialize, Validate)]
struct Order {
    #[validate(required)]
    title: String,
    #[validate(nested)]
    address: Address,
    #[validate(nested)]
    billing: Option<Address>,
    #[validate(required, max = 3, each(nested))]
    items: Vec<Item>,
    #[validate(each(alpha, max = 5))]
    tags: Vec<String>,
}

async fn app() -> TestApp {
    TestApp::new(Application::builder().without_env().api_routes(|r| {
        r.post("/orders", |Valid(o): Valid<Order>| async move { Json(o) });
    }))
    .await
}

fn form(pairs: &[(&str, &str)]) -> laxus::axum::http::Request<laxus::axum::body::Body> {
    laxus::axum::http::Request::builder()
        .method("POST")
        .uri("/api/orders")
        .header("content-type", "application/x-www-form-urlencoded")
        .header("accept", "application/json")
        .body(laxus::axum::body::Body::from(
            serde_urlencoded::to_string(pairs).unwrap(),
        ))
        .unwrap()
}

#[tokio::test]
async fn nested_form_keys_deserialize() {
    let t = app().await;
    let r = t
        .send(form(&[
            ("title", "Order 1"),
            ("address[city]", "Cebu"),
            ("address[zip]", ""),
            ("items[0][name]", "Pen"),
            ("items[0][qty]", "2"),
            ("items[1][name]", "Ink"),
            ("items[1][qty]", "5"),
            ("tags[]", "red"),
            ("tags[]", "blue"),
        ]))
        .await;
    r.assert_ok()
        .assert_json_path("address.city", json!("Cebu"))
        .assert_json_path("address.zip", json!(null))
        .assert_json_path("items.1.qty", json!(5))
        .assert_json_path("tags.1", json!("blue"))
        .assert_json_path("billing", json!(null));

    // plain repeated keys still make a list
    t.send(form(&[
        ("title", "x"),
        ("address[city]", "C"),
        ("items[0][name]", "a"),
        ("items[0][qty]", "1"),
        ("tags", "a"),
        ("tags", "b"),
    ]))
    .await
    .assert_ok()
    .assert_json_path("tags", json!(["a", "b"]));
}

#[tokio::test]
async fn nested_and_per_item_errors_use_dotted_keys() {
    let t = app().await;
    let r = t
        .send(form(&[
            ("title", "Order"),
            ("address[city]", ""),
            ("billing[city]", "this city name is far too long"),
            ("items[0][name]", "Pen"),
            ("items[0][qty]", "1"),
            ("items[1][name]", ""),
            ("items[1][qty]", "0"),
            ("tags[]", "ok"),
            ("tags[]", "bad tag!"),
        ]))
        .await;
    r.assert_json_validation_errors(&[
        "address.city",
        "billing.city",
        "items.1.name",
        "items.1.qty",
        "tags.1",
    ]);
    let errors = &r.json::<serde_json::Value>()["errors"];
    assert!(
        errors.get("items.0.name").is_none() && errors.get("tags.0").is_none(),
        "{errors}"
    );
    assert_eq!(
        errors["tags.1"][0],
        "The tags field must only contain letters."
    );

    // the same rules through JSON, plus the item count
    let r = t
        .post_json(
            "/api/orders",
            json!({
                "title": "x",
                "address": { "city": "C" },
                "items": [{ "name": "a", "qty": 1 }, { "name": "b", "qty": 1 }, { "name": "c", "qty": 1 }, { "name": "", "qty": 1 }],
                "tags": []
            }),
        )
        .await;
    r.assert_json_validation_errors(&["items", "items.3.name"]);
}

#[tokio::test]
async fn old_input_is_nested() {
    let pairs: Vec<(String, String)> = [
        ("address[city]", "Cebu"),
        ("items[0][name]", "Pen"),
        ("tags[]", "a"),
        ("tags[]", "b"),
        ("note", "x"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    // exercised through a failed web form: the session keeps nested old input
    let t = TestApp::new(Application::builder().without_env().routes(|r| {
        r.post("/orders", |Valid(o): Valid<Order>| async move { Json(o) });
    }))
    .await;
    let refs: Vec<(&str, &str)> = pairs
        .iter()
        .map(|(k, v)| (k.as_str(), v.as_str()))
        .collect();
    t.post("/orders", &refs)
        .await
        .assert_redirect(Some("/previous"));
    let old = t.session().await["_old_input"].clone();
    assert_eq!(old["address"]["city"], "Cebu");
    assert_eq!(old["items"][0]["name"], "Pen");
    assert_eq!(old["tags"], json!(["a", "b"]));
}
