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

/// What kind of value a rule is looking at (affects `min`/`max`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    String,
    Numeric,
    Array,
    Bool,
    File,
}

/// Field types that rules can inspect.
pub trait RuleValue {
    fn present(&self) -> bool;
    fn kind(&self) -> Kind;
    fn text(&self) -> Option<String>;
    fn size(&self) -> f64;
    fn db_value(&self) -> DbValue;
    /// The uploaded file, for file rules.
    fn file(&self) -> Option<&crate::http::UploadedFile> {
        None
    }
}

impl RuleValue for String {
    fn present(&self) -> bool {
        !self.trim().is_empty()
    }
    fn kind(&self) -> Kind {
        Kind::String
    }
    fn text(&self) -> Option<String> {
        Some(self.clone())
    }
    fn size(&self) -> f64 {
        self.chars().count() as f64
    }
    fn db_value(&self) -> DbValue {
        DbValue::Text(self.clone())
    }
}

impl RuleValue for &str {
    fn present(&self) -> bool {
        !self.trim().is_empty()
    }
    fn kind(&self) -> Kind {
        Kind::String
    }
    fn text(&self) -> Option<String> {
        Some(self.to_string())
    }
    fn size(&self) -> f64 {
        self.chars().count() as f64
    }
    fn db_value(&self) -> DbValue {
        DbValue::Text(self.to_string())
    }
}

macro_rules! numeric_rule_value {
    ($($t:ty),*) => {$(
        impl RuleValue for $t {
            fn present(&self) -> bool { true }
            fn kind(&self) -> Kind { Kind::Numeric }
            fn text(&self) -> Option<String> { Some(self.to_string()) }
            fn size(&self) -> f64 { *self as f64 }
            fn db_value(&self) -> DbValue { DbValue::from(*self) }
        }
    )*};
}
numeric_rule_value!(i8, i16, i32, i64, u8, u16, u32, u64, usize, f32, f64);

impl RuleValue for bool {
    fn present(&self) -> bool {
        true
    }
    fn kind(&self) -> Kind {
        Kind::Bool
    }
    fn text(&self) -> Option<String> {
        Some(self.to_string())
    }
    fn size(&self) -> f64 {
        *self as u8 as f64
    }
    fn db_value(&self) -> DbValue {
        DbValue::Bool(*self)
    }
}

impl<T: RuleValue> RuleValue for Option<T> {
    fn present(&self) -> bool {
        self.as_ref().is_some_and(|v| v.present())
    }
    fn kind(&self) -> Kind {
        self.as_ref().map(|v| v.kind()).unwrap_or(Kind::String)
    }
    fn text(&self) -> Option<String> {
        self.as_ref().and_then(|v| v.text())
    }
    fn size(&self) -> f64 {
        self.as_ref().map(|v| v.size()).unwrap_or(0.0)
    }
    fn db_value(&self) -> DbValue {
        self.as_ref().map(|v| v.db_value()).unwrap_or(DbValue::Null)
    }
    fn file(&self) -> Option<&crate::http::UploadedFile> {
        self.as_ref().and_then(|v| v.file())
    }
}

impl RuleValue for crate::http::UploadedFile {
    fn present(&self) -> bool {
        !self.data.is_empty() || self.file_name.as_deref().is_some_and(|f| !f.is_empty())
    }
    fn kind(&self) -> Kind {
        Kind::File
    }
    fn text(&self) -> Option<String> {
        self.file_name.clone()
    }
    /// Size in kilobytes (like Laravel's `max:2048` for files).
    fn size(&self) -> f64 {
        self.data.len() as f64 / 1024.0
    }
    fn db_value(&self) -> DbValue {
        DbValue::Null
    }
    fn file(&self) -> Option<&crate::http::UploadedFile> {
        Some(self)
    }
}

impl<T> RuleValue for Vec<T> {
    fn present(&self) -> bool {
        !self.is_empty()
    }
    fn kind(&self) -> Kind {
        Kind::Array
    }
    fn text(&self) -> Option<String> {
        None
    }
    fn size(&self) -> f64 {
        self.len() as f64
    }
    fn db_value(&self) -> DbValue {
        DbValue::Null
    }
}

/// Rule implementations used by the derive macro (also usable directly).
pub mod rules {
    use super::*;

