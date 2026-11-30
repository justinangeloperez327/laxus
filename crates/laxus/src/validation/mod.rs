//! Validation: `#[derive(Validate)]` request structs and the `Valid<T>` extractor
//! (Laravel's Form Requests).
//!
//! ```no_run
//! use laxus::prelude::*;
//!
//! #[derive(Deserialize, Validate)]
//! pub struct StorePost {
//!     #[validate(required, min = 3, max = 255)]
//!     pub title: String,
//!     #[validate(required, email, unique = "users,email")]
//!     pub email: String,
//! }
//!
//! async fn store(Valid(input): Valid<StorePost>) -> Result<Redirect> {
//!     println!("{}", input.title);
//!     Ok(Redirect::back())
//! }
//! ```
//!
//! Rules: `required`, `email`, `url`, `min = n`, `max = n`, `numeric`, `integer`,
//! `alpha`, `alpha_num`, `alpha_dash`, `in_list = "a,b"`, `not_in = "a,b"`,
//! `regex = "..."`, `confirmed`, `same = "field"`, `accepted`, `date`,
//! `unique = "table,column"`, `exists = "table,column"`, `custom = path::to_fn`.
//! Fields without `required` are only validated when present (non-empty).

use async_trait::async_trait;
use axum::extract::{FromRequest, Request};
use axum::http::{Method, header};
use serde::de::DeserializeOwned;

use crate::app::Application;
use crate::db::Value as DbValue;
use crate::error::{Error, Result, ValidationErrors};
use crate::translation::replace_placeholders;

mod extract;
mod value;

#[allow(unused_imports)]
pub use extract::*;
#[allow(unused_imports)]
pub use value::*;

/// Data available to rules while validating.
pub struct Context<'a> {
    pub app: Option<&'a Application>,
    /// Raw input (used by `confirmed` and `same`).
    pub input: &'a serde_json::Value,
}

impl<'a> Context<'a> {
    pub fn new(app: Option<&'a Application>, input: &'a serde_json::Value) -> Self {
        Self { app, input }
    }

    fn attribute(&self, field: &str) -> String {
        if let Some(t) = self.app.and_then(|a| {
            a.translator()
                .get_opt(&format!("validation.attributes.{field}"), &[])
        }) {
            return t;
        }
        field.replace('_', " ")
    }

    /// The message for a failed rule.
    pub fn message(&self, failure: &Failure, field: &str) -> String {
        if let Some(m) = &failure.message {
            return m.clone();
        }
        let attribute = self.attribute(field);
        let mut params: Vec<(&str, &str)> = vec![("attribute", attribute.as_str())];
        params.extend(failure.params.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        let key = format!("validation.{}", failure.rule);
        if let Some(t) = self.app.and_then(|a| a.translator().get_opt(&key, &params)) {
            return t;
        }
        replace_placeholders(default_message(&failure.rule), &params)
    }
}

/// Implemented by `#[derive(Validate)]`.
#[async_trait]
pub trait Validate: Send + Sync {
    async fn validate(&self, ctx: &Context<'_>) -> std::result::Result<(), ValidationErrors>;
}

/// Optional nested values validate only when present.
#[async_trait]
impl<T: Validate> Validate for Option<T> {
    async fn validate(&self, ctx: &Context<'_>) -> std::result::Result<(), ValidationErrors> {
        match self {
            Some(v) => v.validate(ctx).await,
            None => Ok(()),
        }
    }
}

/// A failed rule.
#[derive(Debug, Clone)]
pub struct Failure {
    pub rule: String,
    pub params: Vec<(String, String)>,
    pub message: Option<String>,
}

impl Failure {
    pub fn new(rule: &str) -> Self {
        Self {
            rule: rule.to_string(),
            params: vec![],
            message: None,
        }
    }
    pub fn param(mut self, k: &str, v: impl ToString) -> Self {
        self.params.push((k.to_string(), v.to_string()));
        self
    }
    /// A failure with a fixed message (for `custom` rules).
    pub fn message(msg: impl Into<String>) -> Self {
        Self {
            rule: "custom".into(),
            params: vec![],
            message: Some(msg.into()),
        }
    }
}

pub type RuleResult = std::result::Result<(), Failure>;

fn default_message(rule: &str) -> &'static str {
    match rule {
        "required" => "The :attribute field is required.",
        "email" => "The :attribute field must be a valid email address.",
        "url" => "The :attribute field must be a valid URL.",
        "min.string" => "The :attribute field must be at least :min characters.",
        "min.numeric" => "The :attribute field must be at least :min.",
        "min.array" => "The :attribute field must have at least :min items.",
        "max.string" => "The :attribute field must not be greater than :max characters.",
        "max.numeric" => "The :attribute field must not be greater than :max.",
        "max.array" => "The :attribute field must not have more than :max items.",
        "min.file" => "The :attribute field must be at least :min kilobytes.",
        "max.file" => "The :attribute field must not be greater than :max kilobytes.",
        "file" => "The :attribute field must be a file.",
        "image" => "The :attribute field must be an image.",
        "mimes" | "mimetypes" => "The :attribute field must be a file of type: :values.",
        "numeric" => "The :attribute field must be a number.",
        "integer" => "The :attribute field must be an integer.",
        "alpha" => "The :attribute field must only contain letters.",
        "alpha_num" => "The :attribute field must only contain letters and numbers.",
        "alpha_dash" => {
            "The :attribute field must only contain letters, numbers, dashes, and underscores."
        }
        "in" | "not_in" | "exists" => "The selected :attribute is invalid.",
        "regex" => "The :attribute field format is invalid.",
        "confirmed" => "The :attribute field confirmation does not match.",
        "same" => "The :attribute field must match :other.",
        "accepted" => "The :attribute field must be accepted.",
        "date" => "The :attribute field must be a valid date.",
        "unique" => "The :attribute has already been taken.",
        _ => "The :attribute field is invalid.",
    }
}

/// Rule implementations used by the derive macro (also usable directly).
pub mod rules;

#[cfg(test)]
mod tests {
    use super::rules::*;

    #[test]
    fn basic_rules() {
        assert!(required(&"".to_string()).is_err());
        assert!(required(&"x".to_string()).is_ok());
        assert!(email(&"a@b.co".to_string()).is_ok());
        assert!(email(&"a@b".to_string()).is_err());
        assert!(url(&"https://laxus.dev/x".to_string()).is_ok());
        assert!(url(&"ftp://x".to_string()).is_err());
        assert_eq!(min(&"ab".to_string(), 3.0).unwrap_err().rule, "min.string");
        assert_eq!(max(&10i64, 5.0).unwrap_err().rule, "max.numeric");
        assert!(in_list(&"b".to_string(), "a, b").is_ok());
        assert!(regex(&"abc123".to_string(), "^[a-z]+[0-9]+$").is_ok());
        assert!(date(&"2026-11-27".to_string()).is_ok());
        assert!(alpha_dash(&"a-b_c".to_string()).is_ok());
    }
}
