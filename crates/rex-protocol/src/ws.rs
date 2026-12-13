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
}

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
    request.headers_mut().insert(
        "Sec-WebSocket-Protocol",
        HeaderValue::from_str(subprotocol).expect("subprotocol is a valid header value"),
    );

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
            let (ws, response) = tokio_tungstenite::connect_async(request)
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
