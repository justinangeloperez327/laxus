use laxus::prelude::*;

use crate::models::{Post, User};

/// Authors manage their own posts.
pub struct PostPolicy;

impl Policy<User, Post> for PostPolicy {
    fn view(&self, user: &User, post: &Post) -> bool {
        post.published || user.id == post.user_id
    }

    fn update(&self, user: &User, post: &Post) -> bool {
        user.id == post.user_id
    }

    fn delete(&self, user: &User, post: &Post) -> bool {
        user.id == post.user_id
    }
}
