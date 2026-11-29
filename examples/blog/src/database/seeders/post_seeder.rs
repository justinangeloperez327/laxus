use laxus::prelude::*;

pub struct PostSeeder;

#[async_trait]
impl Seeder for PostSeeder {
    async fn run(&self, app: &Application) -> Result<()> {
        let _db = app.db()?;
        Ok(())
    }
}
