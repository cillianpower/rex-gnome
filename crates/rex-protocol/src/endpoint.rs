//! Where a Rex server listens.

use std::fmt;
use std::path::PathBuf;

use url::Url;

/// The port a Rex server listens on when its address names none.
pub const DEFAULT_PORT: u16 = 7297;

/// The address of a Rex server.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Endpoint {
    /// A Unix socket on this machine.
    Unix(PathBuf),
    /// A server reached over the network, as `http(s)://host[:port]`.
    Url(Url),
}

#[derive(Debug, thiserror::Error)]
pub enum EndpointError {
    #[error("unsupported endpoint scheme `{0}`")]
    UnsupportedScheme(String),
    #[error("invalid endpoint: {0}")]
    Invalid(#[from] url::ParseError),
    #[error("endpoint is empty")]
    Empty,
}

impl Endpoint {
    /// Parses an endpoint as `rex server status` and the host list write it:
    /// `unix:///path`, an absolute path, an `http`, `https`, `ws`, or `wss`
    /// URL, or a bare host name, which means HTTPS.
    pub fn parse(value: &str) -> Result<Self, EndpointError> {
        let value = value.trim();
        if value.is_empty() {
            return Err(EndpointError::Empty);
        }
        if value.starts_with('/') {
            return Ok(Self::Unix(PathBuf::from(value)));
        }
        if let Some(path) = value.strip_prefix("unix://") {
            return Ok(Self::Unix(PathBuf::from(path)));
        }
        // A host name with no scheme, such as studio.example.ts.net.
        let with_scheme;
        let value = if value.contains("://") {
            value
        } else {
            with_scheme = format!("https://{value}");
            &with_scheme
        };
        let mut url = Url::parse(value)?;
        let scheme = match url.scheme() {
            "http" | "ws" => "http",
            "https" | "wss" => "https",
            other => return Err(EndpointError::UnsupportedScheme(other.to_owned())),
        };
        // `set_scheme` refuses some changes between special schemes, so
        // rebuild the URL when the scheme differs.
        if url.scheme() != scheme {
            let rest = &value[url.scheme().len()..];
            url = Url::parse(&format!("{scheme}{rest}"))?;
        }
        url.set_path("");
        url.set_query(None);
        url.set_fragment(None);
        Ok(Self::Url(url))
    }

    /// The addresses to try for what a person typed, in order. An address
    /// with a scheme is the only one. A bare host name tries HTTPS on port
    /// 443, then HTTPS on port 7297, then HTTP on port 7297, as the `rex`
    /// command does. A bare host name with a port tries HTTPS, then HTTP.
    pub fn candidates(value: &str) -> Result<Vec<Self>, EndpointError> {
        let value = value.trim();
        if value.is_empty() {
            return Err(EndpointError::Empty);
        }
        if value.starts_with('/') || value.contains("://") {
            return Self::parse(value).map(|endpoint| vec![endpoint]);
        }
        let secure = Self::parse(&format!("https://{value}"))?;
        let Self::Url(url) = &secure else {
            return Ok(vec![secure]);
        };
        let with = |scheme: &str, port: u16| {
            // The user name before the host names an account, and stays.
            let user = match url.username() {
                "" => String::new(),
                user => format!("{user}@"),
            };
            let host = url.host_str().unwrap_or_default();
            Self::parse(&format!("{scheme}://{user}{host}:{port}"))
        };
        match url.port() {
            Some(port) => Ok(vec![secure.clone(), with("http", port)?]),
            None => Ok(vec![
                secure.clone(),
                with("https", DEFAULT_PORT)?,
                with("http", DEFAULT_PORT)?,
            ]),
        }
    }

    /// The account to ask a login server for: the user name before the
    /// host, as in `https://root@build.example.ts.net`.
    pub fn account(&self) -> Option<&str> {
        match self {
            Self::Url(url) if !url.username().is_empty() => Some(url.username()),
            _ => None,
        }
    }

    /// The local server: `$REX_SERVER` if set, else the default socket of the
    /// personal server under `$XDG_RUNTIME_DIR`.
    pub fn local() -> Option<Self> {
        if let Ok(value) = std::env::var("REX_SERVER")
            && let Ok(endpoint) = Self::parse(&value)
        {
            return Some(endpoint);
        }
        let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR")?;
        Some(Self::Unix(PathBuf::from(runtime_dir).join("rex/server.sock")))
    }

