//! The one place Laxus converts names: `BlogPost` → `blog_posts`.
//!
//! Used by `#[derive(Model)]` (default table and route parameter), the router
//! (resource parameters) and the CLI generators, so they always agree.

/// Irregular singular → plural pairs.
const IRREGULAR: &[(&str, &str)] = &[
    ("person", "people"),
    ("man", "men"),
    ("woman", "women"),
    ("child", "children"),
    ("mouse", "mice"),
    ("goose", "geese"),
    ("tooth", "teeth"),
    ("foot", "feet"),
    ("ox", "oxen"),
    ("leaf", "leaves"),
    ("knife", "knives"),
    ("life", "lives"),
    ("wife", "wives"),
    ("half", "halves"),
    ("wolf", "wolves"),
    ("shelf", "shelves"),
    ("thief", "thieves"),
    ("hero", "heroes"),
    ("potato", "potatoes"),
    ("tomato", "tomatoes"),
    ("echo", "echoes"),
    ("index", "indices"),
    ("matrix", "matrices"),
    ("vertex", "vertices"),
    ("criterion", "criteria"),
    ("analysis", "analyses"),
    ("crisis", "crises"),
    ("thesis", "theses"),
];

/// Words that are the same in singular and plural.
const UNCOUNTABLE: &[&str] = &[
    "sheep",
    "fish",
    "deer",
    "series",
    "species",
    "news",
    "equipment",
    "information",
    "money",
    "rice",
    "metadata",
    "feedback",
    "software",
    "hardware",
    "staff",
    "audio",
    "media",
];

fn is_vowel(c: char) -> bool {
    matches!(c, 'a' | 'e' | 'i' | 'o' | 'u')
}

/// `BlogPost`, `blog-post`, `blog post`, `HTTPClient`, `userID` → `blog_post`,
/// `http_client`, `user_id`.
pub fn snake(name: &str) -> String {
    let chars: Vec<char> = name.chars().collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        if c == '-' || c == ' ' || c == '_' {
            if !out.is_empty() && !out.ends_with('_') {
                out.push('_');
            }
            continue;
        }
        if c.is_uppercase() && i > 0 && !out.ends_with('_') {
            let prev = chars[i - 1];
            let next_lower = chars.get(i + 1).is_some_and(|n| n.is_lowercase());
            // boundary after a lower-case letter or digit, or at the end of an
            // acronym ("HTTPClient": the "C" before "lient")
            if prev.is_lowercase() || prev.is_ascii_digit() || (prev.is_uppercase() && next_lower) {
                out.push('_');
            }
        }
        out.extend(c.to_lowercase());
    }
    out.trim_end_matches('_').to_string()
}

