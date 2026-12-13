//! Finding URLs in a terminal's text, for opening them with Ctrl+click and
//! listing them.

const SCHEMES: &[&str] = &["https://", "http://", "file://", "ftp://", "ssh://", "mailto:"];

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
    fn keeps_balanced_parentheses() {
        let line = cells("https://en.wikipedia.org/wiki/Rust_(language) ok");
        assert_eq!(urls(&line)[0].2, "https://en.wikipedia.org/wiki/Rust_(language)");
        assert!(urls(&cells("https:// alone")).is_empty());
    }
}
