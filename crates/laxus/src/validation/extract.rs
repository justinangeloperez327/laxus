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
pub(super) fn normalize_key(k: &str) -> String {
    k.strip_suffix("[]").unwrap_or(k).to_string()
}

/// Request input as JSON: repeated keys become arrays; files are left out.
pub(super) fn input_json(pairs: &[(String, String)]) -> serde_json::Value {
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
