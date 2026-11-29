use laxus::prelude::*;

use crate::models::{Post, User};

/// Register in a provider's `boot`: `app.gate().policy(PostPolicy);`
/// Check with `gate.authorize("update", &user, &post)?`.
pub struct PostPolicy;

impl Policy<User, Post> for PostPolicy {
    fn view(&self, _user: &User, _post: &Post) -> bool {
        true
    }

    fn update(&self, _user: &User, _post: &Post) -> bool {
        false
    }

    fn delete(&self, _user: &User, _post: &Post) -> bool {
        false
    }
}
