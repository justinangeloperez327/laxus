//! A type-keyed service container.
//!
//! Services are stored behind `Arc<T>` (where `T` may be a trait object such
//! as `dyn Cache`) and resolved with [`Container::make`].

use std::any::{Any, TypeId, type_name};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock, RwLock};

use crate::error::{Error, Result};

type AnyArc = Arc<dyn Any + Send + Sync>;
type Factory = Arc<dyn Fn(&Container) -> Result<AnyArc> + Send + Sync>;

enum Binding {
    /// Shared instance, created lazily the first time it is resolved.
    Singleton {
        factory: Factory,
        cell: Arc<OnceLock<AnyArc>>,
    },
    /// New instance on every resolution.
    Transient(Factory),
}

/// The service container. Cheap to share via `&Container`; all methods take `&self`.
#[derive(Default)]
pub struct Container {
    bindings: RwLock<HashMap<TypeId, Binding>>,
    names: RwLock<HashMap<TypeId, &'static str>>,
    frozen: AtomicBool,
}

impl Container {
    pub fn new() -> Self {
        Self::default()
    }

    fn insert(&self, id: TypeId, name: &'static str, binding: Binding) {
        if self.frozen.load(Ordering::SeqCst) {
            panic!("cannot bind `{name}`: the container is frozen after boot");
        }
        self.bindings.write().unwrap().insert(id, binding);
        self.names.write().unwrap().insert(id, name);
    }

    /// Registers an existing instance.
    pub fn instance<T: ?Sized + Send + Sync + 'static>(&self, value: Arc<T>) {
        let cell = OnceLock::new();
        let _ = cell.set(Arc::new(value) as AnyArc);
        let factory: Factory = Arc::new(|_| Err(Error::Container("unreachable".into())));
        self.insert(
            TypeId::of::<T>(),
            type_name::<T>(),
            Binding::Singleton {
                factory,
                cell: Arc::new(cell),
            },
        );
    }

    /// Registers a lazily-created shared service.
    pub fn singleton<T, F>(&self, factory: F)
    where
        T: ?Sized + Send + Sync + 'static,
        F: Fn(&Container) -> Result<Arc<T>> + Send + Sync + 'static,
    {
        let factory: Factory = Arc::new(move |c| Ok(Arc::new(factory(c)?) as AnyArc));
        self.insert(
            TypeId::of::<T>(),
            type_name::<T>(),
            Binding::Singleton {
                factory,
                cell: Arc::new(OnceLock::new()),
            },
        );
    }

    /// Registers a factory that builds a fresh value on every `make`.
    pub fn bind<T, F>(&self, factory: F)
    where
        T: ?Sized + Send + Sync + 'static,
        F: Fn(&Container) -> Result<Arc<T>> + Send + Sync + 'static,
    {
        let factory: Factory = Arc::new(move |c| Ok(Arc::new(factory(c)?) as AnyArc));
        self.insert(
            TypeId::of::<T>(),
            type_name::<T>(),
            Binding::Transient(factory),
        );
    }

    /// Whether `T` has a binding.
    pub fn bound<T: ?Sized + 'static>(&self) -> bool {
        self.bindings
            .read()
            .unwrap()
            .contains_key(&TypeId::of::<T>())
    }

    /// Resolves `T`.
    pub fn make<T: ?Sized + Send + Sync + 'static>(&self) -> Result<Arc<T>> {
        let id = TypeId::of::<T>();
        let (factory, cell) = {
            let bindings = self.bindings.read().unwrap();
            match bindings.get(&id) {
                None => {
                    return Err(Error::Container(format!(
                        "no binding registered for `{}`",
                        type_name::<T>()
                    )));
                }
                Some(Binding::Transient(f)) => (f.clone(), None),
                Some(Binding::Singleton { factory, cell }) => (factory.clone(), Some(cell.clone())),
            }
        };
        // The lock is released before calling factories so they can resolve
        // their own dependencies.
        let any = match cell {
            Some(cell) => match cell.get() {
                Some(v) => v.clone(),
                None => {
                    let v = factory(self)?;
                    cell.get_or_init(|| v).clone()
                }
            },
            None => factory(self)?,
        };
        any.downcast_ref::<Arc<T>>()
            .cloned()
            .ok_or_else(|| Error::Container(format!("type mismatch for `{}`", type_name::<T>())))
    }

    /// Prevents further bindings. Called by the application after boot.
    pub fn freeze(&self) {
        self.frozen.store(true, Ordering::SeqCst);
    }

    pub fn is_frozen(&self) -> bool {
        self.frozen.load(Ordering::SeqCst)
    }

    /// Names of all bound types, sorted.
    pub fn bound_names(&self) -> Vec<&'static str> {
        let mut v: Vec<_> = self.names.read().unwrap().values().copied().collect();
        v.sort();
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    trait Greeter: Send + Sync {
        fn greet(&self) -> String;
    }
    struct English;
    impl Greeter for English {
        fn greet(&self) -> String {
            "hello".into()
        }
    }

    #[test]
    fn singletons_are_shared_and_lazy() {
        static BUILT: AtomicUsize = AtomicUsize::new(0);
        let c = Container::new();
        c.singleton::<String, _>(|_| {
            BUILT.fetch_add(1, Ordering::SeqCst);
            Ok(Arc::new("x".to_string()))
        });
        assert_eq!(BUILT.load(Ordering::SeqCst), 0);
        let a = c.make::<String>().unwrap();
        let b = c.make::<String>().unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        assert_eq!(BUILT.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn transient_bindings_build_each_time() {
        let c = Container::new();
        c.bind::<Vec<u8>, _>(|_| Ok(Arc::new(vec![1])));
        assert!(!Arc::ptr_eq(
            &c.make::<Vec<u8>>().unwrap(),
            &c.make::<Vec<u8>>().unwrap()
        ));
    }

    #[test]
    fn trait_objects_and_dependencies() {
        let c = Container::new();
        c.instance::<dyn Greeter>(Arc::new(English));
        c.singleton::<String, _>(|c| Ok(Arc::new(c.make::<dyn Greeter>()?.greet() + " world")));
        assert_eq!(*c.make::<String>().unwrap(), "hello world");
        assert!(c.make::<u32>().is_err());
    }

    #[test]
    #[should_panic(expected = "frozen")]
    fn frozen_container_rejects_bindings() {
        let c = Container::new();
        c.freeze();
        c.instance(Arc::new(1u8));
    }
}
