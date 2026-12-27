//! Data connections: one WebSocket per block that streams its output.

use std::sync::Arc;
use std::task::{Context, Poll, Wake, Waker};
use std::thread::{self, Thread};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::protocol::CloseFrame;
use tokio_tungstenite::tungstenite::protocol::frame::coding::CloseCode;

use crate::endpoint::Endpoint;
use crate::ws::{self, WsSink, WsSource};

const DATA_PATH: &str = "/api/data";

const HELLO: u8 = 0x01;
const RESUME: u8 = 0x02;
const WELCOME: u8 = 0x81;
const REJECT: u8 = 0x82;
const WELCOME_LEN: usize = 32;
const TICKET_LEN: usize = 16;

/// Messages buffered between the connection and the consumer. Each holds at
/// most 64 KiB, so this bounds memory while the consumer is busy.
const CHANNEL_CAPACITY: usize = 64;

const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const RESUME_RETRY_DELAY: Duration = Duration::from_millis(500);

/// What a data stream delivers, in order.
#[derive(Debug)]
pub enum DataEvent {
    /// The stream is open. `nonce` marks Rex's own messages in a terminal
    /// stream. It arrives once, before any bytes.
    Started { nonce: u64 },
    /// The next bytes of the stream.
    Bytes(Bytes),
    /// The stream ended. No more events follow.
    Closed(CloseReason),
}

/// Why a data stream ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CloseReason {
    /// The stream ended normally.
    Ended,
    /// The block closed. Don't reconnect.
    BlockClosed,
    /// The stream can't continue. Start a new one with a new ticket.
    ReconnectRequired(String),
    /// The server refused the handshake with this REJECT reason.
    Rejected(u8),
    /// The connection failed and could not be resumed.
    Failed(String),
}

/// One block's stream of bytes. Dropping it ends the stream on the server.
pub struct DataStream {
    pub events: mpsc::Receiver<DataEvent>,
}

impl DataStream {
    /// Opens a data connection with a ticket from `data.connect`.
    ///
    /// The stream resumes by itself after a dropped connection, so the bytes
    /// it delivers are contiguous until [`DataEvent::Closed`].
    pub fn open(endpoint: Endpoint, ticket: &str, subprotocol: &'static str) -> Self {
        let (tx, rx) = mpsc::channel(CHANNEL_CAPACITY);
        let ticket = URL_SAFE_NO_PAD.decode(ticket.trim_end_matches('='));
        tokio::spawn(async move {
            let reason = match ticket {
                Ok(ticket) if ticket.len() == TICKET_LEN => run(&endpoint, &ticket, subprotocol, &tx).await,
                _ => Some(CloseReason::Failed(
                    "the ticket is not 16 bytes of base64url".to_owned(),
                )),
            };
            if let Some(reason) = reason {
                let _ = tx.send(DataEvent::Closed(reason)).await;
            }
        });
        Self { events: rx }
    }

    /// Blocks this thread until the next event, for `limit` at most. Returns
    /// `None` when none came, or when the stream is over.
    ///
    /// It takes the place of a task that waits in [`Self::events`], so wake
    /// that task afterwards.
    pub fn recv_within(&mut self, limit: Duration) -> Option<DataEvent> {
        struct Unpark(Thread);
        impl Wake for Unpark {
            fn wake(self: Arc<Self>) {
                self.0.unpark();
            }
        }
        let waker = Waker::from(Arc::new(Unpark(thread::current())));
        let mut context = Context::from_waker(&waker);
        let deadline = std::time::Instant::now() + limit;
        loop {
            if let Poll::Ready(event) = self.events.poll_recv(&mut context) {
                return event;
            }
            let left = deadline.checked_duration_since(std::time::Instant::now())?;
            thread::park_timeout(left);
        }
    }
}

struct Welcome {
    token: [u8; 16],
    /// How long the server keeps the stream for a resume.
    keep: Duration,
    nonce: u64,
}

enum HandshakeError {
    /// The server answered with a REJECT and this reason.
    Rejected(u8),
    Failed(String),
}

type Connection = (Welcome, WsSink, WsSource);

async fn handshake(endpoint: &Endpoint, subprotocol: &str, hello: Vec<u8>) -> Result<Connection, HandshakeError> {
    use HandshakeError::{Failed, Rejected};
    let attempt = async {
        let (mut sink, mut source) = match ws::connect(endpoint, DATA_PATH, subprotocol).await {
            Ok(pair) => pair,
            Err(error) => return Err(Failed(error.to_string())),
        };
        if let Err(error) = sink.send(Message::binary(hello)).await {
            return Err(Failed(error.to_string()));
        }
        loop {
            match source.next().await {
                Some(Ok(Message::Binary(bytes))) => {
                    return match bytes.first() {
                        Some(&WELCOME) if bytes.len() == WELCOME_LEN => {
                            let mut token = [0; 16];
                            token.copy_from_slice(&bytes[1..17]);
                            let keep_ms = u32::from_le_bytes(bytes[20..24].try_into().expect("4 bytes"));
                            let nonce = u64::from_le_bytes(bytes[24..32].try_into().expect("8 bytes"));
                            let welcome = Welcome {
                                token,
                                keep: Duration::from_millis(keep_ms.into()),
                                nonce,
                            };
                            Ok((welcome, sink, source))
                        }
                        Some(&REJECT) if bytes.len() >= 2 => Err(Rejected(bytes[1])),
                        _ => Err(Failed("malformed handshake answer".to_owned())),
                    };
                }
                Some(Ok(Message::Close(frame))) => {
                    let reason = frame.map(|frame| frame.reason.to_string()).unwrap_or_default();
                    return Err(Failed(format!("closed during handshake: {reason}")));
                }
                Some(Ok(_)) => continue,
                Some(Err(error)) => return Err(Failed(error.to_string())),
                None => return Err(Failed("connection dropped during handshake".to_owned())),
            }
        }
    };
    match tokio::time::timeout(HANDSHAKE_TIMEOUT, attempt).await {
        Ok(result) => result,
        Err(_) => Err(Failed("handshake timed out".to_owned())),
    }
}

