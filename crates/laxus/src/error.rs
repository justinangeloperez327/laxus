//! Framework error type and the HTTP error report carried through responses.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Serialize;

/// Result alias used throughout Laxus.
pub type Result<T, E = Error> = std::result::Result<T, E>;

/// Field → messages map produced by validation.
#[derive(Debug, Clone, Default, Serialize, serde::Deserialize, PartialEq)]
#[serde(transparent)]
pub struct ValidationErrors(pub BTreeMap<String, Vec<String>>);

impl ValidationErrors {
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a message for `field`.
    pub fn add(&mut self, field: impl Into<String>, message: impl Into<String>) {
        self.0.entry(field.into()).or_default().push(message.into());
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn has(&self, field: &str) -> bool {
        self.0.contains_key(field)
    }

    /// First message for `field`, if any.
    pub fn first(&self, field: &str) -> Option<&str> {
        self.0
            .get(field)
            .and_then(|m| m.first())
            .map(String::as_str)
    }

    pub fn into_result(self) -> std::result::Result<(), ValidationErrors> {
        if self.is_empty() { Ok(()) } else { Err(self) }
    }
}

/// The error type for every fallible Laxus operation.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Not Found")]
    NotFound,
    #[error("Unauthenticated.")]
    Unauthenticated,
    #[error("This action is unauthorized.")]
    Forbidden,
    #[error("The given data was invalid.")]
    Validation {
        errors: ValidationErrors,
        input: serde_json::Value,
    },
    #[error("{1}")]
    Http(StatusCode, String),
    #[error("database error: {0}")]
    Database(#[from] sqlx::Error),
    #[error("container: {0}")]
    Container(String),
    #[error("config: {0}")]
    Config(String),
    #[error("view: {0}")]
    View(#[from] minijinja::Error),
    #[error("json: {0}")]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Other(#[from] anyhow::Error),
}

impl Error {
    /// An HTTP error with a status code and message (`abort(404, "...")`).
    pub fn http(status: u16, message: impl Into<String>) -> Self {
        Error::Http(
            StatusCode::from_u16(status).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR),
            message.into(),
        )
    }

    /// Wraps any displayable error as [`Error::Other`].
    pub fn msg(message: impl std::fmt::Display) -> Self {
        Error::Other(anyhow::anyhow!("{message}"))
    }

    /// Validation failure without captured input.
    pub fn validation(errors: ValidationErrors) -> Self {
        Error::Validation {
            errors,
            input: serde_json::Value::Null,
        }
    }

    pub fn status(&self) -> StatusCode {
        match self {
            Error::NotFound => StatusCode::NOT_FOUND,
            Error::Unauthenticated => StatusCode::UNAUTHORIZED,
            Error::Forbidden => StatusCode::FORBIDDEN,
            Error::Validation { .. } => StatusCode::UNPROCESSABLE_ENTITY,
            Error::Http(s, _) => *s,
            Error::Database(sqlx::Error::RowNotFound) => StatusCode::NOT_FOUND,
            _ => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    /// Message that is safe to show to end users.
    pub fn public_message(&self) -> String {
        if self.status().is_server_error() {
            "Server Error".to_string()
        } else {
            self.to_string()
        }
    }
}

/// Snapshot of an error stored in response extensions so the HTTP kernel can
/// render it as JSON, HTML or a redirect depending on the request.
#[derive(Debug, Clone)]
pub struct ErrorReport {
    pub status: StatusCode,
    pub kind: ErrorKind,
    pub message: String,
    pub detail: String,
    pub errors: Option<ValidationErrors>,
    pub input: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    NotFound,
    Unauthenticated,
    Forbidden,
    Validation,
    Http,
    Internal,
}

impl From<&Error> for ErrorReport {
    fn from(e: &Error) -> Self {
        let kind = match e {
            Error::NotFound => ErrorKind::NotFound,
            Error::Database(sqlx::Error::RowNotFound) => ErrorKind::NotFound,
            Error::Unauthenticated => ErrorKind::Unauthenticated,
            Error::Forbidden => ErrorKind::Forbidden,
            Error::Validation { .. } => ErrorKind::Validation,
            Error::Http(..) => ErrorKind::Http,
            _ => ErrorKind::Internal,
        };
        let (errors, input) = match e {
            Error::Validation { errors, input } => (Some(errors.clone()), Some(input.clone())),
            _ => (None, None),
        };
        ErrorReport {
            status: e.status(),
            kind,
            message: e.public_message(),
            detail: format!("{e:?}"),
            errors,
            input,
        }
    }
}

impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let report = ErrorReport::from(&self);
        if report.status.is_server_error() {
            tracing::error!(error = %self, detail = %report.detail, "request failed");
        }
        let mut res = (report.status, report.message.clone()).into_response();
        res.extensions_mut().insert(Arc::new(report));
        res
    }
}
