//! Regression tests for bug classes from Gungnir's post-mortem
//! (docs/LESSONS_FROM_GUNGNIR.md, section 4). Run on every database.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use laxus::prelude::*;
use laxus::testing::TestApp;

#[derive(Debug, Clone, Default, Serialize, Deserialize, Model)]
#[model(table = "notes", soft_deletes, fillable(title, rank))]
struct Note {
    id: i64,
    user_id: i64,
    title: String,
    rank: i64,
    deleted_at: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, Model)]
#[model(table = "people")]
struct Person {
    id: i64,
    name: String,
}

struct Tables;

#[async_trait]
impl Migration for Tables {
    fn name(&self) -> &str {
        "0001_regression_tables"
    }
    async fn up(&self, s: &Schema) -> Result<()> {
        s.create("people", |t| {
            t.id();
            t.string("name");
        })
        .await?;
        s.create("notes", |t| {
            t.id();
            t.big_integer("user_id");
            t.string("title");
            t.big_integer("rank").default(0);
            t.soft_deletes();
        })
        .await
    }
    async fn down(&self, s: &Schema) -> Result<()> {
        s.drop_if_exists("notes").await?;
        s.drop_if_exists("people").await
    }
}

async fn app() -> TestApp {
    TestApp::with_database(Application::builder().without_env().migration(Tables)).await
}

async fn note(db: &Db, user_id: i64, title: &str) -> Note {
    Note::create(
        db,
        Note {
            user_id,
            title: title.into(),
            ..Default::default()
        },
    )
    .await
    .unwrap()
}

fn titles(notes: &[Note]) -> Vec<String> {
    let mut v: Vec<String> = notes.iter().map(|n| n.title.clone()).collect();
    v.sort();
    v
}

/// Lesson 8: a user's `OR` must not bypass the soft-delete scope.
#[tokio::test]
async fn soft_delete_scope_survives_or_where() {
    let t = app().await;
    let db = t.db();
    note(&db, 1, "a").await;
    let mut gone = note(&db, 1, "b").await;
    gone.delete(&db).await.unwrap();

    let found = Note::query(&db)
        .where_("title", "a")
        .or_where("title", "b")
        .get()
        .await
        .unwrap();
    assert_eq!(
        titles(&found),
        vec!["a"],
        "soft-deleted row leaked through OR"
    );
    assert_eq!(
        Note::query(&db)
            .where_("title", "a")
            .or_where("title", "b")
            .count()
            .await
            .unwrap(),
        1
    );
    assert_eq!(
        Note::query(&db)
            .with_trashed()
            .where_("title", "a")
            .or_where("title", "b")
            .count()
            .await
            .unwrap(),
        2
    );
    assert_eq!(
        Note::query(&db)
            .only_trashed()
            .where_("title", "a")
            .or_where("title", "b")
            .count()
            .await
            .unwrap(),
        1
    );

    // mass update/delete through the scope must not touch the trashed row either
    Note::query(&db)
        .where_("title", "a")
        .or_where("title", "b")
        .update([("rank", 7)])
        .await
        .unwrap();
    let trashed = Note::query(&db)
        .only_trashed()
        .first_or_fail()
        .await
        .unwrap();
    assert_eq!(trashed.rank, 0, "mass update reached a soft-deleted row");
}

/// Same class: `or_where` on a relationship must stay inside the relationship.
#[tokio::test]
async fn relationship_constraint_survives_or_where() {
    let t = app().await;
    let db = t.db();
    let ada = Person::create(
        &db,
        Person {
            id: 0,
            name: "Ada".into(),
        },
    )
    .await
    .unwrap();
    let bo = Person::create(
        &db,
        Person {
            id: 0,
            name: "Bo".into(),
        },
    )
    .await
    .unwrap();
    note(&db, ada.id, "ada-1").await;
    note(&db, ada.id, "ada-2").await;
    note(&db, bo.id, "bo-1").await;

    let mine = ada
        .has_many::<Note>(&db, "user_id")
        .where_("title", "ada-1")
        .or_where("title", "bo-1")
        .get()
        .await
        .unwrap();
    assert_eq!(
        titles(&mine),
        vec!["ada-1"],
        "another user's row leaked through OR"
    );

    let first = Note::query(&db)
        .where_("title", "bo-1")
        .first_or_fail()
        .await
        .unwrap();
    let owner = first
        .belongs_to::<Person>(&db, "user_id")
        .or_where("name", "Ada")
        .get()
        .await
        .unwrap();
    // `id = bo AND (name = 'Ada')`: the OR can't reach outside the relationship
    assert!(owner.is_empty(), "belongs_to leaked {owner:?}");
    let owner = first
        .belongs_to::<Person>(&db, "user_id")
        .first_or_fail()
        .await
        .unwrap();
    assert_eq!(owner.name, "Bo");
}

