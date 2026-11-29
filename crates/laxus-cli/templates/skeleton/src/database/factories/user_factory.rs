use laxus::prelude::*;

use crate::models::User;

impl Factory for User {
    fn definition(f: &mut Faker) -> Self {
        User {
            name: f.name(),
            email: f.email(),
            password: Hash::make("password").expect("hash"),
            email_verified_at: Some(laxus::db::orm::now_string()),
            ..Default::default()
        }
    }
}
