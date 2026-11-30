//! Notifications: short messages to a user (or any model) over mail and/or
//! the database (an inbox with read/unread state).
//!
//! ```no_run
//! use laxus::prelude::*;
//! use laxus::notification::{Channel, Notifiable, Notification, NotificationMail};
//!
//! # #[derive(Debug, Clone, Default, Serialize, Model)] struct User { id: i64, email: String }
//! impl Notifiable for User {
//!     fn route_mail(&self) -> Option<String> { Some(self.email.clone()) }
//! }
//!
//! struct InvoicePaid { amount: i64 }
//!
//! impl Notification for InvoicePaid {
//!     fn via(&self) -> Vec<Channel> { vec![Channel::Mail, Channel::Database] }
//!     fn to_mail(&self) -> Option<NotificationMail> {
//!         Some(NotificationMail::text("Invoice paid", format!("We received {}.", self.amount)))
//!     }
//!     fn to_database(&self) -> serde_json::Value { serde_json::json!({ "amount": self.amount }) }
//! }
//!
//! # async fn f(app: Application, user: User) -> Result<()> {
//! app.notify(&user, &InvoicePaid { amount: 42 }).await?;
//! # Ok(()) }
//! ```

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::app::Application;
use crate::db::{Db, Model, Schema, Value};
use crate::error::{Error, Result};
use crate::mail::Mailable;

/// Where a notification is delivered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Channel {
    /// Email, sent immediately through the configured mailer.
    Mail,
    /// Email, sent through the queue.
    QueuedMail,
    /// A row in the `notifications` table.
    Database,
}

/// A model that can receive notifications.
pub trait Notifiable: Model {
    /// Email address for the mail channels (`None`: skip mail).
    fn route_mail(&self) -> Option<String> {
        None
    }
}

/// A notification's email.
#[derive(Debug, Clone, Default)]
pub struct NotificationMail {
    pub subject: String,
    pub text: Option<String>,
    /// Template name and data, rendered like a [`Mailable`] view.
    pub view: Option<(String, minijinja::Value)>,
}

impl NotificationMail {
    pub fn text(subject: impl Into<String>, body: impl Into<String>) -> Self {
        Self {
            subject: subject.into(),
            text: Some(body.into()),
            view: None,
        }
    }

    pub fn view(
        subject: impl Into<String>,
        template: impl Into<String>,
        data: minijinja::Value,
    ) -> Self {
        Self {
            subject: subject.into(),
            text: None,
            view: Some((template.into(), data)),
        }
    }
}

impl Mailable for NotificationMail {
    fn subject(&self) -> String {
        self.subject.clone()
    }
    fn text(&self) -> Option<String> {
        self.text.clone()
    }
    fn view(&self) -> Option<(&str, minijinja::Value)> {
        self.view.as_ref().map(|(t, d)| (t.as_str(), d.clone()))
    }
}

/// A notification.
pub trait Notification: Send + Sync {
    /// Channels to deliver on.
    fn via(&self) -> Vec<Channel>;

    /// The email for the mail channels.
    fn to_mail(&self) -> Option<NotificationMail> {
        None
    }

    /// The data stored by the database channel.
    fn to_database(&self) -> serde_json::Value {
        serde_json::Value::Null
    }

    /// Name stored in the `type` column (defaults to the Rust type name).
    fn kind(&self) -> String {
        let full = std::any::type_name::<Self>();
        full.rsplit("::").next().unwrap_or(full).to_string()
    }
}

/// A notification stored by the database channel.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredNotification {
    pub id: String,
    pub kind: String,
    pub data: serde_json::Value,
    pub read_at: Option<String>,
    pub created_at: Option<String>,
}

fn key_of<N: Notifiable>(notifiable: &N) -> Result<i64> {
    notifiable
        .key()
        .as_i64()
        .ok_or_else(|| Error::msg("notifiable models need an integer primary key"))
}

