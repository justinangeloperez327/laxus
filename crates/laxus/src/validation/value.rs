//! `RuleValue`: how rules see each field type.

#[allow(unused_imports)]
use super::*;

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
