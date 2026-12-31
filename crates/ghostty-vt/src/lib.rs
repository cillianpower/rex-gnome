//! Safe bindings to the parts of libghostty-vt that a Rex client needs: a
//! terminal that parses VT output, restoring one from a snapshot, and a
//! render state for drawing it.
//!
//! libghostty-vt does not draw and does not talk to a pty. A Rex client gets
//! its bytes from the server's data stream and draws with its own toolkit.
//!
//! The handles are not thread-safe. Keep a [`Terminal`] and its
//! [`RenderState`] on one thread.

use std::ffi::c_void;
use std::marker::PhantomData;
use std::ptr;

#[allow(non_upper_case_globals, non_camel_case_types, non_snake_case, dead_code, clippy::all)]
pub mod sys {
    include!("bindings.rs");
}

/// A failed libghostty-vt call.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Error {
    #[error("out of memory")]
    OutOfMemory,
    #[error("invalid value")]
    InvalidValue,
    #[error("out of space")]
    OutOfSpace,
    #[error("no value")]
    NoValue,
    #[error("I/O error")]
    Io,
    #[error("limit exceeded")]
    LimitExceeded,
    #[error("rejected")]
    Rejected,
    #[error("unsupported")]
    Unsupported,
    #[error("unknown error {0}")]
    Unknown(i32),
}

pub type Result<T> = std::result::Result<T, Error>;

fn check(result: sys::GhosttyResult) -> Result<()> {
    match result {
        sys::GHOSTTY_SUCCESS => Ok(()),
        sys::GHOSTTY_OUT_OF_MEMORY => Err(Error::OutOfMemory),
        sys::GHOSTTY_INVALID_VALUE => Err(Error::InvalidValue),
        sys::GHOSTTY_OUT_OF_SPACE => Err(Error::OutOfSpace),
        sys::GHOSTTY_NO_VALUE => Err(Error::NoValue),
        sys::GHOSTTY_IO_ERROR => Err(Error::Io),
        sys::GHOSTTY_LIMIT_EXCEEDED => Err(Error::LimitExceeded),
        sys::GHOSTTY_REJECTED => Err(Error::Rejected),
        sys::GHOSTTY_UNSUPPORTED => Err(Error::Unsupported),
        other => Err(Error::Unknown(other)),
    }
}

/// An sRGB color.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }
}

impl From<sys::GhosttyColorRgb> for Rgb {
    fn from(color: sys::GhosttyColorRgb) -> Self {
        Self::new(color.r, color.g, color.b)
    }
}

impl From<Rgb> for sys::GhosttyColorRgb {
    fn from(color: Rgb) -> Self {
        Self {
            r: color.r,
            g: color.g,
            b: color.b,
        }
    }
}

/// Where to move the viewport in the scrollback.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scroll {
    Top,
    /// Back to the live screen.
    Bottom,
    /// By this many rows. Negative scrolls up, into the history.
    Delta(isize),
    /// So that this row, counted from the top of the history, is first.
    Row(usize),
    /// By this many prompts, as shells mark them with OSC 133. Negative
    /// goes back to earlier prompts.
    Prompt(isize),
}

/// A cell of the screen and its history: the column, and the row counted
/// from the top of the history.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct ScreenPoint {
    pub y: u32,
    pub x: u16,
}

/// The viewport's place in the scrollback, in rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Scrollbar {
    /// Rows in the scrollback and the screen together.
    pub total: u64,
    /// The first visible row, counted from the top.
    pub offset: u64,
    /// Rows visible at once.
    pub len: u64,
}

/// Where the pointer is, for selecting text with it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pointer {
    /// The cell under the pointer, in the viewport.
    pub column: u16,
    pub row: u16,
    /// The pointer's position on the terminal's surface, in pixels.
    pub x: f64,
    pub y: f64,
}

/// How the grid is laid out on the surface, for interpreting a drag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    pub columns: u32,
    /// The width of a cell, in pixels.
    pub cell_width: u32,
    /// The space left of the grid, in pixels.
    pub padding_left: u32,
    /// The height of the surface, in pixels.
    pub surface_height: u32,
}

/// The columns of one viewport row that a search match covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Highlight {
    pub row: u16,
    /// The first and last column, both included.
    pub start: u16,
    pub end: u16,
    /// Whether this is the match that find-next last selected.
    pub selected: bool,
}

/// A terminal: a screen, its scrollback, and the parser that updates them.
pub struct Terminal {
    raw: sys::GhosttyTerminal,
    /// The state of a selection made with the pointer. Made on first use.
    gesture: sys::GhosttySelectionGesture,
    /// The search through the screen and history. Made on first use.
    search: sys::GhosttySearch,
    /// Raw handles are neither `Send` nor `Sync`.
    _not_send: PhantomData<*mut ()>,
}

impl Terminal {
    /// Creates an empty terminal.
    pub fn new(cols: u16, rows: u16) -> Result<Self> {
        let mut raw = ptr::null_mut();
        check(unsafe { sys::ghostty_terminal_new(ptr::null(), &mut raw, cols, rows) })?;
        Ok(Self::from_raw(raw))
    }

    /// Restores a terminal from a complete snapshot in Ghostty's snapshot
    /// format, such as the one that starts a Rex terminal stream.
    pub fn from_snapshot(snapshot: &[u8]) -> Result<Self> {
        let mut decoder = ptr::null_mut();
        check(unsafe {
            sys::ghostty_snapshot_decoder_new_buf(ptr::null(), &mut decoder, snapshot.as_ptr(), snapshot.len())
        })?;
        let mut raw = ptr::null_mut();
        let result = unsafe { sys::ghostty_snapshot_decoder_decode(decoder, &mut raw) };
        // The decoder borrows `snapshot`, so free it before returning.
        unsafe { sys::ghostty_snapshot_decoder_free(decoder) };
        check(result)?;
        if raw.is_null() {
            return Err(Error::InvalidValue);
        }
        Ok(Self::from_raw(raw))
    }

