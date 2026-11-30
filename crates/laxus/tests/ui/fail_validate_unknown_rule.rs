use laxus::prelude::*;

#[derive(Deserialize, Validate)]
struct Input {
    #[validate(required, emial)]
    email: String,
}

fn main() {}
