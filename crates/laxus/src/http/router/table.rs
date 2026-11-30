//! The route table and URL generation.

#[allow(unused_imports)]
use super::*;

/// One registered route (for `route:list`).
#[derive(Debug, Clone, Serialize)]
pub struct RouteInfo {
    pub method: String,
    pub path: String,
    pub name: Option<String>,
    pub middleware: Vec<String>,
}

/// All routes and the name → path map used for URL generation.
#[derive(Debug, Clone, Default)]
pub struct RouteTable {
    pub routes: Vec<RouteInfo>,
    pub(super) names: HashMap<String, String>,
}

impl RouteTable {
    pub fn has(&self, name: &str) -> bool {
        self.names.contains_key(name)
    }

    /// Builds the path for a named route. Unused parameters become the query string.
    pub fn url(&self, name: &str, params: &[(&str, String)]) -> Result<String> {
        let template = self
            .names
            .get(name)
            .ok_or_else(|| Error::msg(format!("route `{name}` is not defined")))?;
        let mut path = template.clone();
        let mut query = vec![];
        for (k, v) in params {
            let encoded: String = form_urlencoded::byte_serialize(v.as_bytes()).collect();
            let plain = format!("{{{k}}}");
            let wildcard = format!("{{*{k}}}");
            if path.contains(&plain) {
                path = path.replace(&plain, &encoded);
            } else if path.contains(&wildcard) {
                path = path.replace(&wildcard, v);
            } else {
                query.push(format!("{k}={encoded}"));
            }
        }
        if path.contains('{') {
            return Err(Error::msg(format!(
                "missing parameters for route `{name}` ({path})"
            )));
        }
        if !query.is_empty() {
            path.push('?');
            path.push_str(&query.join("&"));
        }
        Ok(path)
    }
}

impl IntoResponse for RouteTable {
    fn into_response(self) -> Response {
        axum::Json(self.routes).into_response()
    }
}
