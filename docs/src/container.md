# Service container and providers

The container maps types (including trait objects) to shared or per-call
instances:

```rust,ignore
app.container().singleton::<PaymentGateway, _>(|c| Ok(Arc::new(PaymentGateway::new())));
app.container().instance::<dyn Clock>(Arc::new(SystemClock));
app.container().bind::<RequestId, _>(|_| Ok(Arc::new(RequestId::new())));   // new each time

let gateway = app.make::<PaymentGateway>()?;
pub async fn handler(Inject(gateway): Inject<PaymentGateway>) { … }
```

Singletons are created lazily. The container is frozen after boot.

## Providers

```rust,ignore
pub struct BillingServiceProvider;

#[async_trait]
impl ServiceProvider for BillingServiceProvider {
    fn register(&self, app: &Application) -> Result<()> {   // bind services only
        app.container().singleton::<PaymentGateway, _>(|_| Ok(Arc::new(PaymentGateway::new())));
        Ok(())
    }
    async fn boot(&self, app: &Application) -> Result<()> {  // listeners, gates, jobs
        Ok(())
    }
    fn routes(&self, r: &mut Router) {}                       // optional extra routes
    fn commands(&self) -> Vec<Arc<dyn Command>> { vec![] }    // optional commands
}
```

Register it in `src/lib.rs`: `.provider(BillingServiceProvider)`. All
`register` calls run before any `boot`. Built-in services (database, cache,
queue, mail, storage, views, sessions, gate, events, translator, encrypter) are
registered the same way.
