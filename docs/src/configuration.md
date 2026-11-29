# Configuration

Every `config/*.toml` file becomes a top-level key: `config/app.toml`'s `name`
is `app.name`. Values may reference environment variables, which are loaded
from `.env` first:

```toml
# config/app.toml
name  = "${APP_NAME:Laxus}"     # default after the colon
debug = "${APP_DEBUG:false}"    # a lone placeholder becomes a bool/int when it parses as one
url   = "http://localhost:${APP_PORT:8000}"
```

Read values anywhere you have the application:

```rust,ignore
let name = app.config().string("app.name", "Laxus");
let debug = app.config().bool("app.debug", false);
let origins: Vec<String> = app.config().get_or("cors.allowed_origins", vec![]);
```

Override values in code (handy in tests and small apps):

```rust,ignore
Application::builder().set("cache.default", "memory")
```

## Keys the framework reads

| Key | Default | Notes |
|---|---|---|
| `app.env` | `production` | `local`, `testing`, `production` |
| `app.debug` | `false` | shows error details |
| `app.key` | – | `base64:…`, set by `laxus key:generate`; required in production |
| `app.url`, `app.host`, `app.port` | –, `127.0.0.1`, `8000` | |
| `app.max_body_size` | 8 MiB | |
| `database.default`, `database.connections.<name>.url` | `sqlite` | `sqlite:`, `postgres://`, `mysql://` |
| `session.driver` | `memory` | `file`, `memory`, `database`, `redis`, `none` |
| `session.lifetime` (minutes), `session.cookie`, `session.secure`, `session.same_site`, `session.csrf_except` | | |
| `cache.default`, `cache.prefix` | `memory` | `file`, `memory`, `database`, `redis` |
| `queue.default`, `queue.retry_after` | `sync`, 90 | `sync`, `memory`, `database`, `redis` |
| `redis.url`, `redis.prefix` | `redis://127.0.0.1:6379`, `laxus:` | needs the `redis` feature |
| `mail.default`, `mail.from.address`, `mail.smtp.*` | `log` | `log`, `array`, `smtp` (feature `smtp`) |
| `filesystems.default`, `filesystems.disks.<name>` | `local` | local disks only |
| `logging.level`, `logging.channel` | `info`, `stdout` | `RUST_LOG` overrides; `file` → `storage/logs/laxus.log` |
| `auth.login_path`, `auth.home` | `/login`, `/` | |
| `auth.passwords.expire`, `auth.verification.expire` | 60, 60 | minutes |
| `auth.users_table` | `users` | used by password reset and verification |
| `cors.enabled`, `cors.allowed_origins`, `cors.max_age` | off | |
| `app.locale`, `app.fallback_locale` | `en` | translations in `lang/<locale>/*.toml` |
