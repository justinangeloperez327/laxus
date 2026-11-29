# Sessions and security

## Sessions

Configure in `config/session.toml` (`file`, `memory`, `database`, `redis` or `none`).
The cookie carries only a signed session id. For the database driver run
`laxus make:session-table`.

```rust,ignore
pub async fn handler(session: Session) {
    session.put("cart", vec![1, 2]);
    let cart: Option<Vec<i64>> = session.get("cart");
    session.flash("status", "Saved!");      // available on the next request only
    session.forget("cart");
}
```

`Redirect::...().with(key, value)` flashes too.

## CSRF

The `web` group includes `csrf`: every POST/PUT/PATCH/DELETE needs the
session token as a `_token` field (`{{ csrf_field() }}`) or an
`X-CSRF-TOKEN` header (`<meta name="csrf-token" content="{{ csrf_token() }}">`).
Mismatches get 419. Exclude paths with `session.csrf_except = ["/webhooks/*"]`.
CSRF is skipped when `app.env = "testing"` unless `session.csrf_in_tests` is set.

## Encryption and signing

`APP_KEY` (from `laxus key:generate`) keys AES-256-GCM encryption and
HMAC-SHA256 signing:

```rust,ignore
let enc = app.encrypter()?;
let secret = enc.encrypt_string("hello")?;
let plain = enc.decrypt_string(&secret)?;
let url = app.signed_route("unsubscribe", &[("user", "5".into())], Some(Duration::from_secs(86400)))?;
```

Protect signed routes with the `signed` middleware.

## Other protections

- Rate limiting: `throttle:<max>,<minutes>` (in memory, per process).
- Body size limit: `app.max_body_size`.
- Maintenance mode: `laxus down [--secret token]`, `laxus up`.
- CORS: `config/cors.toml`.
- In production, a missing `APP_KEY` is an error and destructive commands need `--force`.
