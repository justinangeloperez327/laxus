use laxus::auth::ApiTokens;
use laxus::http::api_resource::ApiResource;
use laxus::prelude::*;
use laxus::serde_json::json;

use crate::events::post_published::PostPublished;
use crate::http::requests::store_post_request::{ApiPostRequest, TokenRequest};
use crate::http::resources::post_resource::PostResource;
use crate::models::post::slugify;
use crate::models::{Post, User};

/// `POST /api/tokens`: exchange credentials for a bearer token.
pub async fn create_token(
    db: Db,
    auth: Auth,
    Valid(input): Valid<TokenRequest>,
) -> Result<Response> {
    let Some(user) = auth.validate::<User>(&input.email, &input.password).await? else {
        return Ok((
            StatusCode::UNAUTHORIZED,
            Json(json!({ "message": "Invalid credentials." })),
        )
            .into_response());
    };
    let token = ApiTokens::create(&db, user.id, "api").await?;
    Ok((StatusCode::CREATED, Json(json!({ "token": token }))).into_response())
}

pub async fn index(db: Db, page: Pagination) -> Result<Json<laxus::serde_json::Value>> {
    let posts = Post::query(&db)
        .scope(Post::published)
        .latest()
        .paginate(page.per_page, page.page)
        .await?;
    Ok(PostResource::paginate(&posts, "/api/posts"))
}

pub async fn show(Bound(post): Bound<Post>) -> Result<Json<laxus::serde_json::Value>> {
    if !post.published {
        return Err(Error::NotFound);
    }
    Ok(PostResource::make(&post))
}

pub async fn store(
    app: Application,
    db: Db,
    auth: Auth,
    Valid(input): Valid<ApiPostRequest>,
) -> Result<(StatusCode, Json<laxus::serde_json::Value>)> {
    let user_id = auth.id().ok_or(Error::Unauthenticated)?;
    let mut post = Post::create(
        &db,
        Post {
            user_id,
            title: input.title,
            body: input.body,
            published: input.published,
            ..Default::default()
        },
    )
    .await?;
    post.slug = Some(format!("{}-{}", slugify(&post.title), post.id));
    post.save(&db).await?;
    if post.published {
        app.dispatch(PostPublished { post_id: post.id }).await?;
    }
    app.cache()
        .forget(super::post_controller::INDEX_CACHE_KEY)
        .await?;
    Ok((StatusCode::CREATED, PostResource::make(&post)))
}

pub async fn me(auth: Auth) -> Result<Json<User>> {
    Ok(Json(auth.user_or_fail().await?))
}
