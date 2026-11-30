//! Gates and policies.

#[allow(unused_imports)]
use super::*;

pub(super) type Check<U, R> = Arc<dyn Fn(&U, &R) -> bool + Send + Sync>;

/// Authorization checks keyed by ability name and (user, resource) types.
pub(super) type AbilityKey = (String, TypeId, TypeId);

#[derive(Default)]
pub struct Gate {
    checks: RwLock<HashMap<AbilityKey, Box<dyn Any + Send + Sync>>>,
}

impl Gate {
    /// `gate.define("update-post", |user: &User, post: &Post| post.user_id == user.id)`.
    pub fn define<U: 'static, R: 'static>(
        &self,
        ability: &str,
        f: impl Fn(&U, &R) -> bool + Send + Sync + 'static,
    ) {
        let check: Check<U, R> = Arc::new(f);
        self.checks.write_safe().insert(
            (ability.to_string(), TypeId::of::<U>(), TypeId::of::<R>()),
            Box::new(check),
        );
    }

    /// Registers a [`Policy`]: abilities `view`, `update`, `delete`.
    pub fn policy<U: 'static, R: 'static, P: Policy<U, R> + 'static>(&self, policy: P) {
        let p = Arc::new(policy);
        let (a, b, c) = (p.clone(), p.clone(), p);
        self.define::<U, R>("view", move |u, r| a.view(u, r));
        self.define::<U, R>("update", move |u, r| b.update(u, r));
        self.define::<U, R>("delete", move |u, r| c.delete(u, r));
    }

    /// Whether `user` may perform `ability` on `resource` (undefined → false).
    pub fn allows<U: 'static, R: 'static>(&self, ability: &str, user: &U, resource: &R) -> bool {
        let checks = self.checks.read_safe();
        checks
            .get(&(ability.to_string(), TypeId::of::<U>(), TypeId::of::<R>()))
            .and_then(|b| b.downcast_ref::<Check<U, R>>())
            .is_some_and(|f| f(user, resource))
    }

    pub fn denies<U: 'static, R: 'static>(&self, ability: &str, user: &U, resource: &R) -> bool {
        !self.allows(ability, user, resource)
    }

    /// `Err(Forbidden)` unless allowed.
    pub fn authorize<U: 'static, R: 'static>(
        &self,
        ability: &str,
        user: &U,
        resource: &R,
    ) -> Result<()> {
        if self.allows(ability, user, resource) {
            Ok(())
        } else {
            Err(Error::Forbidden)
        }
    }
}

/// Groups the checks for one resource type. Unimplemented methods deny.
pub trait Policy<U, R>: Send + Sync {
    fn view(&self, _user: &U, _resource: &R) -> bool {
        false
    }
    fn update(&self, _user: &U, _resource: &R) -> bool {
        false
    }
    fn delete(&self, _user: &U, _resource: &R) -> bool {
        false
    }
}
