//! Notifications over mail and the database.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use laxus::notification::{
    Channel, CreateNotificationsTable, Notifiable, Notification, NotificationMail, Notifications,
};
use laxus::prelude::*;
use laxus::testing::TestApp;

#[derive(Debug, Clone, Default, Serialize, Model)]
#[model(table = "members")]
struct Member {
    id: i64,
    email: String,
}

impl Notifiable for Member {
    fn route_mail(&self) -> Option<String> {
        (!self.email.is_empty()).then(|| self.email.clone())
    }
}

struct InvoicePaid {
    amount: i64,
    channels: Vec<Channel>,
}

impl Notification for InvoicePaid {
    fn via(&self) -> Vec<Channel> {
        self.channels.clone()
    }
    fn to_mail(&self) -> Option<NotificationMail> {
        Some(NotificationMail::text(
            "Invoice paid",
            format!("We received {}.", self.amount),
        ))
    }
    fn to_database(&self) -> serde_json::Value {
        serde_json::json!({ "amount": self.amount })
    }
}

struct Members;

#[async_trait]
impl Migration for Members {
    fn name(&self) -> &str {
        "0001_members"
    }
    async fn up(&self, s: &Schema) -> Result<()> {
        s.create("members", |t| {
            t.id();
            t.string("email");
        })
        .await
    }
    async fn down(&self, s: &Schema) -> Result<()> {
        s.drop_if_exists("members").await
    }
}

async fn setup() -> (TestApp, Member, Member) {
    let t = TestApp::with_database(
        Application::builder()
            .without_env()
            .migration(Members)
            .migration(CreateNotificationsTable),
    )
    .await;
    let db = t.db();
    let ada = Member::create(
        &db,
        Member {
            id: 0,
            email: "ada@example.com".into(),
        },
    )
    .await
    .unwrap();
    let bo = Member::create(
        &db,
        Member {
            id: 0,
            email: String::new(),
        },
    )
    .await
    .unwrap();
    (t, ada, bo)
}

#[tokio::test]
async fn mail_and_database_channels() {
    let (t, ada, bo) = setup().await;
    let app = t.app().clone();
    let outbox = app.mail().fake();

    app.notify(
        &ada,
        &InvoicePaid {
            amount: 42,
            channels: vec![Channel::Mail, Channel::Database],
        },
    )
    .await
    .unwrap();
    app.notify(
        &ada,
        &InvoicePaid {
            amount: 7,
            channels: vec![Channel::Database],
        },
    )
    .await
    .unwrap();
    // no email address: the mail channel is skipped, the database one still works
    app.notify(
        &bo,
        &InvoicePaid {
            amount: 1,
            channels: vec![Channel::QueuedMail, Channel::Database],
        },
    )
    .await
    .unwrap();

    let sent = outbox.sent();
    assert_eq!(sent.len(), 1);
    assert_eq!(
        (sent[0].to.clone(), sent[0].subject.as_str()),
        (vec!["ada@example.com".to_string()], "Invoice paid")
    );
    assert_eq!(sent[0].text.as_deref(), Some("We received 42."));

    let db = t.db();
    let mine = Notifications::all(&db, &ada).await.unwrap();
    assert_eq!(mine.len(), 2);
    assert!(
        mine.iter()
            .all(|n| n.kind == "InvoicePaid" && n.read_at.is_none())
    );
    let mut amounts: Vec<i64> = mine
        .iter()
        .map(|n| n.data["amount"].as_i64().unwrap())
        .collect();
    amounts.sort();
    assert_eq!(amounts, vec![7, 42]);
    assert_eq!(Notifications::unread_count(&db, &bo).await.unwrap(), 1);

    // marking read is scoped to the owner
    let bos = Notifications::all(&db, &bo).await.unwrap();
    assert!(
        !Notifications::mark_read(&db, &ada, &bos[0].id)
            .await
            .unwrap(),
        "ada marked bo's notification"
    );
    assert!(
        Notifications::mark_read(&db, &ada, &mine[0].id)
            .await
            .unwrap()
    );
    assert_eq!(Notifications::unread(&db, &ada).await.unwrap().len(), 1);
    assert_eq!(Notifications::mark_all_read(&db, &ada).await.unwrap(), 1);
    assert_eq!(Notifications::unread_count(&db, &ada).await.unwrap(), 0);
    assert_eq!(Notifications::unread_count(&db, &bo).await.unwrap(), 1);
}

#[tokio::test]
async fn queued_mail_goes_through_the_queue() {
    let (t, ada, _) = setup().await;
    let app = t.app().clone();
    let outbox = app.mail().fake();
    let queue = app.queue().fake();
    app.notify(
        &ada,
        &InvoicePaid {
            amount: 5,
            channels: vec![Channel::QueuedMail],
        },
    )
    .await
    .unwrap();
    assert!(outbox.sent().is_empty(), "queued mail was sent inline");
    assert_eq!(queue.pushed().len(), 1);
    app.queue()
        .work(&app, "default", true, std::time::Duration::ZERO)
        .await
        .unwrap();
    assert_eq!(outbox.sent().len(), 1);
}
