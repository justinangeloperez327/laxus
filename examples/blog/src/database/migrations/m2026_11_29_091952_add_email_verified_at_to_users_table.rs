use laxus::prelude::*;

pub struct AddEmailVerifiedAtToUsersTable;

#[async_trait]
impl Migration for AddEmailVerifiedAtToUsersTable {
    fn name(&self) -> &str {
        "2026_11_29_091952_add_email_verified_at_to_users_table"
    }

    async fn up(&self, schema: &Schema) -> Result<()> {
        schema
            .table("users", |t| {
                t.timestamp("email_verified_at").nullable();
            })
            .await
    }

    async fn down(&self, schema: &Schema) -> Result<()> {
        schema
            .table("users", |t| {
                t.drop_column("email_verified_at");
            })
            .await
    }
}
