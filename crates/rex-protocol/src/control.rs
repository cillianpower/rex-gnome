//! The control connection: method calls and events over `rex.control.v1`.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use futures_util::{SinkExt, StreamExt};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tokio::sync::{mpsc, oneshot};
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::Message;

use crate::endpoint::Endpoint;
use crate::events::Event;
use crate::ws::{self, ConnectError, WsSink, WsSource};
use crate::{API_MIN_REVISION, API_REVISION};

const CONTROL_SUBPROTOCOL: &str = "rex.control.v1";
const CONTROL_PATH: &str = "/api/control";

/// How often the client pings the server, so it notices a dead connection.
const PING_INTERVAL: Duration = Duration::from_secs(45);

/// How long the connection may stay silent before the client gives up on it.
/// The server pings every 120 seconds, so a healthy connection is never
/// silent this long.
const SILENCE_LIMIT: Duration = Duration::from_secs(200);

/// The smallest message limit a server can have.
const MIN_MESSAGE_LIMIT: usize = 65_536;

fn check_size(size: usize, limit: usize) -> Result<(), CallError> {
    if size > limit {
        return Err(CallError::TooLarge { size, limit });
    }
    Ok(())
}

/// What the connecting program is, for showing to people.
#[derive(Clone, Debug, Serialize)]
pub struct ClientInfo {
    pub kind: String,
    pub platform: String,
    pub name: String,
    pub version: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Serialize)]
struct Hello<'a> {
    r#type: &'static str,
    api_revision: u32,
    api_min_revision: u32,
    client: &'a ClientInfo,
    #[serde(skip_serializing_if = "Option::is_none")]
    reconnect_token: Option<&'a str>,
}

/// The server's first message on a control connection.
#[derive(Clone, Debug, Deserialize)]
pub struct Welcome {
    pub protocol: String,
    pub limits: Limits,
    #[serde(default)]
    pub client: Option<WelcomeClient>,
    #[serde(default)]
    pub features: Option<Vec<String>>,
    #[serde(default)]
    pub api_revision: u32,
    #[serde(default)]
    pub api_server_revision: u32,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Limits {
    pub max_message_bytes: usize,
}

#[derive(Clone, Deserialize)]
pub struct WelcomeClient {
    pub id: String,
    /// Continues this client on a later connection. Never log it.
    pub reconnect_token: String,
    #[serde(default)]
    pub resumed: bool,
}

impl std::fmt::Debug for WelcomeClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WelcomeClient")
            .field("id", &self.id)
            .field("reconnect_token", &"<redacted>")
            .field("resumed", &self.resumed)
            .finish()
    }
}

fn add_undo(api_revision: u32, payload: &mut serde_json::Value, seconds: u32) {
    if seconds == 0 {
        return;
    }
    if api_revision >= UNDO_SECONDS_REVISION {
        payload["undoable_for_secs"] = seconds.into();
    } else {
        payload["undoable"] = true.into();
    }
}

/// The first API revision known to take `undoable_for_secs`.
const UNDO_SECONDS_REVISION: u32 = 37;

/// Why a method call failed.
#[derive(Clone, Debug, thiserror::Error)]
pub enum CallError {
    /// The server answered with an error.
    #[error("{message} (code={code} status={status})")]
    Server { code: String, message: String, status: u16 },
    /// The connection closed before the response arrived. The server may
    /// have run the request anyway.
    #[error("the control connection closed")]
    Disconnected,
    /// The result did not have the expected shape.
    #[error("unexpected result shape: {0}")]
    Decode(String),
    /// The arguments could not be written as JSON.
    #[error("could not encode arguments: {0}")]
    Encode(String),
    /// The request is larger than the server accepts in one message. It was
    /// not sent, because the server closes the connection on one that is.
    #[error("the request is {size} bytes, and the server takes at most {limit}")]
    TooLarge { size: usize, limit: usize },
}

impl CallError {
    /// The server's error code, such as `not_found`, if the server answered.
    pub fn code(&self) -> Option<&str> {
        match self {
            Self::Server { code, .. } => Some(code),
            _ => None,
        }
    }
}

/// A successful response and the `seq` of the last event it already includes.
#[derive(Clone, Debug)]
pub struct Response {
    pub seq: u64,
    pub payload: Value,
}

