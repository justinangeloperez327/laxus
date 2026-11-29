use laxus::prelude::*;

#[derive(Debug, Deserialize, Validate)]
pub struct LoginRequest {
    #[validate(required, email)]
    pub email: String,
    #[validate(required)]
    pub password: String,
}

#[derive(Debug, Deserialize, Validate)]
pub struct RegisterRequest {
    #[validate(required, max = 255)]
    pub name: String,
    #[validate(required, email, max = 255, unique = "users,email")]
    pub email: String,
    #[validate(required, min = 8, confirmed)]
    pub password: String,
}