enum Pump {
    /// The stream is over, with the reason to report.
    Done(CloseReason),
    /// The consumer dropped the stream.
    Abandoned,
    /// The connection dropped. The stream may be resumed.
    Dropped(String),
}

/// Runs a stream to its end. Returns `None` when the consumer went away.
async fn run(
    endpoint: &Endpoint,
    ticket: &[u8],
    subprotocol: &str,
    tx: &mpsc::Sender<DataEvent>,
) -> Option<CloseReason> {
    let mut hello = vec![HELLO];
    hello.extend_from_slice(ticket);
    let (mut welcome, mut sink, mut source) = match handshake(endpoint, subprotocol, hello).await {
        Ok(connection) => connection,
        Err(HandshakeError::Rejected(reason)) => return Some(CloseReason::Rejected(reason)),
        Err(HandshakeError::Failed(error)) => return Some(CloseReason::Failed(error)),
    };
    if tx.send(DataEvent::Started { nonce: welcome.nonce }).await.is_err() {
        close_normally(&mut sink).await;
        return None;
    }

    // Stream bytes handed to the consumer so far, across every connection.
    let mut received: u64 = 0;
    loop {
        let dropped = match pump(&mut sink, &mut source, tx, &mut received).await {
            Pump::Done(reason) => return Some(reason),
            Pump::Abandoned => {
                close_normally(&mut sink).await;
                return None;
            }
            Pump::Dropped(error) => error,
        };
        tracing::debug!(error = %dropped, received, "data connection dropped; resuming");

        // The server keeps the stream for `keep` after the drop.
        let deadline = Instant::now() + welcome.keep;
        let resumed = loop {
            let mut resume = vec![RESUME];
            resume.extend_from_slice(&welcome.token);
            resume.extend_from_slice(&received.to_le_bytes());
            match handshake(endpoint, subprotocol, resume).await {
                Ok(connection) => break Ok(connection),
                Err(HandshakeError::Rejected(reason)) => {
                    break Err(CloseReason::ReconnectRequired(format!(
                        "resume rejected with reason {reason:#04x}"
                    )));
                }
                Err(HandshakeError::Failed(error)) => {
                    if tx.is_closed() {
                        return None;
                    }
                    if Instant::now() + RESUME_RETRY_DELAY >= deadline {
                        break Err(CloseReason::ReconnectRequired(error));
                    }
                    tokio::time::sleep(RESUME_RETRY_DELAY).await;
                }
            }
        };
        match resumed {
            Ok((next, next_sink, next_source)) => {
                welcome = next;
                sink = next_sink;
                source = next_source;
            }
            Err(reason) => return Some(reason),
        }
    }
}

async fn close_normally(sink: &mut WsSink) {
    // Status 1000 tells the server the stream is over, so it doesn't keep it
    // waiting for a resume.
    let _ = sink
        .send(Message::Close(Some(CloseFrame {
            code: CloseCode::Normal,
            reason: "".into(),
        })))
        .await;
}

async fn pump(sink: &mut WsSink, source: &mut WsSource, tx: &mpsc::Sender<DataEvent>, received: &mut u64) -> Pump {
    loop {
        let message = tokio::select! {
            message = source.next() => message,
            _ = tx.closed() => return Pump::Abandoned,
        };
        match message {
            Some(Ok(Message::Binary(bytes))) => {
                let len = bytes.len() as u64;
                if tx.send(DataEvent::Bytes(bytes)).await.is_err() {
                    return Pump::Abandoned;
                }
                *received += len;
            }
            Some(Ok(Message::Ping(_))) => {
                if let Err(error) = sink.flush().await {
                    return Pump::Dropped(error.to_string());
                }
            }
            Some(Ok(Message::Close(frame))) => {
                let (code, reason) = match frame {
                    Some(frame) => (u16::from(frame.code), frame.reason.to_string()),
                    None => (1005, String::new()),
                };
                return match (code, reason.as_str()) {
                    (1000, _) => Pump::Done(CloseReason::Ended),
                    (4000, _) => Pump::Done(CloseReason::BlockClosed),
                    (1001, "keepalive timeout") => Pump::Dropped(reason),
                    (1001 | 1013, _) => Pump::Done(CloseReason::ReconnectRequired(reason)),
                    _ => Pump::Done(CloseReason::Failed(format!("{code} {reason}"))),
                };
            }
            Some(Ok(_)) => {}
            Some(Err(error)) => return Pump::Dropped(error.to_string()),
            None => return Pump::Dropped("connection dropped".to_owned()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waits_for_an_event_only_so_long() {
        let (tx, events) = mpsc::channel(4);
        let mut stream = DataStream { events };
        assert!(stream.recv_within(Duration::from_millis(5)).is_none());

        let sender = thread::spawn(move || {
            thread::sleep(Duration::from_millis(20));
            tx.blocking_send(DataEvent::Bytes(Bytes::from_static(b"x"))).unwrap();
        });
        let started = std::time::Instant::now();
        let event = stream.recv_within(Duration::from_secs(10));
        assert!(matches!(event, Some(DataEvent::Bytes(bytes)) if &bytes[..] == b"x"));
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "it did not wake for the event"
        );

        sender.join().unwrap();
        // The sender is gone, so the stream is over and there is no wait.
        assert!(stream.recv_within(Duration::from_secs(10)).is_none());
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "it waited for a stream that is over"
        );
    }
}
