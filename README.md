# Laxus

A batteries-included, Laravel-inspired web framework for Rust.

> **Status:** planning. Nothing is usable yet. See [PLAN.md](PLAN.md) for the
> architecture and roadmap.

```rust
// routes/web.rs (target API)
pub fn routes(r: &mut Router) {
    r.get("/", home::index).name("home");
    r.middleware(["auth"]).group(|r| {
        r.resource("posts", PostController);
    });
}
```

```bash
laxus new blog
cd blog
laxus make:model Post -mfs
laxus migrate
laxus serve
```

## License

Dual-licensed under MIT or Apache-2.0.
