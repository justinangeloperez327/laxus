//! Security regressions: each test failed before its fix.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::{Duration, Instant};

use laxus::prelude::*;
use laxus::testing::TestApp;

fn request(
    method: &str,
    uri: &str,
    headers: &[(&str, &str)],
) -> laxus::axum::http::Request<laxus::axum::body::Body> {
    let mut b = laxus::axum::http::Request::builder()
        .method(method)
        .uri(uri);
    for (k, v) in headers {
        b = b.header(*k, *v);
    }
    b.body(laxus::axum::body::Body::empty()).unwrap()
}

async fn people(t: &TestApp) -> Db {
    let db = t.db();
    let schema = db.schema();
    schema.drop_if_exists("people").await.unwrap();
    schema
        .create("people", |t| {
            t.id();
            t.string("name");
            t.string("secret");
        })
        .await
        .unwrap();
    db.table("people")
        .insert([("name", "a"), ("secret", "s1")])
        .await
        .unwrap();
    db.table("people")
        .insert([("name", "b"), ("secret", "s2")])
        .await
        .unwrap();
    db
}

/// Column names are always identifiers, never SQL (e.g. a user-controlled sort column).
#[tokio::test]
async fn column_names_cannot_inject_sql() {
    let t = TestApp::new(Application::builder().without_env()).await;
    let db = people(&t).await;

    let attacks = [
        "name = 'zzz' OR 1",
        "(CASE WHEN (SELECT secret FROM people WHERE id=1) = 's1' THEN id END)",
        "id; DROP TABLE people; --",
        "name\" OR \"1\"=\"1",
        "name` OR `1`=`1",
    ];
    for attack in attacks {
        // filtering on it: either an unknown-column error or no rows, never all rows
        let r = db.table("people").where_(attack, 1).get().await;
        assert!(
            r.as_ref().map(|rows| rows.is_empty()).unwrap_or(true),
            "where_ injected with {attack:?}: {r:?}"
        );
        // sorting/selecting by it: the input stays one quoted identifier. Postgres
        // and MySQL reject the unknown column; SQLite treats an unknown quoted
        // name as a string literal, which is inert.
        let (sql, _) = db.table("people").order_by(attack, "asc").to_sql();
        let q = if db.driver() == laxus::db::Driver::MySql {
            '`'
        } else {
            '"'
        };
        let quoted = format!("{q}{}{q}", attack.replace(q, &format!("{q}{q}")));
        assert!(sql.ends_with(&format!("ORDER BY {quoted} ASC")), "{sql}");
        if let Ok(rows) = db.table("people").select(&[attack]).get().await {
            // SQLite: each row just echoes the literal text back
            for r in &rows {
                let values: Vec<_> = r.clone().into_inner().into_iter().map(|(_, v)| v).collect();
                assert_eq!(
                    values,
                    vec![laxus::db::Value::Text(attack.to_string())],
                    "select evaluated {attack:?}"
                );
            }
        }
        let _ = db.table("people").order_by(attack, "asc").get().await;
    }
    assert_eq!(
        db.table("people").count().await.unwrap(),
        2,
        "table was modified"
    );

    // explicit raw methods still work for developer-written SQL
    let rows = db
        .table("people")
        .select_raw("COUNT(*) AS total")
        .get()
        .await
        .unwrap();
    assert_eq!(rows[0].get::<i64>("total").unwrap(), 2);
    let rows = db
        .table("people")
        .order_by_raw("name DESC")
        .get()
        .await
        .unwrap();
    assert_eq!(rows[0].get::<String>("name").unwrap(), "b");
    let rows = db
        .table("people")
        .select(&["name as n"])
        .get()
        .await
        .unwrap();
    assert!(rows[0].value("n").is_some());
}

/// `Redirect::back()` and validation redirects only follow same-site referers.
#[tokio::test]
async fn back_redirects_are_not_open_redirects() {
    let t = TestApp::new(Application::builder().without_env().routes(|r| {
        r.post("/back", || async { Redirect::back() });
    }))
    .await;
    let cases = [
        ("https://evil.example/phish", None, "/"),
        ("//evil.example/x", None, "/"),
        ("https://app.test.evil.example/", Some("app.test"), "/"),
        (
            "https://app.test/form?x=1",
            Some("app.test"),
            "https://app.test/form?x=1",
        ),
        ("/form", None, "/form"),
    ];
    for (referer, host, expected) in cases {
        let mut headers = vec![("referer", referer)];
        if let Some(h) = host {
            headers.push(("host", h));
        }
        let res = t.send(request("POST", "/back", &headers)).await;
        assert_eq!(
            res.header("location").as_deref(),
            Some(expected),
            "referer {referer}"
        );
    }
}

/// Uploaded files can't run script in the app's origin.
#[tokio::test]
async fn uploads_are_sandboxed_and_responses_have_security_headers() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("storage/app/public")).unwrap();
    std::fs::write(
        dir.path().join("storage/app/public/evil.html"),
        "<script>alert(1)</script>",
    )
    .unwrap();
    let builder = || {
        Application::builder()
            .base_path(dir.path())
            .without_env()
            .routes(|r| {
                r.get("/", || async { "home" });
            })
    };
    let t = TestApp::new(builder()).await;
    let r = t.get("/storage/evil.html").await;
    r.assert_ok();
    let csp = r.header("content-security-policy").unwrap_or_default();
    assert!(
        csp.contains("sandbox") && csp.contains("default-src 'none'"),
        "{csp}"
    );
    r.assert_header("x-content-type-options", "nosniff");

    let r = t.get("/").await;
    r.assert_header("x-content-type-options", "nosniff")
        .assert_header("x-frame-options", "SAMEORIGIN");
    r.assert_header("referrer-policy", "strict-origin-when-cross-origin");

    let t = TestApp::new(builder().set("app.security_headers", false)).await;
    assert!(t.get("/").await.header("x-frame-options").is_none());
}

