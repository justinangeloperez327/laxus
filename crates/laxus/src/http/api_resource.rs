//! API resources: shape models into JSON separately from how they're stored
//! (Laravel's `JsonResource`).
//!
//! ```no_run
//! use laxus::prelude::*;
//! use laxus::http::api_resource::{ApiResource, Fields};
//!
//! # #[derive(Debug, Clone, Default, Serialize, Model)] struct Post { id: i64, title: String, secret: String }
//! struct PostResource;
//!
//! impl ApiResource for PostResource {
//!     type Model = Post;
//!     fn transform(post: &Post) -> serde_json::Value {
//!         Fields::new()
//!             .field("id", post.id)
//!             .field("title", &post.title)
//!             .when(!post.secret.is_empty(), "has_secret", true)
//!             .finish()
//!     }
//! }
//!
//! async fn index(db: Db, page: Pagination) -> Result<Json<serde_json::Value>> {
//!     let posts = Post::query(&db).paginate(page.per_page, page.page).await?;
//!     Ok(PostResource::paginate(&posts, "/api/posts"))
//! }
//! ```

use axum::Json;
use serde::Serialize;
use serde_json::{Map, Value};

use crate::db::Paginator;

/// Transforms one model into its public JSON shape.
pub trait ApiResource {
    type Model;

    fn transform(model: &Self::Model) -> Value;

    /// `{"data": {...}}`
    fn make(model: &Self::Model) -> Json<Value> {
        Json(serde_json::json!({ "data": Self::transform(model) }))
    }

    /// `{"data": [...]}`
    fn collection(models: &[Self::Model]) -> Json<Value> {
        Json(serde_json::json!({ "data": models.iter().map(Self::transform).collect::<Vec<_>>() }))
    }

    /// `{"data": [...], "meta": {...}, "links": {...}}`, with links built from
    /// `path` (e.g. `/api/posts?page=2`).
    fn paginate(page: &Paginator<Self::Model>, path: &str) -> Json<Value> {
        let url = |n: u64| {
            let sep = if path.contains('?') { '&' } else { '?' };
            format!("{path}{sep}page={n}")
        };
        let prev = (page.current_page > 1).then(|| url(page.current_page - 1));
        let next = page.has_more_pages().then(|| url(page.current_page + 1));
        Json(serde_json::json!({
            "data": page.data.iter().map(Self::transform).collect::<Vec<_>>(),
            "meta": {
                "current_page": page.current_page,
                "per_page": page.per_page,
                "total": page.total,
                "last_page": page.last_page,
                "from": page.from,
                "to": page.to,
            },
            "links": { "first": url(1), "last": url(page.last_page), "prev": prev, "next": next },
        }))
    }
}

/// Builds a JSON object field by field, with conditional fields.
#[derive(Debug, Default, Clone)]
#[must_use]
pub struct Fields(Map<String, Value>);

impl Fields {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn field(mut self, name: &str, value: impl Serialize) -> Self {
        self.0.insert(
            name.to_string(),
            serde_json::to_value(value).unwrap_or(Value::Null),
        );
        self
    }

    /// Adds the field only when `condition` holds.
    pub fn when(self, condition: bool, name: &str, value: impl Serialize) -> Self {
        if condition {
            self.field(name, value)
        } else {
            self
        }
    }

    /// Adds the field when `value` is `Some` (e.g. an eager-loaded relation).
    pub fn when_some<T: Serialize>(self, name: &str, value: Option<T>) -> Self {
        match value {
            Some(v) => self.field(name, v),
            None => self,
        }
    }

    /// Merges another object's fields in.
    pub fn merge(mut self, other: Value) -> Self {
        if let Value::Object(map) = other {
            self.0.extend(map);
        }
        self
    }

    pub fn finish(self) -> Value {
        Value::Object(self.0)
    }
}