    fn kind_suffix(k: Kind) -> &'static str {
        match k {
            Kind::String | Kind::Bool => "string",
            Kind::Numeric => "numeric",
            Kind::Array => "array",
            Kind::File => "file",
        }
    }

    pub fn required<V: RuleValue + ?Sized>(v: &V) -> RuleResult {
        if v.present() {
            Ok(())
        } else {
            Err(Failure::new("required"))
        }
    }

    pub fn file<V: RuleValue + ?Sized>(v: &V) -> RuleResult {
        if v.file().is_some() {
            Ok(())
        } else {
            Err(Failure::new("file"))
        }
    }

    pub fn image<V: RuleValue + ?Sized>(v: &V) -> RuleResult {
        if v.file().is_some_and(|f| f.is_image()) {
            Ok(())
        } else {
            Err(Failure::new("image"))
        }
    }

    /// Allowed extensions: `mimes = "png,jpg,pdf"`.
    pub fn mimes<V: RuleValue + ?Sized>(v: &V, list: &str) -> RuleResult {
        let ok = v.file().and_then(|f| f.extension()).is_some_and(|ext| {
            list.split(',')
                .map(|e| e.trim().to_ascii_lowercase())
                .any(|e| e == ext || (e == "jpg" && ext == "jpeg"))
        });
        if ok {
            Ok(())
        } else {
            Err(Failure::new("mimes").param("values", list.replace(',', ", ")))
        }
    }

    /// Allowed content types: `mimetypes = "image/png,application/pdf"` (`image/*` works).
    pub fn mimetypes<V: RuleValue + ?Sized>(v: &V, list: &str) -> RuleResult {
        let ok = v
            .file()
            .and_then(|f| f.content_type.as_deref())
            .is_some_and(|ct| {
                list.split(',').map(str::trim).any(|t| {
                    t == ct
                        || t.strip_suffix("/*")
                            .is_some_and(|p| ct.starts_with(&format!("{p}/")))
                })
            });
        if ok {
            Ok(())
        } else {
            Err(Failure::new("mimetypes").param("values", list.replace(',', ", ")))
        }
    }

    pub fn email<V: RuleValue + ?Sized>(v: &V) -> RuleResult {
        let ok = v.text().is_some_and(|s| {
            let s = s.trim();
            match s.split_once('@') {
                Some((local, domain)) => {
                    !local.is_empty()
                        && !domain.starts_with('.')
                        && !domain.ends_with('.')
                        && domain.contains('.')
                        && !s.contains(char::is_whitespace)
                        && !domain.contains('@')
                }
                None => false,
            }
        });
        if ok {
            Ok(())
        } else {
            Err(Failure::new("email"))
        }
    }

    pub fn url<V: RuleValue + ?Sized>(v: &V) -> RuleResult {
        let ok = v.text().is_some_and(|s| {
            let rest = s
                .strip_prefix("https://")
                .or_else(|| s.strip_prefix("http://"));
            rest.is_some_and(|r| {
                !r.is_empty() && !r.starts_with('/') && !r.contains(char::is_whitespace)
            })
        });
        if ok { Ok(()) } else { Err(Failure::new("url")) }
    }

    pub fn min<V: RuleValue + ?Sized>(v: &V, n: f64) -> RuleResult {
        if v.size() >= n {
            Ok(())
        } else {
            Err(Failure::new(&format!("min.{}", kind_suffix(v.kind()))).param("min", n))
        }
    }

    pub fn max<V: RuleValue + ?Sized>(v: &V, n: f64) -> RuleResult {
        if v.size() <= n {
            Ok(())
        } else {
            Err(Failure::new(&format!("max.{}", kind_suffix(v.kind()))).param("max", n))
        }
    }

    pub fn numeric<V: RuleValue + ?Sized>(v: &V) -> RuleResult {
        let ok =
            v.kind() == Kind::Numeric || v.text().is_some_and(|s| s.trim().parse::<f64>().is_ok());
        if ok {
            Ok(())
        } else {
            Err(Failure::new("numeric"))
        }
    }

    pub fn integer<V: RuleValue + ?Sized>(v: &V) -> RuleResult {
        let ok = v.text().is_some_and(|s| s.trim().parse::<i64>().is_ok());
        if ok {
            Ok(())
        } else {
            Err(Failure::new("integer"))
        }
    }

    fn chars_ok<V: RuleValue + ?Sized>(v: &V, rule: &str, f: impl Fn(char) -> bool) -> RuleResult {
        if v.text().is_some_and(|s| s.chars().all(&f)) {
            Ok(())
        } else {
            Err(Failure::new(rule))
        }
    }

    pub fn alpha<V: RuleValue + ?Sized>(v: &V) -> RuleResult {
        chars_ok(v, "alpha", char::is_alphabetic)
    }

    pub fn alpha_num<V: RuleValue + ?Sized>(v: &V) -> RuleResult {
        chars_ok(v, "alpha_num", char::is_alphanumeric)
    }

    pub fn alpha_dash<V: RuleValue + ?Sized>(v: &V) -> RuleResult {
        chars_ok(v, "alpha_dash", |c| {
            c.is_alphanumeric() || c == '-' || c == '_'
        })
    }

    pub fn in_list<V: RuleValue + ?Sized>(v: &V, list: &str) -> RuleResult {
        let ok = v
            .text()
            .is_some_and(|s| list.split(',').any(|i| i.trim() == s));
        if ok { Ok(()) } else { Err(Failure::new("in")) }
    }

    pub fn not_in<V: RuleValue + ?Sized>(v: &V, list: &str) -> RuleResult {
        let bad = v
            .text()
            .is_some_and(|s| list.split(',').any(|i| i.trim() == s));
        if bad {
            Err(Failure::new("not_in"))
        } else {
            Ok(())
        }
    }

    pub fn regex<V: RuleValue + ?Sized>(v: &V, pattern: &str) -> RuleResult {
        let re = ::regex::Regex::new(pattern).map_err(|_| Failure::new("regex"))?;
        if v.text().is_some_and(|s| re.is_match(&s)) {
            Ok(())
        } else {
            Err(Failure::new("regex"))
        }
    }

    fn input_text(input: &serde_json::Value, key: &str) -> Option<String> {
        input.get(key).map(|v| match v {
            serde_json::Value::String(s) => s.clone(),
            other => other.to_string(),
        })
    }

    pub fn confirmed<V: RuleValue + ?Sized>(v: &V, ctx: &Context<'_>, field: &str) -> RuleResult {
        let other = input_text(ctx.input, &format!("{field}_confirmation"));
        if other.is_some() && other == v.text() {
            Ok(())
        } else {
            Err(Failure::new("confirmed"))
        }
    }

    pub fn same<V: RuleValue + ?Sized>(v: &V, ctx: &Context<'_>, other: &str) -> RuleResult {
        if input_text(ctx.input, other) == v.text() {
            Ok(())
        } else {
            Err(Failure::new("same").param("other", other.replace('_', " ")))
        }
    }

    pub fn accepted<V: RuleValue + ?Sized>(v: &V) -> RuleResult {
        let ok = v
            .text()
            .is_some_and(|s| matches!(s.as_str(), "yes" | "on" | "1" | "true"));
        if ok {
            Ok(())
        } else {
            Err(Failure::new("accepted"))
        }
    }

    pub fn date<V: RuleValue + ?Sized>(v: &V) -> RuleResult {
        let ok = v.text().is_some_and(|s| {
            chrono::NaiveDate::parse_from_str(&s, "%Y-%m-%d").is_ok()
                || chrono::NaiveDateTime::parse_from_str(&s, "%Y-%m-%d %H:%M:%S").is_ok()
                || chrono::NaiveDateTime::parse_from_str(&s, "%Y-%m-%dT%H:%M").is_ok()
                || chrono::DateTime::parse_from_rfc3339(&s).is_ok()
        });
        if ok {
            Ok(())
        } else {
            Err(Failure::new("date"))
        }
    }

    fn table_column<'s>(spec: &'s str, field: &'s str) -> (&'s str, &'s str) {
        match spec.split_once(',') {
            Some((t, c)) => (t.trim(), c.trim()),
            None => (spec.trim(), field),
        }
    }

    async fn count(
        ctx: &Context<'_>,
        table: &str,
        column: &str,
        value: DbValue,
    ) -> std::result::Result<i64, Failure> {
        let app = ctx
            .app
            .ok_or_else(|| Failure::message("database rules need the application"))?;
        let db = app.db().map_err(|e| Failure::message(e.to_string()))?;
        db.table(table)
            .where_(column, value)
            .count()
            .await
            .map_err(|e| Failure::message(e.to_string()))
    }

    /// `unique = "users,email"`.
    pub async fn unique<V: RuleValue + ?Sized>(
        v: &V,
        ctx: &Context<'_>,
        spec: &str,
        field: &str,
    ) -> RuleResult {
        let (table, column) = table_column(spec, field);
        if count(ctx, table, column, v.db_value()).await? == 0 {
            Ok(())
        } else {
            Err(Failure::new("unique"))
        }
    }

    /// `exists = "users,id"`.
    pub async fn exists<V: RuleValue + ?Sized>(
        v: &V,
        ctx: &Context<'_>,
        spec: &str,
        field: &str,
    ) -> RuleResult {
        let (table, column) = table_column(spec, field);
        if count(ctx, table, column, v.db_value()).await? > 0 {
            Ok(())
        } else {
            Err(Failure::new("exists"))
        }
    }
}

