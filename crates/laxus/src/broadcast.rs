//! Broadcasting: push events to browsers over WebSockets.
//!
//! Register the socket endpoint, publish from anywhere, and let clients
//! subscribe:
//!
//! ```no_run
//! # use laxus::prelude::*;
//! # fn routes(r: &mut Router) {
//! r.broadcasting("/broadcasting"); // GET, upgrades to a WebSocket
//! # }
//! # async fn f(app: Application) -> Result<()> {
//! // in a provider's boot(): who may join `private-` channels
//! app.broadcast().authorize("private-orders.{id}", |user_id, params| {
//!     user_id.is_some() && params.get("id").is_some()
//! });
//! // anywhere:
//! app.broadcast().publish("orders.5", "status", serde_json::json!({ "status": "shipped" }))?;
//! # Ok(()) }
//! ```
//!
//! Client protocol (JSON text frames):
//! `{"action":"subscribe","channel":"orders.5"}`, `{"action":"unsubscribe",...}`;
//! the server replies `{"event":"subscribed","channel":...}` or
//! `{"event":"error","channel":...,"message":...}`, and forwards
//! `{"channel":...,"event":...,"data":...}` for every publish.
//!
//! Delivery is in-process: with several server instances, publish on each
//! (or put a shared bus in front).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::Response;
use futures::{SinkExt, StreamExt};
use serde::Serialize;
use tokio::sync::{broadcast, mpsc};

use crate::app::Application;
use crate::auth::Auth;
use crate::error::Result;
use crate::sync::{MutexExt, RwLockExt};

type Authorizer = Arc<dyn Fn(Option<i64>, &HashMap<String, String>) -> bool + Send + Sync>;

/// Buffered messages per channel before slow subscribers start missing some.
const CHANNEL_CAPACITY: usize = 256;

/// In-process channels.
#[derive(Default)]
pub struct Broadcaster {
    channels: Mutex<HashMap<String, broadcast::Sender<String>>>,
    authorizers: RwLock<Vec<(String, Authorizer)>>,
}

impl Broadcaster {
    /// Publishes `event` with `data` to everyone subscribed to `channel`.
    /// Returns how many subscribers received it.
    pub fn publish(&self, channel: &str, event: &str, data: impl Serialize) -> Result<usize> {
        let message =
            serde_json::json!({ "channel": channel, "event": event, "data": data }).to_string();
        let mut channels = self.channels.lock_safe();
        let Some(sender) = channels.get(channel) else {
            return Ok(0);
        };
        match sender.send(message) {
            Ok(n) => Ok(n),
            Err(_) => {
                channels.remove(channel); // nobody listening any more
                Ok(0)
            }
        }
    }

    /// Receives messages published to `channel` (already serialized JSON).
    pub fn subscribe(&self, channel: &str) -> broadcast::Receiver<String> {
        let mut channels = self.channels.lock_safe();
        channels.retain(|_, s| s.receiver_count() > 0);
        channels
            .entry(channel.to_string())
            .or_insert_with(|| broadcast::channel(CHANNEL_CAPACITY).0)
            .subscribe()
    }

    /// Who may join channels matching `pattern` (e.g. `private-orders.{id}`).
    /// The callback gets the logged-in user id and the pattern's parameters.
    pub fn authorize(
        &self,
        pattern: &str,
        f: impl Fn(Option<i64>, &HashMap<String, String>) -> bool + Send + Sync + 'static,
    ) {
        self.authorizers
            .write_safe()
            .push((pattern.to_string(), Arc::new(f)));
    }

    /// Public channels are open; `private-` channels need a matching
    /// authorizer that returns true.
    pub fn can_join(&self, channel: &str, user_id: Option<i64>) -> bool {
        let authorizers = self.authorizers.read_safe();
        for (pattern, check) in authorizers.iter() {
            if let Some(params) = match_pattern(pattern, channel) {
                return check(user_id, &params);
            }
        }
        !channel.starts_with("private-")
    }
}

/// Matches `orders.{id}` against `orders.5` → `{id: "5"}`.
fn match_pattern(pattern: &str, channel: &str) -> Option<HashMap<String, String>> {
    let p: Vec<&str> = pattern.split('.').collect();
    let c: Vec<&str> = channel.split('.').collect();
    if p.len() != c.len() {
        return None;
    }
    let mut params = HashMap::new();
    for (pp, cp) in p.iter().zip(&c) {
        if let Some(name) = pp.strip_prefix('{').and_then(|n| n.strip_suffix('}')) {
            if cp.is_empty() {
                return None;
            }
            params.insert(name.to_string(), cp.to_string());
        } else if pp != cp {
            return None;
        }
    }
    Some(params)
}