/// Session cookies are `Secure` by default when the app URL is HTTPS.
#[tokio::test]
async fn session_cookie_is_secure_over_https() {
    let routes = |r: &mut Router| {
        r.get("/", |s: Session| async move {
            s.put("visited", true);
            "ok"
        });
    };
    let t = TestApp::new(
        Application::builder()
            .without_env()
            .set("app.url", "https://app.test")
            .routes(routes),
    )
    .await;
    assert!(
        t.get("/")
            .await
            .header("set-cookie")
            .unwrap()
            .contains("; Secure")
    );
    let t = TestApp::new(
        Application::builder()
            .without_env()
            .set("app.url", "http://localhost")
            .routes(routes),
    )
    .await;
    assert!(
        !t.get("/")
            .await
            .header("set-cookie")
            .unwrap()
            .contains("; Secure")
    );
}

/// The maintenance bypass needs the exact `secret` parameter.
#[tokio::test]
async fn maintenance_secret_must_match_exactly() {
    let dir = tempfile::tempdir().unwrap();
    let t = TestApp::new(
        Application::builder()
            .base_path(dir.path())
            .without_env()
            .routes(|r| {
                r.get("/", || async { "ok" });
            }),
    )
    .await;
    laxus::console::call(t.app(), "down --secret letmein")
        .await
        .unwrap();
    t.get("/?notsecret=letmein").await.assert_status(503);
    t.get("/?secret=letmein-not").await.assert_status(503);
    t.get("/?secret=letmein").await.assert_ok();
}

/// Signed URLs: the signature must be its own, final query parameter.
#[test]
fn signed_urls_are_parsed_strictly() {
    use laxus::crypt::{Encrypter, sign_url, verify_signed_url};
    let enc = Encrypter::random();
    let url = sign_url(&enc, "/download?file=1", None);
    assert!(verify_signed_url(&enc, &url));
    assert!(!verify_signed_url(&enc, &format!("{url}&extra=1")));
    assert!(!verify_signed_url(
        &enc,
        &url.replace("&signature=", "&xsignature=")
    ));
    assert!(!verify_signed_url(&enc, "/download?file=1&signature="));
}

/// Unknown accounts take as long to reject as wrong passwords.
#[tokio::test]
async fn login_timing_does_not_reveal_accounts() {
    #[derive(Debug, Clone, Default, Model)]
    #[model(table = "people")]
    struct Person {
        id: i64,
        name: String,
        secret: String,
    }
    impl laxus::auth::Authenticatable for Person {
        const IDENTIFIER: &'static str = "name";
        fn password_hash(&self) -> &str {
            &self.secret
        }
    }
    let t = TestApp::new(Application::builder().without_env().routes(|r| {
        r.post(
            "/login/{name}",
            |auth: Auth, Path(name): Path<String>| async move {
                let start = Instant::now();
                let found = auth.validate::<Person>(&name, "wrong").await?.is_some();
                Ok::<_, Error>(format!("{found}:{}", start.elapsed().as_micros()))
            },
        );
    }))
    .await;
    let db = people(&t).await;
    db.table("people")
        .where_("name", "a")
        .update([("secret", Hash::make("right").unwrap())])
        .await
        .unwrap();

    let time = |name: &'static str| {
        let t = &t;
        async move {
            let mut best = Duration::MAX;
            for _ in 0..3 {
                let body = t
                    .send(request("POST", &format!("/login/{name}"), &[]))
                    .await
                    .text();
                let micros: u64 = body.split(':').nth(1).unwrap().parse().unwrap();
                best = best.min(Duration::from_micros(micros));
            }
            best
        }
    };
    let known = time("a").await;
    let unknown = time("nobody").await;
    assert!(
        unknown * 3 >= known,
        "unknown user rejected in {unknown:?} vs {known:?} for a real account"
    );
}

/// Anonymous requests that never touch the session don't create one, so
/// bots can't fill the session store; a session that gets written to does.
#[tokio::test]
async fn untouched_sessions_are_not_stored() {
    let t = TestApp::new(
        Application::builder()
            .without_env()
            .set("session.driver", "memory")
            .routes(|r| {
                r.get("/plain", || async { "ok" });
                r.get("/write", |s: Session| async move {
                    s.put("k", 1);
                    "ok"
                });
                r.get("/read", |s: Session| async move {
                    format!("{:?}", s.get::<i64>("k"))
                });
            }),
    )
    .await;
    assert!(t.get("/plain").await.header("set-cookie").is_none());
    assert!(t.get("/write").await.header("set-cookie").is_some());
    // The cookie jar now holds the session, which keeps being refreshed.
    let res = t.get("/read").await;
    res.assert_see("Some(1)");
    assert!(res.header("set-cookie").is_some());
}
