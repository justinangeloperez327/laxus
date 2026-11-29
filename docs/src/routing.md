# Routing and middleware

Routes live in `src/routes/web.rs` (sessions + CSRF, the `web` group) and
`src/routes/api.rs` (prefixed with `/api`, rate limited, the `api` group).
Paths use axum's syntax: `/posts/{post}`, `/files/{*path}`.

```rust,ignore
pub fn routes(r: &mut Router) {
    r.get("/", home::index).name("home");
    r.post("/contact", contact::store);
    r.match_(&["GET", "POST"], "/search", search::run);
    r.view("/about", "pages.about");          // render a template
    r.redirect("/old", "/new");

    r.prefix("/admin").middleware(["auth", "admin"]).name("admin.").group(|r| {
        r.get("/", admin::dashboard).name("dashboard");   // admin.dashboard
    });

    r.resource("photos", Resource::new()
        .index(photos::index).create(photos::create).store(photos::store)
        .show(photos::show).edit(photos::edit).update(photos::update).destroy(photos::destroy));
}
```

`resource` registers the seven RESTful routes Laravel does
(`photos.index` … `photos.destroy`). Only the actions you set are registered,
so you can split public and authenticated actions across groups.

Route names are global; give API routes their own prefix with
`r.name("api.").group(...)` if they reuse web names.

## URLs

```rust,ignore
app.route_url("photos.show", &[("photo", "5".into())])?;   // "/photos/5"
app.signed_route("unsubscribe", &[("user", id.to_string())], Some(Duration::from_secs(3600)))?;
```

In templates: `{{ route('photos.show', photo=5) }}`. Extra parameters become
the query string.

HTML forms can send `PUT`/`PATCH`/`DELETE` with a hidden `_method` field
(`{{ method_field('PUT') }}`) or an `X-HTTP-Method-Override` header.

## Middleware

Built-in route middleware:

| Name | Effect |
|---|---|
| `csrf` | checks `_token` / `X-CSRF-TOKEN` on unsafe methods (in `web`) |
| `auth` | requires a session login or a bearer API token |
| `guest` | redirects logged-in users to `auth.home` |
| `throttle:<max>,<minutes>` | fixed-window rate limit per IP and path (`api` uses `throttle:60,1`) |
| `signed` | requires a valid `signature` from `signed_route` |
| `verified` | requires a verified email (`email_verified_at`); redirects to `verification.notice` |

Global middleware (always on): request IDs, tracing, maintenance mode,
sessions, error rendering, body-size limit, method spoofing, optional CORS.

Write your own:

```rust,ignore
pub struct EnsureAdmin;

#[async_trait]
impl Middleware for EnsureAdmin {
    async fn handle(&self, req: Request, next: Next) -> Response {
        // read the session, headers, parameters (`req.extensions().get::<MiddlewareParams>()`)…
        next.run(req).await
    }
}
```

Register it in `src/lib.rs` with `.middleware("admin", EnsureAdmin)` and
optionally group it: `.middleware_group("web", ["csrf", "locale"])`.
Closures work too: `laxus::http::middleware_fn(|req, next| async move { next.run(req).await })`.
