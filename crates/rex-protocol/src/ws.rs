//! Opens WebSockets to an [`Endpoint`], hiding the transport.

use std::pin::Pin;
use std::sync::Once;

use futures_util::{Sink, Stream, StreamExt};
use tokio::net::UnixStream;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::HeaderValue;
use tokio_tungstenite::tungstenite::{Error as WsError, Message};

use crate::endpoint::Endpoint;

pub(crate) type WsSink = Pin<Box<dyn Sink<Message, Error = WsError> + Send>>;
pub(crate) type WsSource = Pin<Box<dyn Stream<Item = Result<Message, WsError>> + Send>>;

#[derive(Debug, thiserror::Error)]
pub enum ConnectError {
    #[error("connecting to {endpoint}: {source}")]
    Io {
        endpoint: String,
        #[source]
        source: std::io::Error,
    },
    #[error("WebSocket handshake with {endpoint}: {source}")]
    Handshake {
        endpoint: String,
        #[source]
        source: Box<WsError>,
    },
    #[error("the server did not accept the `{0}` subprotocol")]
    Subprotocol(String),
    #[error("the account in {0} has characters an address can't carry")]
    Account(String),
}

/// What comes before the account's name in the subprotocol that asks a
/// login server for an account.
const ACCOUNT_SUBPROTOCOL_PREFIX: &str = "rex.as.";

fn install_crypto_provider() {
    static INSTALL: Once = Once::new();
    INSTALL.call_once(|| {
        // Fails only when the application already installed one, which is fine.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}

/// Opens a WebSocket at `path` on the server, asking for `subprotocol`.
pub(crate) async fn connect(
    endpoint: &Endpoint,
    path: &str,
    subprotocol: &str,
) -> Result<(WsSink, WsSource), ConnectError> {
    let handshake_error = |source: WsError| ConnectError::Handshake {
        endpoint: endpoint.to_string(),
        source: Box::new(source),
    };

    let mut request = endpoint.ws_url(path).into_client_request().map_err(handshake_error)?;
    // A login server takes the account to connect as from a second
    // subprotocol, `rex.as.` and the account's name.
    let offered = match endpoint.account() {
        Some(account) => format!("{subprotocol},{ACCOUNT_SUBPROTOCOL_PREFIX}{account}"),
        None => subprotocol.to_owned(),
    };
    let offered = HeaderValue::from_str(&offered).map_err(|_| ConnectError::Account(endpoint.to_string()))?;
    request.headers_mut().insert("Sec-WebSocket-Protocol", offered);

    let (sink, source, accepted) = match endpoint {
        Endpoint::Unix(socket) => {
            let stream = UnixStream::connect(socket).await.map_err(|source| ConnectError::Io {
                endpoint: endpoint.to_string(),
                source,
            })?;
            let (ws, response) = tokio_tungstenite::client_async(request, stream)
                .await
                .map_err(handshake_error)?;
            let accepted = accepted_subprotocol(response.headers());
            let (sink, source) = ws.split();
            (Box::pin(sink) as WsSink, Box::pin(source) as WsSource, accepted)
        }
        Endpoint::Url(_) => {
            install_crypto_provider();
            // Without Nagle's algorithm: it holds a key back until the server
            // has acknowledged the one before, which takes a round trip.
            let (ws, response) = tokio_tungstenite::connect_async_with_config(request, None, true)
                .await
                .map_err(handshake_error)?;
            let accepted = accepted_subprotocol(response.headers());
            let (sink, source) = ws.split();
            (Box::pin(sink) as WsSink, Box::pin(source) as WsSource, accepted)
        }
    };

    if accepted.as_deref() != Some(subprotocol) {
        return Err(ConnectError::Subprotocol(subprotocol.to_owned()));
    }
    Ok((sink, source))
}

fn accepted_subprotocol(headers: &tokio_tungstenite::tungstenite::http::HeaderMap) -> Option<String> {
    headers
        .get("Sec-WebSocket-Protocol")
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    use super::*;

    /// Answers one connection as a server that takes the first subprotocol,
    /// and returns the request it got.
    async fn serve_once(listener: TcpListener) -> String {
        let (mut stream, _) = listener.accept().await.unwrap();
        let mut request = Vec::new();
        let mut buffer = [0u8; 1024];
        while !request.windows(4).any(|window| window == b"\r\n\r\n") {
            let read = stream.read(&mut buffer).await.unwrap();
            if read == 0 {
                break;
            }
            request.extend_from_slice(&buffer[..read]);
        }
        let request = String::from_utf8_lossy(&request).into_owned();
        let key = request
            .lines()
            .find_map(|line| {
                line.to_ascii_lowercase()
                    .starts_with("sec-websocket-key:")
                    .then(|| line[18..].trim().to_owned())
            })
            .unwrap();
        let accept = tokio_tungstenite::tungstenite::handshake::derive_accept_key(key.as_bytes());
        let response = format!(
            "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\
             Sec-WebSocket-Accept: {accept}\r\nSec-WebSocket-Protocol: rex.control.v1\r\n\r\n"
        );
        stream.write_all(response.as_bytes()).await.unwrap();
        request
    }

    fn offered(request: &str) -> String {
        request
            .lines()
            .find_map(|line| {
                line.to_ascii_lowercase()
                    .starts_with("sec-websocket-protocol:")
                    .then(|| line[23..].trim().to_owned())
            })
            .unwrap()
    }

    #[tokio::test]
    async fn asks_a_login_server_for_the_account_in_the_address() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(serve_once(listener));
        let endpoint = Endpoint::parse(&format!("http://alice@127.0.0.1:{port}")).unwrap();
        let _connection = connect(&endpoint, "/api/control", "rex.control.v1").await.unwrap();
        let request = server.await.unwrap();
        assert_eq!(offered(&request), "rex.control.v1,rex.as.alice");
        assert!(request.starts_with("GET /api/control "));
        assert!(!request.contains("alice@"), "the account went out in the address");
    }

    #[tokio::test]
    async fn offers_one_subprotocol_without_an_account() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(serve_once(listener));
        let endpoint = Endpoint::parse(&format!("http://127.0.0.1:{port}")).unwrap();
        let _connection = connect(&endpoint, "/api/control", "rex.control.v1").await.unwrap();
        assert_eq!(offered(&server.await.unwrap()), "rex.control.v1");
    }
}
