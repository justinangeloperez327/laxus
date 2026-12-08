//! The application: configuration, container, providers and the HTTP stack.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;

use async_trait::async_trait;
use axum::extract::DefaultBodyLimit;
use tower::Layer;

use crate::auth::{Authenticate, Gate, RedirectIfAuthenticated};
use crate::cache::{Cache, DatabaseStore, FileStore, MemoryStore, Store};
use crate::config::Config;
use crate::console::Command;
use crate::container::Container;
use crate::crypt::Encrypter;
use crate::db::{DatabaseManager, Db, Migration, Migrator, Seeder};
use crate::error::{Error, Result};
use crate::events::EventBus;
use crate::http::middleware::{
    self as mw, Middleware, MiddlewareRegistry, Throttle, ValidateSignature,
};
use crate::http::{RouteTable, Router};
use crate::mail::{ArrayTransport, LogTransport, Mailer, Transport};
use crate::queue::{DatabaseDriver, MemoryDriver, Queue, QueueDriver, SyncDriver};
use crate::schedule::Schedule;
use crate::session::{
    DatabaseSessionStore, FileSessionStore, MemorySessionStore, SessionManager, SessionStore,
    VerifyCsrfToken,
};
use crate::storage::{LocalDisk, Storage};
use crate::sync::RwLockExt;
use crate::translation::Translator;
use crate::view::ViewFactory;

mod builder;
mod services;

#[allow(unused_imports)]
pub use builder::*;
#[allow(unused_imports)]
pub use services::*;

/// Registers and boots services. Framework features use the same mechanism.
#[async_trait]
pub trait ServiceProvider: Send + Sync + 'static {
    /// Bind services into the container. Don't resolve other services here.
    fn register(&self, _app: &Application) -> Result<()> {
        Ok(())
    }
    /// Runs after every provider has registered: listeners, gates, jobs…
    async fn boot(&self, _app: &Application) -> Result<()> {
        Ok(())
    }
    /// Extra routes (registered without the `web`/`api` groups).
    fn routes(&self, _router: &mut Router) {}
    /// Console commands contributed by this provider.
    fn commands(&self) -> Vec<Arc<dyn Command>> {
        vec![]
    }
}

type RouteFn = Box<dyn Fn(&mut Router) + Send + Sync>;
type ScheduleFn = Box<dyn Fn(&mut Schedule) + Send + Sync>;

struct Inner {
    base_path: PathBuf,
    config: Config,
    container: Container,
    routes: Arc<OnceLock<RouteTable>>,
    router: OnceLock<axum::Router>,
    middleware: MiddlewareRegistry,
    migrations: RwLock<Vec<Arc<dyn Migration>>>,
    seeders: Vec<Arc<dyn Seeder>>,
    commands: RwLock<Vec<Arc<dyn Command>>>,
    schedule: RwLock<Schedule>,
    sessions: OnceLock<Option<Arc<SessionManager>>>,
    /// When maintenance mode was last checked, and its secret if the app was down.
    maintenance: std::sync::Mutex<Option<(std::time::Instant, Option<Arc<str>>)>>,
}

/// The Laxus application. Cheap to clone; pass it anywhere.
#[derive(Clone)]
pub struct Application {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Application {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Application")
            .field("base_path", &self.inner.base_path)
            .finish()
    }
}

impl Application {
    pub fn builder() -> AppBuilder {
        AppBuilder::new()
    }

    pub fn config(&self) -> &Config {
        &self.inner.config
    }

    pub fn container(&self) -> &Container {
        &self.inner.container
    }