    /// Makes a second terminal with the same screen and history. The
    /// selection and the search stay with the first. It fails in the middle
    /// of an escape sequence or a character.
    pub fn try_copy(&self) -> Result<Self> {
        let mut bytes = ptr::null_mut();
        let mut len = 0;
        check(unsafe { sys::ghostty_snapshot_encode_alloc(self.raw, ptr::null(), &mut bytes, &mut len) })?;
        let copy = Self::from_snapshot(unsafe { std::slice::from_raw_parts(bytes, len) });
        unsafe { sys::ghostty_free(ptr::null(), bytes, len) };
        copy
    }

    fn from_raw(raw: sys::GhosttyTerminal) -> Self {
        Self {
            raw,
            gesture: ptr::null_mut(),
            search: ptr::null_mut(),
            _not_send: PhantomData,
        }
    }

    /// Feeds one pointer event to the selection gesture. Returns the
    /// selection the event produces, if it produces one.
    fn gesture_event(
        &mut self,
        kind: sys::GhosttySelectionGestureEventType,
        pointer: Pointer,
        configure: impl FnOnce(sys::GhosttySelectionGestureEvent),
    ) -> Result<Option<sys::GhosttySelection>> {
        if self.gesture.is_null() {
            check(unsafe { sys::ghostty_selection_gesture_new(ptr::null(), &mut self.gesture) })?;
        }
        let mut point = sys::GhosttyPoint {
            tag: sys::GHOSTTY_POINT_TAG_VIEWPORT,
            ..Default::default()
        };
        point.value.coordinate = sys::GhosttyPointCoordinate {
            x: pointer.column,
            y: u32::from(pointer.row),
        };
        let mut cell = sys::GhosttyGridRef::default();
        check(unsafe { sys::ghostty_terminal_grid_ref(self.raw, point, &mut cell) })?;

        let mut event = ptr::null_mut();
        check(unsafe { sys::ghostty_selection_gesture_event_new(ptr::null(), &mut event, kind) })?;
        let position = sys::GhosttySurfacePosition {
            x: pointer.x,
            y: pointer.y,
        };
        let set = |option: sys::GhosttySelectionGestureEventOption, value: *const c_void| {
            // An option that doesn't apply to this kind of event is refused,
            // which is fine.
            let _ = unsafe { sys::ghostty_selection_gesture_event_set(event, option, value) };
        };
        set(sys::GHOSTTY_SELECTION_GESTURE_EVENT_OPT_REF, (&raw const cell).cast());
        set(
            sys::GHOSTTY_SELECTION_GESTURE_EVENT_OPT_POSITION,
            (&raw const position).cast(),
        );
        configure(event);

        let mut selection = sys::GhosttySelection::default();
        let result = unsafe { sys::ghostty_selection_gesture_event(self.gesture, self.raw, event, &mut selection) };
        unsafe { sys::ghostty_selection_gesture_event_free(event) };
        match result {
            sys::GHOSTTY_SUCCESS => Ok(Some(selection)),
            sys::GHOSTTY_NO_VALUE => Ok(None),
            other => check(other).map(|()| None),
        }
    }

    fn set_selection(&mut self, selection: Option<&sys::GhosttySelection>) {
        let value = selection.map_or(ptr::null(), |selection| ptr::from_ref(selection).cast::<c_void>());
        let _ = unsafe { sys::ghostty_terminal_set(self.raw, sys::GHOSTTY_TERMINAL_OPT_SELECTION, value) };
    }

    /// Starts a selection where the pointer was pressed.
    ///
    /// `time_ns` is a monotonic time. A press within `repeat_interval_ns` of
    /// the last one, and within `repeat_distance` pixels of it, counts as a
    /// double or triple click, which selects a word or a line.
    pub fn select_press(&mut self, pointer: Pointer, time_ns: u64, repeat_interval_ns: u64, repeat_distance: f64) {
        let selection = self.gesture_event(
            sys::GHOSTTY_SELECTION_GESTURE_EVENT_TYPE_PRESS,
            pointer,
            |event| unsafe {
                let _ = sys::ghostty_selection_gesture_event_set(
                    event,
                    sys::GHOSTTY_SELECTION_GESTURE_EVENT_OPT_TIME_NS,
                    (&raw const time_ns).cast(),
                );
                let _ = sys::ghostty_selection_gesture_event_set(
                    event,
                    sys::GHOSTTY_SELECTION_GESTURE_EVENT_OPT_REPEAT_INTERVAL_NS,
                    (&raw const repeat_interval_ns).cast(),
                );
                let _ = sys::ghostty_selection_gesture_event_set(
                    event,
                    sys::GHOSTTY_SELECTION_GESTURE_EVENT_OPT_REPEAT_DISTANCE,
                    (&raw const repeat_distance).cast(),
                );
            },
        );
        // A single press selects nothing yet, and clears what was selected.
        self.set_selection(selection.ok().flatten().as_ref());
    }

    /// Extends the selection to where the pointer was dragged.
    pub fn select_drag(&mut self, pointer: Pointer, geometry: Geometry, rectangle: bool) {
        let geometry = sys::GhosttySelectionGestureGeometry {
            columns: geometry.columns,
            cell_width: geometry.cell_width,
            padding_left: geometry.padding_left,
            screen_height: geometry.surface_height,
        };
        let selection = self.gesture_event(
            sys::GHOSTTY_SELECTION_GESTURE_EVENT_TYPE_DRAG,
            pointer,
            |event| unsafe {
                let _ = sys::ghostty_selection_gesture_event_set(
                    event,
                    sys::GHOSTTY_SELECTION_GESTURE_EVENT_OPT_GEOMETRY,
                    (&raw const geometry).cast(),
                );
                let _ = sys::ghostty_selection_gesture_event_set(
                    event,
                    sys::GHOSTTY_SELECTION_GESTURE_EVENT_OPT_RECTANGLE,
                    (&raw const rectangle).cast(),
                );
            },
        );
        if let Ok(Some(selection)) = selection {
            self.set_selection(Some(&selection));
        }
    }

    /// Ends the pointer's part in the selection.
    pub fn select_release(&mut self, pointer: Pointer) {
        if let Ok(Some(selection)) =
            self.gesture_event(sys::GHOSTTY_SELECTION_GESTURE_EVENT_TYPE_RELEASE, pointer, |_| {})
        {
            self.set_selection(Some(&selection));
        }
    }

