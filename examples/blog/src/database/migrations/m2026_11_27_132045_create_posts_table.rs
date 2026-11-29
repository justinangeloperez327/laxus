use laxus::prelude::*;

pub struct CreatePostsTable;

#[async_trait]
impl Migration for CreatePostsTable {
    fn name(&self) -> &str {
        "2026_11_27_132045_create_posts_table"
    }

    async fn up(&self, schema: &Schema) -> Result<()> {
        schema
            .create("posts", |t| {
                t.id();
                t.timestamps();
            })
            .await
    }

    async fn down(&self, schema: &Schema) -> Result<()> {
        schema.drop_if_exists("posts").await
    }
}
