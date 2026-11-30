//! The application: configuration, container, providers and the HTTP stack.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};
use std::time::Duration;

use async_trait::async_trait;
use axum::Extension;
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
        let mut r = routes
            .layer(DefaultBodyLimit::max(limit))
            .layer(axum::middleware::from_fn_with_state(
                self.clone(),
                mw::kernel,
            ))
            .layer(axum::middleware::from_fn_with_state(
                self.clone(),
                crate::session::start_session,
            ))
            .layer(Extension(self.clone()))
            .layer(axum::middleware::from_fn_with_state(
                self.clone(),
                mw::maintenance,
            ))
            .layer(axum::middleware::from_fn_with_state(
                self.clone(),
                mw::security_headers,
            ));
        if self.config().bool("cors.enabled", false) {
            r = r.layer(cors_layer(self.config()));
        }
        let r = r
            .layer(axum::middleware::from_fn(mw::request_id))
            .layer(tower_http::trace::TraceLayer::new_for_http());
        let svc = axum::middleware::from_fn(mw::method_spoofing).layer(r);
        axum::Router::new().fallback_service(svc)
    }
}

fn cors_layer(config: &Config) -> tower_http::cors::CorsLayer {
    use tower_http::cors::{AllowOrigin, Any, CorsLayer};
    let origins: Vec<String> = config.get_or("cors.allowed_origins", vec!["*".to_string()]);
    let mut layer = CorsLayer::new().allow_methods(Any).allow_headers(Any);
    if origins.iter().any(|o| o == "*") {
        layer = layer.allow_origin(Any);
    } else {
        let list: Vec<_> = origins.iter().filter_map(|o| o.parse().ok()).collect();
        layer = layer.allow_origin(AllowOrigin::list(list));
    }
    if let Some(age) = config.get::<u64>("cors.max_age") {
        layer = layer.max_age(Duration::from_secs(age));
    }
    layer
}

/// Configures and builds an [`Application`].
pub struct AppBuilder {
    base_path: Option<PathBuf>,
    load_env: bool,
    overrides: Vec<(String, toml::Value)>,
    providers: Vec<Arc<dyn ServiceProvider>>,
    web_routes: Vec<RouteFn>,
    api_routes: Vec<RouteFn>,
    migrations: Vec<Arc<dyn Migration>>,
    seeders: Vec<Arc<dyn Seeder>>,
    commands: Vec<Arc<dyn Command>>,
    schedules: Vec<ScheduleFn>,
    middleware: Vec<(String, Arc<dyn Middleware>)>,
    groups: Vec<(String, Vec<String>)>,
}

impl Default for AppBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl AppBuilder {
    pub fn new() -> Self {
        Self {
            base_path: None,
            load_env: true,
            overrides: vec![],
            providers: vec![],
            web_routes: vec![],
            api_routes: vec![],
            migrations: vec![],
            seeders: vec![],
            commands: vec![],
            schedules: vec![],
            middleware: vec![],
            groups: vec![],
        }
    }

    /// Project root (default: current directory).
    pub fn base_path(mut self, path: impl Into<PathBuf>) -> Self {
        self.base_path = Some(path.into());
        self
    }

    /// Don't read `.env`.
    pub fn without_env(mut self) -> Self {
        self.load_env = false;
        self
    }

    /// Overrides a config value after loading: `.set("app.debug", true)`.
    pub fn set(mut self, key: &str, value: impl Into<toml::Value>) -> Self {
        self.overrides.push((key.to_string(), value.into()));
        self
    }

    /// Settings for automated tests: in-memory SQLite, sessions and cache; sync
    /// queue; array mailer; `app.env = "testing"`.
    /// Values set explicitly with [`AppBuilder::set`] still win.
    pub fn testing(mut self) -> Self {
        let user = std::mem::take(&mut self.overrides);
        let mut b = self
            .set("app.env", "testing")
            .set("app.debug", true)
            .set("database.default", "testing")
            .set("database.connections.testing.url", "sqlite::memory:")
            .set("session.driver", "memory")
            .set("cache.default", "memory")
            .set("queue.default", "sync")
            .set("mail.default", "array")
            .set("logging.level", "warn");
        b.overrides.extend(user);
        b
    }

    pub fn provider(mut self, provider: impl ServiceProvider) -> Self {
        self.providers.push(Arc::new(provider));
        self
    }

    /// Web routes (`web` middleware group: sessions + CSRF).
    pub fn routes(mut self, f: impl Fn(&mut Router) + Send + Sync + 'static) -> Self {
        self.web_routes.push(Box::new(f));
        self
    }