    pub fn clear_selection(&mut self) {
        if !self.gesture.is_null() {
            unsafe { sys::ghostty_selection_gesture_reset(self.gesture, self.raw) };
        }
        self.set_selection(None);
    }

    fn selection(&self) -> Option<sys::GhosttySelection> {
        let mut selection = sys::GhosttySelection::default();
        let result = unsafe {
            sys::ghostty_terminal_get(
                self.raw,
                sys::GHOSTTY_TERMINAL_DATA_SELECTION,
                (&raw mut selection).cast::<c_void>(),
            )
        };
        check(result).ok().map(|()| selection)
    }

    fn grid_ref(&self, tag: sys::GhosttyPointTag, x: u16, y: u32) -> Option<sys::GhosttyGridRef> {
        let mut point = sys::GhosttyPoint {
            tag,
            ..Default::default()
        };
        point.value.coordinate = sys::GhosttyPointCoordinate { x, y };
        let mut grid = sys::GhosttyGridRef::default();
        check(unsafe { sys::ghostty_terminal_grid_ref(self.raw, point, &raw mut grid) }).ok()?;
        Some(grid)
    }

    /// Selects the whole screen and its history.
    pub fn select_all(&mut self) {
        let mut selection = sys::GhosttySelection::default();
        if check(unsafe { sys::ghostty_terminal_select_all(self.raw, &raw mut selection) }).is_ok() {
            self.set_selection(Some(&selection));
        }
    }

    /// Selects from one cell to another, both included. A rectangle takes
    /// the same columns from each row.
    pub fn select_range(&mut self, start: ScreenPoint, end: ScreenPoint, rectangle: bool) {
        let (Some(start), Some(end)) = (
            self.grid_ref(sys::GHOSTTY_POINT_TAG_SCREEN, start.x, start.y),
            self.grid_ref(sys::GHOSTTY_POINT_TAG_SCREEN, end.x, end.y),
        ) else {
            return;
        };
        self.set_selection(Some(&sys::GhosttySelection { start, end, rectangle }));
    }

    /// Selects the whole line, across wrapped rows, that holds a cell.
    pub fn select_line(&mut self, at: ScreenPoint) {
        let Some(grid) = self.grid_ref(sys::GHOSTTY_POINT_TAG_SCREEN, at.x, at.y) else {
            return;
        };
        let options = sys::GhosttyTerminalSelectLineOptions {
            size: std::mem::size_of::<sys::GhosttyTerminalSelectLineOptions>(),
            ref_: grid,
            ..Default::default()
        };
        let mut selection = sys::GhosttySelection::default();
        if check(unsafe { sys::ghostty_terminal_select_line(self.raw, &raw const options, &raw mut selection) }).is_ok()
        {
            self.set_selection(Some(&selection));
        }
    }

    /// The text of each column of a row of the screen and its history,
    /// counted from the top of the history. A column that is empty, or the
    /// second half of a wide character, has an empty string.
    pub fn row_cells(&self, y: u32) -> Vec<String> {
        let mut cells = Vec::with_capacity(usize::from(self.cols()));
        let mut buffer = [0u32; 16];
        for x in 0..self.cols() {
            let mut text = String::new();
            if let Some(grid) = self.grid_ref(sys::GHOSTTY_POINT_TAG_SCREEN, x, y) {
                let mut written = 0usize;
                let result = unsafe {
                    sys::ghostty_grid_ref_graphemes(
                        &raw const grid,
                        buffer.as_mut_ptr(),
                        buffer.len(),
                        &raw mut written,
                    )
                };
                // A cluster longer than the buffer keeps what fits.
                if result == sys::GHOSTTY_SUCCESS || result == sys::GHOSTTY_OUT_OF_SPACE {
                    text.extend(
                        buffer[..written.min(buffer.len())]
                            .iter()
                            .filter_map(|&code| char::from_u32(code)),
                    );
                }
            }
            cells.push(text);
        }
        cells
    }

    /// Where the cursor is, in the screen and its history.
    pub fn cursor_point(&self) -> ScreenPoint {
        let x: u16 = self.get(sys::GHOSTTY_TERMINAL_DATA_CURSOR_X).unwrap_or(0);
        let y: u16 = self.get(sys::GHOSTTY_TERMINAL_DATA_CURSOR_Y).unwrap_or(0);
        let history = self.scrollbar().total.saturating_sub(u64::from(self.rows()));
        ScreenPoint {
            x,
            y: u32::try_from(history + u64::from(y)).unwrap_or(u32::MAX),
        }
    }

    /// The link a program put on a cell of the viewport with OSC 8.
    pub fn hyperlink_at(&self, x: u16, y: u16) -> Option<String> {
        let grid = self.grid_ref(sys::GHOSTTY_POINT_TAG_VIEWPORT, x, u32::from(y))?;
        let mut buffer = vec![0u8; 2048];
        let mut written = 0usize;
        let mut result = unsafe {
            sys::ghostty_grid_ref_hyperlink_uri(&raw const grid, buffer.as_mut_ptr(), buffer.len(), &raw mut written)
        };
        // A longer link says how much room it needs. Ask again with that.
        if result == sys::GHOSTTY_OUT_OF_SPACE && written > buffer.len() {
            buffer = vec![0u8; written];
            result = unsafe {
                sys::ghostty_grid_ref_hyperlink_uri(
                    &raw const grid,
                    buffer.as_mut_ptr(),
                    buffer.len(),
                    &raw mut written,
                )
            };
        }
        check(result).ok()?;
        buffer.truncate(written.min(buffer.len()));
        String::from_utf8(buffer).ok().filter(|uri| !uri.is_empty())
    }

    pub fn has_selection(&self) -> bool {
        self.selection().is_some()
    }

    /// The selected text, with wrapped lines joined, or `None` when nothing
    /// is selected.
    pub fn selection_text(&self) -> Option<String> {
        let selection = self.selection()?;
        self.format(Some(&selection)).ok().filter(|text| !text.is_empty())
    }

