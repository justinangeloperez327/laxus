use laxus::prelude::*;

// Register with:
// r.resource("posts", Resource::new()
//     .index(post_controller::index).create(post_controller::create).store(post_controller::store)
//     .show(post_controller::show).edit(post_controller::edit).update(post_controller::update).destroy(post_controller::destroy));

pub async fn index() -> Result<Html<String>> {
    Ok(Html("posts.index".into()))
}

pub async fn create() -> Result<Html<String>> {
    Ok(Html("posts.create".into()))
}

pub async fn store() -> Result<Redirect> {
    Ok(Redirect::to_route("posts.index"))
}

pub async fn show(Path(id): Path<i64>) -> Result<Html<String>> {
    Ok(Html(format!("posts.show {id}")))
}

pub async fn edit(Path(id): Path<i64>) -> Result<Html<String>> {
    Ok(Html(format!("posts.edit {id}")))
}

pub async fn update(Path(id): Path<i64>) -> Result<Redirect> {
    Ok(Redirect::route("posts.show", [("post", id)]))
}

pub async fn destroy(Path(_id): Path<i64>) -> Result<Redirect> {
    Ok(Redirect::to_route("posts.index"))
}
