//! API resources.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use laxus::db::Paginator;
use laxus::http::api_resource::{ApiResource, Fields};
use laxus::prelude::*;
use serde_json::json;

#[derive(Debug, Clone, Default, Serialize, Model)]
struct Post {
    id: i64,
    title: String,
    password_hint: String,
    published: bool,
}

struct PostResource;

impl ApiResource for PostResource {
    type Model = Post;
    fn transform(p: &Post) -> serde_json::Value {
        Fields::new()
            .field("id", p.id)
            .field("title", &p.title)
            .when(p.published, "url", format!("/posts/{}", p.id))
            .when_some("author", (p.id == 1).then(|| json!({ "name": "Ada" })))
            .merge(json!({ "kind": "post" }))
            .finish()
    }
}

fn posts(n: i64) -> Vec<Post> {
    (1..=n)
        .map(|id| Post {
            id,
            title: format!("P{id}"),
            password_hint: "never shown".into(),
            published: id % 2 == 1,
        })
        .collect()
}

#[test]
fn single_and_collection() {
    let one = PostResource::make(&posts(1)[0]).0;
    assert_eq!(
        one,
        json!({ "data": { "id": 1, "title": "P1", "url": "/posts/1", "author": { "name": "Ada" }, "kind": "post" } })
    );
    assert!(
        !one.to_string().contains("never shown"),
        "hidden field leaked"
    );

    let many = PostResource::collection(&posts(2)).0;
    assert_eq!(
        many["data"][1],
        json!({ "id": 2, "title": "P2", "kind": "post" })
    );
}

#[test]
fn pagination_meta_and_links() {
    let page = Paginator::new(posts(3), 7, 3, 2);
    let body = PostResource::paginate(&page, "/api/posts").0;
    assert_eq!(body["data"].as_array().unwrap().len(), 3);
    assert_eq!(
        body["meta"],
        json!({ "current_page": 2, "per_page": 3, "total": 7, "last_page": 3, "from": 4, "to": 6 })
    );
    assert_eq!(
        body["links"],
        json!({ "first": "/api/posts?page=1", "last": "/api/posts?page=3", "prev": "/api/posts?page=1", "next": "/api/posts?page=3" })
    );
    let last = PostResource::paginate(&Paginator::new(posts(1), 7, 3, 3), "/api/posts?sort=new").0;
    assert_eq!(last["links"]["next"], json!(null));
    assert_eq!(last["links"]["prev"], json!("/api/posts?sort=new&page=2"));
}