    /// API routes (prefixed with `/api`, `api` middleware group).
    pub fn api_routes(mut self, f: impl Fn(&mut Router) + Send + Sync + 'static) -> Self {
        self.api_routes.push(Box::new(f));
        self
    }

    pub fn migrations(mut self, migrations: Vec<Box<dyn Migration>>) -> Self {
        self.migrations
            .extend(migrations.into_iter().map(Arc::from));
        self
    }

    pub fn migration(mut self, m: impl Migration + 'static) -> Self {
        self.migrations.push(Arc::new(m));
        self
    }

    pub fn seeder(mut self, s: impl Seeder + 'static) -> Self {
        self.seeders.push(Arc::new(s));
        self
    }

    pub fn seeders(mut self, seeders: Vec<Box<dyn Seeder>>) -> Self {
        self.seeders.extend(seeders.into_iter().map(Arc::from));
        self
    }

    pub fn command(mut self, c: impl Command + 'static) -> Self {
        self.commands.push(Arc::new(c));
        self
    }

    pub fn commands(mut self, commands: Vec<Arc<dyn Command>>) -> Self {
        self.commands.extend(commands);
        self
    }

    pub fn schedule(mut self, f: impl Fn(&mut Schedule) + Send + Sync + 'static) -> Self {
        self.schedules.push(Box::new(f));
        self
    }

    /// Registers named route middleware.
    pub fn middleware(mut self, name: &str, m: impl Middleware) -> Self {
        self.middleware.push((name.to_string(), Arc::new(m)));
        self
    }

    pub fn middleware_arc(mut self, name: &str, m: Arc<dyn Middleware>) -> Self {
        self.middleware.push((name.to_string(), m));
        self
    }

    /// Defines (or replaces) a middleware group, e.g. `web`.
    pub fn middleware_group<I: IntoIterator<Item = S>, S: Into<String>>(
        mut self,
        name: &str,
        members: I,
    ) -> Self {
        self.groups.push((
            name.to_string(),
            members.into_iter().map(Into::into).collect(),
        ));
        self
    }

    /// Loads config, registers and boots providers, and builds the router.
    pub async fn build(self) -> Result<Application> {
        let base = match self.base_path {
            Some(p) => p,
            None => std::env::current_dir()?,
        };
        if self.load_env {
            let _ = dotenvy::from_path(base.join(".env"));
        }
        let mut config = Config::load(&base.join("config"))?;
        for (k, v) in self.overrides {
            config = config.with(&k, v);
        }
        crate::logging::init(&config, &base);

        let app = Application {
            inner: Arc::new(Inner {
                base_path: base,
                config,
                container: Container::new(),
                routes: Arc::new(OnceLock::new()),
                router: OnceLock::new(),
                middleware: MiddlewareRegistry::default(),
                migrations: RwLock::new(self.migrations),
                seeders: self.seeders,
                commands: RwLock::new(vec![]),
                schedule: RwLock::new(Schedule::default()),
                sessions: OnceLock::new(),
            }),
        };

        register_core(&app)?;
        for (name, m) in self.middleware {
            app.middleware().register(&name, m);
        }
        for (name, members) in self.groups {
            app.middleware().group(&name, members);
        }

        for p in &self.providers {
            p.register(&app)?;
        }
        let _ = app.inner.sessions.set(build_sessions(&app)?);
        for p in &self.providers {
            p.boot(&app).await?;
        }

        {
            let mut commands = crate::console::builtin_commands();
            commands.extend(self.commands);
            for p in &self.providers {
                commands.extend(p.commands());
            }
            *app.inner.commands.write_safe() = commands;
        }
        {
            let mut schedule = app.inner.schedule.write_safe();
            for f in &self.schedules {
                f(&mut schedule);
            }
        }

        let mut router = Router::new();
        let web = self.web_routes;
        let api = self.api_routes;
        router.middleware(["web"]).group(|r| {
            for f in &web {
                f(r);
            }
        });
        router.prefix("/api").middleware(["api"]).group(|r| {
            for f in &api {
                f(r);
            }
        });
        for p in &self.providers {
            p.routes(&mut router);
        }
        let (axum_router, table) = router.build(&app)?;
        let _ = app.inner.routes.set(table);
        let _ = app.inner.router.set(axum_router);
        // Resolve core services now so a misconfiguration (unknown driver,
        // missing feature) fails at startup instead of inside a request.
        app.make::<Cache>()?;
        app.make::<EventBus>()?;
        app.make::<Queue>()?;
        app.make::<Mailer>()?;
        app.make::<Storage>()?;
        app.make::<Gate>()?;
        app.make::<Translator>()?;
        app.container().freeze();
        Ok(app)
    }
}

