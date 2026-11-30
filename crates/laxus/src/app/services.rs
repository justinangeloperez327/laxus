//! Registration of the framework's core services.

#[allow(unused_imports)]
use super::*;

pub(super) fn cors_layer(config: &Config) -> tower_http::cors::CorsLayer {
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

pub(super) fn build_sessions(app: &Application) -> Result<Option<Arc<SessionManager>>> {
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

pub(super) fn register_core(app: &Application) -> Result<()> {
    let c = app.container();
    let config = app.config().clone();
    register_data_and_security(c, &config)?;
    register_cache_events_queue(app, c, &config)?;
    register_mail_and_storage(app, c, &config)?;
    register_views(app, c, &config)?;
    register_middleware(app);
    Ok(())
}

/// Database connections, the encrypter and (with `redis`) the Redis connection.
fn register_data_and_security(c: &Container, config: &Config) -> Result<()> {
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
    Ok(())
}

/// Cache, events, gate and queue.
fn register_cache_events_queue(app: &Application, c: &Container, config: &Config) -> Result<()> {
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
    c.instance(Arc::new(crate::broadcast::Broadcaster::default()));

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
    Ok(())
}

/// Mailer and storage disks.
fn register_mail_and_storage(app: &Application, c: &Container, config: &Config) -> Result<()> {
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
                match driver {
                    "local" => {}
                    #[cfg(feature = "s3")]
                    "s3" => {
                        let disk = crate::storage::S3Disk::from_config(
                            &cfg,
                            &format!("filesystems.disks.{name}"),
                        )?;
                        storage = storage.with_disk(name, Arc::new(disk));
                        continue;
                    }
                    #[cfg(not(feature = "s3"))]
                    "s3" => {
                        return Err(Error::Config(
                            "the s3 storage driver needs laxus' `s3` feature".into(),
                        ));
                    }
                    other => {
                        return Err(Error::Config(format!(
                            "unsupported storage driver `{other}` for disk `{name}`"
                        )));
                    }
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
    Ok(())
}

/// Translator and view factory.
fn register_views(app: &Application, c: &Container, config: &Config) -> Result<()> {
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
    Ok(())
}

/// Built-in route middleware and the `web`/`api` groups.
fn register_middleware(app: &Application) {
    let m = app.middleware();
    m.register("csrf", Arc::new(VerifyCsrfToken));
    m.register("auth", Arc::new(Authenticate));
    m.register("guest", Arc::new(RedirectIfAuthenticated));
    m.register("throttle", Arc::new(Throttle::default()));
    m.register("signed", Arc::new(ValidateSignature));
    m.register("verified", Arc::new(crate::auth::EnsureEmailIsVerified));
    m.group("web", vec!["csrf".into()]);
    m.group("api", vec!["throttle:60,1".into()]);
}
