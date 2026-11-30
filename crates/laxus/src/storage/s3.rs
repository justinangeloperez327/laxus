//! S3-compatible storage (feature `s3`): AWS S3, MinIO, Cloudflare R2, etc.
//!
//! ```toml
//! # config/filesystems.toml
//! [disks.s3]
//! driver = "s3"
//! bucket = "my-bucket"
//! region = "us-east-1"
//! key = "${AWS_ACCESS_KEY_ID:}"
//! secret = "${AWS_SECRET_ACCESS_KEY:}"
//! # For S3-compatible services:
//! endpoint = "${AWS_ENDPOINT:}"      # e.g. http://127.0.0.1:9000
//! path_style = true                  # MinIO and most self-hosted servers
//! url = "https://cdn.example.com"    # public base URL (optional)
//! ```

use std::time::Duration;

use async_trait::async_trait;
use s3::creds::Credentials;
use s3::{Bucket, Region};

use super::{Disk, check_path};
use crate::config::Config;
use crate::error::{Error, Result};

fn s3_err(e: impl std::fmt::Display) -> Error {
    Error::msg(format!("s3: {e}"))
}

/// A bucket on an S3-compatible service.
pub struct S3Disk {
    bucket: Box<Bucket>,
    url: String,
}

impl S3Disk {
    /// Builds a disk from a `filesystems.disks.<name>` table.
    pub fn from_config(config: &Config, key: &str) -> Result<Self> {
        let get = |k: &str| config.string(&format!("{key}.{k}"), "");
        let bucket = get("bucket");
        if bucket.is_empty() {
            return Err(Error::Config(format!(
                "{key}.bucket is required for the s3 driver"
            )));
        }
        let region_name = match get("region") {
            r if r.is_empty() => "us-east-1".to_string(),
            r => r,
        };
        let endpoint = get("endpoint");
        let region = if endpoint.is_empty() {
            region_name.parse().map_err(s3_err)?
        } else {
            Region::Custom {
                region: region_name,
                endpoint: endpoint.clone(),
            }
        };
        let (k, s) = (get("key"), get("secret"));
        let credentials = if k.is_empty() {
            Credentials::default().map_err(s3_err)?
        } else {
            Credentials::new(Some(&k), Some(&s), None, None, None).map_err(s3_err)?
        };
        let mut b = Bucket::new(&bucket, region, credentials).map_err(s3_err)?;
        if config.bool(&format!("{key}.path_style"), !endpoint.is_empty()) {
            b = b.with_path_style();
        }
        let url = match get("url") {
            u if u.is_empty() && !endpoint.is_empty() => {
                format!("{}/{bucket}", endpoint.trim_end_matches('/'))
            }
            u if u.is_empty() => format!("https://{bucket}.s3.amazonaws.com"),
            u => u,
        };
        Ok(Self { bucket: b, url })
    }

    /// Creates the bucket if it doesn't exist (handy for local S3-compatible servers).
    pub async fn ensure_bucket(&self) -> Result<()> {
        if self.bucket.exists().await.map_err(s3_err)? {
            return Ok(());
        }
        Bucket::create_with_path_style(
            &self.bucket.name,
            self.bucket.region.clone(),
            self.bucket.credentials().await.map_err(s3_err)?,
            s3::BucketConfiguration::default(),
        )
        .await
        .map_err(s3_err)?;
        Ok(())
    }
}

fn ok_status(code: u16, what: &str, path: &str) -> Result<()> {
    match code {
        200..=299 => Ok(()),
        404 => Err(Error::NotFound),
        c => Err(Error::msg(format!(
            "s3: {what} `{path}` failed with HTTP {c}"
        ))),
    }
}

#[async_trait]
impl Disk for S3Disk {
    async fn put(&self, path: &str, contents: &[u8]) -> Result<()> {
        check_path(path)?;
        let r = self
            .bucket
            .put_object(path, contents)
            .await
            .map_err(s3_err)?;
        ok_status(r.status_code(), "put", path)
    }
    async fn get(&self, path: &str) -> Result<Vec<u8>> {
        check_path(path)?;
        let r = self.bucket.get_object(path).await.map_err(s3_err)?;
        ok_status(r.status_code(), "get", path)?;
        Ok(r.bytes().to_vec())
    }
    async fn exists(&self, path: &str) -> Result<bool> {
        check_path(path)?;
        let (_, code) = self.bucket.head_object(path).await.map_err(s3_err)?;
        match code {
            200..=299 => Ok(true),
            404 => Ok(false),
            c => Err(Error::msg(format!(
                "s3: head `{path}` failed with HTTP {c}"
            ))),
        }
    }
    async fn delete(&self, path: &str) -> Result<bool> {
        check_path(path)?;
        let existed = self.exists(path).await?;
        let r = self.bucket.delete_object(path).await.map_err(s3_err)?;
        ok_status(r.status_code(), "delete", path)?;
        Ok(existed)
    }
    async fn files(&self, dir: &str) -> Result<Vec<String>> {
        let prefix = if dir.is_empty() {
            String::new()
        } else {
            format!("{}/", dir.trim_end_matches('/'))
        };
        let pages = self
            .bucket
            .list(prefix, Some("/".to_string()))
            .await
            .map_err(s3_err)?;
        let mut out: Vec<String> = pages
            .into_iter()
            .flat_map(|p| p.contents)
            .map(|o| o.key)
            .collect();
        out.sort();
        Ok(out)
    }
    async fn size(&self, path: &str) -> Result<u64> {
        check_path(path)?;
        let (head, code) = self.bucket.head_object(path).await.map_err(s3_err)?;
        ok_status(code, "head", path)?;
        Ok(head.content_length.unwrap_or(0).max(0) as u64)
    }
    fn url(&self, path: &str) -> String {
        format!(
            "{}/{}",
            self.url.trim_end_matches('/'),
            path.trim_start_matches('/')
        )
    }
    async fn temporary_url(&self, path: &str, expires_in: Duration) -> Result<String> {
        check_path(path)?;
        let secs = u32::try_from(expires_in.as_secs())
            .unwrap_or(u32::MAX)
            .clamp(1, 604_800);
        self.bucket
            .presign_get(path, secs, None)
            .await
            .map_err(s3_err)
    }
}
