use laxus::prelude::*;

use crate::events::post_published::PostPublished;

/// Register in a provider's `boot`: `app.events().listen::<PostPublished, _>(NotifyFollowers);`
pub struct NotifyFollowers;

#[async_trait]
impl Listener<PostPublished> for NotifyFollowers {
    async fn handle(&self, event: &PostPublished, _app: &Application) -> Result<()> {
        laxus::tracing::info!("handling {:?}", event);
        Ok(())
    }
}