    /// Resolves a service from the container.
    pub fn make<T: ?Sized + Send + Sync + 'static>(&self) -> Result<Arc<T>> {
        self.inner.container.make::<T>()
    }

    pub fn base_path(&self) -> &Path {
        &self.inner.base_path
    }

    /// A path relative to the project root.
    pub fn path(&self, rel: impl AsRef<Path>) -> PathBuf {
        self.inner.base_path.join(rel)
    }

    pub fn storage_path(&self, rel: impl AsRef<Path>) -> PathBuf {
        self.path("storage").join(rel)
    }

    /// `app.env` (`local`, `production`, `testing`…).
    pub fn environment(&self) -> String {
        self.config().string("app.env", "production")
    }

    pub fn is_debug(&self) -> bool {
        self.config().bool("app.debug", false)
    }

    pub fn is_production(&self) -> bool {
        self.environment() == "production"
    }

    pub fn name(&self) -> String {
        self.config().string("app.name", "Laxus")
    }

    // ----- services -----

    /// The default database connection.
    pub fn db(&self) -> Result<Db> {
        self.make::<DatabaseManager>()?.default_connection()
    }

    /// A named database connection.
    pub fn connection(&self, name: &str) -> Result<Db> {
        self.make::<DatabaseManager>()?.connection(name)
    }

    pub fn encrypter(&self) -> Result<Arc<Encrypter>> {
        self.make::<Encrypter>()
    }

    pub fn cache(&self) -> Arc<Cache> {
        // Resolved during `build()`, so this can't fail afterwards.
        #[allow(clippy::expect_used)]
        self.make::<Cache>()
            .expect("cache service is resolved at boot")
    }

    pub fn events(&self) -> Arc<EventBus> {
        // Resolved during `build()`, so this can't fail afterwards.
        #[allow(clippy::expect_used)]
        self.make::<EventBus>()
            .expect("event service is resolved at boot")
    }

    /// Registers a listener that runs on the queue: dispatching `E` pushes a
    /// job, and a worker (`laxus queue:work`) calls the listener. With the
    /// `sync` queue driver it runs immediately. Call in a provider's `boot`.
    pub fn listen_queued<E, L>(&self, listener: L)
    where
        E: Clone + Send + Sync + serde::Serialize + serde::de::DeserializeOwned + 'static,
        L: crate::events::Listener<E> + 'static,
    {
        let name = format!("laxus.listener:{}", std::any::type_name::<L>());
        let listener = std::sync::Arc::new(listener);
        self.queue().register_runner(
            &name,
            std::sync::Arc::new(move |data, app| {
                let listener = listener.clone();
                Box::pin(async move {
                    let event: E = serde_json::from_value(data)?;
                    listener.handle(&event, &app).await
                })
            }),
        );
        self.events().listen_fn(move |event: E, app: Application| {
            let name = name.clone();
            async move {
                let data = serde_json::to_value(&event)?;
                app.queue().dispatch_named(&app, &name, data).await
            }
        });
    }

    /// Sends a notification on its channels (see [`crate::notification`]).
    pub async fn notify<N, T>(&self, notifiable: &N, notification: &T) -> Result<()>
    where
        N: crate::notification::Notifiable,
        T: crate::notification::Notification + ?Sized,
    {
        crate::notification::send(self, notifiable, notification).await
    }

    /// Dispatches an event to its listeners.
    pub async fn dispatch<E: Clone + Send + Sync + 'static>(&self, event: E) -> Result<()> {
        self.events().dispatch(self, event).await
    }

    pub fn queue(&self) -> Arc<Queue> {
        // Resolved during `build()`, so this can't fail afterwards.
        #[allow(clippy::expect_used)]
        self.make::<Queue>()
            .expect("queue service is resolved at boot")
    }

    pub fn mail(&self) -> Arc<Mailer> {
        // Resolved during `build()`, so this can't fail afterwards.
        #[allow(clippy::expect_used)]
        self.make::<Mailer>()
            .expect("mail service is resolved at boot")
    }

    pub fn storage(&self) -> Arc<Storage> {
        // Resolved during `build()`, so this can't fail afterwards.
        #[allow(clippy::expect_used)]
        self.make::<Storage>()
            .expect("storage service is resolved at boot")
    }

    /// In-process broadcasting to WebSocket clients.
    pub fn broadcast(&self) -> Arc<crate::broadcast::Broadcaster> {
        // Resolved during `build()`, so this can't fail afterwards.
        #[allow(clippy::expect_used)]
        self.make::<crate::broadcast::Broadcaster>()
            .expect("broadcaster is resolved at boot")
    }

    pub fn gate(&self) -> Arc<Gate> {
        // Resolved during `build()`, so this can't fail afterwards.
        #[allow(clippy::expect_used)]
        self.make::<Gate>()
            .expect("gate service is resolved at boot")
    }

    pub fn translator(&self) -> Arc<Translator> {
        // Resolved during `build()`, so this can't fail afterwards.
        #[allow(clippy::expect_used)]
        self.make::<Translator>()
            .expect("translator service is resolved at boot")
    }

    pub fn views(&self) -> Result<Arc<ViewFactory>> {
        self.make::<ViewFactory>()
    }

    pub fn sessions(&self) -> Option<Arc<SessionManager>> {
        self.inner.sessions.get().cloned().flatten()
    }

    pub fn middleware(&self) -> &MiddlewareRegistry {
        &self.inner.middleware
    }

    // ----- registries -----

    pub fn migrations(&self) -> Vec<Arc<dyn Migration>> {
        self.inner.migrations.read_safe().clone()
    }

    pub fn migrator(&self) -> Result<Migrator> {
        Ok(Migrator::new(self.db()?, self.migrations()))
    }

    pub fn seeders(&self) -> &[Arc<dyn Seeder>] {
        &self.inner.seeders
    }

    pub fn commands(&self) -> Vec<Arc<dyn Command>> {
        self.inner.commands.read_safe().clone()
    }

    pub fn schedule(&self) -> Schedule {
        self.inner.schedule.read_safe().clone()
    }

    // ----- URLs -----

    pub fn routes(&self) -> Option<&RouteTable> {
        self.inner.routes.get()
    }

    /// Path for a named route.
    pub fn route_url(&self, name: &str, params: &[(&str, String)]) -> Result<String> {
        self.routes()
            .ok_or_else(|| Error::msg("routes are not built"))?
            .url(name, params)
    }

    /// Absolute URL for a path (`app.url` + path).
    pub fn url(&self, path: &str) -> String {
        format!(
            "{}/{}",
            self.config().string("app.url", "").trim_end_matches('/'),
            path.trim_start_matches('/')
        )
    }

    /// Absolute signed URL for a named route, optionally expiring.
    pub fn signed_route(
        &self,
        name: &str,
        params: &[(&str, String)],
        expires_in: Option<Duration>,
    ) -> Result<String> {
        let path = self.route_url(name, params)?;
        let exp = expires_in.map(|d| chrono::Utc::now().timestamp() + d.as_secs() as i64);
        let enc = self.encrypter()?;
        Ok(self.url(&crate::crypt::sign_url(&enc, &path, exp)))
    }

    // ----- HTTP -----

    /// The bypass secret (possibly empty) while the app is in maintenance mode.
    /// The marker file is re-checked at most once a second.
    pub(crate) fn maintenance_secret(&self) -> Option<Arc<str>> {
        use crate::sync::MutexExt;
        let mut cached = self.inner.maintenance.lock_safe();
        if let Some((at, secret)) = cached.as_ref() {
            if at.elapsed() < std::time::Duration::from_secs(1) {
                return secret.clone();
            }
        }
        let secret = std::fs::read_to_string(self.storage_path("framework/down"))
            .ok()
            .map(|s| Arc::from(s.trim()));
        *cached = Some((std::time::Instant::now(), secret.clone()));
        secret
    }

    /// Makes the next request re-check maintenance mode (`down`/`up` call this).
    pub(crate) fn forget_maintenance_state(&self) {
        use crate::sync::MutexExt;
        *self.inner.maintenance.lock_safe() = None;
    }

    /// The complete HTTP service (routes + global middleware).
    pub fn http(&self) -> axum::Router {
        // `Application` values only exist after `build()` set the router.
        #[allow(clippy::expect_used)]
        let routes = self
            .inner
            .router
            .get()
            .cloned()
            .expect("router is set by build()");
        let limit = self.config().int("app.max_body_size", 8 * 1024 * 1024) as usize;
        let routes = routes.layer(DefaultBodyLimit::max(limit));
        // Framework middleware runs before routing (method spoofing must).
        let svc = axum::middleware::from_fn_with_state(self.clone(), mw::pipeline).layer(routes);
        let svc = tower::ServiceBuilder::new()
            .layer(tower_http::trace::TraceLayer::new_for_http())
            .option_layer(
                self.config()
                    .bool("cors.enabled", false)
                    .then(|| cors_layer(self.config())),
            )
            .service(svc);
        axum::Router::new().fallback_service(svc)
    }
}
