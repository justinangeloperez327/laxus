use std::time::Duration;

use laxus::prelude::*;

#[derive(Debug, Serialize, Deserialize)]
pub struct Stats {
    pub users: i64,
    pub posts: i64,
    pub comments: i64,
}

/// `GET /admin`: site statistics (cached for a minute).
pub async fn index(app: Application, db: Db, views: Views) -> Result<Html<String>> {
    let stats = app
        .cache()
        .remember("admin.stats", Duration::from_secs(60), || async {
            Ok(Stats {
                users: db.table("users").count().await?,
                posts: db.table("posts").count().await?,
                comments: db.table("comments").count().await?,
            })
        })
        .await?;
    views.render("admin", context! { stats })
}