/// Handler for the broadcasting endpoint (see [`crate::http::Router::broadcasting`]).
///
/// Browsers send cookies with cross-site WebSocket handshakes, so a handshake
/// whose `Origin` isn't this host is refused (cross-site WebSocket hijacking).
pub async fn socket(
    ws: WebSocketUpgrade,
    app: Application,
    auth: Auth,
    headers: axum::http::HeaderMap,
) -> Response {
    use axum::response::IntoResponse;
    let host = headers
        .get(axum::http::header::HOST)
        .and_then(|v| v.to_str().ok());
    if let Some(origin) = headers
        .get(axum::http::header::ORIGIN)
        .and_then(|v| v.to_str().ok())
    {
        if !crate::http::middleware::same_origin(origin, host) {
            return crate::Error::http(403, "Cross-origin WebSocket connections are not allowed.")
                .into_response();
        }
    }
    let user_id = auth.id();
    ws.on_upgrade(move |socket| serve_socket(socket, app, user_id))
}

#[derive(serde::Deserialize)]
struct ClientMessage {
    action: String,
    channel: String,
}

async fn serve_socket(socket: WebSocket, app: Application, user_id: Option<i64>) {
    let (mut sink, mut stream) = socket.split();
    let (out_tx, mut out_rx) = mpsc::channel::<String>(64);
    let writer = tokio::spawn(async move {
        while let Some(text) = out_rx.recv().await {
            if sink.send(Message::Text(text.into())).await.is_err() {
                break;
            }
        }
    });
    let mut forwarders: HashMap<String, tokio::task::JoinHandle<()>> = HashMap::new();
    while let Some(Ok(msg)) = stream.next().await {
        let Message::Text(text) = msg else {
            if matches!(msg, Message::Close(_)) {
                break;
            }
            continue;
        };
        let Ok(cmd) = serde_json::from_str::<ClientMessage>(&text) else {
            let _ = out_tx
                .send(reply(
                    "error",
                    "",
                    Some("expected {\"action\", \"channel\"}"),
                ))
                .await;
            continue;
        };
        match cmd.action.as_str() {
            "subscribe" if forwarders.contains_key(&cmd.channel) => {}
            "subscribe" => {
                let broadcaster = app.broadcast();
                if !broadcaster.can_join(&cmd.channel, user_id) {
                    let _ = out_tx
                        .send(reply("error", &cmd.channel, Some("not allowed")))
                        .await;
                    continue;
                }
                let mut rx = broadcaster.subscribe(&cmd.channel);
                let tx = out_tx.clone();
                forwarders.insert(
                    cmd.channel.clone(),
                    tokio::spawn(async move {
                        loop {
                            match rx.recv().await {
                                Ok(m) => {
                                    if tx.send(m).await.is_err() {
                                        break;
                                    }
                                }
                                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                                Err(broadcast::error::RecvError::Closed) => break,
                            }
                        }
                    }),
                );
                let _ = out_tx.send(reply("subscribed", &cmd.channel, None)).await;
            }
            "unsubscribe" => {
                if let Some(task) = forwarders.remove(&cmd.channel) {
                    task.abort();
                }
                let _ = out_tx.send(reply("unsubscribed", &cmd.channel, None)).await;
            }
            _ => {
                let _ = out_tx
                    .send(reply("error", &cmd.channel, Some("unknown action")))
                    .await;
            }
        }
    }
    for (_, task) in forwarders {
        task.abort();
    }
    writer.abort();
}

fn reply(event: &str, channel: &str, message: Option<&str>) -> String {
    let mut v = serde_json::json!({ "event": event, "channel": channel });
    if let Some(m) = message {
        v["message"] = serde_json::Value::String(m.to_string());
    }
    v.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_patterns() {
        assert_eq!(
            match_pattern("private-orders.{id}", "private-orders.5").unwrap()["id"],
            "5"
        );
        assert!(match_pattern("private-orders.{id}", "private-orders").is_none());
        assert!(match_pattern("private-orders.{id}", "private-users.5").is_none());
        let b = Broadcaster::default();
        assert!(b.can_join("news", None));
        assert!(
            !b.can_join("private-orders.5", Some(1)),
            "private channels need an authorizer"
        );
        b.authorize("private-orders.{id}", |user, p| {
            user.is_some() && p["id"] == "5"
        });
        assert!(b.can_join("private-orders.5", Some(1)));
        assert!(!b.can_join("private-orders.5", None));
        assert!(!b.can_join("private-orders.6", Some(1)));
    }
}
