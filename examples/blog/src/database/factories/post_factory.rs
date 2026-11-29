use laxus::prelude::*;

use crate::models::Post;
use crate::models::post::slugify;

impl Factory for Post {
    fn definition(f: &mut Faker) -> Self {
        let title = f.sentence();
        Post {
            slug: Some(format!("{}-{}", slugify(&title), f.number(1000, 9999))),
            title,
            body: f.paragraph(),
            published: true,
            ..Default::default()
        }
    }
}
