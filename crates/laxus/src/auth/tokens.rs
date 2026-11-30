//! Personal API tokens.

#[allow(unused_imports)]
use super::*;

/// Personal API tokens stored hashed in `api_tokens`.
pub struct ApiTokens;

impl ApiTokens {
    /// Creates a token and returns the plain-text value (shown once).
    pub async fn create(db: &Db, user_id: i64, name: &str) -> Result<String> {
        let secret = random_token(32);
        let id = db
            .table("api_tokens")
            .insert_get_id(
                [
                    ("user_id", Value::from(user_id)),
                    ("name", name.into()),
                    ("token", sha256_hex(&secret).into()),
                    ("created_at", crate::db::orm::now_string().into()),
                ],
                "id",
            )
            .await?;
        Ok(format!("{id}|{secret}"))
    }

    pub async fn find_user_id(db: &Db, token: &str) -> Result<Option<i64>> {
        let secret = token.split_once('|').map(|(_, s)| s).unwrap_or(token);
        let row = db
            .table("api_tokens")
            .where_("token", sha256_hex(secret))
            .first()
            .await?;
        let Some(row) = row else { return Ok(None) };
        let id: i64 = row.get("id")?;
        db.table("api_tokens")
            .where_("id", id)
            .update([("last_used_at", crate::db::orm::now_string())])
            .await?;
        Ok(Some(row.get("user_id")?))
    }

    pub async fn revoke_all(db: &Db, user_id: i64) -> Result<u64> {
        db.table("api_tokens")
            .where_("user_id", user_id)
            .delete()
            .await
    }
}

/// Migration for [`ApiTokens`].
pub struct CreateApiTokensTable;

#[async_trait]
impl crate::db::Migration for CreateApiTokensTable {
    fn name(&self) -> &str {
        "0000_00_00_000002_create_api_tokens_table"
    }
    async fn up(&self, schema: &Schema) -> Result<()> {
        schema
            .create("api_tokens", |t| {
                t.id();
                t.big_integer("user_id").index();
                t.string("name");
                t.string_len("token", 64).unique();
                t.timestamp("last_used_at").nullable();
                t.timestamp("created_at").nullable();
            })
            .await
    }
    async fn down(&self, schema: &Schema) -> Result<()> {
        schema.drop_if_exists("api_tokens").await
    }
}
