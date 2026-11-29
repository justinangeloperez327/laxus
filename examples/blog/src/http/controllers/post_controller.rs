use std::time::Duration;

use laxus::db::Paginator;
use laxus::db::orm::load_belongs_to;
use laxus::prelude::*;

use crate::events::post_published::PostPublished;
use crate::http::requests::store_post_request::StorePostRequest;
use crate::models::post::slugify;
use crate::models::{Comment, Post, User};

/// Cache key for the first page of the post list.
pub const INDEX_CACHE_KEY: &str = "posts.index.page1";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PostCard {
    pub post: Post,
    pub excerpt: String,
    pub author: String,
}

async fn load_index(db: &Db, page: u64) -> Result<Paginator<PostCard>> {
    let posts = Post::query(db)
        .scope(Post::published)
        .latest()
        .order_by_desc("posts.id")
        .paginate(10, page)
        .await?;
    let authors = load_belongs_to::<Post, User>(db, &posts.data, "user_id").await?;
    let cards = posts
        .data
        .iter()
        .zip(authors)
        .map(|(p, a)| PostCard {
            excerpt: p.excerpt(),
            author: a.map(|u| u.name).unwrap_or_default(),
            post: p.clone(),
        })
        .collect();
    Ok(Paginator::new(
        cards,
        posts.total,
        posts.per_page,
        posts.current_page,
    ))
}

pub async fn index(
    app: Application,
    db: Db,
    views: Views,
    page: Pagination,
) -> Result<Html<String>> {
    let posts = if page.page == 1 {
        app.cache()
            .remember(INDEX_CACHE_KEY, Duration::from_secs(60), || {
                load_index(&db, 1)
            })
            .await?
    } else {
        load_index(&db, page.page).await?
    };
    views.render("posts.index", context! { posts })
}

pub async fn show(
    app: Application,
    db: Db,
    auth: Auth,
    views: Views,
    Bound(post): Bound<Post>,
) -> Result<Html<String>> {
    let user: Option<User> = auth.user().await?;
    let visible = post.published
        || user
            .as_ref()
            .is_some_and(|u| app.gate().allows("view", u, &post));
    if !visible {
        return Err(Error::NotFound);
    }
    let author: User = post
        .belongs_to::<User>(&db, "user_id")
        .first_or_fail()
        .await?;
    let comments = Comment::query(&db)
        .where_("post_id", post.id)
        .oldest()
        .get_with_one::<User>("user_id")
        .await?;
    let comments: Vec<_> = comments
        .into_iter()
        .map(|(c, u)| context! { body => c.body, created_at => c.created_at, author => u.map(|u| u.name) })
        .collect();
    let can_edit = user
        .as_ref()
        .is_some_and(|u| app.gate().allows("update", u, &post));
    views.render(
        "posts.show",
        context! { post, author, comments, can_edit, signed_in => user.is_some() },
    )
}

pub async fn create(views: Views) -> Result<Html<String>> {
    views.render("posts.create", context! {})
}

pub async fn store(
    app: Application,
    db: Db,
    auth: Auth,
    Valid(input): Valid<StorePostRequest>,
) -> Result<Redirect> {
    let user: User = auth.user_or_fail().await?;
    let published = input.is_published();
    let mut post = Post::create(
        &db,
        Post {
            user_id: user.id,
            title: input.title,
            body: input.body,
            published,
            ..Default::default()
        },
    )
    .await?;
    post.slug = Some(format!("{}-{}", slugify(&post.title), post.id));
    post.save(&db).await?;
    if published {
        app.dispatch(PostPublished { post_id: post.id }).await?;
    }
    app.cache().forget(INDEX_CACHE_KEY).await?;
    Ok(Redirect::route("posts.show", [("post", post.id)]).with("status", "Post created."))
}

pub async fn edit(
    app: Application,
    auth: Auth,
    views: Views,
    Bound(post): Bound<Post>,
) -> Result<Html<String>> {
    let user: User = auth.user_or_fail().await?;
    app.gate().authorize("update", &user, &post)?;
    views.render("posts.edit", context! { post })
}

pub async fn update(
    app: Application,
    db: Db,
    auth: Auth,
    Bound(mut post): Bound<Post>,
    Valid(input): Valid<StorePostRequest>,
) -> Result<Redirect> {
    let user: User = auth.user_or_fail().await?;
    app.gate().authorize("update", &user, &post)?;
    let newly_published = !post.published && input.is_published();
    post.published = input.is_published();
    post.title = input.title;
    post.body = input.body;
    post.save(&db).await?;
    if newly_published {
        app.dispatch(PostPublished { post_id: post.id }).await?;
    }
    app.cache().forget(INDEX_CACHE_KEY).await?;
    Ok(Redirect::route("posts.show", [("post", post.id)]).with("status", "Post updated."))
}

pub async fn destroy(
    app: Application,
    db: Db,
    auth: Auth,
    Bound(mut post): Bound<Post>,
) -> Result<Redirect> {
    let user: User = auth.user_or_fail().await?;
    app.gate().authorize("delete", &user, &post)?;
    post.delete(&db).await?;
    app.cache().forget(INDEX_CACHE_KEY).await?;
    Ok(Redirect::to_route("posts.index").with("status", "Post deleted."))
}
