use laxus::prelude::*;

#[derive(Debug, Clone, Default, Serialize, Deserialize, Model)]
#[model(table = "comments", timestamps)]
pub struct Comment {
    pub id: i64,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}