    /// Feeds bytes that the terminal's program wrote.
    pub fn write(&mut self, bytes: &[u8]) {
        if !bytes.is_empty() {
            unsafe { sys::ghostty_terminal_vt_write(self.raw, bytes.as_ptr(), bytes.len()) };
        }
    }

    /// Changes the terminal's size. Pass 0 for an unknown cell size.
    pub fn resize(&mut self, cols: u16, rows: u16, cell_width_px: u32, cell_height_px: u32) -> Result<()> {
        check(unsafe { sys::ghostty_terminal_resize(self.raw, cols, rows, cell_width_px, cell_height_px) })
    }

    fn get<T: Default>(&self, data: sys::GhosttyTerminalData) -> Result<T> {
        let mut value = T::default();
        check(unsafe { sys::ghostty_terminal_get(self.raw, data, (&raw mut value).cast::<c_void>()) })?;
        Ok(value)
    }

    fn get_string(&self, data: sys::GhosttyTerminalData) -> String {
        let mut value = sys::GhosttyString {
            ptr: ptr::null(),
            len: 0,
        };
        let result = unsafe { sys::ghostty_terminal_get(self.raw, data, (&raw mut value).cast::<c_void>()) };
        if check(result).is_err() || value.ptr.is_null() || value.len == 0 {
            return String::new();
        }
        // The string is borrowed until the next mutating call, so copy it now.
        let bytes = unsafe { std::slice::from_raw_parts(value.ptr, value.len) };
        String::from_utf8_lossy(bytes).into_owned()
    }

    pub fn cols(&self) -> u16 {
        self.get(sys::GHOSTTY_TERMINAL_DATA_COLS).unwrap_or(0)
    }

    pub fn rows(&self) -> u16 {
        self.get(sys::GHOSTTY_TERMINAL_DATA_ROWS).unwrap_or(0)
    }

    /// The title a program set with OSC 0 or 2, or empty.
    pub fn title(&self) -> String {
        self.get_string(sys::GHOSTTY_TERMINAL_DATA_TITLE)
    }

    /// The working directory a program reported with OSC 7, or empty.
    pub fn pwd(&self) -> String {
        self.get_string(sys::GHOSTTY_TERMINAL_DATA_PWD)
    }

    /// Whether a program asked for mouse events.
    pub fn mouse_tracking(&self) -> bool {
        self.get(sys::GHOSTTY_TERMINAL_DATA_MOUSE_TRACKING).unwrap_or(false)
    }

    /// Whether the alternate screen is showing, as for a full-screen program.
    pub fn alternate_screen(&self) -> bool {
        self.get::<sys::GhosttyTerminalScreen>(sys::GHOSTTY_TERMINAL_DATA_ACTIVE_SCREEN)
            .is_ok_and(|screen| screen == sys::GHOSTTY_TERMINAL_SCREEN_ALTERNATE)
    }

    /// Whether the viewport shows the live screen, not the history.
    pub fn viewport_at_bottom(&self) -> bool {
        self.get(sys::GHOSTTY_TERMINAL_DATA_VIEWPORT_ACTIVE).unwrap_or(true)
    }

    pub fn scrollbar(&self) -> Scrollbar {
        self.get::<sys::GhosttyTerminalScrollbar>(sys::GHOSTTY_TERMINAL_DATA_SCROLLBAR)
            .map(|bar| Scrollbar {
                total: bar.total,
                offset: bar.offset,
                len: bar.len,
            })
            .unwrap_or_default()
    }

    /// Moves the viewport in the scrollback.
    pub fn scroll(&mut self, scroll: Scroll) {
        let mut behavior = sys::GhosttyTerminalScrollViewport::default();
        match scroll {
            Scroll::Top => behavior.tag = sys::GHOSTTY_TERMINAL_SCROLL_VIEWPORT_TOP,
            Scroll::Bottom => behavior.tag = sys::GHOSTTY_TERMINAL_SCROLL_VIEWPORT_BOTTOM,
            Scroll::Delta(delta) => {
                behavior.tag = sys::GHOSTTY_TERMINAL_SCROLL_VIEWPORT_DELTA;
                behavior.value.delta = delta;
            }
            Scroll::Row(row) => {
                behavior.tag = sys::GHOSTTY_TERMINAL_SCROLL_VIEWPORT_ROW;
                behavior.value.row = row;
            }
            Scroll::Prompt(delta) => {
                behavior.tag = sys::GHOSTTY_TERMINAL_SCROLL_VIEWPORT_DELTA_PROMPT;
                behavior.value.delta_prompt = delta;
            }
        }
        // Scrolling only fails for a null terminal.
        let _ = unsafe { sys::ghostty_terminal_scroll_viewport(self.raw, behavior) };
    }

    fn set_color(&mut self, option: sys::GhosttyTerminalOption, color: Option<Rgb>) {
        let color = color.map(sys::GhosttyColorRgb::from);
        let value = color
            .as_ref()
            .map_or(ptr::null(), |color| ptr::from_ref(color).cast::<c_void>());
        let _ = unsafe { sys::ghostty_terminal_set(self.raw, option, value) };
    }

    /// Sets the default foreground color. `None` restores the built-in one.
    pub fn set_default_foreground(&mut self, color: Option<Rgb>) {
        self.set_color(sys::GHOSTTY_TERMINAL_OPT_COLOR_FOREGROUND, color);
    }

    /// Sets the default background color. `None` restores the built-in one.
    pub fn set_default_background(&mut self, color: Option<Rgb>) {
        self.set_color(sys::GHOSTTY_TERMINAL_OPT_COLOR_BACKGROUND, color);
    }

    /// Sets the default cursor color. `None` clears it.
    pub fn set_default_cursor(&mut self, color: Option<Rgb>) {
        self.set_color(sys::GHOSTTY_TERMINAL_OPT_COLOR_CURSOR, color);
    }

