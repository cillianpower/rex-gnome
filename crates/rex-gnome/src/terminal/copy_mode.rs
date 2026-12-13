//! Copy mode: moving a cursor through the screen and its history with the
//! keyboard, and selecting text with it, as in tmux, Vim, and Rex for Mac.
//!
//! The motions are pure functions over the rows' text, so they can be
//! tested without a terminal. The widget keeps the state and draws the
//! cursor.

use ghostty_vt::{ScreenPoint, Scroll, Terminal};

/// How a selection grows from its anchor to the cursor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectKind {
    Char,
    Line,
    Block,
}

impl SelectKind {
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "char" => Some(Self::Char),
            "line" => Some(Self::Line),
            "block" => Some(Self::Block),
            _ => None,
        }
    }
}

/// A search for a character in the cursor's line, as with `f` or `t`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FindChar {
    pub forward: bool,
    /// Whether to stop one cell short of the character.
    pub till: bool,
}

#[derive(Clone, Debug)]
pub struct CopyMode {
    pub cursor: ScreenPoint,
    /// Where the selection started, and how it grows.
    pub selection: Option<(ScreenPoint, SelectKind)>,
    /// The digits typed before a motion.
    pub count: u32,
    /// The column to keep while moving up and down.
    pub goal_x: u16,
    /// A character search waiting for its character.
    pub pending_find: Option<FindChar>,
    pub last_find: Option<(char, FindChar)>,
    /// The first visible row when copy mode began, to return to.
    pub saved_offset: u64,
    pub was_at_bottom: bool,
}

/// The kind of a character, for word motions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Class {
    Space,
    Word,
    Punct,
}

fn class(text: &str, big: bool) -> Class {
    match text.chars().next() {
        None => Class::Space,
        Some(c) if c.is_whitespace() => Class::Space,
        Some(_) if big => Class::Word,
        Some(c) if c.is_alphanumeric() || c == '_' => Class::Word,
        Some(_) => Class::Punct,
    }
}

/// Reads rows of the screen and its history.
pub trait Rows {
    fn total(&self) -> u32;
    fn cols(&self) -> u16;
    fn cells(&self, y: u32) -> Vec<String>;
}

impl Rows for Terminal {
    fn total(&self) -> u32 {
        u32::try_from(self.scrollbar().total).unwrap_or(u32::MAX)
    }

    fn cols(&self) -> u16 {
        Terminal::cols(self)
    }

    fn cells(&self, y: u32) -> Vec<String> {
        self.row_cells(y)
    }
}

/// The class of a cell. A row's end counts as space, so that words don't
/// run on from one row to the next.
fn class_at(rows: &impl Rows, point: ScreenPoint, big: bool) -> Class {
    rows.cells(point.y)
        .get(usize::from(point.x))
        .map_or(Class::Space, |text| class(text, big))
}

fn next_point(rows: &impl Rows, point: ScreenPoint) -> Option<ScreenPoint> {
    if point.x + 1 < rows.cols() {
        Some(ScreenPoint {
            x: point.x + 1,
            ..point
        })
    } else if point.y + 1 < rows.total() {
        Some(ScreenPoint { x: 0, y: point.y + 1 })
    } else {
        None
    }
}

fn previous_point(rows: &impl Rows, point: ScreenPoint) -> Option<ScreenPoint> {
    if point.x > 0 {
        Some(ScreenPoint {
            x: point.x - 1,
            ..point
        })
    } else if point.y > 0 {
        Some(ScreenPoint {
            x: rows.cols().saturating_sub(1),
            y: point.y - 1,
        })
    } else {
        None
    }
}

/// The start of the next word, as `w` moves.
pub fn word_forward(rows: &impl Rows, from: ScreenPoint, big: bool) -> ScreenPoint {
    let start = class_at(rows, from, big);
    let mut point = from;
    // Leave the word the cursor is on.
    while start != Class::Space && class_at(rows, point, big) == start {
        match next_point(rows, point) {
            Some(next) => point = next,
            None => return point,
        }
        if point.x == 0 {
            break;
        }
    }
    // Then the space after it.
    while class_at(rows, point, big) == Class::Space {
        match next_point(rows, point) {
            Some(next) => point = next,
            None => return point,
        }
    }
    point
}

