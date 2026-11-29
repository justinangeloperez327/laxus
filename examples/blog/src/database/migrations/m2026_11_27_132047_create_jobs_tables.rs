use laxus::prelude::*;

/// Tables used by the framework's database drivers.
pub struct CreateJobsTables;

#[async_trait]
impl Migration for CreateJobsTables {
    fn name(&self) -> &str {
        "2026_11_27_132047_create_jobs_tables"
    }

    async fn up(&self, schema: &Schema) -> Result<()> {
        laxus::queue::CreateJobsTables.up(schema).await
    }

    async fn down(&self, schema: &Schema) -> Result<()> {
        laxus::queue::CreateJobsTables.down(schema).await
    }
}
