//! Rule implementations used by `#[derive(Validate)]` (also usable directly).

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
    let ok = v.kind() == Kind::Numeric || v.text().is_some_and(|s| s.trim().parse::<f64>().is_ok());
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