/// The start of this word or the one before, as `b` moves.
pub fn word_backward(rows: &impl Rows, from: ScreenPoint, big: bool) -> ScreenPoint {
    let mut point = match previous_point(rows, from) {
        Some(point) => point,
        None => return from,
    };
    while class_at(rows, point, big) == Class::Space {
        match previous_point(rows, point) {
            Some(previous) => point = previous,
            None => return point,
        }
    }
    let word = class_at(rows, point, big);
    while point.x > 0 {
        let previous = ScreenPoint {
            x: point.x - 1,
            ..point
        };
        if class_at(rows, previous, big) != word {
            break;
        }
        point = previous;
    }
    point
}

/// The end of this word or the next, as `e` moves.
pub fn word_end(rows: &impl Rows, from: ScreenPoint, big: bool) -> ScreenPoint {
    let mut point = match next_point(rows, from) {
        Some(point) => point,
        None => return from,
    };
    while class_at(rows, point, big) == Class::Space {
        match next_point(rows, point) {
            Some(next) => point = next,
            None => return point,
        }
    }
    let word = class_at(rows, point, big);
    while point.x + 1 < rows.cols() {
        let next = ScreenPoint {
            x: point.x + 1,
            ..point
        };
        if class_at(rows, next, big) != word {
            break;
        }
        point = next;
    }
    point
}

/// The last column of a row that holds text, or 0.
pub fn line_end(rows: &impl Rows, y: u32) -> u16 {
    let cells = rows.cells(y);
    cells
        .iter()
        .rposition(|text| !text.is_empty() && text != " ")
        .and_then(|x| u16::try_from(x).ok())
        .unwrap_or(0)
}

/// The first column of a row that holds something other than space.
pub fn first_non_blank(rows: &impl Rows, y: u32) -> u16 {
    rows.cells(y)
        .iter()
        .position(|text| !text.is_empty() && text != " ")
        .and_then(|x| u16::try_from(x).ok())
        .unwrap_or(0)
}

fn is_blank_row(rows: &impl Rows, y: u32) -> bool {
    rows.cells(y).iter().all(|text| text.is_empty() || text == " ")
}

/// The next blank row after a paragraph, or before one with `backward`.
pub fn paragraph(rows: &impl Rows, from: u32, backward: bool) -> u32 {
    let last = rows.total().saturating_sub(1);
    let mut y = from;
    // Leave the blank rows the cursor is in, then the paragraph.
    let step = |y: u32| {
        if backward {
            y.checked_sub(1)
        } else {
            (y < last).then_some(y + 1)
        }
    };
    while is_blank_row(rows, y) {
        match step(y) {
            Some(next) => y = next,
            None => return y,
        }
    }
    while !is_blank_row(rows, y) {
        match step(y) {
            Some(next) => y = next,
            None => return y,
        }
    }
    y
}

/// Where a character search lands in the cursor's row, if the row has the
/// character.
pub fn find_char(rows: &impl Rows, from: ScreenPoint, target: char, find: FindChar) -> Option<ScreenPoint> {
    let cells = rows.cells(from.y);
    let matches = |x: usize| cells.get(x).is_some_and(|text| text.starts_with(target));
    let x = usize::from(from.x);
    let found = if find.forward {
        // A till search that is already one short starts past the match.
        let start = x + if find.till { 2 } else { 1 };
        (start..cells.len()).find(|&x| matches(x))?
    } else {
        let end = x.checked_sub(if find.till { 1 } else { 0 })?;
        (0..end).rev().find(|&x| matches(x))?
    };
    let x = match (find.till, find.forward) {
        (false, _) => found,
        (true, true) => found - 1,
        (true, false) => found + 1,
    };
    Some(ScreenPoint {
        x: u16::try_from(x).ok()?,
        y: from.y,
    })
}

/// The corners of a selection, as `select_range` takes them.
pub fn selection_range(
    anchor: ScreenPoint,
    cursor: ScreenPoint,
    kind: SelectKind,
    cols: u16,
) -> (ScreenPoint, ScreenPoint, bool) {
    let (first, last) = if anchor <= cursor {
        (anchor, cursor)
    } else {
        (cursor, anchor)
    };
    match kind {
        SelectKind::Char => (first, last, false),
        SelectKind::Line => (
            ScreenPoint { x: 0, y: first.y },
            ScreenPoint {
                x: cols.saturating_sub(1),
                y: last.y,
            },
            false,
        ),
        SelectKind::Block => (
            ScreenPoint {
                x: anchor.x.min(cursor.x),
                y: first.y,
            },
            ScreenPoint {
                x: anchor.x.max(cursor.x),
                y: last.y,
            },
            true,
        ),
    }
}

