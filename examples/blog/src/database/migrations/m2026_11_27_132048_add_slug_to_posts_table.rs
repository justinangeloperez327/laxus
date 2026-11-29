use laxus::prelude::*;

pub struct AddSlugToPostsTable;

#[async_trait]
impl Migration for AddSlugToPostsTable {
    fn name(&self) -> &str {
        "2026_11_27_132048_add_slug_to_posts_table"
    }

    async fn up(&self, schema: &Schema) -> Result<()> {
        schema
            .table("posts", |t| {
                // t.string("column").nullable();
                let _ = t;
            })
            .await
    }

    async fn down(&self, schema: &Schema) -> Result<()> {
        schema
            .table("posts", |t| {
                // t.drop_column("column");
                let _ = t;
            })
            .await
    }
}
