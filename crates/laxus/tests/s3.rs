//! The S3 disk against a real S3-compatible server (moto, MinIO, ...). Run with:
//! `LAXUS_TEST_S3_URL=http://127.0.0.1:5005 cargo test -p laxus --features s3 --test s3`
#![allow(clippy::unwrap_used, clippy::expect_used)]
#![cfg(feature = "s3")]

use std::time::Duration;

use laxus::prelude::*;
use laxus::storage::S3Disk;
use laxus::testing::TestApp;

fn endpoint() -> String {
    std::env::var("LAXUS_TEST_S3_URL").expect("set LAXUS_TEST_S3_URL to run the s3 tests")
}

/// A fresh bucket name per run so leftovers from earlier runs don't matter.
fn unique(name: &str) -> String {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("{name}-{nanos}")
}

async fn app(bucket: &str) -> TestApp {
    let builder = Application::builder()
        .without_env()
        .set("app.url", "http://localhost")
        .set("filesystems.disks.s3.driver", "s3")
        .set("filesystems.disks.s3.bucket", bucket)
        .set("filesystems.disks.s3.region", "eu-west-1")
        .set("filesystems.disks.s3.endpoint", endpoint())
        .set("filesystems.disks.s3.key", "test")
        .set("filesystems.disks.s3.secret", "test");
    let app = TestApp::new(builder).await;
    let cfg = app.app().config();
    S3Disk::from_config(cfg, "filesystems.disks.s3")
        .unwrap()
        .ensure_bucket()
        .await
        .unwrap();
    app
}

#[tokio::test]
async fn s3_disk_round_trips_files() {
    let bucket = unique("laxus-roundtrip");
    let t = app(&bucket).await;
    let disk = t.app().storage().disk("s3").unwrap();

    assert!(!disk.exists("docs/a.txt").await.unwrap());
    disk.put("docs/a.txt", b"hello").await.unwrap();
    disk.put("docs/b.txt", b"world!").await.unwrap();
    disk.put("docs/nested/c.txt", b"x").await.unwrap();

    assert!(disk.exists("docs/a.txt").await.unwrap());
    assert_eq!(disk.get_string("docs/a.txt").await.unwrap(), "hello");
    assert_eq!(disk.size("docs/b.txt").await.unwrap(), 6);
    assert_eq!(
        disk.files("docs").await.unwrap(),
        vec!["docs/a.txt".to_string(), "docs/b.txt".to_string()]
    );

    disk.rename("docs/a.txt", "docs/renamed.txt").await.unwrap();
    assert!(!disk.exists("docs/a.txt").await.unwrap());
    assert_eq!(disk.get("docs/renamed.txt").await.unwrap(), b"hello");

    assert!(disk.delete("docs/renamed.txt").await.unwrap());
    assert!(!disk.delete("docs/renamed.txt").await.unwrap());
    assert!(matches!(
        disk.get("docs/missing.txt").await,
        Err(Error::NotFound)
    ));
}

#[tokio::test]
async fn s3_disk_urls() {
    let bucket = unique("laxus-urls");
    let t = app(&bucket).await;
    let disk = t.app().storage().disk("s3").unwrap();
    assert_eq!(
        disk.url("a/b.png"),
        format!("{}/{bucket}/a/b.png", endpoint())
    );

    disk.put("secret.txt", b"shh").await.unwrap();
    let url = disk
        .temporary_url("secret.txt", Duration::from_secs(60))
        .await
        .unwrap();
    assert!(url.contains("X-Amz-Signature="), "{url}");
    let body = reqwest_like_get(&url).await;
    assert_eq!(body, "shh");
}

#[tokio::test]
async fn s3_disk_rejects_traversal() {
    let bucket = unique("laxus-paths");
    let t = app(&bucket).await;
    let disk = t.app().storage().disk("s3").unwrap();
    assert!(disk.put("../escape.txt", b"x").await.is_err());
    assert!(disk.get("/abs.txt").await.is_err());
}

/// Minimal HTTP GET over a plain TCP socket (the presigned URL is http://127.0.0.1:...).
async fn reqwest_like_get(url: &str) -> String {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let rest = url.strip_prefix("http://").unwrap();
    let (host, path) = rest.split_once('/').unwrap();
    let mut s = tokio::net::TcpStream::connect(host).await.unwrap();
    s.write_all(format!("GET /{path} HTTP/1.0\r\nHost: {host}\r\n\r\n").as_bytes())
        .await
        .unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).await.unwrap();
    assert!(
        out.starts_with("HTTP/1.0 200") || out.starts_with("HTTP/1.1 200"),
        "{out}"
    );
    out.split("\r\n\r\n").nth(1).unwrap_or("").to_string()
}