impl CopyMode {
    pub fn new(terminal: &Terminal) -> Self {
        let bar = terminal.scrollbar();
        let at_bottom = terminal.viewport_at_bottom();
        // Start at the terminal's cursor, or in the middle of the view when
        // the history is showing.
        let cursor = if at_bottom {
            terminal.cursor_point()
        } else {
            ScreenPoint {
                x: 0,
                y: u32::try_from(bar.offset + bar.len / 2).unwrap_or(0),
            }
        };
        Self {
            cursor,
            selection: None,
            count: 0,
            goal_x: cursor.x,
            pending_find: None,
            last_find: None,
            saved_offset: bar.offset,
            was_at_bottom: at_bottom,
        }
    }

    /// Takes the count typed so far, or `given`, or 1.
    pub fn take_count(&mut self, given: Option<u32>) -> u32 {
        let typed = std::mem::take(&mut self.count);
        given.unwrap_or(if typed == 0 { 1 } else { typed }).max(1)
    }

    /// Moves the cursor. Returns false for a motion it doesn't know.
    pub fn apply(&mut self, terminal: &mut Terminal, to: &str, count: u32) -> bool {
        let bar = terminal.scrollbar();
        let rows = u32::try_from(bar.len).unwrap_or(1).max(1);
        let total = Rows::total(terminal).max(1);
        let last = total - 1;
        let top = u32::try_from(bar.offset).unwrap_or(0);
        let cols = terminal.cols();
        let mut cursor = self.cursor;
        let mut keep_goal = false;
        for _ in 0..count {
            match to {
                "left" => cursor.x = cursor.x.saturating_sub(1),
                "right" => cursor.x = (cursor.x + 1).min(cols.saturating_sub(1)),
                "up" => {
                    cursor.y = cursor.y.saturating_sub(1);
                    keep_goal = true;
                }
                "down" => {
                    cursor.y = (cursor.y + 1).min(last);
                    keep_goal = true;
                }
                "word_forward" => cursor = word_forward(terminal, cursor, false),
                "word_backward" => cursor = word_backward(terminal, cursor, false),
                "word_end" => cursor = word_end(terminal, cursor, false),
                "big_word_forward" => cursor = word_forward(terminal, cursor, true),
                "big_word_backward" => cursor = word_backward(terminal, cursor, true),
                "big_word_end" => cursor = word_end(terminal, cursor, true),
                "line_start" => cursor.x = 0,
                "line_first_non_blank" => cursor.x = first_non_blank(terminal, cursor.y),
                "line_end" => cursor.x = line_end(terminal, cursor.y),
                "screen_top" => cursor.y = top,
                "screen_middle" => cursor.y = (top + rows / 2).min(last),
                "screen_bottom" => cursor.y = (top + rows - 1).min(last),
                "half_page_up" => cursor.y = cursor.y.saturating_sub(rows / 2),
                "half_page_down" => cursor.y = (cursor.y + rows / 2).min(last),
                "page_up" => cursor.y = cursor.y.saturating_sub(rows),
                "page_down" => cursor.y = (cursor.y + rows).min(last),
                "scroll_up" => {
                    terminal.scroll(Scroll::Delta(-1));
                    keep_goal = true;
                }
                "scroll_down" => {
                    terminal.scroll(Scroll::Delta(1));
                    keep_goal = true;
                }
                "history_top" => cursor = ScreenPoint { x: 0, y: 0 },
                "history_bottom" => cursor = ScreenPoint { x: 0, y: last },
                "paragraph_backward" => cursor.y = paragraph(terminal, cursor.y, true),
                "paragraph_forward" => cursor.y = paragraph(terminal, cursor.y, false),
                _ => return false,
            }
        }
        if keep_goal {
            cursor.x = self.goal_x.min(cols.saturating_sub(1));
        } else {
            self.goal_x = cursor.x;
        }
        // Scrolling the view keeps the cursor in it.
        if matches!(to, "scroll_up" | "scroll_down") {
            let bar = terminal.scrollbar();
            let top = u32::try_from(bar.offset).unwrap_or(0);
            cursor.y = cursor.y.clamp(top, top + rows - 1);
        }
        self.cursor = cursor;
        true
    }