/// `blog_post` → `BlogPost`.
pub fn studly(name: &str) -> String {
    snake(name)
        .split('_')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let mut c = p.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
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

fn plural_word(w: &str) -> String {
    if w.is_empty() || UNCOUNTABLE.contains(&w) {
        return w.to_string();
    }
    if let Some((_, p)) = IRREGULAR.iter().find(|(s, _)| *s == w) {
        return p.to_string();
    }
    if let Some((s, p)) = IRREGULAR
        .iter()
        .find(|(s, _)| w.ends_with(&format!("_{s}")))
    {
        return format!("{}{p}", &w[..w.len() - s.len()]);
    }
    let chars: Vec<char> = w.chars().collect();
    let n = chars.len();
    let last = chars[n - 1];
    let before = if n >= 2 { Some(chars[n - 2]) } else { None };
    if last == 'z' {
        // quiz → quizzes, waltz → waltzes
        return if before.is_some_and(is_vowel) && !w.ends_with("zz") {
            format!("{w}zes")
        } else {
            format!("{w}es")
        };
    }
    if last == 'y' && before.is_some_and(|b| !is_vowel(b)) {
        return format!("{}ies", &w[..w.len() - 1]);
    }
    if last == 's' || last == 'x' || w.ends_with("ch") || w.ends_with("sh") {
        return format!("{w}es");
    }
    format!("{w}s")
}

fn singular_word(w: &str) -> String {
    if w.is_empty() || UNCOUNTABLE.contains(&w) {
        return w.to_string();
    }
    if let Some((s, _)) = IRREGULAR.iter().find(|(_, p)| *p == w) {
        return s.to_string();
    }
    if let Some(stem) = w.strip_suffix("zzes") {
        return format!("{stem}z");
    }
    if let Some(stem) = w.strip_suffix("ies") {
        return format!("{stem}y");
    }
    for suffix in ["sses", "xes", "ches", "shes", "zes", "uses"] {
        if w.ends_with(suffix) {
            return w[..w.len() - 2].to_string();
        }
    }
    if w.ends_with("ss") {
        return w.to_string();
    }
    w.strip_suffix('s').unwrap_or(w).to_string()
}

/// Plural of a snake-case name; only the last word changes (`blog_post` → `blog_posts`).
pub fn plural(name: &str) -> String {
    let s = snake(name);
    match s.rsplit_once('_') {
        Some((head, last)) => format!("{head}_{}", plural_word(last)),
        None => plural_word(&s),
    }
}

/// Singular of a snake-case name (`blog_posts` → `blog_post`).
pub fn singular(name: &str) -> String {
    let s = snake(name);
    match s.rsplit_once('_') {
        Some((head, last)) => format!("{head}_{}", singular_word(last)),
        None => singular_word(&s),
    }
}

/// Default table for a model type name: `BlogPost` → `blog_posts`.
pub fn table_name(type_name: &str) -> String {
    plural(&snake(type_name))
}

/// Strips a suffix like `Controller` from a studly name (`PostController` → `Post`).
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
    fn table_names() {
        let cases = [
            ("Post", "posts"),
            ("BlogPost", "blog_posts"),
            ("User", "users"),
            ("Category", "categories"),
            ("Day", "days"),
            ("Box", "boxes"),
            ("Match", "matches"),
            ("Dish", "dishes"),
            ("Bus", "buses"),
            ("Address", "addresses"),
            ("Quiz", "quizzes"),
            ("Waltz", "waltzes"),
            ("Buzz", "buzzes"),
            ("Person", "people"),
            ("SalesPerson", "sales_people"),
            ("Child", "children"),
            ("Leaf", "leaves"),
            ("Roof", "roofs"),
            ("Photo", "photos"),
            ("Hero", "heroes"),
            ("Sheep", "sheep"),
            ("News", "news"),
            ("Series", "series"),
            ("HTTPClient", "http_clients"),
            ("APIKey", "api_keys"),
            ("UserID", "user_ids"),
            ("OAuthToken", "o_auth_tokens"),
            ("Post2Tag", "post2_tags"),
            ("Html5Video", "html5_videos"),
            ("Index", "indices"),
            ("Status", "statuses"),
        ];
        for (model, table) in cases {
            assert_eq!(table_name(model), table, "{model}");
        }
    }

    #[test]
    fn singular_is_the_inverse_for_resources() {
        for (plural_form, single) in [
            ("posts", "post"),
            ("categories", "category"),
            ("boxes", "box"),
            ("quizzes", "quiz"),
            ("people", "person"),
            ("addresses", "address"),
            ("buses", "bus"),
            ("blog_posts", "blog_post"),
            ("sheep", "sheep"),
            ("statuses", "status"),
            ("glass", "glass"),
        ] {
            assert_eq!(singular(plural_form), single, "{plural_form}");
        }
    }

    #[test]
    fn snake_and_studly() {
        for (input, snake_form) in [
            ("BlogPost", "blog_post"),
            ("blog-post", "blog_post"),
            ("blog post", "blog_post"),
            ("HTTPClient", "http_client"),
            ("create_posts_table", "create_posts_table"),
            ("PostController", "post_controller"),
            ("userID", "user_id"),
        ] {
            assert_eq!(snake(input), snake_form, "{input}");
        }
        assert_eq!(studly("create_posts_table"), "CreatePostsTable");
        assert_eq!(studly("http_client"), "HttpClient");
        assert_eq!(title("my-blog"), "My Blog");
        assert_eq!(strip_suffix("PostController", "Controller"), "Post");
    }
}
