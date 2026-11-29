use laxus::prelude::*;

#[derive(Debug, Deserialize, Validate)]
pub struct StorePostRequest {
    #[validate(required, min = 3, max = 255)]
    pub title: String,
    #[validate(required, min = 10)]
    pub body: String,
    /// Checkbox: present ("on") when ticked.
    pub published: Option<String>,
}

impl StorePostRequest {
    pub fn is_published(&self) -> bool {
        self.published
            .as_deref()
            .is_some_and(|v| matches!(v, "on" | "1" | "true" | "yes"))
    }
}

#[derive(Debug, Deserialize, Validate)]
pub struct StoreCommentRequest {
    #[validate(required, max = 2000)]
    pub body: String,
}

#[derive(Debug, Deserialize, Validate)]
pub struct TokenRequest {
    #[validate(required, email)]
    pub email: String,
    #[validate(required)]
    pub password: String,
}

/// JSON body for `POST /api/posts`.
#[derive(Debug, Deserialize, Validate)]
pub struct ApiPostRequest {
    #[validate(required, min = 3, max = 255)]
    pub title: String,
    #[validate(required, min = 10)]
    pub body: String,
    #[serde(default)]
    pub published: bool,
}
