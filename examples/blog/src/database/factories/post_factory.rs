use laxus::prelude::*;

use crate::models::Post;

impl Factory for Post {
    fn definition(_f: &mut Faker) -> Self {
        Post {
            ..Default::default()
        }
    }
}
