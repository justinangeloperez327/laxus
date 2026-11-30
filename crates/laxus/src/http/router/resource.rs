//! Resource (RESTful) routes.

#[allow(unused_imports)]
use super::*;

/// Handlers for a resource controller. Unset actions are not registered.
///
/// ```no_run
/// # use laxus::prelude::*;
/// # mod posts { use laxus::prelude::*; pub async fn index() -> &'static str { "" } pub async fn show(Path(_id): Path<i64>) -> &'static str { "" } }
/// # fn routes(r: &mut Router) {
/// r.resource("posts", Resource::new().index(posts::index).show(posts::show));
/// # }
/// ```
#[derive(Default)]
pub struct Resource {
    pub(super) index: Option<MethodRouter>,
    pub(super) create: Option<MethodRouter>,
    pub(super) store: Option<MethodRouter>,
    pub(super) show: Option<MethodRouter>,
    pub(super) edit: Option<MethodRouter>,
    pub(super) update: Option<MethodRouter>,
    pub(super) destroy: Option<MethodRouter>,
}

impl Resource {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn index<H: Handler<T, ()>, T: 'static>(mut self, h: H) -> Self {
        self.index = Some(on(MethodFilter::GET, h));
        self
    }
    pub fn create<H: Handler<T, ()>, T: 'static>(mut self, h: H) -> Self {
        self.create = Some(on(MethodFilter::GET, h));
        self
    }
    pub fn store<H: Handler<T, ()>, T: 'static>(mut self, h: H) -> Self {
        self.store = Some(on(MethodFilter::POST, h));
        self
    }
    pub fn show<H: Handler<T, ()>, T: 'static>(mut self, h: H) -> Self {
        self.show = Some(on(MethodFilter::GET, h));
        self
    }
    pub fn edit<H: Handler<T, ()>, T: 'static>(mut self, h: H) -> Self {
        self.edit = Some(on(MethodFilter::GET, h));
        self
    }
    pub fn update<H: Handler<T, ()>, T: 'static>(mut self, h: H) -> Self {
        self.update = Some(on(MethodFilter::PUT.or(MethodFilter::PATCH), h));
        self
    }
    pub fn destroy<H: Handler<T, ()>, T: 'static>(mut self, h: H) -> Self {
        self.destroy = Some(on(MethodFilter::DELETE, h));
        self
    }
}
