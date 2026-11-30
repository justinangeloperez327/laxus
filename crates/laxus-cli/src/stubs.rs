//! Generator stubs. Publish them with `laxus stub:publish` and edit `stubs/<name>.stub`
//! to customise what the generators write.

pub const STUBS: &[(&str, &str)] = &[
    ("controller", CONTROLLER),
    ("controller.resource", CONTROLLER_RESOURCE),
    ("controller.api", CONTROLLER_API),
    ("model", MODEL),
    ("migration.create", MIGRATION_CREATE),
    ("migration.update", MIGRATION_UPDATE),
    ("migration.blank", MIGRATION_BLANK),
    ("migration.framework", MIGRATION_FRAMEWORK),
    ("seeder", SEEDER),
    ("factory", FACTORY),
    ("middleware", MIDDLEWARE),
    ("request", REQUEST),
    ("event", EVENT),
    ("listener", LISTENER),
    ("job", JOB),
    ("mail", MAIL),
    ("mail.view", MAIL_VIEW),
    ("policy", POLICY),
    ("provider", PROVIDER),
    ("command", COMMAND),
    ("test", TEST),
    ("notification", NOTIFICATION),
    ("resource", RESOURCE),
];

pub const RESOURCE: &str = r#"use laxus::http::api_resource::{ApiResource, Fields};

use crate::models::{{model}};

/// `{{class}}::make(&model)`, `::collection(&models)`, `::paginate(&page, "/api/...")`.
pub struct {{class}};

impl ApiResource for {{class}} {
    type Model = {{model}};

    fn transform(model: &{{model}}) -> laxus::serde_json::Value {
        Fields::new()
            .field("id", model.id)
            .finish()
    }
}
"#;

pub const NOTIFICATION: &str = r#"use laxus::notification::{Channel, Notification, NotificationMail};

/// Send with `app.notify(&user, &{{class}} { .. }).await?` (the user model must
/// implement `laxus::notification::Notifiable`).
pub struct {{class}} {
    pub message: String,
}

impl Notification for {{class}} {
    fn via(&self) -> Vec<Channel> {
        vec![Channel::Mail, Channel::Database]
    }

    fn to_mail(&self) -> Option<NotificationMail> {
        Some(NotificationMail::text("{{title}}", self.message.clone()))
    }

    fn to_database(&self) -> laxus::serde_json::Value {
        laxus::serde_json::json!({ "message": self.message })
    }
}
"#;

pub fn builtin(name: &str) -> &'static str {
    STUBS
        .iter()
        .find(|(n, _)| *n == name)
        .map(|(_, s)| *s)
        .unwrap_or_else(|| panic!("unknown stub {name}"))
}

pub const CONTROLLER: &str = r#"use laxus::prelude::*;

pub async fn index(views: Views) -> Result<Html<String>> {
    views.render("{{view}}", context! {})
}
"#;

pub const CONTROLLER_RESOURCE: &str = r#"use laxus::prelude::*;

// Register with:
// r.resource("{{route}}", Resource::new()
//     .index({{module}}::index).create({{module}}::create).store({{module}}::store)
//     .show({{module}}::show).edit({{module}}::edit).update({{module}}::update).destroy({{module}}::destroy));

pub async fn index() -> Result<Html<String>> {
    Ok(Html("{{route}}.index".into()))
}

pub async fn create() -> Result<Html<String>> {
    Ok(Html("{{route}}.create".into()))
}

pub async fn store() -> Result<Redirect> {
    Ok(Redirect::to_route("{{route}}.index"))
}

pub async fn show(Path(id): Path<i64>) -> Result<Html<String>> {
    Ok(Html(format!("{{route}}.show {id}")))
}

pub async fn edit(Path(id): Path<i64>) -> Result<Html<String>> {
    Ok(Html(format!("{{route}}.edit {id}")))
}

pub async fn update(Path(id): Path<i64>) -> Result<Redirect> {
    Ok(Redirect::route("{{route}}.show", [("{{param}}", id)]))
}

pub async fn destroy(Path(_id): Path<i64>) -> Result<Redirect> {
    Ok(Redirect::to_route("{{route}}.index"))
}
"#;

pub const CONTROLLER_API: &str = r#"use laxus::prelude::*;
use laxus::db::Paginator;
use laxus::serde_json::{Map, Value as JsonValue};

use crate::models::{{model}};

// Register with (in routes/api.rs):
// r.resource("{{route}}", Resource::new()
//     .index({{module}}::index).store({{module}}::store).show({{module}}::show)
//     .update({{module}}::update).destroy({{module}}::destroy));

