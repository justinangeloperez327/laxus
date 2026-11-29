use laxus::prelude::*;

#[derive(Debug, Clone, Default, Serialize, Deserialize, Model)]
#[model(table = "posts", timestamps, fillable(title, body))]
pub struct Post {
    pub id: i64,
    pub user_id: i64,
    pub title: String,
    pub slug: Option<String>,
    pub body: String,
    pub published: bool,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}

impl Post {
    /// Local scope: `Post::query(&db).scope(Post::published)`.
    pub fn published(q: laxus::db::ModelQuery<Post>) -> laxus::db::ModelQuery<Post> {
        q.where_("posts.published", true)
    }

    /// First 160 characters of the body.
    pub fn excerpt(&self) -> String {
        let mut s: String = self.body.chars().take(160).collect();
        if self.body.chars().count() > 160 {
            s.push('…');
        }
        s
    }
}

/// `"Hello, World!"` → `"hello-world"`.
pub fn slugify(title: &str) -> String {
    let mut out = String::new();
    for c in title.to_lowercase().chars() {
        if c.is_alphanumeric() {
            out.push(c);
        } else if !out.ends_with('-') && !out.is_empty() {
            out.push('-');
        }
    }
    out.trim_end_matches('-').to_string()
}
