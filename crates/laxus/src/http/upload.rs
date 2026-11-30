//! Uploaded files from `multipart/form-data` requests.
//!
//! Use `UploadedFile` (or `Option<UploadedFile>` / `Vec<UploadedFile>`) as a field
//! of a `Valid<T>` struct:
//!
//! ```no_run
//! use laxus::prelude::*;
//!
//! #[derive(Deserialize, Validate)]
//! struct UpdateAvatar {
//!     #[validate(required, image, max = 2048)] // max in kilobytes
//!     avatar: UploadedFile,
//! }
//!
//! async fn update(app: Application, Valid(input): Valid<UpdateAvatar>) -> Result<String> {
//!     let path = input.avatar.store(&*app.storage().disk("public")?, "avatars").await?;
//!     Ok(path)
//! }
//! ```

use std::cell::RefCell;

use bytes::Bytes;
use serde::de::{self, Deserialize, Deserializer, Visitor};

use crate::error::Result;
use crate::storage::Disk;

/// A file received in a multipart request.
#[derive(Debug, Clone, PartialEq)]
pub struct UploadedFile {
    /// Form field name.
    pub field: String,
    /// Client-supplied file name (untrusted).
    pub file_name: Option<String>,
    /// Client-supplied content type (untrusted).
    pub content_type: Option<String>,
    pub data: Bytes,
}

impl UploadedFile {
    pub fn size(&self) -> usize {
        self.data.len()
    }

    /// Lower-case extension from the client file name.
    pub fn extension(&self) -> Option<String> {
        let name = self.file_name.as_deref()?;
        let ext = std::path::Path::new(name)
            .extension()?
            .to_str()?
            .to_ascii_lowercase();
        ext.chars()
            .all(|c| c.is_ascii_alphanumeric())
            .then_some(ext)
    }

    /// Whether the extension or content type looks like an image.
    pub fn is_image(&self) -> bool {
        let by_ext = self.extension().is_some_and(|e| {
            matches!(
                e.as_str(),
                "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp" | "svg"
            )
        });
        let by_type = self
            .content_type
            .as_deref()
            .is_some_and(|t| t.starts_with("image/"));
        by_ext && (self.content_type.is_none() || by_type)
    }

    /// Stores the file under `dir` with a random name and returns its path on the disk.
    pub async fn store(&self, disk: &dyn Disk, dir: &str) -> Result<String> {
        let name = match self.extension() {
            Some(ext) => format!("{}.{ext}", crate::crypt::random_token(20)),
            None => crate::crypt::random_token(20),
        };
        let path = if dir.is_empty() {
            name
        } else {
            format!("{}/{name}", dir.trim_end_matches('/'))
        };
        disk.put(&path, &self.data).await?;
        Ok(path)
    }

    /// Stores the file at an exact path.
    pub async fn store_as(&self, disk: &dyn Disk, path: &str) -> Result<String> {
        disk.put(path, &self.data).await?;
        Ok(path.to_string())
    }
}

thread_local! {
    static PENDING: RefCell<Vec<UploadedFile>> = const { RefCell::new(Vec::new()) };
}

pub(crate) const TOKEN_PREFIX: &str = "\u{0}laxus-upload:";

/// Makes `files` available to `UploadedFile`'s `Deserialize` impl while `f` runs.
/// Deserialization is synchronous, so a thread-local is sufficient.
pub(crate) fn with_files<R>(files: Vec<UploadedFile>, f: impl FnOnce() -> R) -> R {
    PENDING.with(|p| *p.borrow_mut() = files);
    let out = f();
    PENDING.with(|p| p.borrow_mut().clear());
    out
}

impl<'de> Deserialize<'de> for UploadedFile {
    fn deserialize<D: Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct V;
        impl Visitor<'_> for V {
            type Value = UploadedFile;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an uploaded file")
            }
            fn visit_str<E: de::Error>(self, v: &str) -> std::result::Result<UploadedFile, E> {
                // A blank value means "no file": `required` reports it, other rules still run.
                if v.is_empty() {
                    return Ok(UploadedFile {
                        field: String::new(),
                        file_name: None,
                        content_type: None,
                        data: Bytes::new(),
                    });
                }
                let idx: usize = v
                    .strip_prefix(TOKEN_PREFIX)
                    .and_then(|i| i.parse().ok())
                    .ok_or_else(|| {
                        E::custom("expected an uploaded file (send multipart/form-data)")
                    })?;
                PENDING
                    .with(|p| p.borrow().get(idx).cloned())
                    .ok_or_else(|| E::custom("uploaded file is no longer available"))
            }
        }
        d.deserialize_str(V)
    }
}