    /// Keeps the cursor in view, and the selection up to date.
    pub fn sync(&self, terminal: &mut Terminal) {
        let bar = terminal.scrollbar();
        let rows = bar.len.max(1);
        let y = u64::from(self.cursor.y);
        if y < bar.offset {
            terminal.scroll(Scroll::Row(self.cursor.y as usize));
        } else if y >= bar.offset + rows {
            terminal.scroll(Scroll::Row((y + 1 - rows) as usize));
        }
        match self.selection {
            Some((anchor, kind)) => {
                let (start, end, rectangle) = selection_range(anchor, self.cursor, kind, terminal.cols());
                terminal.select_range(start, end, rectangle);
            }
            None => terminal.clear_selection(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Text(Vec<&'static str>);

    impl Rows for Text {
        fn total(&self) -> u32 {
            self.0.len() as u32
        }

        fn cols(&self) -> u16 {
            12
        }

        fn cells(&self, y: u32) -> Vec<String> {
            let line = self.0.get(y as usize).copied().unwrap_or_default();
            let mut cells: Vec<String> = line.chars().map(String::from).collect();
            cells.resize(12, String::new());
            cells
        }
    }

    fn at(x: u16, y: u32) -> ScreenPoint {
        ScreenPoint { x, y }
    }

    #[test]
    fn moves_by_words() {
        let text = Text(vec!["foo.bar baz", "", "  qux"]);
        assert_eq!(word_forward(&text, at(0, 0), false), at(3, 0));
        assert_eq!(word_forward(&text, at(3, 0), false), at(4, 0));
        assert_eq!(word_forward(&text, at(0, 0), true), at(8, 0));
        // A word at the row's end goes on to the next row with text.
        assert_eq!(word_forward(&text, at(8, 0), false), at(2, 2));
        assert_eq!(word_backward(&text, at(2, 2), false), at(8, 0));
        assert_eq!(word_backward(&text, at(6, 0), false), at(4, 0));
        assert_eq!(word_backward(&text, at(6, 0), true), at(0, 0));
        assert_eq!(word_end(&text, at(0, 0), false), at(2, 0));
        assert_eq!(word_end(&text, at(0, 0), true), at(6, 0));
    }

    #[test]
    fn finds_line_edges_paragraphs_and_characters() {
        let text = Text(vec!["  ab cd", "ef", "", "gh", ""]);
        assert_eq!(first_non_blank(&text, 0), 2);
        assert_eq!(line_end(&text, 0), 6);
        assert_eq!(paragraph(&text, 0, false), 2);
        assert_eq!(paragraph(&text, 3, true), 2);
        let forward = FindChar {
            forward: true,
            till: false,
        };
        let till = FindChar {
            forward: true,
            till: true,
        };
        let back = FindChar {
            forward: false,
            till: false,
        };
        assert_eq!(find_char(&text, at(0, 0), 'c', forward), Some(at(5, 0)));
        assert_eq!(find_char(&text, at(0, 0), 'c', till), Some(at(4, 0)));
        assert_eq!(find_char(&text, at(6, 0), 'a', back), Some(at(2, 0)));
        assert_eq!(find_char(&text, at(0, 0), 'z', forward), None);
    }

    #[test]
    fn orders_a_selection_from_either_end() {
        let (start, end, rectangle) = selection_range(at(5, 3), at(2, 1), SelectKind::Char, 80);
        assert_eq!((start, end, rectangle), (at(2, 1), at(5, 3), false));
        let (start, end, _) = selection_range(at(5, 3), at(2, 1), SelectKind::Line, 80);
        assert_eq!((start, end), (at(0, 1), at(79, 3)));
        let (start, end, rectangle) = selection_range(at(2, 3), at(5, 1), SelectKind::Block, 80);
        assert_eq!((start, end, rectangle), (at(2, 1), at(5, 3), true));
    }
}
