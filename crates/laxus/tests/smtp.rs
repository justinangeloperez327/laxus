//! The SMTP transport against a local SMTP server (feature `smtp`).
#![allow(clippy::unwrap_used, clippy::expect_used)]
#![cfg(feature = "smtp")]

use std::sync::{Arc, Mutex};

use laxus::prelude::*;
use laxus::testing::TestApp;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

/// A minimal SMTP server that records each message's envelope and data.
async fn smtp_sink() -> (u16, Arc<Mutex<Vec<(Vec<String>, String)>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let received = Arc::new(Mutex::new(vec![]));
    let store = received.clone();
    tokio::spawn(async move {
        loop {
            let Ok((sock, _)) = listener.accept().await else {
                return;
            };
            let store = store.clone();
            tokio::spawn(async move {
                let (r, mut w) = sock.into_split();
                let mut lines = BufReader::new(r).lines();
                w.write_all(b"220 localhost test SMTP\r\n").await.unwrap();
                let mut envelope = vec![];
                while let Ok(Some(line)) = lines.next_line().await {
                    let upper = line.to_ascii_uppercase();
                    if upper.starts_with("EHLO") || upper.starts_with("HELO") {
                        w.write_all(b"250-localhost\r\n250 8BITMIME\r\n")
                            .await
                            .unwrap();
                    } else if upper.starts_with("MAIL FROM") || upper.starts_with("RCPT TO") {
                        envelope.push(line.clone());
                        w.write_all(b"250 OK\r\n").await.unwrap();
                    } else if upper == "DATA" {
                        w.write_all(b"354 End data with <CR><LF>.<CR><LF>\r\n")
                            .await
                            .unwrap();
                        let mut data = String::new();
                        while let Ok(Some(l)) = lines.next_line().await {
                            if l == "." {
                                break;
                            }
                            data.push_str(&l);
                            data.push('\n');
                        }
                        store
                            .lock()
                            .unwrap()
                            .push((std::mem::take(&mut envelope), data));
                        w.write_all(b"250 OK queued\r\n").await.unwrap();
                    } else if upper == "QUIT" {
                        w.write_all(b"221 Bye\r\n").await.unwrap();
                        return;
                    } else {
                        w.write_all(b"250 OK\r\n").await.unwrap();
                    }
                }
            });
        }
    });
    (port, received)
}

struct Hello;
impl Mailable for Hello {
    fn subject(&self) -> String {
        "Hello over SMTP".into()
    }
    fn text(&self) -> Option<String> {
        Some("Plain body".into())
    }
    fn view(&self) -> Option<(&str, laxus::minijinja::Value)> {
        None
    }
}

#[tokio::test]
async fn sends_through_smtp() {
    let (port, received) = smtp_sink().await;
    let t = TestApp::new(
        Application::builder()
            .without_env()
            .set("mail.default", "smtp")
            .set("mail.smtp.host", "127.0.0.1")
            .set("mail.smtp.port", port as i64)
            .set("mail.smtp.tls", false)
            .set("mail.from.address", "app@example.com")
            .set("mail.from.name", "Laxus App"),
    )
    .await;
    let app = t.app().clone();
    app.mail()
        .send(&app, &["ada@example.com", "bo@example.com"], &Hello)
        .await
        .unwrap();

    let msgs = received.lock().unwrap().clone();
    assert_eq!(msgs.len(), 1);
    let (envelope, data) = &msgs[0];
    assert!(
        envelope.iter().any(|l| l.contains("<app@example.com>")),
        "{envelope:?}"
    );
    assert_eq!(
        envelope
            .iter()
            .filter(|l| l.to_ascii_uppercase().starts_with("RCPT TO"))
            .count(),
        2
    );
    assert!(data.contains("Subject: Hello over SMTP"), "{data}");
    assert!(
        data.contains("From: \"Laxus App\" <app@example.com>")
            || data.contains("From: Laxus App <app@example.com>"),
        "{data}"
    );
    assert!(data.contains("Plain body"), "{data}");

    // HTML + text alternative
    let msg = laxus::mail::Message {
        from: "app@example.com".into(),
        to: vec!["ada@example.com".into()],
        subject: "Both".into(),
        html: Some("<p>Hi</p>".into()),
        text: Some("Hi".into()),
        ..Default::default()
    };
    app.mail().send_message(&msg).await.unwrap();
    let data = received.lock().unwrap()[1].1.clone();
    assert!(
        data.contains("multipart/alternative") && data.contains("<p>Hi</p>"),
        "{data}"
    );

    // an unreachable server is an error, not a silent drop
    let bad = laxus::mail::SmtpTransport::new("127.0.0.1", 1, None, None, false).unwrap();
    use laxus::mail::Transport;
    assert!(bad.send(&msg).await.is_err());
}
