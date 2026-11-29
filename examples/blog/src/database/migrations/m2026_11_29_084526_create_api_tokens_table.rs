use laxus::prelude::*;

/// Tables used by the framework's database drivers.
pub struct CreateApiTokensTable;

#[async_trait]
impl Migration for CreateApiTokensTable {
    fn name(&self) -> &str {
        "2026_11_29_084526_create_api_tokens_table"
    }

    async fn up(&self, schema: &Schema) -> Result<()> {
        laxus::auth::CreateApiTokensTable.up(schema).await
    }

    async fn down(&self, schema: &Schema) -> Result<()> {
        laxus::auth::CreateApiTokensTable.down(schema).await
    }
}
