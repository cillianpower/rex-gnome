use ghostty_vt::{
    CursorStyle, Dirty, Geometry, Highlight, Pointer, RenderState, Rgb, ScreenPoint, Scroll, Style, Terminal,
    Underline, Wide, default_palette,
};

/// A snapshot of a shell that ran `printf '\033[1;31mred\033[0m plain\n'`,
/// captured from a Rex 1.0.1 server with the rex-protocol `probe` example.
const SHELL_SNAPSHOT: &[u8] = include_bytes!("fixtures/shell.ghostsnp");

struct CellInfo {
    text: String,
    style: Style,
    foreground: Option<Rgb>,
    background: Option<Rgb>,
    wide: Wide,
}

fn frame(terminal: &mut Terminal) -> (RenderState, Vec<Vec<CellInfo>>) {
    let mut state = RenderState::new().unwrap();
    state.update(terminal).unwrap();
    let mut rows = Vec::new();
    state.for_each_row(|row| {
        let mut cells = Vec::new();
        row.for_each_cell(|cell| {
            let mut text = String::new();
            cell.push_text(&mut text);
            cells.push(CellInfo {
                text,
                style: cell.style(),
                foreground: cell.foreground(),
                background: cell.background(),
                wide: cell.wide(),
            });
        });
        rows.push(cells);
    });
    (state, rows)
}

fn row_text(row: &[CellInfo]) -> String {
    row.iter()
        .map(|cell| if cell.text.is_empty() { " " } else { &cell.text })
        .collect::<String>()
        .trim_end()
        .to_owned()
}

#[test]
fn parses_output_into_styled_cells() {
    let mut terminal = Terminal::new(40, 5).unwrap();
    terminal.write(b"hello\r\n\x1b[1;31mred\x1b[0m \x1b[4;48;2;1;2;3mul\x1b[0m\r\n\xe4\xbd\xa0x");
    assert_eq!((terminal.cols(), terminal.rows()), (40, 5));
    assert_eq!(terminal.plain_text().unwrap(), "hello\nred ul\n你x");

    let (state, rows) = frame(&mut terminal);
    assert_eq!((state.cols(), state.rows()), (40, 5));
    assert_eq!(rows.len(), 5);
    assert_eq!(rows[0].len(), 40);
    assert_eq!(row_text(&rows[0]), "hello");
    assert_eq!(rows[0][0].style, Style::DEFAULT);
    assert_eq!(rows[0][0].foreground, None);

    let palette = default_palette();
    let red = &rows[1][0];
    assert!(red.style.bold);
    assert_eq!(red.foreground, Some(palette[1]));
    assert_eq!(red.background, None);

    let underlined = &rows[1][4];
    assert_eq!(underlined.text, "u");
    assert_eq!(underlined.style.underline, Underline::Single);
    assert_eq!(underlined.background, Some(Rgb::new(1, 2, 3)));

    assert_eq!(rows[2][0].text, "你");
    assert_eq!(rows[2][0].wide, Wide::Wide);
    assert_eq!(rows[2][1].wide, Wide::SpacerTail);
    assert_eq!(rows[2][2].text, "x");

    let cursor = state.cursor();
    assert_eq!(cursor.position, Some((3, 2)));
    assert!(cursor.visible);
    assert_eq!(cursor.style, CursorStyle::Block);
    assert_eq!(state.colors().palette[1], palette[1]);
}

#[test]
fn tracks_dirty_rows() {
    let mut terminal = Terminal::new(20, 4).unwrap();
    let mut state = RenderState::new().unwrap();
    state.update(&mut terminal).unwrap();
    assert_eq!(state.dirty(), Dirty::Full);
    state.mark_clean();

    terminal.write(b"\x1b[3;1Hx");
    state.update(&mut terminal).unwrap();
    assert_ne!(state.dirty(), Dirty::Clean);
    let mut dirty = Vec::new();
    state.for_each_row(|row| dirty.push(row.dirty()));
    // The row the cursor left is dirty too, because the cursor is drawn there.
    assert_eq!(dirty, [true, false, true, false]);

    state.mark_clean();
    state.update(&mut terminal).unwrap();
    assert_eq!(state.dirty(), Dirty::Clean);
}

