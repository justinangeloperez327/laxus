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
                t.string("slug").nullable().unique();
            })
            .await
    }

    async fn down(&self, schema: &Schema) -> Result<()> {
        schema
            .table("posts", |t| {
                t.drop_index("posts_slug_unique");
                t.drop_column("slug");
            })
            .await
    }
}