    /// Sets the default 256-color palette. `None` restores the built-in one.
    pub fn set_default_palette(&mut self, palette: Option<&[Rgb; 256]>) {
        let palette = palette.map(|palette| palette.map(sys::GhosttyColorRgb::from));
        let value = palette
            .as_ref()
            .map_or(ptr::null(), |palette| palette.as_ptr().cast::<c_void>());
        let _ = unsafe { sys::ghostty_terminal_set(self.raw, sys::GHOSTTY_TERMINAL_OPT_COLOR_PALETTE, value) };
    }

    /// Searches the screen and its history for `needle`, ignoring the case
    /// of ASCII letters, and returns how many matches there are. An empty
    /// needle ends the search.
    pub fn search(&mut self, needle: &str) -> usize {
        if needle.is_empty() {
            self.clear_search();
            return 0;
        }
        if self.search.is_null()
            && check(unsafe { sys::ghostty_search_new(ptr::null(), &mut self.search, self.raw) }).is_err()
        {
            return 0;
        }
        let value = sys::GhosttyString {
            ptr: needle.as_ptr(),
            len: needle.len(),
        };
        unsafe {
            let _ = sys::ghostty_search_set(self.search, sys::GHOSTTY_SEARCH_OPT_NEEDLE, (&raw const value).cast());
        }
        self.search_refresh()
    }

    /// Brings an active search up to date with the terminal's contents, as
    /// after new output, and returns how many matches there are.
    pub fn search_refresh(&mut self) -> usize {
        if self.search.is_null() {
            return 0;
        }
        let _ = unsafe { sys::ghostty_search_run(self.search) };
        self.search_get::<usize>(sys::GHOSTTY_SEARCH_DATA_TOTAL_MATCHES)
            .unwrap_or(0)
    }

    fn search_get<T: Default>(&self, data: sys::GhosttySearchData) -> Option<T> {
        if self.search.is_null() {
            return None;
        }
        let mut value = T::default();
        let result = unsafe { sys::ghostty_search_get(self.search, data, (&raw mut value).cast::<c_void>()) };
        check(result).ok().map(|()| value)
    }

    /// Whether a search is in progress.
    pub fn search_active(&self) -> bool {
        self.search_get::<sys::GhosttyString>(sys::GHOSTTY_SEARCH_DATA_NEEDLE)
            .is_some_and(|needle| needle.len > 0)
    }

    /// Selects the next match toward older output, scrolling it into view.
    /// Returns false when there are no matches.
    pub fn search_next(&mut self) -> bool {
        !self.search.is_null() && check(unsafe { sys::ghostty_search_select_next(self.search) }).is_ok()
    }

    /// Selects the previous match, toward newer output.
    pub fn search_previous(&mut self) -> bool {
        !self.search.is_null() && check(unsafe { sys::ghostty_search_select_prev(self.search) }).is_ok()
    }

    /// The selected match's place among the matches, counted from 1 at the
    /// newest, and how many matches there are.
    pub fn search_position(&self) -> (Option<usize>, usize) {
        let total = self
            .search_get::<usize>(sys::GHOSTTY_SEARCH_DATA_TOTAL_MATCHES)
            .unwrap_or(0);
        let selected = self
            .search_get::<usize>(sys::GHOSTTY_SEARCH_DATA_SELECTED_INDEX)
            .map(|index| index + 1);
        (selected, total)
    }

    /// Ends the search and forgets its matches.
    pub fn clear_search(&mut self) {
        if !self.search.is_null() {
            unsafe { sys::ghostty_search_free(self.search) };
            self.search = ptr::null_mut();
        }
    }

    /// Where a selection's ends are in the viewport, clipped to it. `None`
    /// when the selection is wholly outside the viewport.
    fn viewport_span(&self, selection: &sys::GhosttySelection) -> Option<((u16, u16), (u16, u16))> {
        let locate = |cell: &sys::GhosttyGridRef| {
            let mut point = sys::GhosttyPointCoordinate::default();
            let result = unsafe {
                sys::ghostty_terminal_point_from_grid_ref(self.raw, cell, sys::GHOSTTY_POINT_TAG_VIEWPORT, &mut point)
            };
            check(result).ok().map(|()| (point.x, point.y as u16))
        };
        let (start, end) = (locate(&selection.start), locate(&selection.end));
        let (cols, rows) = (self.cols().max(1), self.rows().max(1));
        match (start, end) {
            (None, None) => None,
            // A match that starts above the viewport or ends below it.
            (start, end) => Some((start.unwrap_or((0, 0)), end.unwrap_or((cols - 1, rows - 1)))),
        }
    }

    /// The matches in the viewport and on the row below it, as the columns
    /// they cover on each row.
    pub fn search_highlights(&self) -> Vec<Highlight> {
        if self.search.is_null() {
            return Vec::new();
        }
        let mut buffer = sys::GhosttySelectionBuffer {
            ptr: ptr::null_mut(),
            cap: 0,
            len: 0,
        };
        let data = sys::GHOSTTY_SEARCH_DATA_VIEWPORT_MATCHES;
        // The first call says how many matches there are.
        let _ = unsafe { sys::ghostty_search_get(self.search, data, (&raw mut buffer).cast::<c_void>()) };
        if buffer.len == 0 {
            return Vec::new();
        }
        let mut matches = vec![sys::GhosttySelection::default(); buffer.len];
        buffer.ptr = matches.as_mut_ptr();
        buffer.cap = matches.len();
        if check(unsafe { sys::ghostty_search_get(self.search, data, (&raw mut buffer).cast::<c_void>()) }).is_err() {
            return Vec::new();
        }
        matches.truncate(buffer.len.min(matches.len()));

        let selected = self
            .search_get::<sys::GhosttySelection>(sys::GHOSTTY_SEARCH_DATA_SELECTED_MATCH)
            .and_then(|selection| self.viewport_span(&selection));
        let (cols, rows) = (self.cols().max(1), self.rows().max(1));
        let mut highlights = Vec::new();
        for selection in &matches {
            let Some(span) = self.viewport_span(selection) else {
                continue;
            };
            let ((start_x, start_y), (end_x, end_y)) = span;
            for row in start_y..=end_y.min(rows) {
                highlights.push(Highlight {
                    row,
                    start: if row == start_y { start_x } else { 0 },
                    end: if row == end_y { end_x } else { cols - 1 },
                    selected: selected == Some(span),
                });
            }
        }
        highlights
    }

