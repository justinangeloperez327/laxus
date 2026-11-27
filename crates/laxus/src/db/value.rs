//! Database values and rows, independent of the underlying driver.

use std::fmt;

use serde::{Serialize, Serializer};
use sqlx::any::AnyRow;
use sqlx::{Column, Row as _, ValueRef};

use crate::error::{Error, Result};

/// A dynamically-typed SQL value.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Value {
    #[default]
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Text(String),
    Bytes(Vec<u8>),
}

impl Value {
    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    /// Stable string form used for hashing keys during eager loading.
    pub fn key_string(&self) -> String {
        match self {
            Value::Null => "\0null".into(),
            Value::Bool(b) => (*b as i64).to_string(),
            Value::Int(i) => i.to_string(),
            Value::Float(f) => f.to_string(),
            Value::Text(s) => s.clone(),
            Value::Bytes(b) => format!("{b:?}"),
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Value::Int(i) => Some(*i),
            Value::Bool(b) => Some(*b as i64),
            Value::Float(f) => Some(*f as i64),
            Value::Text(s) => s.parse().ok(),
            _ => None,
        }
    }

    /// Converts a JSON value (e.g. request input) into a SQL value.
    pub fn from_json(v: &serde_json::Value) -> Value {
        match v {
            serde_json::Value::Null => Value::Null,
            serde_json::Value::Bool(b) => Value::Bool(*b),
            serde_json::Value::Number(n) => match n.as_i64() {
                Some(i) => Value::Int(i),
                None => Value::Float(n.as_f64().unwrap_or_default()),
            },
            serde_json::Value::String(s) => Value::Text(s.clone()),
            other => Value::Text(other.to_string()),
        }
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or(serde_json::Value::Null)
    }
}

impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Value::Null => write!(f, "NULL"),
            Value::Bool(b) => write!(f, "{b}"),
            Value::Int(i) => write!(f, "{i}"),
            Value::Float(x) => write!(f, "{x}"),
            Value::Text(s) => write!(f, "{s}"),
            Value::Bytes(b) => write!(f, "<{} bytes>", b.len()),
        }
    }
}

impl Serialize for Value {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        match self {
            Value::Null => s.serialize_none(),
            Value::Bool(b) => s.serialize_bool(*b),
            Value::Int(i) => s.serialize_i64(*i),
            Value::Float(f) => s.serialize_f64(*f),
            Value::Text(t) => s.serialize_str(t),
            Value::Bytes(b) => s.serialize_bytes(b),
        }
    }
}

macro_rules! from_int {
    ($($t:ty),*) => {$(
        impl From<$t> for Value { fn from(v: $t) -> Self { Value::Int(v as i64) } }
    )*};
}
from_int!(i8, i16, i32, i64, u8, u16, u32, u64, isize, usize);

impl From<bool> for Value {
    fn from(v: bool) -> Self {
        Value::Bool(v)
    }
}
impl From<f32> for Value {
    fn from(v: f32) -> Self {
        Value::Float(v as f64)
    }
}
impl From<f64> for Value {
    fn from(v: f64) -> Self {
        Value::Float(v)
    }
}
impl From<String> for Value {
    fn from(v: String) -> Self {
        Value::Text(v)
    }
}
impl From<&String> for Value {
    fn from(v: &String) -> Self {
        Value::Text(v.clone())
    }
}
impl From<&str> for Value {
    fn from(v: &str) -> Self {
        Value::Text(v.to_string())
    }
}
impl From<Vec<u8>> for Value {
    fn from(v: Vec<u8>) -> Self {
        Value::Bytes(v)
    }
}
impl From<chrono::NaiveDateTime> for Value {
    fn from(v: chrono::NaiveDateTime) -> Self {
        Value::Text(v.format("%Y-%m-%d %H:%M:%S").to_string())
    }
}
impl From<chrono::NaiveDate> for Value {
    fn from(v: chrono::NaiveDate) -> Self {
        Value::Text(v.format("%Y-%m-%d").to_string())
    }
}
impl<Tz: chrono::TimeZone> From<chrono::DateTime<Tz>> for Value {
    fn from(v: chrono::DateTime<Tz>) -> Self {
        Value::from(v.naive_utc())
    }
}
impl<T: Into<Value>> From<Option<T>> for Value {
    fn from(v: Option<T>) -> Self {
        v.map(Into::into).unwrap_or(Value::Null)
    }
}
impl From<&Value> for Value {
    fn from(v: &Value) -> Self {
        v.clone()
    }
}
impl From<serde_json::Value> for Value {
    fn from(v: serde_json::Value) -> Self {
        Value::from_json(&v)
    }
}

