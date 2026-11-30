//! WebSockets and broadcasting over a real socket.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;

use futures::{SinkExt, StreamExt};
use laxus::http::ws::{Message as WsMessage, WebSocketUpgrade};
use laxus::prelude::*;
use laxus::testing::TestApp;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;

struct Channels;

#[async_trait]
impl ServiceProvider for Channels {
    async fn boot(&self, app: &Application) -> Result<()> {
        app.broadcast()
            .authorize("private-orders.{id}", |user, params| {
                user == Some(7) && params["id"] == "1"
            });
        Ok(())
    }
}

async fn serve() -> (TestApp, String) {
    let t = TestApp::new(
        Application::builder()
            .without_env()
            .provider(Channels)
            .routes(|r| {
                r.broadcasting("/broadcasting");
                r.get("/echo", |ws: WebSocketUpgrade| async move {
                    ws.on_upgrade(|mut socket| async move {
                        while let Some(Ok(WsMessage::Text(t))) = socket.recv().await {
                            let _ = socket
                                .send(WsMessage::Text(format!("echo: {t}").into()))
                                .await;
                        }
                    })
                });
            }),
    )
    .await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let svc = t
        .app()
        .http()
        .into_make_service_with_connect_info::<std::net::SocketAddr>();
    tokio::spawn(async move { laxus::axum::serve(listener, svc).await.unwrap() });
    (t, format!("ws://{addr}"))
}

type Socket =
    tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn connect(url: &str, cookie: Option<String>) -> Socket {
    let mut req = url.into_client_request().unwrap();
    if let Some(c) = cookie {
        req.headers_mut().insert("cookie", c.parse().unwrap());
    }
    tokio_tungstenite::connect_async(req).await.unwrap().0
}

async fn send(ws: &mut Socket, action: &str, channel: &str) {
    let msg = serde_json::json!({ "action": action, "channel": channel }).to_string();
    ws.send(Message::Text(msg.into())).await.unwrap();
}

async fn next_json(ws: &mut Socket) -> serde_json::Value {
    let msg = tokio::time::timeout(Duration::from_secs(5), ws.next())
        .await
        .expect("timed out")
        .unwrap()
        .unwrap();
    serde_json::from_str(msg.to_text().unwrap()).unwrap()
}

async fn nothing_within(ws: &mut Socket, ms: u64) -> bool {
    tokio::time::timeout(Duration::from_millis(ms), ws.next())
        .await
        .is_err()
}

#[tokio::test]
async fn public_channels_deliver_and_unsubscribe_stops() {
    let (t, base) = serve().await;
    let mut ws = connect(&format!("{base}/broadcasting"), None).await;
    send(&mut ws, "subscribe", "news").await;
    assert_eq!(next_json(&mut ws).await["event"], "subscribed");

    let delivered = t
        .app()
        .broadcast()
        .publish("news", "posted", serde_json::json!({ "id": 3 }))
        .unwrap();
    assert_eq!(delivered, 1);
    let msg = next_json(&mut ws).await;
    assert_eq!(
        (
            msg["channel"].as_str(),
            msg["event"].as_str(),
            msg["data"]["id"].as_i64()
        ),
        (Some("news"), Some("posted"), Some(3))
    );

    // other channels don't leak in
    t.app().broadcast().publish("sports", "goal", 1).unwrap();
    assert!(nothing_within(&mut ws, 200).await);

    send(&mut ws, "unsubscribe", "news").await;
    assert_eq!(next_json(&mut ws).await["event"], "unsubscribed");
    t.app().broadcast().publish("news", "posted", 2).unwrap();
    assert!(
        nothing_within(&mut ws, 200).await,
        "message after unsubscribe"
    );

    // malformed input gets an error, not a dropped connection
    ws.send(Message::Text("hello".into())).await.unwrap();
    assert_eq!(next_json(&mut ws).await["event"], "error");
}

#[tokio::test]
async fn private_channels_need_authorization() {
    let (t, base) = serve().await;
    let mut guest = connect(&format!("{base}/broadcasting"), None).await;
    send(&mut guest, "subscribe", "private-orders.1").await;
    let reply = next_json(&mut guest).await;
    assert_eq!(
        (reply["event"].as_str(), reply["message"].as_str()),
        (Some("error"), Some("not allowed"))
    );

    t.acting_as(7).await;
    let mut user = connect(&format!("{base}/broadcasting"), t.cookie_header()).await;
    send(&mut user, "subscribe", "private-orders.2").await;
    assert_eq!(
        next_json(&mut user).await["event"],
        "error",
        "authorizer rejects other orders"
    );
    send(&mut user, "subscribe", "private-orders.1").await;
    assert_eq!(next_json(&mut user).await["event"], "subscribed");

    t.app()
        .broadcast()
        .publish("private-orders.1", "shipped", serde_json::json!({}))
        .unwrap();
    assert_eq!(next_json(&mut user).await["event"], "shipped");
    assert!(
        nothing_within(&mut guest, 200).await,
        "guest received a private message"
    );
}

#[tokio::test]
async fn cross_origin_handshakes_are_refused() {
    let (t, base) = serve().await;
    t.acting_as(7).await;
    let addr = base.trim_start_matches("ws://").to_string();
    let attempt = |origin: String| {
        let mut req = format!("{base}/broadcasting")
            .into_client_request()
            .unwrap();
        req.headers_mut()
            .insert("cookie", t.cookie_header().unwrap().parse().unwrap());
        req.headers_mut().insert("origin", origin.parse().unwrap());
        tokio_tungstenite::connect_async(req)
    };
    let err = attempt("https://evil.example".into())
        .await
        .err()
        .expect("cross-origin handshake accepted");
    assert!(err.to_string().contains("403"), "{err}");
    attempt(format!("http://{addr}"))
        .await
        .expect("same-origin handshake refused");
}

#[tokio::test]
async fn custom_websocket_routes_work() {
    let (_t, base) = serve().await;
    let mut ws = connect(&format!("{base}/echo"), None).await;
    ws.send(Message::Text("hi".into())).await.unwrap();
    let reply = tokio::time::timeout(Duration::from_secs(5), ws.next())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(reply.to_text().unwrap(), "echo: hi");
}
