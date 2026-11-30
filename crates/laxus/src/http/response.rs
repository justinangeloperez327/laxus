//! Response helpers: redirects with flash data, JSON, `abort`.

use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Serialize;

use crate::error::{Error, ValidationErrors};

/// Flash values attached to a response; applied to the session by the kernel.
#[derive(Debug, Clone, Default)]
pub(crate) struct FlashData(pub Vec<(String, serde_json::Value)>);

/// Redirect destinations the kernel resolves from the request.
#[derive(Debug, Clone)]
pub(crate) enum RedirectTarget {
    Back,
    Route(String, Vec<(String, String)>),
}

#[derive(Debug, Clone)]
enum Target {
    To(String),
    Back,
    Route(String, Vec<(String, String)>),
}

/// A redirect response, optionally flashing data to the session.
///
/// ```no_run
/// # use laxus::prelude::*;
/// # fn f(id: i64, errors: ValidationErrors) -> (Redirect, Redirect) {
/// # (
/// Redirect::route("posts.show", [("post", id)]).with("status", "Post saved!"),
/// Redirect::back().with_errors(errors),
/// # )
/// # }
/// ```
#[derive(Debug, Clone)]
#[must_use]
pub struct Redirect {
    target: Target,
    status: StatusCode,
    flash: Vec<(String, serde_json::Value)>,
}

impl Redirect {
    fn new(target: Target) -> Self {
        Self {
            target,
            status: StatusCode::FOUND,
            flash: vec![],
        }
    }

    pub fn to(url: impl Into<String>) -> Self {
        Self::new(Target::To(url.into()))
    }

    /// Back to the `Referer` (or `/`).
    pub fn back() -> Self {
        Self::new(Target::Back)
    }

    /// To a named route.
    pub fn route<I, K, V>(name: &str, params: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: ToString,
    {
        let params = params
            .into_iter()
            .map(|(k, v)| (k.into(), v.to_string()))
            .collect();
        Self::new(Target::Route(name.to_string(), params))
    }

    /// To a named route without parameters.
    pub fn to_route(name: &str) -> Self {
        Self::new(Target::Route(name.to_string(), vec![]))
    }

    /// 301 instead of 302.
    pub fn permanent(mut self) -> Self {
        self.status = StatusCode::MOVED_PERMANENTLY;
        self
    }

    /// 303 See Other.
    pub fn see_other(mut self) -> Self {
        self.status = StatusCode::SEE_OTHER;
        self
    }

    /// Flashes `key` for the next request.
    pub fn with(mut self, key: &str, value: impl Serialize) -> Self {
        self.flash.push((
            key.to_string(),
            serde_json::to_value(value).unwrap_or_default(),
        ));
        self
    }

    /// Flashes validation errors (`errors` in templates).
    pub fn with_errors(self, errors: ValidationErrors) -> Self {
        self.with("errors", errors)
    }

    /// Flashes old input (`old()` in templates).
    pub fn with_input(self, input: impl Serialize) -> Self {
        self.with("_old_input", input)
    }
}

/// Shorthand for [`Redirect::to`].
pub fn redirect(url: impl Into<String>) -> Redirect {
    Redirect::to(url)
}

/// Shorthand for [`Redirect::back`].
pub fn back() -> Redirect {
    Redirect::back()
}

impl IntoResponse for Redirect {
    fn into_response(self) -> Response {
        let location = match &self.target {
            Target::To(u) => u.clone(),
            _ => "/".to_string(),
        };
        let mut res = (self.status, [(header::LOCATION, location)]).into_response();
        match self.target {
            Target::Back => {
                res.extensions_mut().insert(RedirectTarget::Back);
            }
            Target::Route(n, p) => {
                res.extensions_mut().insert(RedirectTarget::Route(n, p));
            }
            Target::To(_) => {}
        }
        if !self.flash.is_empty() {
            res.extensions_mut().insert(FlashData(self.flash));
        }
        res
    }
}

/// JSON response helper.
pub fn json<T: Serialize>(value: T) -> axum::Json<T> {
    axum::Json(value)
}

/// Builds an HTTP error to return from a handler: `return Err(abort(403, "Nope"))`.
pub fn abort(status: u16, message: impl Into<String>) -> Error {
    Error::http(status, message)
}

/// Returns `Error::NotFound` when `value` is `None`.
pub fn or_404<T>(value: Option<T>) -> Result<T, Error> {
    value.ok_or(Error::NotFound)
}
