use laxus::prelude::*;

#[derive(Debug, Clone, Default, Model)]
#[model(fillable(cache))]
struct Post {
    id: i64,
    #[model(skip)]
    cache: u8,
}

fn main() {}
