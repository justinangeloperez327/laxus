use laxus::http::api_resource::{ApiResource, Fields};

use crate::models::Post;

/// The public JSON shape of a post.
pub struct PostResource;

impl ApiResource for PostResource {
    type Model = Post;

    fn transform(post: &Post) -> laxus::serde_json::Value {
        Fields::new()
            .field("id", post.id)
            .field("title", &post.title)
            .field("slug", &post.slug)
            .field("body", &post.body)
            .field("author_id", post.user_id)
            .field("published_at", &post.updated_at)
            .when(!post.published, "draft", true)
            .finish()
    }
}
