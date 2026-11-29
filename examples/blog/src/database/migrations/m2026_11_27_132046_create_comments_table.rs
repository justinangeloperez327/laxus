use laxus::prelude::*;

pub struct CreateCommentsTable;

#[async_trait]
impl Migration for CreateCommentsTable {
    fn name(&self) -> &str {
        "2026_11_27_132046_create_comments_table"
    }

    async fn up(&self, schema: &Schema) -> Result<()> {
        schema
            .create("comments", |t| {
                t.id();
                t.timestamps();
            })
            .await
    }

    async fn down(&self, schema: &Schema) -> Result<()> {
        schema.drop_if_exists("comments").await
    }
}
