//! Mail: mailables rendered from templates, with log, array (fake) and SMTP transports.

use std::sync::{Arc, Mutex, RwLock};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::app::Application;
use crate::error::{Error, Result};
use crate::sync::{MutexExt, RwLockExt};

/// A fully-built email.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct Message {
    pub from: String,
    pub to: Vec<String>,
    pub cc: Vec<String>,
    pub bcc: Vec<String>,
    pub reply_to: Option<String>,
    pub subject: String,
    pub html: Option<String>,
    pub text: Option<String>,
}

/// Describes an email. Templates are rendered with the view factory.
///
/// ```no_run
/// # use laxus::prelude::*;
/// struct Welcome { name: String }
///
/// impl Mailable for Welcome {
///     fn subject(&self) -> String { format!("Welcome, {}!", self.name) }
///     fn view(&self) -> Option<(&str, laxus::minijinja::Value)> {
///         Some(("mail.welcome", context! { name => self.name.clone() }))
///     }
/// }
/// ```
pub trait Mailable: Send + Sync {
    fn subject(&self) -> String;
    /// HTML template and data.
    fn view(&self) -> Option<(&str, minijinja::Value)> {
        None
    }
    /// Plain-text body.
    fn text(&self) -> Option<String> {
        None
    }
    fn from(&self) -> Option<String> {
        None
    }
}

/// Delivers messages.
#[async_trait]
pub trait Transport: Send + Sync {
    async fn send(&self, message: &Message) -> Result<()>;
}

/// Writes messages to the log (default in development).
pub struct LogTransport;

#[async_trait]
impl Transport for LogTransport {
    async fn send(&self, m: &Message) -> Result<()> {
        tracing::info!(
            target: "laxus::mail",
            from = %m.from, to = ?m.to, subject = %m.subject,
            "\n{}",
            m.text.clone().or_else(|| m.html.clone()).unwrap_or_default()
        );
        Ok(())
    }
}

/// Keeps messages in memory (the test fake).
#[derive(Default)]
pub struct ArrayTransport {
    sent: Mutex<Vec<Message>>,
}

impl ArrayTransport {
    pub fn sent(&self) -> Vec<Message> {
        self.sent.lock_safe().clone()
    }
}

#[async_trait]
impl Transport for ArrayTransport {
    async fn send(&self, m: &Message) -> Result<()> {
        self.sent.lock_safe().push(m.clone());
        Ok(())
    }
}

/// SMTP via `lettre` (feature `smtp`).
#[cfg(feature = "smtp")]
pub struct SmtpTransport {
    inner: lettre::AsyncSmtpTransport<lettre::Tokio1Executor>,
}

#[cfg(feature = "smtp")]
impl SmtpTransport {
    pub fn new(
        host: &str,
        port: u16,
        username: Option<String>,
        password: Option<String>,
        tls: bool,
    ) -> Result<Self> {
        use lettre::transport::smtp::authentication::Credentials;
        let mut b = if tls {
            lettre::AsyncSmtpTransport::<lettre::Tokio1Executor>::starttls_relay(host)
                .map_err(Error::msg)?
        } else {
            lettre::AsyncSmtpTransport::<lettre::Tokio1Executor>::builder_dangerous(host)
        };
        b = b.port(port);
        if let (Some(u), Some(p)) = (username, password) {
            b = b.credentials(Credentials::new(u, p));
        }
        Ok(Self { inner: b.build() })
    }
}

#[cfg(feature = "smtp")]
#[async_trait]
impl Transport for SmtpTransport {
    async fn send(&self, m: &Message) -> Result<()> {
        use lettre::AsyncTransport;
        use lettre::message::{MultiPart, SinglePart, header::ContentType};
        let mut b = lettre::Message::builder()
            .from(m.from.parse().map_err(Error::msg)?)
            .subject(&m.subject);
        for t in &m.to {
            b = b.to(t.parse().map_err(Error::msg)?);
        }
        for t in &m.cc {
            b = b.cc(t.parse().map_err(Error::msg)?);
        }
        for t in &m.bcc {
            b = b.bcc(t.parse().map_err(Error::msg)?);
        }
        if let Some(r) = &m.reply_to {
            b = b.reply_to(r.parse().map_err(Error::msg)?);
        }
        let email = match (&m.html, &m.text) {
            (Some(h), Some(t)) => {
                b.multipart(MultiPart::alternative_plain_html(t.clone(), h.clone()))
            }
            (Some(h), None) => b.singlepart(
                SinglePart::builder()
                    .header(ContentType::TEXT_HTML)
                    .body(h.clone()),
            ),
            (None, t) => b.singlepart(SinglePart::plain(t.clone().unwrap_or_default())),
        }
        .map_err(Error::msg)?;
        self.inner.send(email).await.map_err(Error::msg)?;
        Ok(())
    }
}

/// Builds and sends mailables.
pub struct Mailer {
    transport: RwLock<Arc<dyn Transport>>,
    from: String,
}

impl Mailer {
    pub fn new(transport: Arc<dyn Transport>, from: impl Into<String>) -> Self {
        Self {
            transport: RwLock::new(transport),
            from: from.into(),
        }
    }

    pub fn transport(&self) -> Arc<dyn Transport> {
        self.transport.read_safe().clone()
    }

    /// Renders a mailable into a [`Message`] for `to`.
    pub fn build(
        &self,
        app: &Application,
        to: &[&str],
        mailable: &dyn Mailable,
    ) -> Result<Message> {
        let html = match mailable.view() {
            Some((name, ctx)) => Some(app.views()?.render_template(name, ctx)?),
            None => None,
        };
        Ok(Message {
            from: mailable.from().unwrap_or_else(|| self.from.clone()),
            to: to.iter().map(|s| s.to_string()).collect(),
            subject: mailable.subject(),
            html,
            text: mailable.text(),
            ..Default::default()
        })
    }

    /// Sends now.
    pub async fn send(
        &self,
        app: &Application,
        to: &[&str],
        mailable: &dyn Mailable,
    ) -> Result<()> {
        let message = self.build(app, to, mailable)?;
        self.send_message(&message).await
    }

    pub async fn send_message(&self, message: &Message) -> Result<()> {
        if message.to.is_empty() {
            return Err(Error::msg("mail has no recipients"));
        }
        self.transport().send(message).await
    }

    /// Renders now and sends from a queue worker.
    pub async fn queue(
        &self,
        app: &Application,
        to: &[&str],
        mailable: &dyn Mailable,
    ) -> Result<()> {
        let message = self.build(app, to, mailable)?;
        app.queue().dispatch(app, SendQueuedMail { message }).await
    }

    /// Swaps in an [`ArrayTransport`] and returns it (for tests).
    pub fn fake(&self) -> Arc<ArrayTransport> {
        let fake = Arc::new(ArrayTransport::default());
        *self.transport.write_safe() = fake.clone();
        fake
    }
}

/// Job used by [`Mailer::queue`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SendQueuedMail {
    pub message: Message,
}

#[async_trait]
impl crate::queue::Job for SendQueuedMail {
    const NAME: &'static str = "laxus.send_queued_mail";
    async fn handle(&self, app: &Application) -> Result<()> {
        app.mail().send_message(&self.message).await
    }
}