#[test]
fn applies_default_colors_and_titles() {
    let mut terminal = Terminal::new(20, 4).unwrap();
    terminal.set_default_foreground(Some(Rgb::new(10, 20, 30)));
    terminal.set_default_background(Some(Rgb::new(200, 210, 220)));
    terminal.write(b"\x1b]2;build\x07\x1b]7;file://host/tmp\x07");
    assert_eq!(terminal.title(), "build");
    assert_eq!(terminal.pwd(), "file://host/tmp");
    assert!(!terminal.alternate_screen());
    terminal.write(b"\x1b[?1049h\x1b[?1000h");
    assert!(terminal.alternate_screen());
    assert!(terminal.mouse_tracking());

    let mut state = RenderState::new().unwrap();
    state.update(&mut terminal).unwrap();
    let colors = state.colors();
    assert_eq!(colors.foreground, Rgb::new(10, 20, 30));
    assert_eq!(colors.background, Rgb::new(200, 210, 220));
}

#[test]
fn scrolls_through_history() {
    let mut terminal = Terminal::new(10, 3).unwrap();
    for line in 0..10 {
        terminal.write(format!("line{line}\r\n").as_bytes());
    }
    assert!(terminal.viewport_at_bottom());
    let bar = terminal.scrollbar();
    assert_eq!(bar.len, 3);
    assert_eq!(bar.total, 11);
    assert_eq!(bar.offset, bar.total - bar.len);

    terminal.scroll(Scroll::Top);
    assert!(!terminal.viewport_at_bottom());
    assert_eq!(terminal.scrollbar().offset, 0);
    let (_, rows) = frame(&mut terminal);
    assert_eq!(row_text(&rows[0]), "line0");

    terminal.scroll(Scroll::Delta(2));
    assert_eq!(terminal.scrollbar().offset, 2);
    terminal.scroll(Scroll::Bottom);
    assert!(terminal.viewport_at_bottom());
}

#[test]
fn reads_the_row_below_the_viewport() {
    let mut terminal = Terminal::new(10, 3).unwrap();
    for line in 0..10 {
        terminal.write(format!("line{line}\r\n").as_bytes());
    }
    let mut state = RenderState::new().unwrap();
    state.set_rows_below(1).unwrap();
    let mut rows = |terminal: &mut Terminal| {
        state.update(terminal).unwrap();
        let mut rows = Vec::new();
        state.for_each_row(|row| {
            let mut text = String::new();
            row.for_each_cell(|cell| {
                cell.push_text(&mut text);
            });
            rows.push((row.y(), text.trim_end().to_owned()));
        });
        assert_eq!(state.rows(), 3);
        rows
    };
    // Nothing is below the live screen.
    assert_eq!(rows(&mut terminal).len(), 3);
    terminal.scroll(Scroll::Top);
    let rows = rows(&mut terminal);
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[3], (3, "line3".to_owned()));
}

#[test]
fn restores_a_rex_snapshot() {
    let mut terminal = Terminal::from_snapshot(SHELL_SNAPSHOT).unwrap();
    assert_eq!((terminal.cols(), terminal.rows()), (80, 24));
    let text = terminal.plain_text().unwrap();
    assert!(text.contains("red plain"), "unexpected screen: {text:?}");

    let (_, rows) = frame(&mut terminal);
    let palette = default_palette();
    let line = rows
        .iter()
        .find(|row| row_text(row) == "red plain")
        .expect("the printed line");
    assert!(line[0].style.bold);
    assert_eq!(line[0].foreground, Some(palette[1]));
    assert!(!line[4].style.bold);

    // The restored terminal keeps parsing the stream that follows.
    terminal.write(b"\r\nafter-snapshot");
    assert!(terminal.plain_text().unwrap().contains("after-snapshot"));
}

#[test]
fn rejects_a_truncated_snapshot() {
    assert!(Terminal::from_snapshot(&SHELL_SNAPSHOT[..SHELL_SNAPSHOT.len() / 2]).is_err());
    assert!(Terminal::from_snapshot(b"not a snapshot").is_err());
}

