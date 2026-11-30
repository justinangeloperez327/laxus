//! Request extractors: the application, container services, the database and
//! route model binding.

use std::collections::HashMap;
use std::sync::Arc;

use axum::extract::{FromRequestParts, Path, Query};
use axum::http::request::Parts;
use serde::Deserialize;

use crate::app::Application;
use crate::db::{Db, Model};
use crate::error::{Error, Result};

fn app_from(parts: &Parts) -> Result<Application> {
    parts
        .extensions
        .get::<Application>()
        .cloned()
        .ok_or_else(|| Error::msg("Laxus application is not available on this request"))
}

impl<S: Send + Sync> FromRequestParts<S> for Application {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self> {
        app_from(parts)
    }
}

/// Resolves a service from the container: `Inject(mailer): Inject<Mailer>`.
pub struct Inject<T: ?Sized>(pub Arc<T>);

impl<T: ?Sized> std::ops::Deref for Inject<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

impl<S, T> FromRequestParts<S> for Inject<T>
where
    S: Send + Sync,
    T: ?Sized + Send + Sync + 'static,
{
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self> {
        Ok(Inject(app_from(parts)?.make::<T>()?))
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Db {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self> {
        app_from(parts)?.db()
    }
}

/// Route model binding: loads `M` by the route parameter named `M::ROUTE_PARAM`
/// (or the only/last parameter) and responds 404 when it does not exist.
///
/// ```no_run
/// # use laxus::prelude::*;
/// # #[derive(Debug, Clone, Default, Serialize, Model)] struct Post { id: i64, title: String }
/// async fn show(Bound(post): Bound<Post>) -> Json<Post> {
///     Json(post)
/// }
/// ```
pub struct Bound<M>(pub M);

impl<M> std::ops::Deref for Bound<M> {
    type Target = M;
    fn deref(&self) -> &M {
        &self.0
    }
}

impl<S: Send + Sync, M: Model> FromRequestParts<S> for Bound<M> {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self> {
        let Path(params) = Path::<Vec<(String, String)>>::from_request_parts(parts, state)
            .await
            .map_err(|_| Error::NotFound)?;
        let value = params
            .iter()
            .find(|(k, _)| k == M::ROUTE_PARAM)
            .or(params.last())
            .map(|(_, v)| v.clone())
            .ok_or(Error::NotFound)?;
        let db = app_from(parts)?.db()?;
        let key = match value.parse::<i64>() {
            Ok(i) => crate::db::Value::Int(i),
            Err(_) => crate::db::Value::Text(value),
        };
        Ok(Bound(M::find_or_fail(&db, key).await?))
    }
}

/// `?page=2&per_page=20` with sane bounds (per_page ≤ 100, default 15).
#[derive(Debug, Clone, Copy)]
pub struct Pagination {
    pub page: u64,
    pub per_page: u64,
}

impl<S: Send + Sync> FromRequestParts<S> for Pagination {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self> {
        #[derive(Deserialize)]
        struct Q {
            page: Option<String>,
            per_page: Option<String>,
        }
        let q = Query::<Q>::from_request_parts(parts, state)
            .await
            .ok()
            .map(|q| q.0);
        let page = q
            .as_ref()
            .and_then(|q| q.page.as_deref())
            .and_then(|p| p.parse().ok())
            .unwrap_or(1u64)
            .max(1);
        let per_page = q
            .as_ref()
            .and_then(|q| q.per_page.as_deref())
            .and_then(|p| p.parse().ok())
            .unwrap_or(15u64)
            .clamp(1, 100);
        Ok(Pagination { page, per_page })
    }
}

/// Raw query parameters as a map.
pub struct QueryMap(pub HashMap<String, String>);

impl<S: Send + Sync> FromRequestParts<S> for QueryMap {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> Result<Self> {
        let q = parts.uri.query().unwrap_or_default();
        Ok(QueryMap(
            form_urlencoded::parse(q.as_bytes()).into_owned().collect(),
        ))
    }
}