/// Deserializes and validates `input` (a JSON object).
pub async fn validate_json<T: DeserializeOwned + Validate>(
    app: Option<&Application>,
    input: serde_json::Value,
) -> Result<T> {
    let mut attempt = input.clone();
    let mut missing = vec![];
    let value = loop {
        match serde_json::from_value::<T>(attempt.clone()) {
            Ok(v) => break v,
            Err(e) => match (missing_field(&e.to_string()), attempt.as_object_mut()) {
                (Some(f), Some(obj)) if !missing.contains(&f) && missing.len() < 64 => {
                    obj.insert(f.clone(), serde_json::Value::String(String::new()));
                    missing.push(f);
                }
                _ => return Err(deserialize_error(app, &e.to_string(), &input, &missing)),
            },
        }
    };
    finish(app, value, input, &missing).await
}

/// Runs the rules, adding `required` errors for fields absent from the input.
async fn finish<T: Validate>(
    app: Option<&Application>,
    value: T,
    input: serde_json::Value,
    missing: &[String],
) -> Result<T> {
    let ctx = Context::new(app, &input);
    let mut errors = match value.validate(&ctx).await {
        Ok(()) => ValidationErrors::new(),
        Err(e) => e,
    };
    for f in missing {
        if !errors.has(f) {
            errors.add(f.clone(), ctx.message(&Failure::new("required"), f));
        }
    }
    if errors.is_empty() {
        Ok(value)
    } else {
        Err(Error::Validation { errors, input })
    }
}