/// A pointer near the right edge of a cell. A drag takes in a cell only
/// once the pointer is past most of its width.
fn pointer(column: u16, row: u16) -> Pointer {
    // Cells are 10 by 20 pixels in these tests, with no padding.
    Pointer {
        column,
        row,
        x: f64::from(column) * 10.0 + 8.0,
        y: f64::from(row) * 20.0 + 10.0,
    }
}

const DOUBLE_CLICK_NS: u64 = 400_000_000;

/// Presses near the left edge of a cell, which starts a selection on it.
fn press(terminal: &mut Terminal, column: u16, row: u16, time_ns: u64) {
    let pointer = Pointer {
        x: f64::from(column) * 10.0 + 2.0,
        ..pointer(column, row)
    };
    terminal.select_press(pointer, time_ns, DOUBLE_CLICK_NS, 10.0);
}

const GEOMETRY: Geometry = Geometry {
    columns: 20,
    cell_width: 10,
    padding_left: 0,
    surface_height: 80,
};

#[test]
fn selects_text_with_the_pointer() {
    let mut terminal = Terminal::new(20, 4).unwrap();
    terminal.write(b"hello world\r\nsecond line");
    assert!(!terminal.has_selection());
    assert_eq!(terminal.selection_text(), None);

    // Press on the `w`, drag to the `c` on the next row.
    press(&mut terminal, 6, 0, 1_000_000_000);
    assert!(!terminal.has_selection());
    terminal.select_drag(pointer(2, 1), GEOMETRY, false);
    terminal.select_release(pointer(2, 1));
    assert_eq!(terminal.selection_text().as_deref(), Some("world\nsec"));

    // The frame marks the selected columns of each row.
    let mut state = RenderState::new().unwrap();
    state.update(&mut terminal).unwrap();
    let mut selections = Vec::new();
    state.for_each_row(|row| selections.push(row.selection()));
    assert_eq!(selections[0], Some((6, 19)));
    assert_eq!(selections[1], Some((0, 2)));
    assert_eq!(selections[2], None);

    terminal.clear_selection();
    assert!(!terminal.has_selection());
}

#[test]
fn selects_a_word_on_double_click() {
    let mut terminal = Terminal::new(20, 4).unwrap();
    terminal.write(b"hello world");
    press(&mut terminal, 7, 0, 1_000_000_000);
    terminal.select_release(pointer(7, 0));
    press(&mut terminal, 7, 0, 1_100_000_000);
    terminal.select_release(pointer(7, 0));
    assert_eq!(terminal.selection_text().as_deref(), Some("world"));
}

#[test]
fn joins_wrapped_lines_in_copied_text() {
    let mut terminal = Terminal::new(10, 4).unwrap();
    terminal.write(b"0123456789abcdef");
    press(&mut terminal, 0, 0, 1_000_000_000);
    terminal.select_drag(
        pointer(5, 1),
        Geometry {
            columns: 10,
            ..GEOMETRY
        },
        false,
    );
    terminal.select_release(pointer(5, 1));
    assert_eq!(terminal.selection_text().as_deref(), Some("0123456789abcdef"));
}

#[test]
fn searches_the_screen_and_history() {
    let mut terminal = Terminal::new(20, 3).unwrap();
    for line in 0..8 {
        terminal.write(format!("row {line} Needle here\r\n").as_bytes());
    }
    assert!(!terminal.search_active());
    assert_eq!(terminal.search("needle"), 8);
    assert!(terminal.search_active());
    assert_eq!(terminal.search_position(), (None, 8));

    // The viewport shows rows 6 and 7 and an empty line.
    let highlights = terminal.search_highlights();
    let row = |row| Highlight {
        row,
        start: 6,
        end: 11,
        selected: false,
    };
    assert_eq!(highlights, vec![row(0), row(1)]);

    // The first selection is the newest match. The next ones go back
    // through the history and scroll it into view.
    assert!(terminal.search_next());
    assert_eq!(terminal.search_position(), (Some(1), 8));
    assert!(terminal.search_highlights().iter().any(|highlight| highlight.selected));
    for _ in 0..7 {
        assert!(terminal.search_next());
    }
    assert_eq!(terminal.search_position(), (Some(8), 8));
    assert!(!terminal.viewport_at_bottom());
    assert!(terminal.search_previous());
    assert_eq!(terminal.search_position(), (Some(7), 8));

    // New output is found after a refresh.
    terminal.write(b"one more needle");
    assert_eq!(terminal.search_refresh(), 9);

    assert_eq!(terminal.search("absent"), 0);
    assert!(!terminal.search_next());
    terminal.clear_search();
    assert!(!terminal.search_active());
    assert!(terminal.search_highlights().is_empty());
}

