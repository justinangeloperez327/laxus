//! End-to-end tests of the framework through a real application.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use laxus::db::Value;
use laxus::prelude::*;
use laxus::testing::TestApp;
use serde_json::json;

// ---------------------------------------------------------------- models

#[derive(Debug, Clone, Default, Serialize, Deserialize, Model)]
#[model(table = "users", fillable(name, email))]
struct User {
    id: i64,
    name: String,
    email: String,
    password: String,
}

impl Authenticatable for User {
    fn password_hash(&self) -> &str {
        &self.password
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Model)]
#[model(timestamps, soft_deletes)]
struct Post {
    id: i64,
    user_id: i64,
    title: String,
    published: bool,
    created_at: Option<String>,
    updated_at: Option<String>,
    deleted_at: Option<String>,
    #[model(skip)]
    #[serde(skip)]
    scratch: u8,
}

impl Post {
    fn published(q: laxus::db::ModelQuery<Post>) -> laxus::db::ModelQuery<Post> {
        q.where_("published", true)
    }
}

#[derive(Debug, Clone, Default, Serialize, Model)]
struct Tag {
    id: i64,
    name: String,
}

impl Factory for User {
    fn definition(f: &mut Faker) -> Self {
        User {
            id: 0,
            name: f.name(),
            email: f.email(),
            password: Hash::make("secret").unwrap(),
        }
    }
}

// ---------------------------------------------------------------- migrations

struct CreateTables;

