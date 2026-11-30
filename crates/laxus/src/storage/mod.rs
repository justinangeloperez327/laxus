//! File storage disks (`config/filesystems.toml`).

use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use async_trait::async_trait;

use crate::error::{Error, Result};

#[cfg(feature = "s3")]
mod s3;
#[cfg(feature = "s3")]
pub use s3::S3Disk;

/// Rejects absolute paths and `..` segments.
pub(crate) fn check_path(path: &str) -> Result<()> {
    let ok = !path.is_empty()
        && Path::new(path)
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir));
    if ok {
        Ok(())
    } else {
        Err(Error::msg(format!("invalid storage path `{path}`")))
    }
}

/// A storage disk.
#[async_trait]
pub trait Disk: Send + Sync {
    async fn put(&self, path: &str, contents: &[u8]) -> Result<()>;
    async fn get(&self, path: &str) -> Result<Vec<u8>>;
    async fn exists(&self, path: &str) -> Result<bool>;
    async fn delete(&self, path: &str) -> Result<bool>;
    /// Files directly inside `dir` (relative paths).
    async fn files(&self, dir: &str) -> Result<Vec<String>>;
    async fn size(&self, path: &str) -> Result<u64>;
    /// Public URL for a file.
    fn url(&self, path: &str) -> String;
    /// A URL that grants temporary read access (S3 presigned URLs).
    /// Local disks don't support this; use a signed route instead.
    async fn temporary_url(&self, path: &str, expires_in: std::time::Duration) -> Result<String> {
        let _ = (path, expires_in);
        Err(Error::msg("this disk does not support temporary URLs"))
    }

    async fn get_string(&self, path: &str) -> Result<String> {
        String::from_utf8(self.get(path).await?).map_err(Error::msg)
    }
    async fn copy(&self, from: &str, to: &str) -> Result<()> {
        let data = self.get(from).await?;
        self.put(to, &data).await
    }
    async fn rename(&self, from: &str, to: &str) -> Result<()> {
        self.copy(from, to).await?;
        self.delete(from).await.map(|_| ())
    }
}

/// A directory on the local filesystem.
pub struct LocalDisk {
    root: PathBuf,
    url: String,
}

impl LocalDisk {
    pub fn new(root: impl Into<PathBuf>, url: impl Into<String>) -> Self {
        Self {
            root: root.into(),
            url: url.into(),
        }
    }

    /// Joins `path` under the root, rejecting `..` and absolute paths.
    fn full(&self, path: &str) -> Result<PathBuf> {
        if !path.is_empty() {
            check_path(path)?;
        }
        Ok(self.root.join(path))
    }
}

#[async_trait]
impl Disk for LocalDisk {
    async fn put(&self, path: &str, contents: &[u8]) -> Result<()> {
        let full = self.full(path)?;
        if let Some(parent) = full.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        tokio::fs::write(full, contents).await?;
        Ok(())
    }
    async fn get(&self, path: &str) -> Result<Vec<u8>> {
        tokio::fs::read(self.full(path)?)
            .await
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::NotFound => Error::NotFound,
                _ => e.into(),
            })
    }
    async fn exists(&self, path: &str) -> Result<bool> {
        Ok(tokio::fs::try_exists(self.full(path)?)
            .await
            .unwrap_or(false))
    }
    async fn delete(&self, path: &str) -> Result<bool> {
        Ok(tokio::fs::remove_file(self.full(path)?).await.is_ok())
    }
    async fn files(&self, dir: &str) -> Result<Vec<String>> {
        let full = if dir.is_empty() {
            self.root.clone()
        } else {
            self.full(dir)?
        };
        let mut out = vec![];
        let Ok(mut rd) = tokio::fs::read_dir(&full).await else {
            return Ok(out);
        };
        while let Some(e) = rd.next_entry().await? {
            if e.file_type().await?.is_file() {
                let name = e.file_name().to_string_lossy().to_string();
                out.push(if dir.is_empty() {
                    name
                } else {
                    format!("{}/{name}", dir.trim_end_matches('/'))
                });
            }
        }
        out.sort();
        Ok(out)
    }
    async fn size(&self, path: &str) -> Result<u64> {
        Ok(tokio::fs::metadata(self.full(path)?).await?.len())
    }
    fn url(&self, path: &str) -> String {
        format!(
            "{}/{}",
            self.url.trim_end_matches('/'),
            path.trim_start_matches('/')
        )
    }
}

/// Named disks.
#[derive(Clone)]
pub struct Storage {
    default: String,
    disks: HashMap<String, Arc<dyn Disk>>,
}

impl Storage {
    pub fn new(default: &str) -> Self {
        Self {
            default: default.to_string(),
            disks: HashMap::new(),
        }
    }

    pub fn with_disk(mut self, name: &str, disk: Arc<dyn Disk>) -> Self {
        self.disks.insert(name.to_string(), disk);
        self
    }

    /// The default disk.
    pub fn default_disk(&self) -> Result<Arc<dyn Disk>> {
        self.disk(&self.default)
    }

    pub fn disk(&self, name: &str) -> Result<Arc<dyn Disk>> {
        self.disks
            .get(name)
            .cloned()
            .ok_or_else(|| Error::Config(format!("storage disk `{name}` is not configured")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn local_disk() {
        let dir = tempfile::tempdir().unwrap();
        let disk = LocalDisk::new(dir.path(), "/storage");
        disk.put("avatars/a.txt", b"hi").await.unwrap();
        assert!(disk.exists("avatars/a.txt").await.unwrap());
        assert_eq!(disk.get_string("avatars/a.txt").await.unwrap(), "hi");
        assert_eq!(disk.files("avatars").await.unwrap(), vec!["avatars/a.txt"]);
        assert_eq!(disk.url("avatars/a.txt"), "/storage/avatars/a.txt");
        assert!(disk.put("../escape", b"x").await.is_err());
        disk.rename("avatars/a.txt", "b.txt").await.unwrap();
        assert!(!disk.exists("avatars/a.txt").await.unwrap());
        assert_eq!(disk.size("b.txt").await.unwrap(), 2);
    }
}
