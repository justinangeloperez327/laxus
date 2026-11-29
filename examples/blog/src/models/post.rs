use laxus::prelude::*;

#[derive(Debug, Clone, Default, Serialize, Deserialize, Model)]
#[model(table = "posts", timestamps)]
pub struct Post {
    pub id: i64,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}
