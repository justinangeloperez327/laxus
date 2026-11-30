use laxus::prelude::*;

#[derive(Debug, Clone, Default, Serialize, Model)]
#[model(timestamps, soft_deletes, fillable(title))]
struct Post {
    id: i64,
    title: String,
    created_at: Option<String>,
    updated_at: Option<String>,
    deleted_at: Option<String>,
    #[model(skip)]
    #[serde(skip)]
    cache: u8,
}

#[derive(Deserialize, Validate)]
struct Input {
    #[validate(required, min = 3, max = 10, alpha_dash)]
    name: String,
    #[validate(image, max = 1024)]
    avatar: Option<UploadedFile>,
}

fn main() {
    assert_eq!(Post::TABLE, "posts");
    assert_eq!(Post::TITLE, "title");
}
