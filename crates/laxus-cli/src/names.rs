//! Name conversions used by the generators.

/// `BlogPost` / `blog-post` / `blog post` → `blog_post`.
pub fn snake(name: &str) -> String {
    let mut out = String::new();
    let mut prev_lower = false;
    for c in name.chars() {
        if c == '-' || c == ' ' || c == '_' {
            if !out.ends_with('_') && !out.is_empty() {
                out.push('_');
            }
            prev_lower = false;
        } else if c.is_uppercase() {
            if prev_lower && !out.ends_with('_') {
                out.push('_');
            }
            out.extend(c.to_lowercase());
            prev_lower = false;
        } else {
            out.push(c);
            prev_lower = c.is_lowercase() || c.is_ascii_digit();
        }
    }
    out.trim_matches('_').to_string()
}

/// `blog_post` → `BlogPost`.
pub fn studly(name: &str) -> String {
    snake(name)
        .split('_')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let mut c = p.chars();
            match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }
        })
        .collect()
}

/// `blog_post` → `Blog Post`.
pub fn title(name: &str) -> String {
    snake(name)
        .split('_')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let mut c = p.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        })
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn plural(word: &str) -> String {
    let vowel_y = ["ay", "ey", "iy", "oy", "uy"]
        .iter()
        .any(|s| word.ends_with(s));
    if word.ends_with('y') && !vowel_y {
        format!("{}ies", &word[..word.len() - 1])
    } else if word.ends_with('s')
        || word.ends_with('x')
        || word.ends_with("ch")
        || word.ends_with("sh")
    {
        format!("{word}es")
    } else {
        format!("{word}s")
    }
}

/// Removes a suffix like `Controller` (case-insensitive) from a studly name.
pub fn strip_suffix(name: &str, suffix: &str) -> String {
    let s = studly(name);
    match s.strip_suffix(suffix) {
        Some(stem) if !stem.is_empty() => stem.to_string(),
        _ => s,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversions() {
        assert_eq!(snake("BlogPost"), "blog_post");
        assert_eq!(snake("blog-post"), "blog_post");
        assert_eq!(snake("HTTPClient"), "httpclient");
        assert_eq!(snake("create_posts_table"), "create_posts_table");
        assert_eq!(studly("create_posts_table"), "CreatePostsTable");
        assert_eq!(studly("PostController"), "PostController");
        assert_eq!(title("my-blog"), "My Blog");
        assert_eq!(plural("category"), "categories");
        assert_eq!(plural("post"), "posts");
        assert_eq!(plural("day"), "days");
        assert_eq!(plural("box"), "boxes");
        assert_eq!(strip_suffix("PostController", "Controller"), "Post");
    }
}
