//! Route handles and route groups.

#[allow(unused_imports)]
use super::*;

/// Returned by route registration; sets the name or extra middleware.
pub struct RouteHandle {
    pub(super) shared: Arc<Mutex<Shared>>,
    pub(super) index: usize,
    pub(super) name_prefix: String,
}

impl RouteHandle {
    /// Names the route (prefixed by enclosing `name()` groups).
    pub fn name(self, name: &str) -> Self {
        self.shared.lock_safe().routes[self.index].name =
            Some(format!("{}{name}", self.name_prefix));
        self
    }

    /// Adds middleware to this route only.
    pub fn middleware<I: IntoIterator<Item = S>, S: Into<String>>(self, names: I) -> Self {
        let mut shared = self.shared.lock_safe();
        shared.routes[self.index]
            .middleware
            .extend(names.into_iter().map(Into::into));
        drop(shared);
        self
    }
}

/// Builder for grouped routes.
pub struct GroupBuilder<'a> {
    router: &'a mut Router,
    prefix: String,
    middleware: Vec<String>,
    name: String,
}

impl<'a> GroupBuilder<'a> {
    pub(super) fn new(router: &'a mut Router) -> Self {
        Self {
            router,
            prefix: String::new(),
            middleware: vec![],
            name: String::new(),
        }
    }

    pub fn prefix(mut self, prefix: &str) -> Self {
        self.prefix = join_path(&self.prefix, prefix);
        self
    }

    pub fn middleware<I: IntoIterator<Item = S>, S: Into<String>>(mut self, names: I) -> Self {
        self.middleware.extend(names.into_iter().map(Into::into));
        self
    }

    pub fn name(mut self, prefix: &str) -> Self {
        self.name.push_str(prefix);
        self
    }

    pub fn group(self, f: impl FnOnce(&mut Router)) {
        let mut child = Router {
            shared: self.router.shared.clone(),
            prefix: if self.prefix.is_empty() {
                self.router.prefix.clone()
            } else {
                join_path(&self.router.prefix, &self.prefix)
            },
            middleware: self
                .router
                .middleware
                .iter()
                .cloned()
                .chain(self.middleware)
                .collect(),
            name_prefix: format!("{}{}", self.router.name_prefix, self.name),
        };
        f(&mut child)
    }
}
