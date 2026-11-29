use laxus::prelude::*;

/// Dispatch with `app.queue().dispatch(&app, PublishPost { .. }).await?`.
/// Register in a provider's `boot`: `app.queue().register::<PublishPost>();`
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublishPost {
    pub id: i64,
}

#[async_trait]
impl Job for PublishPost {
    const NAME: &'static str = "publish_post";

    async fn handle(&self, _app: &Application) -> Result<()> {
        Ok(())
    }
}
