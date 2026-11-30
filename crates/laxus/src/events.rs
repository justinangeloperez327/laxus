//! Typed events and listeners.

use std::any::{Any, TypeId, type_name};
use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex, RwLock};

use async_trait::async_trait;

use crate::app::Application;
use crate::error::Result;
use crate::sync::{MutexExt, RwLockExt};

/// Handles events of type `E`.
#[async_trait]
pub trait Listener<E>: Send + Sync {
    async fn handle(&self, event: &E, app: &Application) -> Result<()>;
}

type BoxFut<'a> = Pin<Box<dyn Future<Output = Result<()>> + Send + 'a>>;
type ErasedListener =
    Arc<dyn Fn(&(dyn Any + Send + Sync), &Application) -> BoxFut<'static> + Send + Sync>;

type Recorded = (&'static str, Arc<dyn Any + Send + Sync>);

/// Dispatches events to their listeners in registration order.
#[derive(Default)]
pub struct EventBus {
    listeners: RwLock<HashMap<TypeId, Vec<ErasedListener>>>,
    fake: Mutex<Option<Vec<Recorded>>>,
}

impl EventBus {
    /// Registers a listener for `E`.
    pub fn listen<E, L>(&self, listener: L)
    where
        E: Clone + Send + Sync + 'static,
        L: Listener<E> + 'static,
    {
        let listener = Arc::new(listener);
        let erased: ErasedListener = Arc::new(move |event, app| {
            // Listeners are stored under `TypeId::of::<E>()`, so the type always matches.
            #[allow(clippy::expect_used)]
            let event = event
                .downcast_ref::<E>()
                .expect("listener registered for this event type")
                .clone();
            let listener = listener.clone();
            let app = app.clone();
            Box::pin(async move { listener.handle(&event, &app).await })
        });
        self.listeners
            .write_safe()
            .entry(TypeId::of::<E>())
            .or_default()
            .push(erased);
    }

    /// Registers an async closure as a listener.
    pub fn listen_fn<E, F, Fut>(&self, f: F)
    where
        E: Clone + Send + Sync + 'static,
        F: Fn(E, Application) -> Fut + Send + Sync + 'static,
        Fut: Future<Output = Result<()>> + Send + 'static,
    {
        let f = Arc::new(f);
        let erased: ErasedListener = Arc::new(move |event, app| {
            // Listeners are stored under `TypeId::of::<E>()`, so the type always matches.
            #[allow(clippy::expect_used)]
            let event = event
                .downcast_ref::<E>()
                .expect("listener registered for this event type")
                .clone();
            Box::pin(f(event, app.clone()))
        });
        self.listeners
            .write_safe()
            .entry(TypeId::of::<E>())
            .or_default()
            .push(erased);
    }

    pub fn has_listeners<E: 'static>(&self) -> bool {
        self.listeners
            .read_safe()
            .get(&TypeId::of::<E>())
            .is_some_and(|l| !l.is_empty())
    }

    /// Runs every listener for `event`; stops at the first error.
    pub async fn dispatch<E: Clone + Send + Sync + 'static>(
        &self,
        app: &Application,
        event: E,
    ) -> Result<()> {
        if let Some(recorded) = self.fake.lock_safe().as_mut() {
            recorded.push((type_name::<E>(), Arc::new(event)));
            return Ok(());
        }
        let listeners = self
            .listeners
            .read_safe()
            .get(&TypeId::of::<E>())
            .cloned()
            .unwrap_or_default();
        for l in listeners {
            l(&event, app).await?;
        }
        Ok(())
    }

    /// Records events instead of running listeners (for tests).
    pub fn fake(&self) {
        *self.fake.lock_safe() = Some(vec![]);
    }

    /// Recorded events of type `E` (requires [`EventBus::fake`]).
    pub fn dispatched<E: Clone + 'static>(&self) -> Vec<E> {
        self.fake
            .lock_safe()
            .as_ref()
            .map(|v| {
                v.iter()
                    .filter_map(|(_, e)| e.downcast_ref::<E>().cloned())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub fn assert_dispatched<E: Clone + 'static>(&self) {
        assert!(
            !self.dispatched::<E>().is_empty(),
            "expected event `{}` to be dispatched",
            type_name::<E>()
        );
    }

    pub fn assert_not_dispatched<E: Clone + 'static>(&self) {
        assert!(
            self.dispatched::<E>().is_empty(),
            "unexpected event `{}` was dispatched",
            type_name::<E>()
        );
    }
}
