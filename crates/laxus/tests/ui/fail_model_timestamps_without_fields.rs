use laxus::prelude::*;

#[derive(Debug, Clone, Default, Model)]
#[model(timestamps)]
struct Post {
    id: i64,
    created_at: Option<String>,
}

fn main() {}
