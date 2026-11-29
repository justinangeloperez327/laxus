use laxus::prelude::*;

pub struct AppServiceProvider;

#[async_trait]
impl ServiceProvider for AppServiceProvider {
    /// Bind services: `app.container().singleton::<MyService, _>(|_| Ok(Arc::new(MyService)))`.
    fn register(&self, _app: &Application) -> Result<()> {
        Ok(())
    }

    /// Wire everything up: event listeners, gates/policies, queued jobs.
    async fn boot(&self, _app: &Application) -> Result<()> {
        Ok(())
    }
}