/// Conversion from a [`Value`] into a Rust type (used by `#[derive(Model)]`).
pub trait FromValue: Sized {
    fn from_value(v: Value) -> Result<Self>;
}

fn mismatch<T>(v: &Value) -> Error {
    Error::msg(format!(
        "cannot convert {v:?} into {}",
        std::any::type_name::<T>()
    ))
}

macro_rules! from_value_int {
    ($($t:ty),*) => {$(
        impl FromValue for $t {
            fn from_value(v: Value) -> Result<Self> {
                v.as_i64().and_then(|i| <$t>::try_from(i).ok()).ok_or_else(|| mismatch::<$t>(&v))
            }
        }
    )*};
}
from_value_int!(i8, i16, i32, i64, u8, u16, u32, u64, usize);

impl FromValue for bool {
    fn from_value(v: Value) -> Result<Self> {
        match &v {
            Value::Bool(b) => Ok(*b),
            Value::Int(i) => Ok(*i != 0),
            Value::Text(s) => Ok(matches!(s.as_str(), "1" | "true" | "t" | "yes")),
            _ => Err(mismatch::<bool>(&v)),
        }
    }
}
impl FromValue for f64 {
    fn from_value(v: Value) -> Result<Self> {
        match &v {
            Value::Float(f) => Ok(*f),
            Value::Int(i) => Ok(*i as f64),
            Value::Text(s) => s.parse().map_err(|_| mismatch::<f64>(&v)),
            _ => Err(mismatch::<f64>(&v)),
        }
    }
}
impl FromValue for f32 {
    fn from_value(v: Value) -> Result<Self> {
        f64::from_value(v).map(|f| f as f32)
    }
}
impl FromValue for String {
    fn from_value(v: Value) -> Result<Self> {
        match v {
            Value::Text(s) => Ok(s),
            Value::Null => Err(Error::msg("cannot convert NULL into String")),
            Value::Bytes(b) => String::from_utf8(b).map_err(Error::msg),
            other => Ok(other.to_string()),
        }
    }
}
impl FromValue for Vec<u8> {
    fn from_value(v: Value) -> Result<Self> {
        match v {
            Value::Bytes(b) => Ok(b),
            Value::Text(s) => Ok(s.into_bytes()),
            other => Err(mismatch::<Vec<u8>>(&other)),
        }
    }
}
impl FromValue for chrono::NaiveDateTime {
    fn from_value(v: Value) -> Result<Self> {
        let s = String::from_value(v)?;
        chrono::NaiveDateTime::parse_from_str(&s, "%Y-%m-%d %H:%M:%S")
            .or_else(|_| chrono::NaiveDateTime::parse_from_str(&s, "%Y-%m-%dT%H:%M:%S%.f"))
            .or_else(|_| chrono::DateTime::parse_from_rfc3339(&s).map(|d| d.naive_utc()))
            .map_err(Error::msg)
    }
}
impl FromValue for chrono::NaiveDate {
    fn from_value(v: Value) -> Result<Self> {
        let s = String::from_value(v)?;
        chrono::NaiveDate::parse_from_str(&s[..s.len().min(10)], "%Y-%m-%d").map_err(Error::msg)
    }
}
impl FromValue for chrono::DateTime<chrono::Utc> {
    fn from_value(v: Value) -> Result<Self> {
        chrono::NaiveDateTime::from_value(v).map(|n| n.and_utc())
    }
}
impl FromValue for serde_json::Value {
    fn from_value(v: Value) -> Result<Self> {
        match v {
            Value::Text(s) => Ok(serde_json::from_str(&s).unwrap_or(serde_json::Value::String(s))),
            other => Ok(other.to_json()),
        }
    }
}
impl FromValue for Value {
    fn from_value(v: Value) -> Result<Self> {
        Ok(v)
    }
}
impl<T: FromValue> FromValue for Option<T> {
    fn from_value(v: Value) -> Result<Self> {
        if v.is_null() {
            Ok(None)
        } else {
            T::from_value(v).map(Some)
        }
    }
}

