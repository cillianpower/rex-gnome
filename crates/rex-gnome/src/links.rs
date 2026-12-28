//! Finding URLs in a terminal's text, for opening them with Ctrl+click and
//! listing them, and reading the `rex://` links that the app opens itself.

const SCHEMES: &[&str] = &[
    "https://", "http://", "file://", "ftp://", "ssh://", "rex://", "mailto:",
];

/// What a `rex://` link asks the app to do. Rex for Mac opens the same links.
#[derive(Clone, Debug, PartialEq)]
pub enum RexLink {
    /// `rex://session/ID`, which can name a tab and a pane of the session
    /// with `window_id` and `block_id`. The link does not name a host.
    Session {
        session_id: String,
        window_id: Option<String>,
        block_id: Option<String>,
    },
    /// `rex://settings`, with the name of a section after it or not.
    Settings(Option<String>),
    /// `rex://pair`, which pairs a device with a server.
    Pair,
    /// A link that asks for nothing the app knows.
    Other,
}

impl RexLink {
    /// Reads a link. A link with another scheme is not one of these.
    pub fn parse(url: &str) -> Option<Self> {
        let scheme = url.get(..6)?;
        if !scheme.eq_ignore_ascii_case("rex://") {
            return None;
        }
        let rest = url[6..].split('#').next().unwrap_or_default();
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let mut parts = path.split('/').filter(|part| !part.is_empty()).map(percent_decode);
        let argument = |name: &str| {
            query
                .split('&')
                .filter_map(|pair| pair.split_once('='))
                .find(|(key, value)| *key == name && !value.is_empty())
                .map(|(_, value)| percent_decode(value))
        };
        Some(match (parts.next().as_deref(), parts.next()) {
            (Some("session"), Some(session_id)) => Self::Session {
                session_id,
                window_id: argument("window_id"),
                block_id: argument("block_id"),
            },
            (Some("settings"), section) => Self::Settings(section),
            (Some("pair"), _) => Self::Pair,
            _ => Self::Other,
        })
    }
}

/// Turns each `%XX` of a part of a URL back into its byte.
pub(crate) fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let byte = text
            .get(index + 1..index + 3)
            .filter(|_| bytes[index] == b'%')
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match byte {
            Some(byte) => {
                decoded.push(byte);
                index += 3;
            }
            None => {
                decoded.push(bytes[index]);
                index += 1;
            }
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

/// The characters that end a URL in running text.
fn ends_url(c: char) -> bool {
    c.is_whitespace() || matches!(c, '<' | '>' | '"' | '\'' | '`' | '|' | '{' | '}' | '^' | '\\')
}

/// The URLs in a line, with the column each starts and ends at, both
/// included. `cells` holds one string per column, as `row_cells` gives.
pub fn urls(cells: &[String]) -> Vec<(usize, usize, String)> {
    // One character per column, so that string positions are columns.
    let line: Vec<char> = cells.iter().map(|cell| cell.chars().next().unwrap_or(' ')).collect();
    let mut found = Vec::new();
    let mut column = 0;
    while column < line.len() {
        let rest: String = line[column..].iter().collect();
        let Some(scheme) = SCHEMES.iter().find(|scheme| rest.starts_with(*scheme)) else {
            column += 1;
            continue;
        };
        // A scheme glued to a word, as in "xhttp://", isn't a URL's start.
        if column > 0 && line[column - 1].is_alphanumeric() {
            column += 1;
            continue;
        }
        let mut end = column + scheme.chars().count();
        while end < line.len() && !ends_url(line[end]) {
            end += 1;
        }
        // Leave off punctuation that ends a sentence, and a closing
        // parenthesis that has no opening one in the URL.
        while end > column {
            let last = line[end - 1];
            let opens = line[column..end].iter().filter(|&&c| c == '(').count();
            let closes = line[column..end].iter().filter(|&&c| c == ')').count();
            if matches!(last, '.' | ',' | ';' | ':' | '!' | '?' | ']') || (last == ')' && closes > opens) {
                end -= 1;
            } else {
                break;
            }
        }
        let url: String = line[column..end].iter().collect();
        if url.chars().count() > scheme.chars().count() {
            found.push((column, end - 1, url));
        }
        column = end.max(column + 1);
    }
    found
}

/// The URL that covers a column of a line.
pub fn url_in_row(cells: &[String], column: usize) -> Option<String> {
    urls(cells)
        .into_iter()
        .find(|(start, end, _)| (*start..=*end).contains(&column))
        .map(|(_, _, url)| url)
}

/// The URL that starts at a column of a line.
pub fn url_starting_at(cells: &[String], column: usize) -> Option<String> {
    urls(cells)
        .into_iter()
        .find(|(start, _, _)| *start == column)
        .map(|(_, _, url)| url)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cells(line: &str) -> Vec<String> {
        line.chars().map(String::from).collect()
    }

    #[test]
    fn finds_urls_in_text() {
        let line = cells("see https://example.com/a?b=1. and (http://x.io/y) or xhttp://no");
        let found = urls(&line);
        assert_eq!(found[0], (4, 28, "https://example.com/a?b=1".to_owned()));
        assert_eq!(found[1].2, "http://x.io/y");
        assert_eq!(found.len(), 2);
        assert_eq!(url_in_row(&line, 10).as_deref(), Some("https://example.com/a?b=1"));
        assert_eq!(url_in_row(&line, 1), None);
        assert_eq!(url_starting_at(&line, 4).as_deref(), Some("https://example.com/a?b=1"));
    }

    #[test]
    fn reads_rex_links() {
        let session = |session_id: &str, window_id: Option<&str>, block_id: Option<&str>| RexLink::Session {
            session_id: session_id.to_owned(),
            window_id: window_id.map(str::to_owned),
            block_id: block_id.map(str::to_owned),
        };
        assert_eq!(
            RexLink::parse("rex://session/session:0123"),
            Some(session("session:0123", None, None))
        );
        assert_eq!(
            RexLink::parse("REX://session/session%3A0123?block_id=block:b&window_id=window%3Aa&x=1#top"),
            Some(session("session:0123", Some("window:a"), Some("block:b")))
        );
        assert_eq!(
            RexLink::parse("rex://session/s?window_id="),
            Some(session("s", None, None))
        );
        assert_eq!(RexLink::parse("rex://session/"), Some(RexLink::Other));
        assert_eq!(RexLink::parse("rex://settings"), Some(RexLink::Settings(None)));
        assert_eq!(
            RexLink::parse("rex://settings/server"),
            Some(RexLink::Settings(Some("server".to_owned())))
        );
        assert_eq!(RexLink::parse("rex://pair?a=rx&n=studio&t=x"), Some(RexLink::Pair));
        assert_eq!(RexLink::parse("rex://"), Some(RexLink::Other));
        assert_eq!(RexLink::parse("rex://what/ever"), Some(RexLink::Other));
        assert_eq!(RexLink::parse("https://example.com/session/x"), None);
        assert_eq!(RexLink::parse("rex"), None);
        assert_eq!(percent_decode("50%25 %zz %4"), "50% %zz %4");
    }

    #[test]
    fn keeps_balanced_parentheses() {
        let line = cells("https://en.wikipedia.org/wiki/Rust_(language) ok");
        assert_eq!(urls(&line)[0].2, "https://en.wikipedia.org/wiki/Rust_(language)");
        assert!(urls(&cells("https:// alone")).is_empty());
    }
}