pub async fn index(db: Db, page: Pagination) -> Result<Json<Paginator<{{model}}>>> {
    Ok(Json({{model}}::query(&db).paginate(page.per_page, page.page).await?))
}

pub async fn store(db: Db, Json(input): Json<Map<String, JsonValue>>) -> Result<(StatusCode, Json<{{model}}>)> {
    let mut model = {{model}}::default();
    model.fill(&input)?;
    model.save(&db).await?;
    Ok((StatusCode::CREATED, Json(model)))
}

pub async fn show(Bound(model): Bound<{{model}}>) -> Json<{{model}}> {
    Json(model)
}

pub async fn update(db: Db, Bound(mut model): Bound<{{model}}>, Json(input): Json<Map<String, JsonValue>>) -> Result<Json<{{model}}>> {
    model.fill(&input)?;
    model.save(&db).await?;
    Ok(Json(model))
}

pub async fn destroy(db: Db, Bound(mut model): Bound<{{model}}>) -> Result<StatusCode> {
    model.delete(&db).await?;
    Ok(StatusCode::NO_CONTENT)
}
"#;

pub const MODEL: &str = r#"use laxus::prelude::*;

#[derive(Debug, Clone, Default, Serialize, Deserialize, Model)]
#[model(table = "{{table}}", timestamps)]
pub struct {{model}} {
    pub id: i64,
    pub created_at: Option<String>,
    pub updated_at: Option<String>,
}
"#;

pub const MIGRATION_CREATE: &str = r#"use laxus::prelude::*;

pub struct {{class}};

#[async_trait]
impl Migration for {{class}} {
    fn name(&self) -> &str {
        "{{name}}"
    }

    async fn up(&self, schema: &Schema) -> Result<()> {
        schema
            .create("{{table}}", |t| {
                t.id();
                t.timestamps();
            })
            .await
    }

    async fn down(&self, schema: &Schema) -> Result<()> {
        schema.drop_if_exists("{{table}}").await
    }
}
"#;

pub const MIGRATION_UPDATE: &str = r#"use laxus::prelude::*;

pub struct {{class}};

#[async_trait]
impl Migration for {{class}} {
    fn name(&self) -> &str {
        "{{name}}"
    }

    async fn up(&self, schema: &Schema) -> Result<()> {
        schema
            .table("{{table}}", |t| {
                // t.string("column").nullable();
                let _ = t;
            })
            .await
    }

    async fn down(&self, schema: &Schema) -> Result<()> {
        schema
            .table("{{table}}", |t| {
                // t.drop_column("column");
                let _ = t;
            })
            .await
    }
}
"#;

pub const MIGRATION_BLANK: &str = r#"use laxus::prelude::*;

pub struct {{class}};

#[async_trait]
impl Migration for {{class}} {
    fn name(&self) -> &str {
        "{{name}}"
    }

    async fn up(&self, _schema: &Schema) -> Result<()> {
        Ok(())
    }

    async fn down(&self, _schema: &Schema) -> Result<()> {
        Ok(())
    }
}
"#;

pub const MIGRATION_FRAMEWORK: &str = r#"use laxus::prelude::*;

/// Tables used by the framework's database drivers.
pub struct {{class}};

#[async_trait]
impl Migration for {{class}} {
    fn name(&self) -> &str {
        "{{name}}"
    }

    async fn up(&self, schema: &Schema) -> Result<()> {
        {{framework}}.up(schema).await
    }

    async fn down(&self, schema: &Schema) -> Result<()> {
        {{framework}}.down(schema).await
    }
}
"#;

pub const SEEDER: &str = r#"use laxus::prelude::*;

pub struct {{class}};

#[async_trait]
impl Seeder for {{class}} {
    async fn run(&self, app: &Application) -> Result<()> {
        let _db = app.db()?;
        Ok(())
    }
}
"#;

pub const FACTORY: &str = r#"use laxus::prelude::*;

use crate::models::{{model}};

impl Factory for {{model}} {
    fn definition(_f: &mut Faker) -> Self {
        {{model}} {
            ..Default::default()
        }
    }
}
"#;

pub const MIDDLEWARE: &str = r#"use laxus::prelude::*;

/// Register in `src/lib.rs`: `.middleware("{{alias}}", {{module}}::{{class}})`
/// then use it on routes: `r.get("/", h).middleware(["{{alias}}"])`.
pub struct {{class}};