/// What a control connection delivers besides responses.
#[derive(Debug)]
pub enum ControlEvent {
    /// An event the server sent, with its place among this connection's events.
    Event { seq: u64, event: Event },
    /// The connection ended. No more events follow.
    Closed { code: Option<u16>, reason: String },
}

#[derive(Debug, thiserror::Error)]
pub enum ControlError {
    #[error(transparent)]
    Connect(#[from] ConnectError),
    #[error("the server closed the connection during the handshake: {0}")]
    Handshake(String),
    #[error("the server speaks `{0}`, not `rex.control.v1`")]
    Protocol(String),
}

/// An open control connection: the handle for calls, the welcome, and the
/// receiver for events.
pub struct ControlConnection {
    pub client: ControlClient,
    pub welcome: Welcome,
    pub events: mpsc::UnboundedReceiver<ControlEvent>,
}

/// The response to a call. The request is already on its way when a method
/// returns one, so dropping it only discards the result.
pub type CallFuture<T> = Pin<Box<dyn Future<Output = Result<T, CallError>> + Send>>;

fn encode(payload: impl Serialize) -> Result<Value, CallError> {
    serde_json::to_value(payload).map_err(|error| CallError::Encode(error.to_string()))
}

fn decode<T: DeserializeOwned>(payload: Value) -> Result<T, CallError> {
    // A method with an empty result may answer with no payload at all.
    let payload = if payload.is_null() {
        Value::Object(Default::default())
    } else {
        payload
    };
    serde_json::from_value(payload).map_err(|error| CallError::Decode(error.to_string()))
}

enum Command {
    Request {
        id: String,
        text: String,
        reply: oneshot::Sender<Result<Response, CallError>>,
    },
}

struct Inner {
    commands: mpsc::UnboundedSender<Command>,
    next_id: AtomicU64,
    /// The largest message the server accepts, from its welcome.
    max_message_bytes: usize,
    /// The API revision the connection uses, from the welcome.
    api_revision: u32,
}

/// Sends method calls on a control connection. Cheap to clone.
#[derive(Clone)]
pub struct ControlClient {
    inner: Arc<Inner>,
}

impl ControlClient {
    /// Opens a control connection and completes the hello/welcome handshake.
    ///
    /// Pass the `reconnect_token` of the previous welcome to continue that
    /// client after a dropped connection.
    pub async fn connect(
        endpoint: &Endpoint,
        info: &ClientInfo,
        reconnect_token: Option<&str>,
    ) -> Result<ControlConnection, ControlError> {
        let (mut sink, mut source) = ws::connect(endpoint, CONTROL_PATH, CONTROL_SUBPROTOCOL).await?;

        let hello = serde_json::to_string(&Hello {
            r#type: "hello",
            api_revision: API_REVISION,
            api_min_revision: API_MIN_REVISION,
            client: info,
            reconnect_token,
        })
        .expect("hello serializes");
        sink.send(Message::text(hello))
            .await
            .map_err(|error| ControlError::Handshake(error.to_string()))?;

        let welcome: Welcome = loop {
            match source.next().await {
                Some(Ok(Message::Text(text))) => {
                    break serde_json::from_str(text.as_str())
                        .map_err(|error| ControlError::Handshake(error.to_string()))?;
                }
                Some(Ok(Message::Close(frame))) => {
                    let reason = frame
                        .map(|frame| format!("{} {}", u16::from(frame.code), frame.reason))
                        .unwrap_or_else(|| "closed".to_owned());
                    return Err(ControlError::Handshake(reason));
                }
                Some(Ok(_)) => continue,
                Some(Err(error)) => return Err(ControlError::Handshake(error.to_string())),
                None => return Err(ControlError::Handshake("connection dropped".to_owned())),
            }
        };
        if welcome.protocol != CONTROL_SUBPROTOCOL {
            return Err(ControlError::Protocol(welcome.protocol));
        }

        let (commands_tx, commands_rx) = mpsc::unbounded_channel();
        let (events_tx, events_rx) = mpsc::unbounded_channel();
        tokio::spawn(run(sink, source, commands_rx, events_tx));

        Ok(ControlConnection {
            client: ControlClient {
                inner: Arc::new(Inner {
                    commands: commands_tx,
                    next_id: AtomicU64::new(1),
                    // Every server allows at least this much.
                    max_message_bytes: welcome.limits.max_message_bytes.max(MIN_MESSAGE_LIMIT),
                    api_revision: welcome.api_revision,
                }),
            },
            welcome,
            events: events_rx,
        })
    }

