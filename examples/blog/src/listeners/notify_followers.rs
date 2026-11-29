use laxus::prelude::*;

use crate::events::post_published::PostPublished;
use crate::mail::welcome_mail::PostLiveMail;
use crate::models::{Post, User};

/// Emails the author (queued) when their post is published.
pub struct NotifyFollowers;

#[async_trait]
impl Listener<PostPublished> for NotifyFollowers {
    async fn handle(&self, event: &PostPublished, app: &Application) -> Result<()> {
        let db = app.db()?;
        let post = Post::find_or_fail(&db, event.post_id).await?;
        let author: User = post
            .belongs_to::<User>(&db, "user_id")
            .first_or_fail()
            .await?;
        app.mail()
            .queue(
                app,
                &[&author.email],
                &PostLiveMail {
                    name: author.name,
                    title: post.title,
                },
            )
            .await
    }
}