#[async_trait]
impl Middleware for {{class}} {
    async fn handle(&self, req: Request, next: Next) -> Response {
        // Before the request...
        let response = next.run(req).await;
        // ...after the response.
        response
    }
}
"#;

pub const REQUEST: &str = r#"use laxus::prelude::*;

/// Use as `Valid(input): Valid<{{class}}>` in a handler.
#[derive(Debug, Deserialize, Validate)]
pub struct {{class}} {
    #[validate(required, max = 255)]
    pub name: String,
}
"#;

pub const EVENT: &str = r#"/// Dispatch with `app.dispatch({{class}} { .. }).await?`.
#[derive(Debug, Clone)]
pub struct {{class}} {
    pub id: i64,
}
"#;

pub const LISTENER: &str = r#"use laxus::prelude::*;

use crate::events::{{event_module}}::{{event}};

/// Register in a provider's `boot`: `app.events().listen::<{{event}}, _>({{class}});`
pub struct {{class}};

#[async_trait]
impl Listener<{{event}}> for {{class}} {
    async fn handle(&self, event: &{{event}}, _app: &Application) -> Result<()> {
        laxus::tracing::info!("handling {:?}", event);
        Ok(())
    }
}
"#;

pub const JOB: &str = r#"use laxus::prelude::*;

/// Dispatch with `app.queue().dispatch(&app, {{class}} { .. }).await?`.
/// Register in a provider's `boot`: `app.queue().register::<{{class}}>();`
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct {{class}} {
    pub id: i64,
}

#[async_trait]
impl Job for {{class}} {
    const NAME: &'static str = "{{snake}}";

    async fn handle(&self, _app: &Application) -> Result<()> {
        Ok(())
    }
}
"#;

pub const MAIL: &str = r#"use laxus::prelude::*;

/// Send with `app.mail().send(&app, &["to@example.com"], &{{class}} { .. }).await?`.
pub struct {{class}} {
    pub name: String,
}

impl Mailable for {{class}} {
    fn subject(&self) -> String {
        "{{title}}".into()
    }

    fn view(&self) -> Option<(&str, laxus::minijinja::Value)> {
        Some(("mail.{{snake}}", context! { name => self.name.clone() }))
    }
}
"#;

pub const MAIL_VIEW: &str = r#"<p>Hello {{ name }},</p>
<p>This is the {{title}} email.</p>
"#;

pub const POLICY: &str = r#"use laxus::prelude::*;

use crate::models::{User, {{model}}};

/// Register in a provider's `boot`: `app.gate().policy({{class}});`
/// Check with `gate.authorize("update", &user, &{{model_var}})?`.
pub struct {{class}};

impl Policy<User, {{model}}> for {{class}} {
    fn view(&self, _user: &User, _{{model_var}}: &{{model}}) -> bool {
        true
    }

    fn update(&self, _user: &User, _{{model_var}}: &{{model}}) -> bool {
        false
    }

    fn delete(&self, _user: &User, _{{model_var}}: &{{model}}) -> bool {
        false
    }
}
"#;

pub const PROVIDER: &str = r#"use laxus::prelude::*;

/// Register in `src/lib.rs`: `.provider(providers::{{class}})`
pub struct {{class}};

#[async_trait]
impl ServiceProvider for {{class}} {
    fn register(&self, _app: &Application) -> Result<()> {
        Ok(())
    }

    async fn boot(&self, _app: &Application) -> Result<()> {
        Ok(())
    }
}
"#;

pub const COMMAND: &str = r#"use laxus::clap::{Arg, ArgMatches};
use laxus::prelude::*;

pub struct {{class}};

#[async_trait]
impl Command for {{class}} {
    fn name(&self) -> &str {
        "{{signature}}"
    }

    fn description(&self) -> &str {
        "Command description"
    }

    fn configure(&self, cmd: laxus::clap::Command) -> laxus::clap::Command {
        cmd.arg(Arg::new("name").long("name").help("An example option"))
    }

    async fn handle(&self, _app: &Application, args: &ArgMatches) -> Result<()> {
        let name = args.get_one::<String>("name").map(String::as_str).unwrap_or("world");
        println!("Hello, {name}!");
        Ok(())
    }
}
"#;

pub const TEST: &str = r#"use laxus::testing::TestApp;

#[tokio::test]
async fn {{snake}}() {
    let t = TestApp::with_database({{app_crate}}::app()).await;
    t.get("/").await.assert_ok();
}
"#;
