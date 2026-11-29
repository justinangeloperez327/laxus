use laxus::prelude::*;

/// Register in `src/lib.rs`: `.provider(providers::EventServiceProvider)`
pub struct EventServiceProvider;

#[async_trait]
impl ServiceProvider for EventServiceProvider {
    fn register(&self, _app: &Application) -> Result<()> {
        Ok(())
    }

    async fn boot(&self, _app: &Application) -> Result<()> {
        Ok(())
    }
}
