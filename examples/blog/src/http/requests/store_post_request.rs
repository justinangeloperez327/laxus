use laxus::prelude::*;

/// Use as `Valid(input): Valid<StorePostRequest>` in a handler.
#[derive(Debug, Deserialize, Validate)]
pub struct StorePostRequest {
    #[validate(required, max = 255)]
    pub name: String,
}
