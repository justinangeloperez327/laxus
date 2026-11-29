use laxus::prelude::*;

use crate::policies::post_policy::PostPolicy;

pub struct AppServiceProvider;

#[async_trait]
impl ServiceProvider for AppServiceProvider {
    fn register(&self, _app: &Application) -> Result<()> {
        Ok(())
    }

    async fn boot(&self, app: &Application) -> Result<()> {
        app.gate().policy(PostPolicy);
        Ok(())
    }
}