fn build_sessions(app: &Application) -> Result<Option<Arc<SessionManager>>> {
    let c = app.config();
    let driver = c.string("session.driver", "memory");
    let store: Arc<dyn SessionStore> = match driver.as_str() {
        "none" => return Ok(None),
        "memory" | "array" => Arc::new(MemorySessionStore::default()),
        "file" => Arc::new(FileSessionStore::new(
            app.storage_path("framework/sessions"),
        )),
        "database" => Arc::new(DatabaseSessionStore::new(app.db()?)),
        #[cfg(feature = "redis")]
        "redis" => Arc::new(crate::redis::RedisSessionStore::new(
            app.make::<crate::redis::RedisConnection>()?,
        )),
        #[cfg(not(feature = "redis"))]
        "redis" => {
            return Err(Error::Config(
                "the redis session driver needs laxus' `redis` feature".into(),
            ));
        }
        other => return Err(Error::Config(format!("unknown session driver `{other}`"))),
    };
    let lottery: Vec<u32> = c.get_or("session.lottery", vec![2, 100]);
    Ok(Some(Arc::new(SessionManager {
        store,
        lottery: (
            lottery.first().copied().unwrap_or(2),
            lottery.get(1).copied().unwrap_or(100),
        ),
        cookie: c.string("session.cookie", "laxus_session"),
        lifetime: Duration::from_secs(c.int("session.lifetime", 120).max(1) as u64 * 60),
        // Secure cookies by default when the app is served over HTTPS.
        secure: c.bool(
            "session.secure",
            c.string("app.url", "").starts_with("https://"),
        ),
        same_site: c.string("session.same_site", "Lax"),
    })))
}

