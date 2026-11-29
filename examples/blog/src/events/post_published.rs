/// Dispatch with `app.dispatch(PostPublished { .. }).await?`.
#[derive(Debug, Clone)]
pub struct PostPublished {
    pub id: i64,
}
