use laxus::prelude::*;

#[derive(Debug, Clone, Default, Serialize, Deserialize, Model)]
#[model(table = "users", timestamps, fillable(name, email))]
pub struct User {
    pub id: i64,
    pub name: String,
    pub email: String,
    #[serde(skip_serializing)]
    pub password: String,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}

impl Authenticatable for User {
    fn password_hash(&self) -> &str {
        &self.password
    }
}