#[test]
fn selects_ranges_lines_and_everything() {
    let mut terminal = Terminal::new(20, 3).unwrap();
    for line in 0..5 {
        terminal.write(format!("line{line} word\r\n").as_bytes());
    }
    // Rows 0 to 4 hold the lines, and the history holds the first three.
    let cells = terminal.row_cells(1);
    assert_eq!(cells[..5].concat(), "line1");
    assert_eq!(cells[5], " ");
    assert_eq!(cells[19], "");
    assert_eq!(cells[6], "w");

    terminal.select_range(ScreenPoint { x: 6, y: 1 }, ScreenPoint { x: 4, y: 2 }, false);
    assert_eq!(terminal.selection_text().as_deref(), Some("word\nline2"));
    terminal.select_range(ScreenPoint { x: 0, y: 1 }, ScreenPoint { x: 4, y: 3 }, true);
    assert_eq!(terminal.selection_text().as_deref(), Some("line1\nline2\nline3"));
    terminal.select_line(ScreenPoint { x: 2, y: 4 });
    assert_eq!(terminal.selection_text().as_deref(), Some("line4 word"));
    terminal.select_all();
    let all = terminal.selection_text().unwrap();
    assert!(
        all.starts_with("line0 word\nline1") && all.contains("line4 word"),
        "{all:?}"
    );

    let cursor = terminal.cursor_point();
    assert_eq!((cursor.x, cursor.y), (0, 5));
}

#[test]
fn jumps_between_prompts_and_reads_links() {
    let mut terminal = Terminal::new(30, 3).unwrap();
    for command in 0..4 {
        terminal.write(format!("\x1b]133;A\x07$ cmd{command}\r\nout{command}\r\nmore{command}\r\n").as_bytes());
    }
    terminal.scroll(Scroll::Top);
    terminal.scroll(Scroll::Prompt(1));
    let (_, rows) = frame(&mut terminal);
    assert_eq!(row_text(&rows[0]), "$ cmd1");

    let mut terminal = Terminal::new(30, 3).unwrap();
    terminal.write(b"see \x1b]8;;https://example.com/a\x1b\\here\x1b]8;;\x1b\\ now");
    assert_eq!(terminal.hyperlink_at(5, 0).as_deref(), Some("https://example.com/a"));
    assert_eq!(terminal.hyperlink_at(1, 0), None);
}

#[test]
fn highlights_matches_where_the_view_scrolls() {
    let mut terminal = Terminal::new(20, 3).unwrap();
    for line in 0..2000 {
        terminal.write(format!("line{line}\r\n").as_bytes());
    }
    assert!(terminal.search("line") > 0);
    let rows = |terminal: &Terminal| {
        let mut rows: Vec<u16> = terminal
            .search_highlights()
            .iter()
            .map(|highlight| highlight.row)
            .collect();
        rows.sort_unstable();
        rows
    };
    terminal.scroll(Scroll::Row(100));
    // The row below the viewport counts too.
    assert_eq!(rows(&terminal), [0, 1, 2, 3]);
    terminal.scroll(Scroll::Delta(1));
    assert_eq!(rows(&terminal), [0, 1, 2, 3]);
}

#[test]
fn a_copy_is_on_its_own() {
    let mut terminal = Terminal::new(20, 3).unwrap();
    terminal.write(b"one two three four five");
    let mut copy = terminal.try_copy().unwrap();
    assert_eq!(copy.plain_text().unwrap(), terminal.plain_text().unwrap());
    copy.resize(9, 3, 8, 16).unwrap();
    copy.write(b" six");
    assert_eq!((copy.cols(), terminal.cols()), (9, 20));
    assert!(!terminal.plain_text().unwrap().contains("six"));
    // In the middle of an escape sequence, there is no copy.
    terminal.write(b"\x1b[3");
    assert!(terminal.try_copy().is_err());
}
