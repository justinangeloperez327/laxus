# Cache, events, queues, scheduling, mail, notifications and storage

## Cache

```rust,ignore
let cache = app.cache();
cache.put("key", &value, Duration::from_secs(600)).await?;
let v: Option<Stats> = cache.get("key").await?;
let stats = cache.remember("stats", Duration::from_secs(60), || async { compute(&db).await }).await?;
cache.forget("key").await?;
```

Stores: `memory`, `file` (`storage/framework/cache`), `database`
(`laxus make:cache-table`) and `redis` (feature `redis`; flushing only
removes keys under `redis.prefix`). `laxus cache:clear` flushes.

## Events

```rust,ignore
#[derive(Clone)]
pub struct PostPublished { pub post_id: i64 }

pub struct NotifyFollowers;
#[async_trait]
impl Listener<PostPublished> for NotifyFollowers {
    async fn handle(&self, e: &PostPublished, app: &Application) -> Result<()> { Ok(()) }
}

app.events().listen::<PostPublished, _>(NotifyFollowers);            // in boot()
app.events().listen_fn(|e: PostPublished, app| async move { Ok(()) });
app.dispatch(PostPublished { post_id: 1 }).await?;
```

Slow listeners can run on the queue instead. The event must be
`Serialize + Deserialize`; dispatching it pushes a job, and `laxus queue:work`
calls the listener (immediately with the `sync` driver):

```rust,ignore
app.listen_queued::<PostPublished, _>(NotifyFollowers);   // in boot()
```

## Queues

```rust,ignore
#[derive(Serialize, Deserialize)]
pub struct ResizeImage { pub path: String }

#[async_trait]
impl Job for ResizeImage {
    const NAME: &'static str = "resize_image";
    fn tries(&self) -> u32 { 3 }
    fn backoff(&self) -> u64 { 10 }
    async fn handle(&self, app: &Application) -> Result<()> { Ok(()) }
}

app.queue().register::<ResizeImage>();                               // in boot()
app.queue().dispatch(&app, ResizeImage { path }).await?;
app.queue().dispatch_later(&app, job, Duration::from_secs(60)).await?;
```

Drivers: `sync` (runs immediately), `memory`, `database`
(`laxus make:queue-table`; failed jobs go to `failed_jobs`) and `redis`
(feature `redis`). With `database` and `redis`, a job whose worker dies is
retried after `queue.retry_after` seconds. Run workers with
`laxus queue:work [--queue name] [--stop-when-empty] [--once]`.

## Scheduling

In `src/routes/console.rs`:

```rust,ignore
pub fn schedule(s: &mut Schedule) {
    s.command("digest:send --limit 10").daily_at("08:00");
    s.call("prune", |app| async move { /* … */ Ok(()) }).hourly();
    s.job(CleanupJob).cron("*/15 * * * *").weekdays();
}
```

Run `laxus schedule:work`, or call `laxus schedule:run` every minute from
cron. `laxus schedule:list` shows the schedule.

## Mail

```rust,ignore
pub struct Welcome { pub name: String }
impl Mailable for Welcome {
    fn subject(&self) -> String { format!("Welcome, {}!", self.name) }
    fn view(&self) -> Option<(&str, minijinja::Value)> {
        Some(("mail.welcome", context! { name => self.name.clone() }))
    }
}

app.mail().send(&app, &["ada@example.com"], &Welcome { name }).await?;
app.mail().queue(&app, &["ada@example.com"], &Welcome { name }).await?;   // via the queue
```

Mailers: `log` (default), `array` (tests) and `smtp` (enable the `smtp`
feature; settings in `config/mail.toml`).

## Notifications

A notification goes to a model (usually a user) over one or more channels:
`Channel::Mail`, `Channel::QueuedMail` and `Channel::Database` (an inbox
stored in the `notifications` table; run `laxus make:notifications-table`).

```rust,ignore
impl Notifiable for User {
    fn route_mail(&self) -> Option<String> { Some(self.email.clone()) }
}

// laxus make:notification InvoicePaid
impl Notification for InvoicePaid {
    fn via(&self) -> Vec<Channel> { vec![Channel::Mail, Channel::Database] }
    fn to_mail(&self) -> Option<NotificationMail> {
        Some(NotificationMail::text("Invoice paid", format!("We received {}.", self.amount)))
    }
    fn to_database(&self) -> serde_json::Value { json!({ "amount": self.amount }) }
}

app.notify(&user, &InvoicePaid { amount: 42 }).await?;

let unread = Notifications::unread(&db, &user).await?;
Notifications::mark_read(&db, &user, &unread[0].id).await?;   // scoped to the owner
Notifications::mark_all_read(&db, &user).await?;
```

## WebSockets and broadcasting

Any route can upgrade to a WebSocket with axum's extractor, re-exported as
`laxus::http::ws`:

```rust,ignore
r.get("/echo", |ws: WebSocketUpgrade| async move {
    ws.on_upgrade(|mut socket| async move {
        while let Some(Ok(Message::Text(t))) = socket.recv().await {
            let _ = socket.send(Message::Text(t)).await;
        }
    })
});
```

For pushing events to browsers, register the broadcasting endpoint and
publish to channels:

```rust,ignore
r.broadcasting("/broadcasting");                          // in web routes

app.broadcast().authorize("private-orders.{id}", |user_id, p| {
    user_id.is_some()                                      // look up ownership here
});                                                        // in boot()

app.broadcast().publish("orders.5", "status", json!({ "status": "shipped" }))?;
```

Clients send `{"action":"subscribe","channel":"orders.5"}` and receive
`{"channel","event","data"}` messages. Channels starting with `private-`
need a matching `authorize` rule (the session's user is passed in), and
handshakes from other origins are refused. Delivery is per process.

## Storage

```rust,ignore
let disk = app.storage().disk("public")?;      // storage/app/public, served at /storage
disk.put("avatars/1.png", &bytes).await?;
let url = disk.url("avatars/1.png");
let data = disk.get("avatars/1.png").await?;
```

Disks: `local` (`storage/app`), `public`, and any disks in
`config/filesystems.toml`. Paths containing `..` or starting with `/` are
rejected.

### S3 and compatible services

With laxus' `s3` feature (which needs Rust 1.88; the rest of Laxus
builds on 1.85), a disk can live on AWS S3 or any S3-compatible
service (MinIO, Cloudflare R2, …):

```toml
# config/filesystems.toml
[disks.s3]
driver = "s3"
bucket = "uploads"
region = "us-east-1"
key = "${AWS_ACCESS_KEY_ID:}"         # empty: use the AWS credential chain
secret = "${AWS_SECRET_ACCESS_KEY:}"
endpoint = "${AWS_ENDPOINT:}"         # set for non-AWS services
# path_style = true                   # default when `endpoint` is set
# url = "https://cdn.example.com"     # public base URL for `disk.url()`
```

```rust,ignore
let disk = app.storage().disk("s3")?;
disk.put("invoices/42.pdf", &pdf).await?;
let link = disk.temporary_url("invoices/42.pdf", Duration::from_secs(600)).await?;
```

`temporary_url` returns a presigned GET URL (at most 7 days). Local disks
return an error from it; serve private local files through a `signed` route.
`S3Disk::ensure_bucket()` creates the bucket, which is handy for local
development servers.