    /// Sends a request now and returns a future for its response.
    ///
    /// The request is queued before this function returns, so calls made in
    /// order reach the server in order even if their futures are awaited
    /// later. That matters for keys and the other ordered methods.
    pub fn request(&self, method: &str, payload: Value) -> CallFuture<Response> {
        self.send(method, Ok(payload))
    }

    fn send(&self, method: &str, payload: Result<Value, CallError>) -> CallFuture<Response> {
        let payload = match payload {
            Ok(payload) => payload,
            Err(error) => return Box::pin(async move { Err(error) }),
        };
        let id = self.inner.next_id.fetch_add(1, Ordering::Relaxed).to_string();
        let message = if payload.is_null() {
            serde_json::json!({"type": "request", "id": id, "method": method})
        } else {
            serde_json::json!({"type": "request", "id": id, "method": method, "payload": payload})
        };
        let text = message.to_string();
        // A request over the limit would close the connection and take every
        // other request with it, so fail only this one.
        if let Err(error) = check_size(text.len(), self.inner.max_message_bytes) {
            return Box::pin(async move { Err(error) });
        }
        let (reply, response) = oneshot::channel();
        let sent = self.inner.commands.send(Command::Request { id, text, reply }).is_ok();
        Box::pin(async move {
            if !sent {
                return Err(CallError::Disconnected);
            }
            response.await.unwrap_or(Err(CallError::Disconnected))
        })
    }

    /// Calls a method and decodes its result. Like [`request`](Self::request),
    /// the request is queued before this function returns.
    pub fn call<T: DeserializeOwned + 'static>(&self, method: &str, payload: impl Serialize) -> CallFuture<T> {
        let pending = self.send(method, encode(payload));
        Box::pin(async move { decode(pending.await?.payload) })
    }

    /// Like [`call`](Self::call), and also returns the response's `seq` for
    /// combining the result with events.
    pub fn call_with_seq<T: DeserializeOwned + 'static>(
        &self,
        method: &str,
        payload: impl Serialize,
    ) -> CallFuture<(T, u64)> {
        let pending = self.send(method, encode(payload));
        Box::pin(async move {
            let response = pending.await?;
            Ok((decode(response.payload)?, response.seq))
        })
    }

    /// Calls a method of a block, such as `com.superlogical.terminal.resize`.
    pub fn call_block<T: DeserializeOwned + 'static>(
        &self,
        method: &str,
        session_id: &str,
        block_id: &str,
        args: impl Serialize,
    ) -> CallFuture<T> {
        let payload =
            encode(args).map(|args| serde_json::json!({"session_id": session_id, "block_id": block_id, "args": args}));
        let pending = self.send(method, payload);
        Box::pin(async move { decode(pending.await?.payload) })
    }

    /// The largest request the server accepts, in bytes of JSON.
    pub fn max_message_bytes(&self) -> usize {
        self.inner.max_message_bytes
    }

    /// The API revision the server chose for this connection: the newest
    /// one that both sides speak.
    pub fn api_revision(&self) -> u32 {
        self.inner.api_revision
    }

    /// Adds to a close request the field that lets the person undo the
    /// close for `seconds`. Zero adds nothing, so the close is final.
    ///
    /// Revision 37 takes the time as `undoable_for_secs`. Revision 31
    /// takes `undoable`, and holds for about a minute.
    pub fn add_undo(&self, payload: &mut serde_json::Value, seconds: u32) {
        add_undo(self.inner.api_revision, payload, seconds);
    }

    /// Whether the connection has ended.
    pub fn is_closed(&self) -> bool {
        self.inner.commands.is_closed()
    }
}

#[derive(Deserialize)]
struct Incoming {
    r#type: String,
    #[serde(default)]
    id: Option<String>,
    #[serde(default)]
    seq: u64,
    #[serde(default)]
    payload: Option<Value>,
    #[serde(default)]
    error: Option<ServerError>,
}

#[derive(Deserialize)]
struct ServerError {
    code: String,
    message: String,
    #[serde(default)]
    status: u16,
}