    /// The screen as plain text, one line per row, with trailing blanks
    /// removed.
    pub fn plain_text(&self) -> Result<String> {
        self.format(None)
    }

    fn format(&self, selection: Option<&sys::GhosttySelection>) -> Result<String> {
        let mut formatter = ptr::null_mut();
        check(unsafe { sys::ghostty_formatter_terminal_new(ptr::null(), &mut formatter, self.raw) })?;
        if let Some(selection) = selection {
            // Copied text reads as the program wrote it, so a line that
            // wrapped on screen comes out as one line.
            let unwrap = true;
            unsafe {
                let _ = sys::ghostty_formatter_set(
                    formatter,
                    sys::GHOSTTY_FORMATTER_OPT_SELECTION,
                    ptr::from_ref(selection).cast::<c_void>(),
                );
                let _ = sys::ghostty_formatter_set(
                    formatter,
                    sys::GHOSTTY_FORMATTER_OPT_UNWRAP,
                    (&raw const unwrap).cast::<c_void>(),
                );
            }
        }
        let mut bytes = ptr::null_mut();
        let mut len = 0;
        let result = unsafe { sys::ghostty_formatter_format_alloc(formatter, ptr::null(), &mut bytes, &mut len) };
        unsafe { sys::ghostty_formatter_free(formatter) };
        check(result)?;
        if bytes.is_null() {
            return Ok(String::new());
        }
        let text = String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(bytes, len) }).into_owned();
        unsafe { sys::ghostty_free(ptr::null(), bytes, len) };
        Ok(text)
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        unsafe {
            if !self.search.is_null() {
                sys::ghostty_search_free(self.search);
            }
            if !self.gesture.is_null() {
                sys::ghostty_selection_gesture_free(self.gesture, self.raw);
            }
            sys::ghostty_terminal_free(self.raw);
        }
    }
}

/// The built-in 256-color palette.
pub fn default_palette() -> [Rgb; 256] {
    let mut palette = [sys::GhosttyColorRgb::default(); 256];
    unsafe { sys::ghostty_color_palette_default(palette.as_mut_ptr()) };
    palette.map(Rgb::from)
}

/// How much of a frame changed since the render state was last cleaned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dirty {
    Clean,
    /// Some rows changed. Each row says whether it did.
    Partial,
    /// Redraw everything.
    Full,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorStyle {
    Bar,
    Block,
    Underline,
    BlockHollow,
}

/// The cursor in a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cursor {
    /// Where the cursor is in the viewport, as `(x, y)`, or `None` when it is
    /// scrolled out of view.
    pub position: Option<(u16, u16)>,
    /// Whether the program wants the cursor shown.
    pub visible: bool,
    pub blinking: bool,
    pub style: CursorStyle,
    /// Whether the cursor is on the second half of a wide character.
    pub wide_tail: bool,
}

/// The colors of a frame.
#[derive(Clone, Debug)]
pub struct Colors {
    pub background: Rgb,
    pub foreground: Rgb,
    /// The cursor color, when the terminal state sets one.
    pub cursor: Option<Rgb>,
    pub palette: Box<[Rgb; 256]>,
}

/// One frame of a terminal: its rows, cells, cursor, and colors.
///
/// Call [`update`](Self::update) to copy the terminal's current viewport,
/// then read the frame. Updates only set dirty state. Clear it with
/// [`mark_clean`](Self::mark_clean) after drawing a frame.
pub struct RenderState {
    raw: sys::GhosttyRenderState,
    rows: sys::GhosttyRenderStateRowIterator,
    cells: sys::GhosttyRenderStateRowCells,
    _not_send: PhantomData<*mut ()>,
}

impl RenderState {
    pub fn new() -> Result<Self> {
        let mut state = Self {
            raw: ptr::null_mut(),
            rows: ptr::null_mut(),
            cells: ptr::null_mut(),
            _not_send: PhantomData,
        };
        // On an early return, `Drop` frees whatever was created.
        check(unsafe { sys::ghostty_render_state_new(ptr::null(), &mut state.raw) })?;
        check(unsafe { sys::ghostty_render_state_row_iterator_new(ptr::null(), &mut state.rows) })?;
        check(unsafe { sys::ghostty_render_state_row_cells_new(ptr::null(), &mut state.cells) })?;
        Ok(state)
    }

    /// Asks for rows below the viewport too, from the next update on. A frame
    /// has fewer when they don't exist, as at the bottom.
    pub fn set_rows_below(&mut self, below: u16) -> Result<()> {
        let overscan = sys::GhosttyRenderStateOverscan { above: 0, below };
        check(unsafe {
            sys::ghostty_render_state_set(
                self.raw,
                sys::GHOSTTY_RENDER_STATE_OPT_OVERSCAN,
                (&raw const overscan).cast::<c_void>(),
            )
        })
    }

    /// Copies the terminal's viewport into this frame.
    pub fn update(&mut self, terminal: &mut Terminal) -> Result<()> {
        check(unsafe { sys::ghostty_render_state_update(self.raw, terminal.raw) })
    }

    fn get<T: Default>(&self, data: sys::GhosttyRenderStateData) -> Result<T> {
        let mut value = T::default();
        check(unsafe { sys::ghostty_render_state_get(self.raw, data, (&raw mut value).cast::<c_void>()) })?;
        Ok(value)
    }

    pub fn cols(&self) -> u16 {
        self.get(sys::GHOSTTY_RENDER_STATE_DATA_COLS).unwrap_or(0)
    }

    pub fn rows(&self) -> u16 {
        self.get(sys::GHOSTTY_RENDER_STATE_DATA_ROWS).unwrap_or(0)
    }

    pub fn dirty(&self) -> Dirty {
        match self.get::<sys::GhosttyRenderStateDirty>(sys::GHOSTTY_RENDER_STATE_DATA_DIRTY) {
            Ok(sys::GHOSTTY_RENDER_STATE_DIRTY_FALSE) => Dirty::Clean,
            Ok(sys::GHOSTTY_RENDER_STATE_DIRTY_PARTIAL) => Dirty::Partial,
            _ => Dirty::Full,
        }
    }

