use laxus::prelude::*;

use crate::http::requests::store_post_request::StoreCommentRequest;
use crate::models::{Comment, Post, User};

pub async fn store(
    db: Db,
    auth: Auth,
    Bound(post): Bound<Post>,
    Valid(input): Valid<StoreCommentRequest>,
) -> Result<Redirect> {
    let user: User = auth.user_or_fail().await?;
    if !post.published {
        return Err(Error::NotFound);
    }
    Comment::create(
        &db,
        Comment {
            post_id: post.id,
            user_id: user.id,
            body: input.body,
            ..Default::default()
        },
    )
    .await?;
    Ok(Redirect::route("posts.show", [("post", post.id)]).with("status", "Comment added."))
}
