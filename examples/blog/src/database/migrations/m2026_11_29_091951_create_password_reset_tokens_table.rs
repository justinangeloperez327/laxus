use laxus::prelude::*;

/// Tables used by the framework's database drivers.
pub struct CreatePasswordResetTokensTable;

#[async_trait]
impl Migration for CreatePasswordResetTokensTable {
    fn name(&self) -> &str {
        "2026_11_29_091951_create_password_reset_tokens_table"
    }

    async fn up(&self, schema: &Schema) -> Result<()> {
        laxus::auth::CreatePasswordResetTokensTable.up(schema).await
    }

    async fn down(&self, schema: &Schema) -> Result<()> {
        laxus::auth::CreatePasswordResetTokensTable
            .down(schema)
            .await
    }
}