fn register_core(app: &Application) -> Result<()> {
    let c = app.container();
    let config = app.config().clone();

    let cfg = config.clone();
    c.singleton::<DatabaseManager, _>(move |_| Ok(Arc::new(DatabaseManager::from_config(&cfg)?)));

    let cfg = config.clone();
    c.singleton::<Encrypter, _>(move |_| {
        let key = cfg.string("app.key", "");
        if key.is_empty() {
            let env = cfg.string("app.env", "production");
            if env == "production" {
                return Err(Error::Config(
                    "APP_KEY is not set; run `laxus key:generate`".into(),
                ));
            }
            if env != "testing" {
                tracing::warn!(
                    "APP_KEY is not set; using a random key (sessions won't survive restarts)"
                );
            }
            return Ok(Arc::new(Encrypter::random()));
        }
        Ok(Arc::new(Encrypter::from_app_key(&key)?))
    });

    #[cfg(feature = "redis")]
    {
        let cfg = config.clone();
        c.singleton::<crate::redis::RedisConnection, _>(move |_| {
            let url = cfg.string("redis.url", "redis://127.0.0.1:6379");
            let prefix = cfg.string("redis.prefix", "laxus:");
            Ok(Arc::new(crate::redis::RedisConnection::new(&url, prefix)?))
        });
    }

    let cfg = config.clone();
    let cache_dir = app.storage_path("framework/cache");
    c.singleton::<Cache, _>(move |c| {
        let store: Arc<dyn Store> = match cfg.string("cache.default", "memory").as_str() {
            "memory" | "array" => Arc::new(MemoryStore::default()),
            "file" => Arc::new(FileStore::new(cache_dir.clone())),
            "database" => Arc::new(DatabaseStore::new(
                c.make::<DatabaseManager>()?.default_connection()?,
            )),
            #[cfg(feature = "redis")]
            "redis" => Arc::new(crate::redis::RedisStore::new(
                c.make::<crate::redis::RedisConnection>()?,
            )),
            #[cfg(not(feature = "redis"))]
            "redis" => {
                return Err(Error::Config(
                    "the redis cache store needs laxus' `redis` feature".into(),
                ));
            }
            other => return Err(Error::Config(format!("unknown cache store `{other}`"))),
        };
        Ok(Arc::new(Cache::new(store, cfg.string("cache.prefix", ""))))
    });

    c.instance(Arc::new(EventBus::default()));
    c.instance(Arc::new(Gate::default()));

    let cfg = config.clone();
    c.singleton::<Queue, _>(move |c| {
        let driver: Arc<dyn QueueDriver> = match cfg.string("queue.default", "sync").as_str() {
            "sync" => Arc::new(SyncDriver),
            "memory" | "array" => Arc::new(MemoryDriver::default()),
            "database" => Arc::new(DatabaseDriver::new(
                c.make::<DatabaseManager>()?.default_connection()?,
            )),
            #[cfg(feature = "redis")]
            "redis" => Arc::new(crate::redis::RedisQueueDriver::new(
                c.make::<crate::redis::RedisConnection>()?,
                cfg.int("queue.retry_after", 90).max(1) as u64,
            )),
            #[cfg(not(feature = "redis"))]
            "redis" => {
                return Err(Error::Config(
                    "the redis queue driver needs laxus' `redis` feature".into(),
                ));
            }
            other => return Err(Error::Config(format!("unknown queue driver `{other}`"))),
        };
        let q = Queue::new(driver);
        q.register::<crate::mail::SendQueuedMail>();
        Ok(Arc::new(q))
    });

    let cfg = config.clone();
    c.singleton::<Mailer, _>(move |_| {
        let transport: Arc<dyn Transport> = match cfg.string("mail.default", "log").as_str() {
            "log" => Arc::new(LogTransport),
            "array" => Arc::new(ArrayTransport::default()),
            #[cfg(feature = "smtp")]
            "smtp" => Arc::new(crate::mail::SmtpTransport::new(
                &cfg.string("mail.smtp.host", "localhost"),
                cfg.int("mail.smtp.port", 587) as u16,
                cfg.get("mail.smtp.username")
                    .filter(|s: &String| !s.is_empty()),
                cfg.get("mail.smtp.password")
                    .filter(|s: &String| !s.is_empty()),
                cfg.bool("mail.smtp.tls", true),
            )?),
            #[cfg(not(feature = "smtp"))]
            "smtp" => {
                return Err(Error::Config(
                    "the `smtp` mailer needs laxus' `smtp` feature".into(),
                ));
            }
            other => return Err(Error::Config(format!("unknown mailer `{other}`"))),
        };
        let from = cfg.string("mail.from.address", "hello@example.com");
        let name = cfg.string("mail.from.name", "");
        let from = if name.is_empty() {
            from
        } else {
            format!("{name} <{from}>")
        };
        Ok(Arc::new(Mailer::new(transport, from)))
    });

    let cfg = config.clone();
    let base = app.base_path().to_path_buf();
    c.singleton::<Storage, _>(move |_| {
        let app_url = cfg.string("app.url", "").trim_end_matches('/').to_string();
        let mut storage = Storage::new(&cfg.string("filesystems.default", "local"))
            .with_disk(
                "local",
                Arc::new(LocalDisk::new(
                    base.join("storage/app"),
                    format!("{app_url}/storage"),
                )),
            )
            .with_disk(
                "public",
                Arc::new(LocalDisk::new(
                    base.join("storage/app/public"),
                    format!("{app_url}/storage"),
                )),
            );
        if let Some(disks) = cfg.value("filesystems.disks").and_then(|d| d.as_table()) {
            for (name, d) in disks {
                let driver = d.get("driver").and_then(|v| v.as_str()).unwrap_or("local");
                if driver != "local" {
                    return Err(Error::Config(format!(
                        "unsupported storage driver `{driver}` for disk `{name}`"
                    )));
                }
                let root = d
                    .get("root")
                    .and_then(|v| v.as_str())
                    .unwrap_or("storage/app");
                let url = d.get("url").and_then(|v| v.as_str()).unwrap_or("/storage");
                let root = if Path::new(root).is_absolute() {
                    PathBuf::from(root)
                } else {
                    base.join(root)
                };
                storage = storage.with_disk(name, Arc::new(LocalDisk::new(root, url)));
            }
        }
        Ok(Arc::new(storage))
    });

    let cfg = config.clone();
    let lang = app.path("lang");
    c.singleton::<Translator, _>(move |_| {
        let locale = cfg.string("app.locale", "en");
        let fallback = cfg.string("app.fallback_locale", "en");
        Ok(Arc::new(Translator::load(&lang, &locale, &fallback)))
    });

    let cfg = config.clone();
    let views = app.path("resources/views");
    let routes = app.inner.routes.clone();
    c.singleton::<ViewFactory, _>(move |c| {
        let reload = cfg.bool("view.reload", cfg.bool("app.debug", false));
        Ok(Arc::new(ViewFactory::new(
            views.clone(),
            reload,
            routes.clone(),
            cfg.clone(),
            c.make::<Translator>()?,
        )))
    });

    let m = app.middleware();
    m.register("csrf", Arc::new(VerifyCsrfToken));
    m.register("auth", Arc::new(Authenticate));
    m.register("guest", Arc::new(RedirectIfAuthenticated));
    m.register("throttle", Arc::new(Throttle::default()));
    m.register("signed", Arc::new(ValidateSignature));
    m.register("verified", Arc::new(crate::auth::EnsureEmailIsVerified));
    m.group("web", vec!["csrf".into()]);
    m.group("api", vec!["throttle:60,1".into()]);
    Ok(())
}