async fn run(
    mut sink: WsSink,
    mut source: WsSource,
    mut commands: mpsc::UnboundedReceiver<Command>,
    events: mpsc::UnboundedSender<ControlEvent>,
) {
    let mut pending: HashMap<String, oneshot::Sender<Result<Response, CallError>>> = HashMap::new();
    let mut ping = tokio::time::interval(PING_INTERVAL);
    ping.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut last_received = Instant::now();

    let (code, reason) = loop {
        tokio::select! {
            command = commands.recv() => match command {
                Some(Command::Request { id, text, reply }) => {
                    pending.insert(id, reply);
                    if let Err(error) = sink.send(Message::text(text)).await {
                        break (None, error.to_string());
                    }
                }
                // Every handle was dropped: close cleanly so the server ends
                // the client at once instead of keeping it for a reconnect.
                None => {
                    let _ = sink.close().await;
                    break (Some(1000), "client closed".to_owned());
                }
            },
            message = source.next() => {
                last_received = Instant::now();
                match message {
                    Some(Ok(Message::Text(text))) => handle_text(text.as_str(), &mut pending, &events),
                    Some(Ok(Message::Ping(_))) => {
                        // tungstenite queues the pong; make sure it leaves.
                        if let Err(error) = sink.flush().await {
                            break (None, error.to_string());
                        }
                    }
                    Some(Ok(Message::Close(frame))) => {
                        break match frame {
                            Some(frame) => (Some(u16::from(frame.code)), frame.reason.to_string()),
                            None => (None, "closed".to_owned()),
                        };
                    }
                    Some(Ok(_)) => {}
                    Some(Err(error)) => break (None, error.to_string()),
                    None => break (None, "connection dropped".to_owned()),
                }
            },
            _ = ping.tick() => {
                if last_received.elapsed() > SILENCE_LIMIT {
                    break (None, "keepalive timeout".to_owned());
                }
                if let Err(error) = sink.send(Message::Ping(Default::default())).await {
                    break (None, error.to_string());
                }
            }
        }
    };

    for (_, reply) in pending.drain() {
        let _ = reply.send(Err(CallError::Disconnected));
    }
    // Requests still queued get `Disconnected` when their senders drop here.
    commands.close();
    let _ = events.send(ControlEvent::Closed { code, reason });
}

fn handle_text(
    text: &str,
    pending: &mut HashMap<String, oneshot::Sender<Result<Response, CallError>>>,
    events: &mpsc::UnboundedSender<ControlEvent>,
) {
    let incoming: Incoming = match serde_json::from_str(text) {
        Ok(incoming) => incoming,
        Err(error) => {
            tracing::warn!(%error, "skipping a control message that is not valid JSON");
            return;
        }
    };
    match incoming.r#type.as_str() {
        "response" => {
            let Some(reply) = incoming.id.and_then(|id| pending.remove(&id)) else {
                return;
            };
            let result = match incoming.error {
                Some(error) => Err(CallError::Server {
                    code: error.code,
                    message: error.message,
                    status: error.status,
                }),
                None => Ok(Response {
                    seq: incoming.seq,
                    payload: incoming.payload.unwrap_or(Value::Null),
                }),
            };
            let _ = reply.send(result);
        }
        "event" => {
            let event = Event::from_value(incoming.payload.unwrap_or(Value::Null));
            let _ = events.send(ControlEvent::Event {
                seq: incoming.seq,
                event,
            });
        }
        // A newer server may add message types; skip them.
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_for_undo_in_the_shape_of_the_revision() {
        let closing = |revision: u32, seconds: u32| {
            let mut payload = serde_json::json!({"session_id": "s"});
            add_undo(revision, &mut payload, seconds);
            payload
        };
        assert_eq!(
            closing(31, 60),
            serde_json::json!({"session_id": "s", "undoable": true})
        );
        assert_eq!(
            closing(37, 90),
            serde_json::json!({"session_id": "s", "undoable_for_secs": 90})
        );
        // Zero seconds means the close can't be undone.
        assert_eq!(closing(31, 0), serde_json::json!({"session_id": "s"}));
        assert_eq!(closing(37, 0), serde_json::json!({"session_id": "s"}));
    }

    #[test]
    fn refuses_a_request_over_the_limit() {
        assert!(check_size(1_048_576, 1_048_576).is_ok());
        let error = check_size(1_048_577, 1_048_576).unwrap_err();
        assert!(matches!(
            error,
            CallError::TooLarge {
                size: 1_048_577,
                limit: 1_048_576
            }
        ));
        assert_eq!(error.code(), None);
    }
}