/// Sends `notification` to `notifiable` on each of its channels.
pub async fn send<N: Notifiable, T: Notification + ?Sized>(
    app: &Application,
    notifiable: &N,
    notification: &T,
) -> Result<()> {
    for channel in notification.via() {
        match channel {
            Channel::Mail | Channel::QueuedMail => {
                let (Some(to), Some(mail)) = (notifiable.route_mail(), notification.to_mail())
                else {
                    continue;
                };
                if channel == Channel::Mail {
                    app.mail().send(app, &[&to], &mail).await?;
                } else {
                    app.mail().queue(app, &[&to], &mail).await?;
                }
            }
            Channel::Database => {
                app.db()?
                    .table("notifications")
                    .insert([
                        ("id", Value::from(uuid::Uuid::new_v4().to_string())),
                        ("type", Value::from(notification.kind())),
                        ("notifiable_type", Value::from(N::TABLE)),
                        ("notifiable_id", Value::from(key_of(notifiable)?)),
                        ("data", Value::from(notification.to_database().to_string())),
                        ("created_at", Value::from(crate::db::orm::now_string())),
                    ])
                    .await?;
            }
        }
    }
    Ok(())
}

/// Reading and marking stored notifications.
pub struct Notifications;

impl Notifications {
    fn query<N: Notifiable>(db: &Db, notifiable: &N) -> Result<crate::db::QueryBuilder> {
        Ok(db
            .table("notifications")
            .where_("notifiable_type", N::TABLE)
            .where_("notifiable_id", key_of(notifiable)?)
            .order_by("created_at", "desc")
            .order_by("id", "asc"))
    }

    fn rows(rows: Vec<crate::db::Row>) -> Result<Vec<StoredNotification>> {
        rows.iter()
            .map(|r| {
                Ok(StoredNotification {
                    id: r.get("id")?,
                    kind: r.get("type")?,
                    data: serde_json::from_str(&r.get::<String>("data")?).unwrap_or_default(),
                    read_at: r.get("read_at")?,
                    created_at: r.get("created_at")?,
                })
            })
            .collect()
    }

    /// All of a model's notifications, newest first.
    pub async fn all<N: Notifiable>(db: &Db, notifiable: &N) -> Result<Vec<StoredNotification>> {
        Self::rows(Self::query(db, notifiable)?.get().await?)
    }

    /// Unread notifications, newest first.
    pub async fn unread<N: Notifiable>(db: &Db, notifiable: &N) -> Result<Vec<StoredNotification>> {
        Self::rows(
            Self::query(db, notifiable)?
                .where_null("read_at")
                .get()
                .await?,
        )
    }

    pub async fn unread_count<N: Notifiable>(db: &Db, notifiable: &N) -> Result<i64> {
        Self::query(db, notifiable)?
            .where_null("read_at")
            .count()
            .await
    }

    /// Marks one notification read (only if it belongs to `notifiable`).
    pub async fn mark_read<N: Notifiable>(db: &Db, notifiable: &N, id: &str) -> Result<bool> {
        let now = crate::db::orm::now_string();
        Ok(Self::query(db, notifiable)?
            .where_("id", id)
            .where_null("read_at")
            .update([("read_at", now)])
            .await?
            > 0)
    }

    pub async fn mark_all_read<N: Notifiable>(db: &Db, notifiable: &N) -> Result<u64> {
        let now = crate::db::orm::now_string();
        Self::query(db, notifiable)?
            .where_null("read_at")
            .update([("read_at", now)])
            .await
    }
}

/// Migration for the database channel (`laxus make:notifications-table`).
pub struct CreateNotificationsTable;

#[async_trait]
impl crate::db::Migration for CreateNotificationsTable {
    fn name(&self) -> &str {
        "0000_00_00_000006_create_notifications_table"
    }
    async fn up(&self, schema: &Schema) -> Result<()> {
        schema
            .create("notifications", |t| {
                t.uuid("id").primary();
                t.string("type");
                t.string("notifiable_type");
                t.big_integer("notifiable_id");
                t.text("data");
                t.timestamp("read_at").nullable();
                t.timestamp("created_at").nullable();
                t.index(&["notifiable_type", "notifiable_id"]);
            })
            .await
    }
    async fn down(&self, schema: &Schema) -> Result<()> {
        schema.drop_if_exists("notifications").await
    }
}
