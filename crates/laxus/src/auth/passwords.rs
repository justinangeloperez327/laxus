//! Password reset tokens.

#[allow(unused_imports)]
use super::*;

// ---------------------------------------------------------------------------
// Password reset
// ---------------------------------------------------------------------------

/// Password-reset tokens stored (hashed) in `password_reset_tokens`.
pub struct PasswordBroker;

impl PasswordBroker {
    fn now() -> i64 {
        chrono::Utc::now().timestamp()
    }

    /// Creates a reset token for `email` (replacing any previous one) and returns
    /// the plain token to put in the link.
    pub async fn create_token(db: &Db, email: &str) -> Result<String> {
        let token = random_token(32);
        db.table("password_reset_tokens")
            .where_("email", email)
            .delete()
            .await?;
        db.table("password_reset_tokens")
            .insert([
                ("email", Value::from(email)),
                ("token", sha256_hex(&token).into()),
                ("created_at", Value::from(Self::now())),
            ])
            .await?;
        Ok(token)
    }

    /// Whether `token` is valid for `email` and younger than `expire_minutes`.
    pub async fn token_valid(
        db: &Db,
        email: &str,
        token: &str,
        expire_minutes: i64,
    ) -> Result<bool> {
        let Some(row) = db
            .table("password_reset_tokens")
            .where_("email", email)
            .first()
            .await?
        else {
            return Ok(false);
        };
        let stored: String = row.get("token")?;
        let created: i64 = row.get("created_at")?;
        let fresh = Self::now() - created <= expire_minutes * 60;
        Ok(
            fresh
                && crate::crypt::constant_time_eq(stored.as_bytes(), sha256_hex(token).as_bytes()),
        )
    }

    pub async fn delete_token(db: &Db, email: &str) -> Result<()> {
        db.table("password_reset_tokens")
            .where_("email", email)
            .delete()
            .await
            .map(|_| ())
    }

    /// Verifies the token, sets the new password hash on `users.password`
    /// (or `auth.users_table`) and deletes the token. Returns `false` for a bad token.
    pub async fn reset(
        app: &Application,
        email: &str,
        token: &str,
        new_password: &str,
    ) -> Result<bool> {
        let db = app.db()?;
        let expire = app.config().int("auth.passwords.expire", 60);
        if !Self::token_valid(&db, email, token, expire).await? {
            return Ok(false);
        }
        let table = app.config().string("auth.users_table", "users");
        let updated = db
            .table(&table)
            .where_("email", email)
            .update([("password", Hash::make(new_password)?)])
            .await?;
        Self::delete_token(&db, email).await?;
        Ok(updated > 0)
    }
}

/// Migration for [`PasswordBroker`].
pub struct CreatePasswordResetTokensTable;

#[async_trait]
impl crate::db::Migration for CreatePasswordResetTokensTable {
    fn name(&self) -> &str {
        "0000_00_00_000005_create_password_reset_tokens_table"
    }
    async fn up(&self, schema: &Schema) -> Result<()> {
        schema
            .create("password_reset_tokens", |t| {
                t.string("email").primary();
                t.string_len("token", 64);
                t.big_integer("created_at");
            })
            .await
    }
    async fn down(&self, schema: &Schema) -> Result<()> {
        schema.drop_if_exists("password_reset_tokens").await
    }
}
