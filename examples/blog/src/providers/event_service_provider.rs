use laxus::prelude::*;

use crate::events::post_published::PostPublished;
use crate::jobs::publish_post::PublishPost;
use crate::listeners::notify_followers::NotifyFollowers;

/// Event listeners and queued jobs.
pub struct EventServiceProvider;

#[async_trait]
impl ServiceProvider for EventServiceProvider {
    async fn boot(&self, app: &Application) -> Result<()> {
        app.events().listen::<PostPublished, _>(NotifyFollowers);
        app.queue().register::<PublishPost>();
        Ok(())
    }
}