#[async_trait]
impl Migration for CreateTables {
    fn name(&self) -> &str {
        "2026_01_01_000000_create_tables"
    }
    async fn up(&self, s: &Schema) -> Result<()> {
        s.create("users", |t| {
            t.id();
            t.string("name");
            t.string("email").unique();
            t.string("password");
        })
        .await?;
        s.create("posts", |t| {
            t.id();
            t.foreign_id("user_id")
                .constrained("users")
                .cascade_on_delete();
            t.string("title");
            t.boolean("published").default(false);
            t.timestamps();
            t.soft_deletes();
        })
        .await?;
        s.create("tags", |t| {
            t.id();
            t.string("name");
        })
        .await?;
        s.create("post_tag", |t| {
            t.foreign_id("post_id");
            t.foreign_id("tag_id");
            t.primary(&["post_id", "tag_id"]);
        })
        .await
    }
    async fn down(&self, s: &Schema) -> Result<()> {
        for t in ["post_tag", "tags", "posts", "users"] {
            s.drop_if_exists(t).await?;
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- http

#[derive(Debug, Deserialize, Validate)]
struct StorePost {
    #[validate(required, min = 3, max = 50)]
    title: String,
    #[validate(in_list = "yes,no")]
    published: Option<String>,
}

#[derive(Debug, Deserialize, Validate)]
struct Register {
    #[validate(required, email, unique = "users,email")]
    email: String,
    #[validate(required, min = 6, confirmed)]
    password: String,
}

async fn index(db: Db, page: Pagination) -> Result<Json<laxus::db::Paginator<Post>>> {
    Ok(Json(
        Post::query(&db)
            .scope(Post::published)
            .paginate(page.per_page, page.page)
            .await?,
    ))
}

async fn show(Bound(post): Bound<Post>) -> Json<Post> {
    Json(post)
}

async fn store(db: Db, auth: Auth, Valid(input): Valid<StorePost>) -> Result<Redirect> {
    let user_id = auth.id().ok_or(Error::Unauthenticated)?;
    let post = Post::create(
        &db,
        Post {
            user_id,
            title: input.title,
            published: input.published.as_deref() == Some("yes"),
            ..Default::default()
        },
    )
    .await?;
    Ok(Redirect::route("posts.show", [("post", post.id)]).with("status", "Post created!"))
}

async fn destroy(
    db: Db,
    auth: Auth,
    Inject(gate): Inject<Gate>,
    Bound(mut post): Bound<Post>,
) -> Result<StatusCode> {
    let user: User = auth.user_or_fail().await?;
    gate.authorize("delete", &user, &post)?;
    post.delete(&db).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn register(auth: Auth, db: Db, Valid(input): Valid<Register>) -> Result<Redirect> {
    let user = User::create(
        &db,
        User {
            name: "New".into(),
            email: input.email,
            password: Hash::make(&input.password)?,
            ..Default::default()
        },
    )
    .await?;
    auth.login_user(&user)?;
    Ok(Redirect::to("/dashboard"))
}

#[derive(Deserialize)]
struct Login {
    email: String,
    password: String,
}

async fn login(auth: Auth, Form(f): Form<Login>) -> Result<Redirect> {
    match auth.attempt::<User>(&f.email, &f.password).await? {
        Some(_) => Ok(Redirect::to("/dashboard")),
        None => {
            let mut e = ValidationErrors::new();
            e.add("email", "These credentials do not match our records.");
            Ok(Redirect::back().with_errors(e))
        }
    }
}

async fn dashboard(auth: Auth) -> Result<String> {
    let user: User = auth.user_or_fail().await?;
    Ok(format!("Hello {}", user.name))
}

struct PostPolicy;
impl Policy<User, Post> for PostPolicy {
    fn delete(&self, u: &User, p: &Post) -> bool {
        u.id == p.user_id
    }
}

#[derive(Clone)]
struct PostCreated(i64);

#[derive(Serialize, Deserialize)]
struct CountJob {
    n: i64,
}

static JOB_RUNS: AtomicUsize = AtomicUsize::new(0);

#[async_trait]
impl Job for CountJob {
    const NAME: &'static str = "count";
    async fn handle(&self, _app: &Application) -> Result<()> {
        if self.n < 0 {
            return Err(Error::msg("negative"));
        }
        JOB_RUNS.fetch_add(self.n as usize, Ordering::SeqCst);
        Ok(())
    }
    fn tries(&self) -> u32 {
        2
    }
    fn backoff(&self) -> u64 {
        0
    }
}

struct Boot;

#[async_trait]
impl ServiceProvider for Boot {
    fn register(&self, app: &Application) -> Result<()> {
        app.container().instance(Arc::new(String::from("injected")));
        Ok(())
    }
    async fn boot(&self, app: &Application) -> Result<()> {
        app.gate().policy(PostPolicy);
        app.queue().register::<CountJob>();
        Ok(())
    }
}

fn base_dir() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let views = dir.path().join("resources/views/errors");
    std::fs::create_dir_all(&views).unwrap();
    std::fs::write(
        dir.path().join("resources/views/flash.html"),
        "<h1>{{ title }}</h1>{% if session('status') %}<p>{{ session('status') }}</p>{% endif %}\
         <form>{{ csrf_field() }}{{ method_field('put') }}<input value=\"{{ old('title') }}\">{{ error('title') }}</form>\
         <a href=\"{{ route('posts.show', post=7) }}\">x</a>",
    )
    .unwrap();
    std::fs::write(views.join("404.html"), "Custom missing page: {{ message }}").unwrap();
    std::fs::create_dir_all(dir.path().join("lang/en")).unwrap();
    std::fs::write(
        dir.path().join("lang/en/validation.toml"),
        "accepted = \"You must accept :attribute.\"\n",
    )
    .unwrap();
    dir
}

fn builder(dir: &tempfile::TempDir) -> AppBuilder {
    Application::builder()
        .base_path(dir.path())
        .without_env()
        .provider(Boot)
        .migration(CreateTables)
        .routes(|r| {
            r.get("/", || async { "home" }).name("home");
            r.view("/flash", "flash").name("flash");
            r.get("/injected", |Inject(s): Inject<String>| async move {
                s.to_string()
            });
            r.post("/register", register);
            r.post("/login", login);
            r.middleware(["auth"]).group(|r| {
                r.get("/dashboard", dashboard).name("dashboard");
                r.resource("posts", Resource::new().store(store).destroy(destroy));
            });
            r.resource("posts", Resource::new().index(index).show(show));
            r.get("/error", || async { Err::<String, _>(Error::msg("boom")) });
            r.get("/limited", || async { "ok" })
                .middleware(["throttle:2,1"]);
            r.get("/unsubscribe/{user}", |Path(u): Path<i64>| async move {
                format!("unsubscribed {u}")
            })
            .name("unsubscribe")
            .middleware(["signed"]);
            r.put("/spoofed", || async { "put via _method" });
        })
        .api_routes(|r| {
            r.get("/me", |auth: Auth| async move {
                Json(json!({ "id": auth.id() }))
            })
            .middleware(["auth"]);
            r.post("/posts", |Valid(p): Valid<StorePost>| async move {
                (StatusCode::CREATED, Json(json!({ "title": p.title })))
            });
        })
}

async fn seeded(t: &TestApp) -> (User, User) {
    let db = t.db();
    let alice = User::factory()
        .state(|u| u.name = "Alice".into())
        .create_one(&db)
        .await
        .unwrap();
    let bob = User::factory()
        .state(|u| u.name = "Bob".into())
        .create_one(&db)
        .await
        .unwrap();
    (alice, bob)
}

// ---------------------------------------------------------------- tests

#[tokio::test]
async fn query_builder_and_orm() {
    let dir = base_dir();
    let t = TestApp::with_database(builder(&dir)).await;
    let db = t.db();
    let (alice, bob) = seeded(&t).await;
    assert_eq!(alice.id, 1);
    assert_eq!(User::query(&db).count().await.unwrap(), 2);
    assert_eq!(User::TABLE, "users");
    assert_eq!(User::EMAIL, "email");

    for (i, published) in [true, false, true].into_iter().enumerate() {
        Post::create(
            &db,
            Post {
                user_id: alice.id,
                title: format!("Post {i}"),
                published,
                ..Default::default()
            },
        )
        .await
        .unwrap();
    }
    Post::create(
        &db,
        Post {
            user_id: bob.id,
            title: "Bob's".into(),
            published: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();

    let mut first = Post::find_or_fail(&db, 1).await.unwrap();
    assert!(first.published && first.created_at.is_some() && first.scratch == 0);
    first.title = "Renamed".into();
    first.save(&db).await.unwrap();
    assert_eq!(Post::find_or_fail(&db, 1).await.unwrap().title, "Renamed");

    check_scopes(&db, &bob).await;
    check_relations(&db, &alice, &first).await;
    check_many_to_many(&db, &first).await;
    check_soft_deletes_and_pagination(&db).await;
    check_raw_builder_and_transactions(&db).await;
}

async fn check_scopes(db: &Db, bob: &User) {
    // scopes, ordering, where groups
    let published = Post::query(db)
        .scope(Post::published)
        .order_by("id", "desc")
        .get()
        .await
        .unwrap();
    assert_eq!(
        published.iter().map(|p| p.id).collect::<Vec<_>>(),
        vec![4, 3, 1]
    );
    let q =
        Post::query(db).where_group(|q| q.where_("user_id", bob.id).or_where("title", "Post 1"));
    assert_eq!(q.count().await.unwrap(), 2);
}

async fn check_relations(db: &Db, alice: &User, first: &Post) {
    // relations + eager loading
    let alices: Vec<Post> = alice.has_many::<Post>(db, "user_id").get().await.unwrap();
    assert_eq!(alices.len(), 3);
    let owner: User = first
        .belongs_to::<User>(db, "user_id")
        .first_or_fail()
        .await
        .unwrap();
    assert_eq!(owner.name, "Alice");
    let with_posts = User::query(db)
        .order_by("id", "asc")
        .get_with_many::<Post>("user_id")
        .await
        .unwrap();
    assert_eq!(
        with_posts.iter().map(|(_, p)| p.len()).collect::<Vec<_>>(),
        vec![3, 1]
    );
    let with_owner = Post::query(db)
        .get_with_one::<User>("user_id")
        .await
        .unwrap();
    assert!(
        with_owner
            .iter()
            .all(|(p, u)| u.as_ref().unwrap().id == p.user_id)
    );
}

async fn check_many_to_many(db: &Db, first: &Post) {
    // many to many
    let rust = Tag::create(
        db,
        Tag {
            id: 0,
            name: "rust".into(),
        },
    )
    .await
    .unwrap();
    let web = Tag::create(
        db,
        Tag {
            id: 0,
            name: "web".into(),
        },
    )
    .await
    .unwrap();
    first
        .attach(db, "post_tag", "post_id", "tag_id", [rust.id, web.id])
        .await
        .unwrap();
    let tags: Vec<Tag> = first
        .belongs_to_many::<Tag>(db, "post_tag", "post_id", "tag_id")
        .get()
        .await
        .unwrap();
    assert_eq!(tags.len(), 2);
    first
        .sync(db, "post_tag", "post_id", "tag_id", [web.id])
        .await
        .unwrap();
    assert_eq!(
        first
            .belongs_to_many::<Tag>(db, "post_tag", "post_id", "tag_id")
            .count()
            .await
            .unwrap(),
        1
    );
}

async fn check_soft_deletes_and_pagination(db: &Db) {
    // soft deletes
    let mut p2 = Post::find_or_fail(db, 2).await.unwrap();
    p2.delete(db).await.unwrap();
    assert!(p2.trashed());
    assert!(Post::find(db, 2).await.unwrap().is_none());
    assert_eq!(Post::query(db).with_trashed().count().await.unwrap(), 4);
    assert_eq!(Post::query(db).only_trashed().count().await.unwrap(), 1);
    p2.restore(db).await.unwrap();
    assert!(Post::find(db, 2).await.unwrap().is_some());

    // pagination
    let page = Post::query(db)
        .order_by("id", "asc")
        .paginate(3, 2)
        .await
        .unwrap();
    assert_eq!(
        (page.total, page.last_page, page.data.len(), page.from),
        (4, 2, 1, Some(4))
    );
    let cursor = Post::query(db).cursor_paginate(3, None).await.unwrap();
    assert_eq!(cursor.next_cursor, Some(3));
}

async fn check_raw_builder_and_transactions(db: &Db) {
    // raw builder, aggregates, transactions
    assert_eq!(
        db.table("posts")
            .where_op("id", ">", 1)
            .count()
            .await
            .unwrap(),
        3
    );
    assert_eq!(db.table("posts").max("id").await.unwrap(), Value::Int(4));
    assert_eq!(db.table("posts").pluck("title").await.unwrap().len(), 4);
    let r: Result<()> = db
        .transaction(|tx| async move {
            tx.table("tags").insert([("name", "rolled-back")]).await?;
            Err(Error::msg("abort"))
        })
        .await;
    assert!(r.is_err());
    assert!(
        !db.table("tags")
            .where_("name", "rolled-back")
            .exists()
            .await
            .unwrap()
    );
    db.transaction(|tx| async move { tx.table("tags").insert([("name", "kept")]).await })
        .await
        .unwrap();
    assert!(
        db.table("tags")
            .where_("name", "kept")
            .exists()
            .await
            .unwrap()
    );

    // mass assignment respects fillable
    let mut u = User::default();
    u.fill(
        json!({"name": "N", "email": "e@x.io", "password": "nope"})
            .as_object()
            .unwrap(),
    )
    .unwrap();
    assert_eq!((u.name.as_str(), u.password.as_str()), ("N", ""));
}

#[tokio::test]
async fn migrator_status_rollback_and_fresh() {
    let dir = base_dir();
    let t = TestApp::new(builder(&dir)).await;
    t.db().schema().drop_all_tables().await.unwrap(); // a real test database may hold tables
    let m = t.app().migrator().unwrap();
    assert_eq!(m.status().await.unwrap()[0].batch, None);
    assert_eq!(m.run().await.unwrap().len(), 1);
    assert!(m.run().await.unwrap().is_empty());
    assert!(
        t.db()
            .schema()
            .has_column("posts", "deleted_at")
            .await
            .unwrap()
    );
    assert_eq!(m.rollback(1).await.unwrap().len(), 1);
    assert!(!t.db().schema().has_table("posts").await.unwrap());
    m.run().await.unwrap();
    assert_eq!(m.fresh().await.unwrap().len(), 1);
    assert_eq!(m.status().await.unwrap()[0].batch, Some(1));
}

#[tokio::test]
async fn routing_extractors_and_errors() {
    let dir = base_dir();
    let t = TestApp::with_database(builder(&dir)).await;
    t.get("/").await.assert_ok().assert_see("home");
    t.get("/injected").await.assert_see("injected");
    assert_eq!(
        t.app()
            .route_url("posts.show", &[("post", "3".into())])
            .unwrap(),
        "/posts/3"
    );

    // 404 rendering: custom view for HTML, JSON for API clients
    t.get("/missing")
        .await
        .assert_not_found()
        .assert_see("Custom missing page");
    t.get_json("/missing")
        .await
        .assert_not_found()
        .assert_json_path("message", json!("Not Found"));
    t.get("/posts/99").await.assert_not_found();

    // 500 shows details in debug mode
    t.get_json("/error")
        .await
        .assert_status(500)
        .assert_json_path("message", json!("Server Error"));

    // route model binding + JSON + pagination
    let (alice, _) = seeded(&t).await;
    let db = t.db();
    Post::create(
        &db,
        Post {
            user_id: alice.id,
            title: "Hello".into(),
            published: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    t.get("/posts/1")
        .await
        .assert_ok()
        .assert_json_path("title", json!("Hello"));
    t.get("/posts?per_page=1")
        .await
        .assert_json_path("total", json!(1))
        .assert_json_path("data.0.id", json!(1));

    // middleware params (throttle) and request id
    t.get("/limited")
        .await
        .assert_ok()
        .assert_header("x-ratelimit-remaining", "1");
    t.get("/limited").await.assert_ok();
    let r = t.get("/limited").await;
    r.assert_status(429);
    assert!(r.header("x-request-id").is_some());

    // method spoofing
    t.post("/spoofed", &[("_method", "PUT")])
        .await
        .assert_ok()
        .assert_see("put via _method");

    // signed URLs
    let url = t
        .app()
        .signed_route("unsubscribe", &[("user", "5".into())], None)
        .unwrap();
    let path = url.trim_start_matches(|c| c != '/');
    t.get(path).await.assert_ok().assert_see("unsubscribed 5");
    t.get(&path.replace("/5?", "/6?")).await.assert_forbidden();

    // route listing
    let names: Vec<_> = t
        .app()
        .routes()
        .unwrap()
        .routes
        .iter()
        .filter_map(|r| r.name.clone())
        .collect();
    assert!(names.contains(&"posts.store".to_string()) && names.contains(&"dashboard".to_string()));
}

#[tokio::test]
async fn auth_sessions_validation_and_policies() {
    let dir = base_dir();
    let t = TestApp::with_database(builder(&dir)).await;
    let (alice, bob) = seeded(&t).await;

    // guests are redirected to /login (web) or get 401 (api)
    t.get("/dashboard").await.assert_redirect(Some("/login"));
    t.get_json("/api/me").await.assert_unauthorized();

    // failed login flashes errors back
    t.post(
        "/login",
        &[("email", alice.email.as_str()), ("password", "wrong")],
    )
    .await
    .assert_redirect(Some("/previous"));
    t.assert_session_has_errors(&["email"]).await;

    // successful login
    t.post(
        "/login",
        &[("email", alice.email.as_str()), ("password", "secret")],
    )
    .await
    .assert_redirect(Some("/dashboard"));
    t.get("/dashboard")
        .await
        .assert_ok()
        .assert_see("Hello Alice");
    t.get_json("/api/me")
        .await
        .assert_json_path("id", json!(alice.id));

    // validation failure on a web form: redirect back with errors + old input
    t.post("/posts", &[("title", "ab"), ("published", "maybe")])
        .await
        .assert_redirect(Some("/previous"));
    t.assert_session_has_errors(&["title", "published"]).await;
    let page = t.get("/flash").await;
    page.assert_see("value=\"ab\"")
        .assert_see("The title field must be at least 3 characters.");

    // success: redirect to named route with flash
    t.post("/posts", &[("title", "A real post"), ("published", "yes")])
        .await
        .assert_redirect(Some("/posts/1"));
    t.assert_session_has("status").await;
    t.get("/flash")
        .await
        .assert_see("Post created!")
        .assert_see("name=\"_method\" value=\"PUT\"")
        .assert_see("/posts/7");
    t.get("/flash").await.assert_dont_see("Post created!");
    t.assert_database_has(
        "posts",
        &[("title", "A real post".into()), ("published", true.into())],
    )
    .await;

    // policies: bob may not delete alice's post
    t.acting_as(bob.id).await;
    t.delete_json("/posts/1").await.assert_forbidden();
    t.acting_as(alice.id).await;
    t.delete_json("/posts/1").await.assert_no_content();
    t.assert_database_has("posts", &[("id", 1.into())]).await; // soft-deleted
    assert!(Post::find(&t.db(), 1).await.unwrap().is_none());

    // API validation returns 422 JSON
    t.post_json("/api/posts", json!({ "title": "x" }))
        .await
        .assert_json_validation_errors(&["title"]);
    t.post_json("/api/posts", json!({}))
        .await
        .assert_json_validation_errors(&["title"]);
    t.post_json("/api/posts", json!({ "title": "Good title" }))
        .await
        .assert_created();

    // register: unique + confirmed rules, login after
    let t2 = TestApp::with_database(builder(&dir)).await;
    seeded(&t2).await;
    let taken = User::find_or_fail(&t2.db(), 1).await.unwrap().email;
    t2.post(
        "/register",
        &[
            ("email", taken.as_str()),
            ("password", "secret1"),
            ("password_confirmation", "nope"),
        ],
    )
    .await
    .assert_redirect(None);
    let s = t2.session().await;
    assert_eq!(s["errors"]["email"][0], "The email has already been taken.");
    assert_eq!(
        s["errors"]["password"][0],
        "The password field confirmation does not match."
    );
    assert!(
        s["_old_input"].get("password").is_none(),
        "passwords must not be flashed"
    );
    t2.post(
        "/register",
        &[
            ("email", "new@example.com"),
            ("password", "secret1"),
            ("password_confirmation", "secret1"),
        ],
    )
    .await
    .assert_redirect(Some("/dashboard"));
    t2.get("/dashboard").await.assert_see("Hello New");
}

#[tokio::test]
async fn csrf_is_enforced_outside_tests() {
    let dir = base_dir();
    let t = TestApp::with_database(builder(&dir).set("session.csrf_in_tests", true)).await;
    t.post("/login", &[("email", "a"), ("password", "b")])
        .await
        .assert_status(419);
    let html = t.get("/flash").await.text();
    let token = html
        .split("name=\"_token\" value=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap()
        .to_string();
    t.post(
        "/login",
        &[
            ("_token", token.as_str()),
            ("email", "a"),
            ("password", "b"),
        ],
    )
    .await
    .assert_redirect(None);
}

#[tokio::test]
async fn services_cache_events_queue_mail_storage_schedule() {
    let dir = base_dir();
    let t = TestApp::with_database(builder(&dir).set("queue.default", "database")).await;
    let app = t.app().clone();

    // container
    assert_eq!(*app.make::<String>().unwrap(), "injected");

    // cache
    let hits = AtomicUsize::new(0);
    for _ in 0..2 {
        let v: i64 = app
            .cache()
            .remember("answer", std::time::Duration::from_secs(60), || async {
                hits.fetch_add(1, Ordering::SeqCst);
                Ok(42)
            })
            .await
            .unwrap();
        assert_eq!(v, 42);
    }
    assert_eq!(hits.load(Ordering::SeqCst), 1);

    // events
    let seen = Arc::new(AtomicUsize::new(0));
    let s2 = seen.clone();
    app.events().listen_fn(move |e: PostCreated, _app| {
        let s2 = s2.clone();
        async move {
            s2.fetch_add(e.0 as usize, Ordering::SeqCst);
            Ok(())
        }
    });
    app.dispatch(PostCreated(5)).await.unwrap();
    assert_eq!(seen.load(Ordering::SeqCst), 5);

    // database queue: retries then failed_jobs
    app.migrator().unwrap();
    let schema = app.db().unwrap().schema();
    use laxus::db::Migration as _;
    laxus::queue::CreateJobsTables.up(&schema).await.unwrap();
    let q = app.queue();
    q.dispatch(&app, CountJob { n: 3 }).await.unwrap();
    q.dispatch(&app, CountJob { n: -1 }).await.unwrap();
    assert_eq!(q.driver().size("default").await.unwrap(), 2);
    let processed = q
        .work(&app, "default", true, std::time::Duration::ZERO)
        .await
        .unwrap();
    assert_eq!(processed, 3); // ok job + failing job twice
    assert!(JOB_RUNS.load(Ordering::SeqCst) >= 3);
    t.assert_database_count("jobs", 0).await;
    t.assert_database_count("failed_jobs", 1).await;

    // mail fake
    struct Welcome;
    impl Mailable for Welcome {
        fn subject(&self) -> String {
            "Welcome!".into()
        }
        fn view(&self) -> Option<(&str, minijinja::Value)> {
            Some(("flash", context! { title => "Mail body" }))
        }
    }
    let outbox = app.mail().fake();
    app.mail()
        .send(&app, &["a@example.com"], &Welcome)
        .await
        .unwrap();
    let sent = outbox.sent();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].html.as_ref().unwrap().contains("Mail body"));

    // storage
    let disk = app.storage().disk("public").unwrap();
    disk.put("avatars/1.txt", b"hello").await.unwrap();
    assert_eq!(disk.get_string("avatars/1.txt").await.unwrap(), "hello");

    // schedule + console
    let now = chrono::NaiveDateTime::parse_from_str("2026-11-27 08:00", "%Y-%m-%d %H:%M").unwrap();
    let mut s = Schedule::default();
    s.command("cache:clear").daily_at("08:00");
    s.call("noop", |_app| async { Ok(()) }).hourly();
    assert_eq!(s.due(now).len(), 2);
    laxus::console::call(&app, "cache:clear").await.unwrap();
    assert!(!app.cache().has("answer").await.unwrap());
    assert!(laxus::console::call(&app, "nope").await.is_err());

    // translations
    let input = json!({});
    let ctx = laxus::validation::Context::new(Some(&app), &input);
    assert_eq!(
        ctx.message(&laxus::validation::Failure::new("accepted"), "terms"),
        "You must accept terms."
    );
}

#[tokio::test]
async fn maintenance_mode() {
    let dir = base_dir();
    let t = TestApp::new(builder(&dir)).await;
    laxus::console::call(t.app(), "down --secret letmein")
        .await
        .unwrap();
    t.get("/").await.assert_status(503);
    t.get("/?secret=letmein").await.assert_ok();
    laxus::console::call(t.app(), "up").await.unwrap();
    t.get("/").await.assert_ok();
}
