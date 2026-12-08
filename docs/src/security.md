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

A new session is only stored, and its cookie only sent, once something is
written to it (including the CSRF token a form renders). Anonymous visitors,
bots and API clients therefore don't fill the session store.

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

## Headers and uploads

Every response gets `X-Content-Type-Options: nosniff`,
`X-Frame-Options: SAMEORIGIN` and `Referrer-Policy:
strict-origin-when-cross-origin` unless it already sets them (turn off with
`app.security_headers = false`). Files under `/storage` (the public disk,
where uploads go) are also served with a sandboxing Content-Security-Policy,
so an uploaded `.html` or `.svg` can't run script in your origin.

## Redirects

`Redirect::back()` and validation redirects only follow a `Referer` that is a
relative path or the request's own host; otherwise they go to `/`.

## Client IPs and proxies

`X-Forwarded-For` is ignored unless the connecting peer is listed in
`app.trusted_proxies` (or it's `["*"]`). The right-most untrusted hop is used,
so clients can't dodge rate limits by sending their own header.

## Other protections

- Rate limiting: `throttle:<max>,<minutes>` (in memory, per process, bounded).
- Login: rejecting an unknown account takes as long as a wrong password, so
  timing doesn't reveal which accounts exist.
- Session cookies are `HttpOnly`, `SameSite=Lax`, and `Secure` when `app.url`
  is HTTPS.
- Body size limit: `app.max_body_size`.
- Maintenance mode: `laxus down [--secret token]`, `laxus up`.
- CORS: `config/cors.toml`.
- In production, a missing `APP_KEY` is an error and destructive commands need `--force`.
