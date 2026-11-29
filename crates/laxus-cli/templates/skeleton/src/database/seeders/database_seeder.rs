use laxus::prelude::*;

use crate::models::User;

pub struct DatabaseSeeder;

#[async_trait]
impl Seeder for DatabaseSeeder {
    async fn run(&self, app: &Application) -> Result<()> {
        let db = app.db()?;
        User::factory()
            .state(|u| {
                u.name = "Test User".into();
                u.email = "test@example.com".into();
            })
            .create(&db)
            .await?;
        Ok(())
    }
}