/// Lesson 3: mass assignment is all-or-nothing.
#[tokio::test]
async fn fill_is_all_or_nothing() {
    let mut n = Note {
        title: "orig".into(),
        rank: 1,
        ..Default::default()
    };
    let bad = serde_json::json!({ "title": "changed", "rank": "not-a-number" });
    assert!(n.fill(bad.as_object().unwrap()).is_err());
    assert_eq!(
        (n.title.as_str(), n.rank),
        ("orig", 1),
        "a failed fill changed the model"
    );

    // non-fillable keys are ignored, fillable ones applied together
    let good = serde_json::json!({ "title": "new", "rank": 5, "user_id": 99, "id": 7 });
    n.fill(good.as_object().unwrap()).unwrap();
    assert_eq!(
        (n.title.as_str(), n.rank, n.user_id, n.id),
        ("new", 5, 0, 0)
    );
}

/// Lesson 5: default table names come from one function (laxus-naming).
#[test]
fn default_table_names() {
    #[derive(Debug, Clone, Default, Model)]
    struct HTTPClient {
        id: i64,
    }
    #[derive(Debug, Clone, Default, Model)]
    struct Quiz {
        id: i64,
    }
    #[derive(Debug, Clone, Default, Model)]
    struct SalesPerson {
        id: i64,
    }
    assert_eq!(
        (HTTPClient::TABLE, HTTPClient::ROUTE_PARAM),
        ("http_clients", "http_client")
    );
    assert_eq!(Quiz::TABLE, "quizzes");
    assert_eq!(SalesPerson::TABLE, "sales_people");
    assert_eq!(Note::TABLE, "notes"); // explicit `table = "..."` wins
}

/// Lesson 7: migration defaults and identifiers.
#[tokio::test]
async fn migration_defaults_round_trip_and_bad_values_are_rejected() {
    let t = app().await;
    let db = t.db();
    let schema = db.schema();
    let tricky = r"C:\path\to 'quoted' \n value";
    schema.drop_if_exists("defaults_probe").await.unwrap();
    schema
        .create("defaults_probe", |t| {
            t.id();
            t.string("label");
            t.string("note").default(tricky);
            t.double("ratio").default(0.1);
            t.double("tiny").default(1e-7);
        })
        .await
        .unwrap();
    db.table("defaults_probe")
        .insert([("label", "x")])
        .await
        .unwrap();
    let row = db.table("defaults_probe").first().await.unwrap().unwrap();
    assert_eq!(
        row.get::<String>("note").unwrap(),
        tricky,
        "string default changed on the way through the database"
    );
    assert_eq!(row.get::<f64>("ratio").unwrap(), 0.1);
    assert_eq!(row.get::<f64>("tiny").unwrap(), 1e-7);

    for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        let err = schema
            .create("nan_probe", |t| {
                t.double("x").default(bad);
            })
            .await
            .unwrap_err();
        assert!(err.to_string().contains("not a finite number"), "{err}");
    }
    assert!(
        !schema.has_table("nan_probe").await.unwrap(),
        "a rejected migration must not create the table"
    );

    for (kind, result) in [
        (
            "column",
            schema
                .create("ok_table", |t| {
                    t.string("bad name");
                })
                .await,
        ),
        (
            "table",
            schema
                .create("bad;table", |t| {
                    t.id();
                })
                .await,
        ),
        (
            "column",
            schema
                .create("ok_table", |t| {
                    t.string("2fast");
                })
                .await,
        ),
        (
            "column",
            schema.table("notes", |t| t.drop_column("x\"y")).await,
        ),
    ] {
        let err = result.unwrap_err().to_string();
        assert!(err.contains(&format!("invalid {kind} name")), "{err}");
    }
    schema.drop("defaults_probe").await.unwrap();
}

/// Stable error codes appear in JSON error responses.
#[tokio::test]
async fn json_errors_carry_stable_codes() {
    let t = TestApp::new(Application::builder().without_env().api_routes(|r| {
        r.get("/forbidden", || async {
            Err::<String, _>(Error::Forbidden)
        });
    }))
    .await;
    t.get_json("/api/missing")
        .await
        .assert_not_found()
        .assert_json_path("code", serde_json::json!("LAX4004"));
    t.get_json("/api/forbidden")
        .await
        .assert_forbidden()
        .assert_json_path("code", serde_json::json!("LAX4003"));
}