    /// Clears the frame's dirty state and every row's.
    pub fn mark_clean(&mut self) {
        let _ = unsafe { sys::ghostty_render_state_clean(self.raw) };
    }

    pub fn colors(&self) -> Colors {
        let mut colors = sys::GhosttyRenderStateColors {
            size: size_of::<sys::GhosttyRenderStateColors>(),
            ..Default::default()
        };
        let _ = unsafe {
            sys::ghostty_render_state_get(
                self.raw,
                sys::GHOSTTY_RENDER_STATE_DATA_COLORS,
                (&raw mut colors).cast::<c_void>(),
            )
        };
        Colors {
            background: colors.background.into(),
            foreground: colors.foreground.into(),
            cursor: colors.cursor_has_value.then(|| colors.cursor.into()),
            palette: Box::new(colors.palette.map(Rgb::from)),
        }
    }

    pub fn cursor(&self) -> Cursor {
        let mut cursor = sys::GhosttyRenderStateCursor {
            size: size_of::<sys::GhosttyRenderStateCursor>(),
            ..Default::default()
        };
        let _ = unsafe {
            sys::ghostty_render_state_get(
                self.raw,
                sys::GHOSTTY_RENDER_STATE_DATA_CURSOR,
                (&raw mut cursor).cast::<c_void>(),
            )
        };
        Cursor {
            position: cursor
                .viewport_has_value
                .then_some((cursor.viewport_x, cursor.viewport_y)),
            visible: cursor.visible,
            blinking: cursor.blinking,
            style: match cursor.visual_style {
                sys::GHOSTTY_CURSOR_STYLE_BAR => CursorStyle::Bar,
                sys::GHOSTTY_CURSOR_STYLE_UNDERLINE => CursorStyle::Underline,
                sys::GHOSTTY_CURSOR_STYLE_BLOCK_HOLLOW => CursorStyle::BlockHollow,
                _ => CursorStyle::Block,
            },
            wide_tail: cursor.wide_tail,
        }
    }

    /// Calls `visit` for each row of the frame, from top to bottom.
    pub fn for_each_row(&mut self, mut visit: impl FnMut(&mut Row<'_>)) {
        let populated = unsafe {
            sys::ghostty_render_state_get(
                self.raw,
                sys::GHOSTTY_RENDER_STATE_DATA_ROW_ITERATOR,
                (&raw mut self.rows).cast::<c_void>(),
            )
        };
        if check(populated).is_err() {
            return;
        }
        let mut y = 0;
        while unsafe { sys::ghostty_render_state_row_iterator_next(self.rows) } {
            visit(&mut Row {
                rows: self.rows,
                cells: self.cells,
                y,
                _state: PhantomData,
            });
            y += 1;
        }
    }
}

impl Drop for RenderState {
    fn drop(&mut self) {
        unsafe {
            if !self.cells.is_null() {
                sys::ghostty_render_state_row_cells_free(self.cells);
            }
            if !self.rows.is_null() {
                sys::ghostty_render_state_row_iterator_free(self.rows);
            }
            if !self.raw.is_null() {
                sys::ghostty_render_state_free(self.raw);
            }
        }
    }
}

/// A row's identity across updates, for caching per-row work. Reuse a cached
/// row only when its id is in the new frame and the row is not dirty.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RowId(pub [u64; 2]);

/// One row of a frame.
pub struct Row<'a> {
    rows: sys::GhosttyRenderStateRowIterator,
    cells: sys::GhosttyRenderStateRowCells,
    y: u16,
    _state: PhantomData<&'a mut RenderState>,
}

impl Row<'_> {
    /// The row's position in the viewport, from 0 at the top. Rows below the
    /// viewport count on.
    pub fn y(&self) -> u16 {
        self.y
    }

    fn get<T: Default>(&self, data: sys::GhosttyRenderStateRowData) -> Result<T> {
        let mut value = T::default();
        check(unsafe { sys::ghostty_render_state_row_get(self.rows, data, (&raw mut value).cast::<c_void>()) })?;
        Ok(value)
    }

    /// Whether the row changed since it was last marked clean.
    pub fn dirty(&self) -> bool {
        self.get(sys::GHOSTTY_RENDER_STATE_ROW_DATA_DIRTY).unwrap_or(true)
    }

    pub fn id(&self) -> RowId {
        RowId(
            self.get::<sys::GhosttyRenderStateRowId>(sys::GHOSTTY_RENDER_STATE_ROW_DATA_ID)
                .map(|id| id.bits)
                .unwrap_or_default(),
        )
    }

    /// The selected columns of the row, as an inclusive `(start, end)`.
    pub fn selection(&self) -> Option<(u16, u16)> {
        let mut selection = sys::GhosttyRenderStateRowSelection {
            size: size_of::<sys::GhosttyRenderStateRowSelection>(),
            ..Default::default()
        };
        let result = unsafe {
            sys::ghostty_render_state_row_get(
                self.rows,
                sys::GHOSTTY_RENDER_STATE_ROW_DATA_SELECTION,
                (&raw mut selection).cast::<c_void>(),
            )
        };
        check(result).ok().map(|()| (selection.start_x, selection.end_x))
    }

    /// Calls `visit` for each cell of the row, from left to right.
    pub fn for_each_cell(&mut self, mut visit: impl FnMut(&Cell<'_>)) {
        let populated = unsafe {
            sys::ghostty_render_state_row_get(
                self.rows,
                sys::GHOSTTY_RENDER_STATE_ROW_DATA_CELLS,
                (&raw mut self.cells).cast::<c_void>(),
            )
        };
        if check(populated).is_err() {
            return;
        }
        let mut x = 0;
        while unsafe { sys::ghostty_render_state_row_cells_next(self.cells) } {
            visit(&Cell {
                cells: self.cells,
                x,
                _row: PhantomData,
            });
            x += 1;
        }
    }
}

