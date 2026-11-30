//! The `Valid<T>` extractor: JSON, form and multipart input.

#[allow(unused_imports)]
use super::*;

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
pub(super) async fn finish<T: Validate>(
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

pub(super) fn missing_field(msg: &str) -> Option<String> {
    msg.split("missing field `")
        .nth(1)
        .and_then(|r| r.split('`').next())
        .map(str::to_string)
}

pub(super) fn deserialize_error(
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
            let pairs = form_urlencoded::parse(&raw).into_owned().collect();
            (pairs, vec![])
        };
        let input = input_json(&pairs);
        let mut pairs = bracket_repeated_keys(
            pairs
                .into_iter()
                .filter(|(k, _)| k != "_token" && k != "_method")
                .collect(),
        );
        let qs = serde_qs::Config::new(8, false);
        let mut missing = vec![];
        let value: T = loop {
            let encoded = serde_urlencoded::to_string(&pairs).unwrap_or_default();
            let parsed = crate::http::upload::with_files(files.clone(), || {
                qs.deserialize_str::<T>(&encoded)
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

/// `tags=a&tags=b` → `tags[]=a&tags[]=b`, so plain repeated keys still fill a
/// `Vec` (bracketed keys like `address[city]` or `items[0][name]` are kept).
pub(super) fn bracket_repeated_keys(pairs: Vec<(String, String)>) -> Vec<(String, String)> {
    let mut counts = std::collections::HashMap::new();
    for (k, _) in &pairs {
        *counts.entry(k.clone()).or_insert(0usize) += 1;
    }
    pairs
        .into_iter()
        .map(|(k, v)| {
            if !k.contains('[') && counts[&k] > 1 {
                (format!("{k}[]"), v)
            } else {
                (k, v)
            }
        })
        .collect()
}

/// `items[0][name]` → `["items", "0", "name"]`; `tags[]` → `["tags", ""]`.
fn key_path(key: &str) -> Vec<String> {
    let (head, rest) = key.split_once('[').map_or((key, ""), |(h, r)| (h, r));
    let mut path = vec![head.to_string()];
    for part in rest.split('[') {
        if let Some(p) = part.strip_suffix(']') {
            path.push(p.to_string());
        }
    }
    path
}

fn insert_path(node: &mut serde_json::Value, path: &[String], value: serde_json::Value) {
    use serde_json::Value as J;
    let Some((head, rest)) = path.split_first() else {
        *node = value;
        return;
    };
    let is_index = head.is_empty() || head.chars().all(|c| c.is_ascii_digit());
    if is_index {
        if !node.is_array() {
            *node = J::Array(vec![]);
        }
        let J::Array(items) = node else { return };
        let i = if head.is_empty() {
            items.len()
        } else {
            head.parse().unwrap_or(items.len())
        };
        if i > 10_000 {
            return; // ignore absurd indexes instead of allocating
        }
        while items.len() <= i {
            items.push(J::Null);
        }
        insert_path(&mut items[i], rest, value);
    } else {
        if !node.is_object() {
            *node = J::Object(serde_json::Map::new());
        }
        let J::Object(map) = node else { return };
        let child = map.entry(head.clone()).or_insert(J::Null);
        if rest.is_empty() && !child.is_null() {
            // a plain key given twice: keep every value
            let first = child.take();
            *child = match first {
                J::Array(mut a) => {
                    a.push(value);
                    J::Array(a)
                }
                other => J::Array(vec![other, value]),
            };
            return;
        }
        insert_path(child, rest, value);
    }
}

/// Request input as (nested) JSON, used for old input and `confirmed`/`same`;
/// files are left out.
pub(super) fn input_json(pairs: &[(String, String)]) -> serde_json::Value {
    let mut root = serde_json::Value::Object(serde_json::Map::new());
    for (k, v) in pairs {
        if k == "_token" || k == "_method" || v.starts_with(crate::http::upload::TOKEN_PREFIX) {
            continue;
        }
        insert_path(
            &mut root,
            &key_path(k),
            serde_json::Value::String(v.clone()),
        );
    }
    root
}

pub(super) type Parts = (Vec<(String, String)>, Vec<crate::http::UploadedFile>);

pub(super) async fn read_multipart<S: Send + Sync>(req: Request, state: &S) -> Result<Parts> {
    use axum::extract::Multipart;
    let bad = |e: axum::extract::multipart::MultipartError| Error::http(400, e.body_text());
    let mut mp = Multipart::from_request(req, state)
        .await
        .map_err(|e| Error::http(400, e.body_text()))?;
    let mut pairs = vec![];
    let mut files = vec![];
    while let Some(field) = mp.next_field().await.map_err(bad)? {
        let name = field.name().unwrap_or_default().to_string();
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
