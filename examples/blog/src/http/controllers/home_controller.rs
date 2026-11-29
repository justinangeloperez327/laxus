use laxus::prelude::*;

pub async fn index(views: Views) -> Result<Html<String>> {
    views.render("welcome", context! {})
}