fn missing_field(msg: &str) -> Option<String> {
    msg.split("missing field `")
        .nth(1)
        .and_then(|r| r.split('`').next())
        .map(str::to_string)
}

fn deserialize_error(
    app: Option<&Application>,
    msg: &str,
    input: &serde_json::Value,
    missing: &[String],
) -> Error {
    let mut errors = ValidationErrors::new();
    let ctx = Context::new(app, input);
    for f in missing {
        errors.add(f.clone(), ctx.message(&Failure::new("required"), f));
    }
    if let Some(field) = missing_field(msg) {
        errors.add(
            field.clone(),
            ctx.message(&Failure::new("required"), &field),
        );
    } else if missing.is_empty() {
        errors.add("_body", format!("The given data is malformed: {msg}"));
    }
    Error::Validation {
        errors,
        input: input.clone(),
    }
}

/// Form-request extractor: parses JSON, form or query input into `T`, validates it,
/// and on failure redirects back with errors (web) or responds 422 (JSON).
pub struct Valid<T>(pub T);

impl<T> std::ops::Deref for Valid<T> {
    type Target = T;
    fn deref(&self) -> &T {
        &self.0
    }
}

impl<S, T> FromRequest<S> for Valid<T>
where
    S: Send + Sync,
    T: DeserializeOwned + Validate + 'static,
{
    type Rejection = Error;

    async fn from_request(req: Request, state: &S) -> Result<Self> {
        let app = req.extensions().get::<Application>().cloned();
        let content_type = req
            .headers()
            .get(header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or_default()
            .to_ascii_lowercase();
        let method = req.method().clone();

        if content_type.contains("json") && method != Method::GET {
            let bytes = axum::body::to_bytes(req.into_body(), 16 * 1024 * 1024)
                .await
                .map_err(|_| Error::http(413, "Payload Too Large"))?;
            let input: serde_json::Value = if bytes.is_empty() {
                serde_json::json!({})
            } else {
                serde_json::from_slice(&bytes).map_err(|e| {
                    let mut errs = ValidationErrors::new();
                    errs.add("_body", format!("Invalid JSON: {e}"));
                    Error::validation(errs)
                })?
            };
            return validate_json(app.as_ref(), input).await.map(Valid);
        }

        let (pairs, files) = if content_type.starts_with("multipart/form-data") {
            read_multipart(req, state).await?
        } else {
            let query = req.uri().query().unwrap_or_default().to_string();
            let raw = if method == Method::GET || method == Method::HEAD {
                query.into_bytes()
            } else {
                axum::body::to_bytes(req.into_body(), 16 * 1024 * 1024)
                    .await
                    .map_err(|_| Error::http(413, "Payload Too Large"))?
                    .to_vec()
            };
            let pairs = form_urlencoded::parse(&raw)
                .into_owned()
                .map(|(k, v)| (normalize_key(&k), v))
                .collect();
            (pairs, vec![])
        };
        let input = input_json(&pairs);
        let mut pairs: Vec<(String, String)> = pairs
            .into_iter()
            .filter(|(k, _)| k != "_token" && k != "_method")
            .collect();
        let mut missing = vec![];
        let value: T = loop {
            let encoded = serde_urlencoded::to_string(&pairs).unwrap_or_default();
            let parsed = crate::http::upload::with_files(files.clone(), || {
                serde_html_form::from_bytes::<T>(encoded.as_bytes())
            });
            match parsed {
                Ok(v) => break v,
                Err(e) => match missing_field(&e.to_string()) {
                    Some(f) if !missing.contains(&f) && missing.len() < 64 => {
                        pairs.push((f.clone(), String::new()));
                        missing.push(f);
                    }
                    _ => {
                        return Err(deserialize_error(
                            app.as_ref(),
                            &e.to_string(),
                            &input,
                            &missing,
                        ));
                    }
                },
            }
        };
        let value = finish(app.as_ref(), value, input, &missing).await?;
        Ok(Valid(value))
    }
}

/// `tags[]` → `tags`.
fn normalize_key(k: &str) -> String {
    k.strip_suffix("[]").unwrap_or(k).to_string()
}

/// Request input as JSON: repeated keys become arrays; files are left out.
fn input_json(pairs: &[(String, String)]) -> serde_json::Value {
    let mut map = serde_json::Map::new();
    for (k, v) in pairs {
        if k == "_token" || k == "_method" || v.starts_with(crate::http::upload::TOKEN_PREFIX) {
            continue;
        }
        let v = serde_json::Value::String(v.clone());
        match map.get_mut(k) {
            Some(serde_json::Value::Array(a)) => a.push(v),
            Some(existing) => {
                let first = existing.take();
                *existing = serde_json::Value::Array(vec![first, v]);
            }
            None => {
                map.insert(k.clone(), v);
            }
        }
    }
    serde_json::Value::Object(map)
}

type Parts = (Vec<(String, String)>, Vec<crate::http::UploadedFile>);

async fn read_multipart<S: Send + Sync>(req: Request, state: &S) -> Result<Parts> {
    use axum::extract::Multipart;
    let bad = |e: axum::extract::multipart::MultipartError| Error::http(400, e.body_text());
    let mut mp = Multipart::from_request(req, state)
        .await
        .map_err(|e| Error::http(400, e.body_text()))?;
    let mut pairs = vec![];
    let mut files = vec![];
    while let Some(field) = mp.next_field().await.map_err(bad)? {
        let name = normalize_key(field.name().unwrap_or_default());
        let file_name = field.file_name().map(str::to_string);
        let content_type = field.content_type().map(str::to_string);
        let data = field.bytes().await.map_err(bad)?;
        match file_name {
            // Browsers send an empty part when no file was chosen.
            Some(f) if f.is_empty() && data.is_empty() => {}
            Some(f) => {
                pairs.push((
                    name.clone(),
                    format!("{}{}", crate::http::upload::TOKEN_PREFIX, files.len()),
                ));
                files.push(crate::http::UploadedFile {
                    field: name,
                    file_name: Some(f),
                    content_type,
                    data,
                });
            }
            None => pairs.push((name, String::from_utf8_lossy(&data).into_owned())),
        }
    }
    Ok((pairs, files))
}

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