    /// Whether this endpoint is a socket on this machine.
    pub fn is_local(&self) -> bool {
        matches!(self, Self::Unix(_))
    }

    /// The WebSocket URL for `path`, such as `/api/control`.
    pub(crate) fn ws_url(&self, path: &str) -> String {
        match self {
            // Over a Unix socket any host name works.
            Self::Unix(_) => format!("ws://localhost{path}"),
            Self::Url(url) => {
                let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
                let host = url.host_str().unwrap_or("localhost");
                match url.port() {
                    Some(port) => format!("{scheme}://{host}:{port}{path}"),
                    None => format!("{scheme}://{host}{path}"),
                }
            }
        }
    }
}

impl fmt::Display for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unix(path) => write!(f, "unix://{}", path.display()),
            Self::Url(url) => write!(f, "{}", url.as_str().trim_end_matches('/')),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_unix_forms() {
        let expected = Endpoint::Unix(PathBuf::from("/run/user/1000/rex/server.sock"));
        assert_eq!(
            Endpoint::parse("unix:///run/user/1000/rex/server.sock").unwrap(),
            expected
        );
        assert_eq!(Endpoint::parse("/run/user/1000/rex/server.sock").unwrap(), expected);
        assert_eq!(expected.ws_url("/api/control"), "ws://localhost/api/control");
        assert_eq!(expected.to_string(), "unix:///run/user/1000/rex/server.sock");
    }

    #[test]
    fn parses_urls() {
        let endpoint = Endpoint::parse("https://rex.example.ts.net").unwrap();
        assert_eq!(endpoint.ws_url("/api/data"), "wss://rex.example.ts.net/api/data");
        assert_eq!(endpoint.to_string(), "https://rex.example.ts.net");

        let endpoint = Endpoint::parse("ws://127.0.0.1:7700/ignored?x=1").unwrap();
        assert_eq!(endpoint.ws_url("/api/control"), "ws://127.0.0.1:7700/api/control");

        let endpoint = Endpoint::parse("studio.example.ts.net").unwrap();
        assert_eq!(endpoint.ws_url("/api/data"), "wss://studio.example.ts.net/api/data");
        let endpoint = Endpoint::parse("studio.example.ts.net:8443").unwrap();
        assert_eq!(
            endpoint.ws_url("/api/data"),
            "wss://studio.example.ts.net:8443/api/data"
        );

        assert!(matches!(
            Endpoint::parse("ssh://devbox"),
            Err(EndpointError::UnsupportedScheme(_))
        ));
        assert!(matches!(Endpoint::parse("  "), Err(EndpointError::Empty)));
    }

    #[test]
    fn a_bare_host_name_stands_for_several_addresses() {
        let all = |value: &str| -> Vec<String> {
            Endpoint::candidates(value)
                .unwrap()
                .iter()
                .map(ToString::to_string)
                .collect()
        };
        assert_eq!(
            all("build.example.ts.net"),
            [
                "https://build.example.ts.net",
                "https://build.example.ts.net:7297",
                "http://build.example.ts.net:7297"
            ]
        );
        assert_eq!(all("10.0.0.5:9000"), ["https://10.0.0.5:9000", "http://10.0.0.5:9000"]);
        assert_eq!(all("http://10.0.0.5:7297"), ["http://10.0.0.5:7297"]);
        assert_eq!(all("/run/rex/server.sock"), ["unix:///run/rex/server.sock"]);
        assert_eq!(
            all("root@build.example.ts.net")[2],
            "http://root@build.example.ts.net:7297"
        );
    }

    #[test]
    fn keeps_the_account_out_of_the_websocket_address() {
        let account = Endpoint::parse("https://root@build.example.ts.net").unwrap();
        assert_eq!(account.account(), Some("root"));
        assert_eq!(account.ws_url("/api/control"), "wss://build.example.ts.net/api/control");
        assert_eq!(Endpoint::parse("https://build.example.ts.net").unwrap().account(), None);
        assert_eq!(Endpoint::parse("/run/rex/server.sock").unwrap().account(), None);
    }
}
