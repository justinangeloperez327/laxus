//! Array form fields and multipart uploads through `Valid<T>`.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use laxus::prelude::*;
use laxus::testing::TestApp;
use serde_json::json;

#[derive(Debug, Deserialize, Validate)]
struct Tagged {
    #[validate(required, max = 50)]
    title: String,
    #[validate(required, min = 2, max = 3)]
    tags: Vec<String>,
    age: Option<i64>,
}

#[derive(Debug, Deserialize, Validate)]
struct Avatar {
    #[validate(required, image, mimes = "png,jpg", max = 1)]
    avatar: UploadedFile,
    #[validate(max = 20)]
    caption: Option<String>,
}

#[derive(Debug, Deserialize, Validate)]
struct Attachments {
    #[validate(required, max = 2)]
    files: Vec<UploadedFile>,
    #[validate(mimetypes = "application/pdf")]
    contract: Option<UploadedFile>,
}

async fn app() -> (TestApp, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let builder = Application::builder().base_path(dir.path()).without_env().api_routes(|r| {
        r.post("/tagged", |Valid(t): Valid<Tagged>| async move { Json(json!({ "title": t.title, "tags": t.tags, "age": t.age })) });
        r.post("/avatar", |app: Application, Valid(a): Valid<Avatar>| async move {
            let disk = app.storage().disk("public")?;
            let path = a.avatar.store(&*disk, "avatars").await?;
            Ok::<_, Error>(Json(json!({ "path": path, "size": a.avatar.size(), "name": a.avatar.file_name, "caption": a.caption })))
        });
        r.post("/attachments", |Valid(a): Valid<Attachments>| async move {
            Json(json!({ "count": a.files.len(), "contract": a.contract.map(|c| c.file_name) }))
        });
    });
    (TestApp::new(builder).await, dir)
}

const PNG: &[u8] = b"\x89PNG\r\n\x1a\nfake-image-bytes";

#[tokio::test]
async fn array_fields_from_forms() {
    let (t, _dir) = app().await;
    let form = |pairs: &[(&str, &str)]| {
        let body = serde_urlencoded::to_string(pairs).unwrap();
        laxus::axum::http::Request::builder()
            .method("POST")
            .uri("/api/tagged")
            .header("content-type", "application/x-www-form-urlencoded")
            .header("accept", "application/json")
            .body(laxus::axum::body::Body::from(body))
            .unwrap()
    };
    // `tags[]` and repeated `tags` both work; an empty optional number is None
    t.send(form(&[
        ("title", "Hi"),
        ("tags[]", "rust"),
        ("tags[]", "web"),
        ("age", ""),
    ]))
    .await
    .assert_ok()
    .assert_json_path("tags", json!(["rust", "web"]))
    .assert_json_path("age", json!(null));
    t.send(form(&[
        ("title", "Hi"),
        ("tags", "a"),
        ("tags", "b"),
        ("tags", "c"),
        ("age", "41"),
    ]))
    .await
    .assert_ok()
    .assert_json_path("tags.2", json!("c"))
    .assert_json_path("age", json!(41));
    // count rules apply to arrays
    let r = t.send(form(&[("title", "Hi"), ("tags[]", "solo")])).await;
    r.assert_json_validation_errors(&["tags"]);
    assert_eq!(
        r.json::<serde_json::Value>()["errors"]["tags"][0],
        "The tags field must have at least 2 items."
    );
    // everything missing → every required field reported
    t.send(form(&[]))
        .await
        .assert_json_validation_errors(&["title", "tags"]);
    // JSON arrays still work
    t.post_json("/api/tagged", json!({ "title": "Hi", "tags": ["x", "y"] }))
        .await
        .assert_ok();
}

#[tokio::test]
async fn single_file_upload_is_validated_and_stored() {
    let (t, dir) = app().await;
    let r = t
        .post_multipart(
            "/api/avatar",
            &[("caption", "me")],
            &[("avatar", "me.png", "image/png", PNG)],
        )
        .await;
    r.assert_ok()
        .assert_json_path("name", json!("me.png"))
        .assert_json_path("caption", json!("me"));
    let path = r.json::<serde_json::Value>()["path"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(path.starts_with("avatars/") && path.ends_with(".png"));
    assert_eq!(
        std::fs::read(dir.path().join("storage/app/public").join(&path)).unwrap(),
        PNG
    );

    // not an image
    t.post_multipart(
        "/api/avatar",
        &[],
        &[("avatar", "notes.txt", "text/plain", b"hello")],
    )
    .await
    .assert_json_validation_errors(&["avatar"]);
    // too large (max = 1 KB)
    let big = vec![0u8; 2048];
    let r = t
        .post_multipart(
            "/api/avatar",
            &[],
            &[("avatar", "big.png", "image/png", &big)],
        )
        .await;
    r.assert_json_validation_errors(&["avatar"]);
    assert_eq!(
        r.json::<serde_json::Value>()["errors"]["avatar"][0],
        "The avatar field must not be greater than 1 kilobytes."
    );
    // wrong extension for `mimes`
    let r = t
        .post_multipart(
            "/api/avatar",
            &[],
            &[("avatar", "anim.gif", "image/gif", PNG)],
        )
        .await;
    assert_eq!(
        r.json::<serde_json::Value>()["errors"]["avatar"][0],
        "The avatar field must be a file of type: png, jpg."
    );
    // missing file and a text field that's too long → both reported
    t.post_multipart("/api/avatar", &[("caption", "x".repeat(30).as_str())], &[])
        .await
        .assert_json_validation_errors(&["avatar", "caption"]);
    // an empty file input (what browsers send when nothing is chosen) counts as missing
    t.post_multipart(
        "/api/avatar",
        &[],
        &[("avatar", "", "application/octet-stream", b"")],
    )
    .await
    .assert_json_validation_errors(&["avatar"]);
    // JSON can't carry files
    t.post_json("/api/avatar", json!({ "avatar": "me.png" }))
        .await
        .assert_unprocessable();
}

#[tokio::test]
async fn multiple_files_and_mimetypes() {
    let (t, _dir) = app().await;
    let files = [
        ("files[]", "a.txt", "text/plain", &b"a"[..]),
        ("files[]", "b.txt", "text/plain", &b"b"[..]),
    ];
    t.post_multipart("/api/attachments", &[], &files)
        .await
        .assert_ok()
        .assert_json_path("count", json!(2));
    let three = [
        files[0],
        files[1],
        ("files[]", "c.txt", "text/plain", &b"c"[..]),
    ];
    t.post_multipart("/api/attachments", &[], &three)
        .await
        .assert_json_validation_errors(&["files"]);
    let with_bad_contract = [
        files[0],
        ("contract", "c.doc", "application/msword", &b"x"[..]),
    ];
    t.post_multipart("/api/attachments", &[], &with_bad_contract)
        .await
        .assert_json_validation_errors(&["contract"]);
    let with_contract = [
        files[0],
        ("contract", "c.pdf", "application/pdf", &b"%PDF"[..]),
    ];
    t.post_multipart("/api/attachments", &[], &with_contract)
        .await
        .assert_ok()
        .assert_json_path("contract", json!("c.pdf"));
}