/// JSON column wrapper: stored as text, (de)serialized with serde.
#[derive(Debug, Clone, PartialEq, Default, Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct Json<T>(pub T);

impl<T: serde::de::DeserializeOwned> FromValue for Json<T> {
    fn from_value(v: Value) -> Result<Self> {
        let s = String::from_value(v)?;
        Ok(Json(serde_json::from_str(&s)?))
    }
}
impl<T: Serialize> From<Json<T>> for Value {
    fn from(v: Json<T>) -> Self {
        Value::Text(serde_json::to_string(&v.0).unwrap_or_default())
    }
}
impl<T: Serialize> From<&Json<T>> for Value {
    fn from(v: &Json<T>) -> Self {
        Value::Text(serde_json::to_string(&v.0).unwrap_or_default())
    }
}

/// A result row: ordered column/value pairs.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Row {
    columns: Vec<(String, Value)>,
}

impl Row {
    pub fn new(columns: Vec<(String, Value)>) -> Self {
        Self { columns }
    }

    pub(crate) fn from_any(row: &AnyRow) -> Result<Self> {
        let mut columns = Vec::with_capacity(row.columns().len());
        for (i, col) in row.columns().iter().enumerate() {
            columns.push((col.name().to_string(), decode(row, i)?));
        }
        Ok(Self { columns })
    }

    /// Raw value for a column.
    pub fn value(&self, column: &str) -> Option<&Value> {
        self.columns
            .iter()
            .find(|(c, _)| c == column)
            .map(|(_, v)| v)
    }

    /// Typed value for a column. Missing columns decode as `NULL`.
    pub fn get<T: FromValue>(&self, column: &str) -> Result<T> {
        let v = self.value(column).cloned().unwrap_or(Value::Null);
        T::from_value(v).map_err(|e| Error::msg(format!("column `{column}`: {e}")))
    }

    pub fn columns(&self) -> impl Iterator<Item = &str> {
        self.columns.iter().map(|(c, _)| c.as_str())
    }

    pub fn into_inner(self) -> Vec<(String, Value)> {
        self.columns
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::Value::Object(
            self.columns
                .iter()
                .map(|(k, v)| (k.clone(), v.to_json()))
                .collect(),
        )
    }
}

impl Serialize for Row {
    fn serialize<S: Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut m = s.serialize_map(Some(self.columns.len()))?;
        for (k, v) in &self.columns {
            m.serialize_entry(k, v)?;
        }
        m.end()
    }
}

fn decode(row: &AnyRow, i: usize) -> Result<Value> {
    if row.try_get_raw(i)?.is_null() {
        return Ok(Value::Null);
    }
    if let Ok(v) = row.try_get::<i64, _>(i) {
        return Ok(Value::Int(v));
    }
    if let Ok(v) = row.try_get::<i32, _>(i) {
        return Ok(Value::Int(v as i64));
    }
    if let Ok(v) = row.try_get::<i16, _>(i) {
        return Ok(Value::Int(v as i64));
    }
    if let Ok(v) = row.try_get::<f64, _>(i) {
        return Ok(Value::Float(v));
    }
    if let Ok(v) = row.try_get::<f32, _>(i) {
        return Ok(Value::Float(v as f64));
    }
    if let Ok(v) = row.try_get::<String, _>(i) {
        return Ok(Value::Text(v));
    }
    if let Ok(v) = row.try_get::<bool, _>(i) {
        return Ok(Value::Bool(v));
    }
    if let Ok(v) = row.try_get::<Vec<u8>, _>(i) {
        return Ok(Value::Bytes(v));
    }
    Err(Error::msg(format!("unsupported column type at index {i}")))
}