/// How a cell takes part in a wide character.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Wide {
    Narrow,
    /// The first half of a character two cells wide.
    Wide,
    /// The second half of a wide character. Draw nothing.
    SpacerTail,
    /// A filler at the end of a row before a wide character that wrapped.
    SpacerHead,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Underline {
    None,
    Single,
    Double,
    Curly,
    Dotted,
    Dashed,
}

/// A cell's text attributes. Colors come from [`Cell::foreground`] and
/// [`Cell::background`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Style {
    pub bold: bool,
    pub italic: bool,
    pub faint: bool,
    pub blink: bool,
    pub inverse: bool,
    pub invisible: bool,
    pub strikethrough: bool,
    pub overline: bool,
    pub underline: Underline,
    /// The underline's own color, when it has one.
    pub underline_color: Option<StyleColor>,
}

/// A color as a style names it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum StyleColor {
    Palette(u8),
    Rgb(Rgb),
}

impl Style {
    pub const DEFAULT: Self = Self {
        bold: false,
        italic: false,
        faint: false,
        blink: false,
        inverse: false,
        invisible: false,
        strikethrough: false,
        overline: false,
        underline: Underline::None,
        underline_color: None,
    };

    fn from_raw(style: &sys::GhosttyStyle) -> Self {
        // The flag bits of `GhosttyStyleFlags`. bindgen can't translate the
        // header's cast macros, so they are repeated here.
        let flag = |bit: u32| u32::from(style.flags) & (1 << bit) != 0;
        let underline = (u32::from(style.flags) >> sys::GHOSTTY_STYLE_UNDERLINE_SHIFT) & 0x7;
        Self {
            bold: flag(0),
            italic: flag(1),
            faint: flag(2),
            blink: flag(3),
            inverse: flag(4),
            invisible: flag(5),
            strikethrough: flag(6),
            overline: flag(7),
            underline: match underline {
                0 => Underline::None,
                2 => Underline::Double,
                3 => Underline::Curly,
                4 => Underline::Dotted,
                5 => Underline::Dashed,
                _ => Underline::Single,
            },
            underline_color: match u32::from(style.underline_color.tag) {
                sys::GHOSTTY_STYLE_COLOR_PALETTE => {
                    Some(StyleColor::Palette(unsafe { style.underline_color.value.palette }))
                }
                sys::GHOSTTY_STYLE_COLOR_RGB => {
                    Some(StyleColor::Rgb(unsafe { style.underline_color.value.rgb }.into()))
                }
                _ => None,
            },
        }
    }
}

/// One cell of a row.
pub struct Cell<'a> {
    cells: sys::GhosttyRenderStateRowCells,
    x: u16,
    _row: PhantomData<&'a ()>,
}

impl Cell<'_> {
    /// The cell's column, from 0 at the left.
    pub fn x(&self) -> u16 {
        self.x
    }

    fn get<T: Default>(&self, data: sys::GhosttyRenderStateRowCellsData) -> Result<T> {
        let mut value = T::default();
        check(unsafe { sys::ghostty_render_state_row_cells_get(self.cells, data, (&raw mut value).cast::<c_void>()) })?;
        Ok(value)
    }

    /// Whether the cell has any text.
    pub fn has_text(&self) -> bool {
        self.get::<u32>(sys::GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_GRAPHEMES_LEN)
            .is_ok_and(|len| len > 0)
    }

    /// Appends the cell's grapheme cluster to `text`. Returns whether the
    /// cell had any text.
    pub fn push_text(&self, text: &mut String) -> bool {
        let mut codepoints = [0u32; 16];
        let mut buffer = sys::GhosttyCodepointBuffer {
            ptr: codepoints.as_mut_ptr(),
            cap: codepoints.len(),
            len: 0,
        };
        let result = unsafe {
            sys::ghostty_render_state_row_cells_get(
                self.cells,
                sys::GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_GRAPHEMES_BUF,
                (&raw mut buffer).cast::<c_void>(),
            )
        };
        // A cluster longer than the buffer is cut short, which only loses
        // combining marks past the sixteenth.
        if !matches!(result, sys::GHOSTTY_SUCCESS | sys::GHOSTTY_OUT_OF_SPACE) {
            return false;
        }
        let len = buffer.len.min(codepoints.len());
        text.extend(
            codepoints[..len]
                .iter()
                .filter_map(|&codepoint| char::from_u32(codepoint)),
        );
        len > 0
    }

    pub fn wide(&self) -> Wide {
        let Ok(raw) = self.get::<sys::GhosttyCell>(sys::GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_RAW) else {
            return Wide::Narrow;
        };
        let mut wide: sys::GhosttyCellWide = sys::GHOSTTY_CELL_WIDE_NARROW;
        let _ = unsafe { sys::ghostty_cell_get(raw, sys::GHOSTTY_CELL_DATA_WIDE, (&raw mut wide).cast::<c_void>()) };
        match wide {
            sys::GHOSTTY_CELL_WIDE_WIDE => Wide::Wide,
            sys::GHOSTTY_CELL_WIDE_SPACER_TAIL => Wide::SpacerTail,
            sys::GHOSTTY_CELL_WIDE_SPACER_HEAD => Wide::SpacerHead,
            _ => Wide::Narrow,
        }
    }

    /// The cell's attributes. A cell without styling has [`Style::DEFAULT`].
    pub fn style(&self) -> Style {
        if !self
            .get::<bool>(sys::GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_HAS_STYLING)
            .unwrap_or(false)
        {
            return Style::DEFAULT;
        }
        self.get::<sys::GhosttyStyle>(sys::GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_STYLE)
            .map(|style| Style::from_raw(&style))
            .unwrap_or(Style::DEFAULT)
    }

    /// The cell's own foreground color, or `None` for the default.
    pub fn foreground(&self) -> Option<Rgb> {
        self.get::<sys::GhosttyColorRgb>(sys::GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_FG_COLOR)
            .ok()
            .map(Rgb::from)
    }

    /// The cell's own background color, or `None` for the default.
    pub fn background(&self) -> Option<Rgb> {
        self.get::<sys::GhosttyColorRgb>(sys::GHOSTTY_RENDER_STATE_ROW_CELLS_DATA_BG_COLOR)
            .ok()
            .map(Rgb::from)
    }
}
