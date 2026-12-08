//! `AppBuilder`: configure and build an `Application`.

#[allow(unused_imports)]
use super::*;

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
                maintenance: std::sync::Mutex::default(),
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
        // `with_state` turns every boxed handler into a ready `Route` once;
        // without it axum rebuilds each handler (and its middleware) per request.
        let _ = app.inner.router.set(axum_router.with_state(()));
        // Resolve core services now so a misconfiguration (unknown driver,
        // missing feature) fails at startup instead of inside a request.
        app.make::<Cache>()?;
        app.make::<EventBus>()?;
        app.make::<Queue>()?;
        app.make::<Mailer>()?;
        app.make::<Storage>()?;
        app.make::<Gate>()?;
        app.make::<crate::broadcast::Broadcaster>()?;
        app.make::<Translator>()?;
        app.container().freeze();
        Ok(app)
    }
}
