use laxus::prelude::*;

use crate::events::post_published::PostPublished;
use crate::models::Post;

/// Publishes a draft (e.g. dispatched with a delay to schedule a post).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublishPost {
    pub post_id: i64,
}

#[async_trait]
impl Job for PublishPost {
    const NAME: &'static str = "publish_post";

    async fn handle(&self, app: &Application) -> Result<()> {
        let db = app.db()?;
        let mut post = Post::find_or_fail(&db, self.post_id).await?;
        if !post.published {
            post.published = true;
            post.save(&db).await?;
            app.dispatch(PostPublished { post_id: post.id }).await?;
        }
        Ok(())
    }
}
