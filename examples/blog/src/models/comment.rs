use laxus::prelude::*;

#[derive(Debug, Clone, Default, Serialize, Deserialize, Model)]
#[model(table = "comments", timestamps, fillable(body))]
pub struct Comment {
    pub id: i64,
    pub post_id: i64,
    pub user_id: i64,
    pub body: String,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}
