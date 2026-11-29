use laxus::prelude::*;

use crate::models::{Post, User};

pub struct PostSeeder;

#[async_trait]
impl Seeder for PostSeeder {
    async fn run(&self, app: &Application) -> Result<()> {
        let db = app.db()?;
        for user in User::all(&db).await? {
            let id = user.id;
            Post::factory()
                .count(3)
                .state(move |p| p.user_id = id)
                .create(&db)
                .await?;
        }
        Ok(())
    }
}
