use laxus::prelude::*;

#[derive(Debug, Clone, Default, Model)]
#[model(fillable(title, bdoy))]
struct Post {
    id: i64,
    title: String,
    body: String,
}

fn main() {}
