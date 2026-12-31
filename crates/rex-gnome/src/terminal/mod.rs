//! The terminal widget: draws one block's terminal and sends its input.
//!
//! The widget holds a libghostty-vt terminal that mirrors the one on the
//! server. The block's data stream feeds it: a snapshot first, then the
//! program's output, with Rex's resize and theme messages in between. The
//! widget never encodes keys or talks to a pty. It reports key events and
//! the size it has room for, and its owner sends those to the server.

mod boxdraw;
pub mod copy_mode;
pub mod cursor;
mod scrolling;

use std::cell::{Cell, OnceCell, RefCell};
use std::collections::HashMap;
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
use std::rc::Rc;
use std::time::Duration;

use ghostty_vt::{
    CursorStyle, Dirty, Geometry, Pointer, RenderState, Rgb, RowId, Scroll, Style, Terminal, Underline, Wide,
};
use gtk::prelude::*;
use gtk::subclass::prelude::*;
use gtk::{gdk, glib, graphene, gsk, pango};
use rex_protocol::stream::{RexMessage, TerminalDemux, TerminalItem, Theme};
use rex_protocol::types::KeyEvent;

use crate::keys;
use crate::theme::TerminalTheme;
use copy_mode::{CopyMode, FindChar, SelectKind};
use cursor::{Area, Flash, Trail, Way};
use scrolling::Glide;

/// How fast the cursor blinks when a program asks for a blinking cursor
/// and the settings have none.
const CURSOR_BLINK: Duration = Duration::from_millis(600);

/// The least contrast between text and its background that Improve Text
/// Contrast leaves alone, as a WCAG contrast ratio.
const MINIMUM_CONTRAST: f32 = 3.0;

/// Extra width for each cell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spacing {
    Pixels(f32),
    /// A part of the cell's own width, where 1 is the whole width.
    Fraction(f32),
}

impl Spacing {
    /// Reads a setting such as `1px`, `-0.5`, or `5%`. Anything else is no
    /// spacing.
    pub fn parse(text: &str) -> Self {
        let text = text.trim();
        if let Some(percent) = text.strip_suffix('%') {
            return percent.trim().parse::<f32>().map_or(Self::Pixels(0.0), |percent| {
                Self::Fraction((percent / 100.0).clamp(-0.5, 2.0))
            });
        }
        let pixels = text.strip_suffix("px").unwrap_or(text).trim().parse::<f32>();
        Self::Pixels(pixels.map_or(0.0, |pixels| pixels.clamp(-4.0, 40.0)))
    }
}

/// Where a selection's color comes from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SelectionColor {
    /// The theme's selection color.
    #[default]
    Theme,
    CellForeground,
    CellBackground,
}

impl SelectionColor {
    pub fn parse(name: &str) -> Self {
        match name {
            "cell_foreground" => Self::CellForeground,
            "cell_background" => Self::CellBackground,
            _ => Self::Theme,
        }
    }
}

/// When the cells at the grid's edge color the space around it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PaddingColor {
    #[default]
    Off,
    /// For a full-screen program only.
    Automatic,
    Always,
}

impl PaddingColor {
    pub fn parse(name: &str) -> Self {
        match name {
            "automatic" => Self::Automatic,
            "always" => Self::Always,
            _ => Self::Off,
        }
    }
}

/// How the widget draws and behaves, from the settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Options {
    /// Space between the widget's edge and the grid, in pixels.
    pub padding_x: f32,
    pub padding_y: f32,
    pub padding_color: PaddingColor,
    /// A row's height as a multiple of the font's line. Rex for Mac's
    /// default is the same 1.2.
    pub line_height: f32,
    pub spacing: Spacing,
    pub ligatures: bool,
    /// Whether bold and italic text are drawn so.
    pub bold: bool,
    pub italic: bool,
    pub smoothing: bool,
    /// Whether text too close in color to its background is adjusted.
    pub contrast: bool,
    /// Whether colors outside the theme move to the nearest theme color.
    pub force_palette: bool,
    /// Whether the theme's background is left out, for the color of the pane
    /// behind to show.
    pub clear_background: bool,
    /// Whether bold text in one of the eight plain colors uses the bright
    /// one.
    pub bold_bright: bool,
    /// The cursor's shape and blink when no program chose one.
    pub cursor_style: CursorStyle,
    /// The time between the cursor's blinks. `None` for a steady cursor.
    pub cursor_blink: Option<Duration>,
    /// Whether a program's choice of cursor is ignored.
    pub cursor_force: bool,
    pub selection_foreground: SelectionColor,
    pub selection_background: SelectionColor,
    /// Whether finishing a selection also copies it to the clipboard.
    pub copy_on_select: bool,
    /// Whether Ctrl+click opens links.
    pub open_links: bool,
    /// Whether the history scrolls by pixels, not by whole lines.
    pub smooth_scrolling: bool,
    /// Whether the text wraps anew in the frame in which the size changes,
    /// before the server says that the program has the new size.
    pub smooth_resizing: bool,
    /// Whether the cursor glides from one cell to the next.
    pub smooth_cursor: bool,
    /// The trail that the cursor leaves.
    pub cursor_trail: Option<Trail>,
    /// Whether copied text lights up for a moment.
    pub copy_flash: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            padding_x: 10.0,
            padding_y: 6.0,
            padding_color: PaddingColor::Off,
            line_height: 1.2,
            spacing: Spacing::Pixels(0.0),
            ligatures: true,
            bold: true,
            italic: true,
            smoothing: true,
            contrast: false,
            force_palette: false,
            clear_background: false,
            bold_bright: false,
            cursor_style: CursorStyle::Block,
            cursor_blink: None,
            cursor_force: false,
            selection_foreground: SelectionColor::Theme,
            selection_background: SelectionColor::Theme,
            copy_on_select: false,
            open_links: false,
            smooth_scrolling: false,
            smooth_resizing: false,
            smooth_cursor: false,
            cursor_trail: None,
            copy_flash: false,
        }
    }
}

impl Options {
    /// The cursor shape a setting names: `block`, `bar`, or `underline`.
    pub fn cursor_style(name: &str) -> CursorStyle {
        match name {
            "bar" => CursorStyle::Bar,
            "underline" => CursorStyle::Underline,
            _ => CursorStyle::Block,
        }
    }
}

/// A color's brightness as WCAG measures it, from 0 to 1.
fn luminance(color: Rgb) -> f32 {
    let channel = |value: u8| {
        let value = f32::from(value) / 255.0;
        if value <= 0.03928 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(color.r) + 0.7152 * channel(color.g) + 0.0722 * channel(color.b)
}

fn contrast_ratio(first: Rgb, second: Rgb) -> f32 {
    let (first, second) = (luminance(first), luminance(second));
    (first.max(second) + 0.05) / (first.min(second) + 0.05)
}

/// Moves a text color away from its background until the two are far
/// enough apart to read: toward white on a dark background, and toward
/// black on a light one.
fn with_contrast(foreground: Rgb, background: Rgb) -> Rgb {
    if contrast_ratio(foreground, background) >= MINIMUM_CONTRAST {
        return foreground;
    }
    let target = if luminance(background) < 0.5 {
        Rgb::new(255, 255, 255)
    } else {
        Rgb::new(0, 0, 0)
    };
    (1..=10)
        .map(|step| crate::theme::mix(foreground, target, f64::from(step) / 10.0))
        .find(|color| contrast_ratio(*color, background) >= MINIMUM_CONTRAST)
        .unwrap_or(target)
}

/// The color of `known` that is nearest to a color.
fn nearest(color: Rgb, known: &[Rgb]) -> Rgb {
    let distance = |other: &Rgb| {
        let part = |a: u8, b: u8| (i32::from(a) - i32::from(b)).pow(2);
        part(color.r, other.r) * 3 + part(color.g, other.g) * 4 + part(color.b, other.b) * 2
    };
    known.iter().copied().min_by_key(distance).unwrap_or(color)
}

/// How long a terminal shows in the widget's size without word from the
/// server that it has that size.
const PREVIEW_TIME: Duration = Duration::from_secs(1);

/// The most rows, with the history, that a terminal has when it is copied to
/// wrap anew in the same frame. A copy of these takes about 7 ms.
const PREVIEW_ROWS: u64 = 10_000;

/// How long to wait for the size to settle before asking the server for it.
const RESIZE_DELAY: Duration = Duration::from_millis(40);

/// Lines one notch of a mouse wheel scrolls.
const WHEEL_LINES: f64 = 3.0;

/// How far smooth scrolling moves for each pixel that a touchpad reports.
/// GTK's own scrolled views use the same factor.
const TOUCHPAD_SPEED: f64 = 2.5;

/// The most steps that a program is sent for one movement.
const MOST_STEPS: u32 = 100;

/// How long a wheel with fine steps must rest before the view moves on to a
/// whole row.
const WHEEL_REST: Duration = Duration::from_millis(150);

/// The width the selection gesture is told a cell has. Real cells are a
/// fraction of a pixel wide, so pointer positions are scaled to this instead.
const GESTURE_CELL_WIDTH: u32 = 100;

/// Input for the terminal's program, for the owner to send to the server.
#[derive(Clone, Debug)]
pub enum Input {
    /// A key event, for `client.key`.
    Key(KeyEvent),
    /// The widget gained or lost the keyboard focus.
    Focus(bool),
    /// A pointer event for a program that asked for them.
    Mouse {
        /// `press`, `release`, or `motion`.
        action: &'static str,
        /// The button pressed, released, or held during the motion.
        button: Option<&'static str>,
        column: u16,
        row: u16,
        mods: String,
    },
    /// The wheel or a touchpad scrolled a full-screen program by one step.
    Wheel {
        /// 1 to the right, -1 to the left, or 0.
        across: i32,
        /// 1 down, -1 up, or 0.
        down: i32,
        column: u16,
        row: u16,
        mods: String,
    },
    /// Text to paste, from a middle click.
    Paste(String),
}

/// What the widget asks of its owner.
pub struct Handlers {
    pub input: Box<dyn Fn(Input)>,
    /// A key press was sent. The owner can feed the widget its echo now.
    pub key_sent: Box<dyn Fn()>,
    /// The widget has room for this many columns and rows, with cells this
    /// many pixels wide and high.
    pub resize: Box<dyn Fn(u16, u16, u32, u32)>,
    /// Whether the terminal takes the size that the widget asks for. It
    /// follows only the client that owns it.
    pub owns: Box<dyn Fn() -> bool>,
    /// The person Ctrl+clicked a link.
    pub open_link: Box<dyn Fn(String)>,
    /// The person asked for the menu at a point of the widget, with the
    /// link under it if there is one.
    pub context_menu: Box<dyn Fn(f64, f64, Option<String>)>,
    /// Files were dropped on the widget.
    pub drop_files: Box<dyn Fn(Vec<std::path::PathBuf>)>,
}

fn button_name(button: u32) -> Option<&'static str> {
    match button {
        gdk::BUTTON_PRIMARY => Some("left"),
        gdk::BUTTON_MIDDLE => Some("middle"),
        gdk::BUTTON_SECONDARY => Some("right"),
        _ => None,
    }
}

/// The size of a cell, in logical pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Metrics {
    cell_width: f32,
    cell_height: f32,
    /// Distance from the top of a cell to the top of its text.
    text_offset: f32,
    /// How much wider a cell is than the font's own advance.
    letter_spacing: f32,
}

/// What a text run is drawn with. Cells that share it join into one run.
#[derive(Clone, Copy, PartialEq)]
struct RunStyle {
    color: Rgb,
    faint: bool,
    bold: bool,
    italic: bool,
    underline: Underline,
    strikethrough: bool,
}

/// One drawn row, and the colors at its edges for the space around the
/// grid.
#[derive(Clone)]
struct RowDraw {
    node: Option<gsk::RenderNode>,
    /// Stands for the cells that the node was made from.
    cells: u64,
    /// The backgrounds of the first and last cells.
    left: Option<Rgb>,
    right: Option<Rgb>,
    /// The background every cell of the row has, if they all share one.
    uniform: Option<Rgb>,
}

/// What a row's text is drawn with, from the options.
#[derive(Clone, Copy)]
struct TextOptions {
    bold: bool,
    italic: bool,
    ligatures: bool,
    /// Space to add after each character, in Pango units.
    letter_spacing: i32,
}

#[derive(Hash)]
struct CellData {
    text: String,
    foreground: Rgb,
    background: Option<Rgb>,
    style: Style,
    wide: Wide,
}

fn rgba(color: Rgb, alpha: f32) -> gdk::RGBA {
    gdk::RGBA::new(
        f32::from(color.r) / 255.0,
        f32::from(color.g) / 255.0,
        f32::from(color.b) / 255.0,
        alpha,
    )
}

/// Whether a cell's text can share a layout with its neighbors. Printable
/// ASCII has the font's own advance, so a run of it stays on the grid.
fn is_simple(text: &str) -> bool {
    text.len() == 1 && matches!(text.as_bytes()[0], 0x21..=0x7e)
}

/// What a frame shows over its rows.
struct Over<'a> {
    theme: &'a TerminalTheme,
    colors: &'a ghostty_vt::Colors,
    cursor: ghostty_vt::Cursor,
    /// The cell under the cursor.
    cursor_cell: Option<CellData>,
    /// How far the rows are above their places.
    shift: f32,
    /// Whether the cursor is in its place at once, because the cells moved
    /// and not the cursor.
    jumps: bool,
}

/// What a scroll over the terminal moves.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Scrolls {
    #[default]
    History,
    /// A full-screen program that asks for the wheel.
    Program,
    /// A full-screen program that doesn't, such as a pager.
    Pager,
}

/// Adds a movement to what is left of the ones before it, and takes the
/// whole steps out.
fn whole_steps(left: &Cell<f64>, movement: f64) -> i32 {
    let total = left.get() + movement;
    left.set(total.fract());
    total.trunc() as i32
}

/// How many frames showed something, and how many rows they had to shape, for
/// tests. These moments are too short
/// to look for from outside.
#[derive(Clone, Copy, Debug, Default)]
pub struct Frames {
    /// The terminal had another size than the widget.
    pub misfit: u32,
    /// The cursor was between two cells.
    pub glide: u32,
    pub trail: u32,
    pub flash: u32,
    /// The rows that had their text shaped.
    pub shaped: u32,
}

mod imp {
    use super::*;

    /// A copy of the terminal that has the widget's size already. The first
    /// one keeps the server's size, because the program's output is made for
    /// that size.
    pub struct Preview {
        terminal: Terminal,
        render: Option<RenderState>,
    }

    #[derive(Default)]
    pub struct TerminalView {
        pub terminal: RefCell<Option<Terminal>>,
        pub render: RefCell<Option<RenderState>>,
        pub demux: RefCell<Option<TerminalDemux>>,
        /// The drawn rows of the last frame, for rows that didn't change.
        pub(super) row_cache: RefCell<HashMap<RowId, RowDraw>>,
        pub font: RefCell<Option<pango::FontDescription>>,
        metrics: Cell<Option<Metrics>>,
        pub theme: RefCell<Option<Rc<TerminalTheme>>>,
        pub options: Cell<Options>,
        /// The grid size last asked of the server.
        pub requested: Cell<(u16, u16)>,
        pub resize_timer: RefCell<Option<glib::SourceId>>,
        /// What shows until the server's terminal has the widget's size.
        pub preview: RefCell<Option<Preview>>,
        pub preview_timer: RefCell<Option<glib::SourceId>>,
        /// The cursor's way to its cell.
        way: Cell<Option<Way>>,
        flash: RefCell<Option<Flash>>,
        /// Whether a tick callback draws each frame for one of these.
        ticking: Cell<bool>,
        /// The grid of the last frame.
        drawn_grid: Cell<(u16, u16)>,
        pub frames: Cell<Frames>,
        pub handlers: RefCell<Option<Rc<Handlers>>>,
        pub im: OnceCell<gtk::IMMulticontext>,
        /// The key press the input method is looking at, and whether it is
        /// a repeat.
        pub pending_key: RefCell<Option<(gdk::KeyEvent, keys::Action)>>,
        /// The key that is held down. GDK doesn't say whether a press is a
        /// repeat, so a second press of the held key counts as one.
        pub held_key: Cell<Option<u32>>,
        pub focused: Cell<bool>,
        pub blink_on: Cell<bool>,
        pub blink_timer: RefCell<Option<glib::SourceId>>,
        /// The part of a line or a step that scrolling by whole ones has yet
        /// to move.
        pub scroll_remainder: Cell<f64>,
        /// The same for a scroll to the side.
        scroll_remainder_x: Cell<f64>,
        /// How much of the viewport's first row smooth scrolling has moved
        /// out of view, from 0 up to 1.
        pub scroll_part: Cell<f64>,
        glide: Cell<Option<Glide>>,
        /// What the glide moves.
        glide_scrolls: Cell<Scrolls>,
        /// Whether a tick callback moves the glide on.
        gliding: Cell<bool>,
        /// When the wheel last turned, in microseconds.
        wheel_turned: Cell<i64>,
        pub exit_code: Cell<Option<i64>>,
        /// Where a press began, and with which button.
        pub press: Cell<Option<(f64, f64, u32)>>,
        /// Whether the press is selecting text, as opposed to being
        /// reported to the program.
        pub selecting: Cell<bool>,
        /// The cell the pointer was last over.
        pub pointer_cell: Cell<(u16, u16)>,
        /// Copy mode's cursor and selection, while it is on.
        pub copy: RefCell<Option<CopyMode>>,
        /// Text an input method is composing, shown at the cursor until it
        /// is committed.
        pub preedit: RefCell<String>,
        /// The cursor's place last told to the input method, so that its
        /// window opens beside the cursor.
        pub im_cursor: Cell<Option<(i32, i32, i32, i32)>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for TerminalView {
        const NAME: &'static str = "RexTerminalView";
        type Type = super::TerminalView;
        type ParentType = gtk::Widget;

        fn class_init(class: &mut Self::Class) {
            class.set_css_name("rex-terminal");
            class.set_accessible_role(gtk::AccessibleRole::Terminal);
        }
    }

    impl ObjectImpl for TerminalView {
        fn constructed(&self) {
            self.parent_constructed();
            let widget = self.obj();
            widget.set_focusable(true);
            widget.set_can_focus(true);
            widget.set_hexpand(true);
            widget.set_vexpand(true);
            widget.set_overflow(gtk::Overflow::Hidden);
            self.blink_on.set(true);

            let im = gtk::IMMulticontext::new();
            im.set_client_widget(Some(&*widget));
            im.connect_commit(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_, text| this.committed(text)
            ));
            im.connect_preedit_changed(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |im| {
                    let (text, _, _) = im.preedit_string();
                    this.preedit.replace(text.to_string());
                    this.obj().queue_draw();
                }
            ));
            im.connect_preedit_end(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| {
                    this.preedit.borrow_mut().clear();
                    this.obj().queue_draw();
                }
            ));
            self.im.set(im).expect("constructed runs once");

            let key = gtk::EventControllerKey::new();
            key.connect_key_pressed(glib::clone!(
                #[weak(rename_to = this)]
                self,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |controller, _, _, _| this.key_pressed(controller)
            ));
            key.connect_key_released(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |controller, _, _, _| this.key_released(controller)
            ));
            widget.add_controller(key);

            let focus = gtk::EventControllerFocus::new();
            focus.connect_enter(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| this.set_focused(true)
            ));
            focus.connect_leave(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| this.set_focused(false)
            ));
            widget.add_controller(focus);

            // One gesture follows a press through its drag to its release,
            // for any button.
            let drag = gtk::GestureDrag::new();
            drag.set_button(0);
            drag.connect_drag_begin(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |gesture, x, y| this.pressed(gesture, x, y)
            ));
            drag.connect_drag_update(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |gesture, dx, dy| this.dragged(gesture, dx, dy)
            ));
            drag.connect_drag_end(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |gesture, dx, dy| this.released(gesture, dx, dy)
            ));
            widget.add_controller(drag);

            let motion = gtk::EventControllerMotion::new();
            motion.connect_motion(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |controller, x, y| this.moved(controller.current_event_state(), x, y)
            ));
            // The wheel reports the cell under the pointer, which is known
            // from the moment the pointer comes in, before it moves.
            motion.connect_enter(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_, x, y| this.pointer_cell.set(this.cell_at(x, y))
            ));
            widget.add_controller(motion);

            let scroll = gtk::EventControllerScroll::new(
                gtk::EventControllerScrollFlags::BOTH_AXES | gtk::EventControllerScrollFlags::KINETIC,
            );
            // Fingers on the touchpad stop a view that runs on.
            scroll.connect_scroll_begin(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |_| {
                    this.glide.set(None);
                    this.scroll_remainder.set(0.0);
                    this.scroll_remainder_x.set(0.0);
                }
            ));
            scroll.connect_decelerate(glib::clone!(
                #[weak(rename_to = this)]
                self,
                move |controller, across, down| this.let_go(controller, across, down)
            ));
            scroll.connect_scroll(glib::clone!(
                #[weak(rename_to = this)]
                self,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |controller, dx, dy| this.scrolled(controller, dx, dy)
            ));
            widget.add_controller(scroll);

            // Files dropped on the terminal go to its owner, which types
            // their paths. Dropped text is pasted.
            let drop = gtk::DropTarget::new(glib::Type::INVALID, gdk::DragAction::COPY);
            drop.set_types(&[gdk::FileList::static_type(), glib::Type::STRING]);
            drop.connect_drop(glib::clone!(
                #[weak(rename_to = this)]
                self,
                #[upgrade_or]
                false,
                move |_, value, _, _| {
                    let Some(handlers) = this.handlers() else {
                        return false;
                    };
                    if let Ok(files) = value.get::<gdk::FileList>() {
                        let paths: Vec<_> = files.files().iter().filter_map(|file| file.path()).collect();
                        if paths.is_empty() {
                            return false;
                        }
                        (handlers.drop_files)(paths);
                        return true;
                    }
                    match value.get::<String>() {
                        Ok(text) if !text.is_empty() => {
                            (handlers.input)(Input::Paste(text));
                            true
                        }
                        _ => false,
                    }
                }
            ));
            widget.add_controller(drop);

            widget.connect_scale_factor_notify(|widget| widget.imp().invalidate_metrics());
        }

        fn dispose(&self) {
            if let Some(timer) = self.resize_timer.take() {
                timer.remove();
            }
            for timer in [&self.blink_timer, &self.preview_timer] {
                if let Some(timer) = timer.take() {
                    timer.remove();
                }
            }
        }
    }

    impl WidgetImpl for TerminalView {
        fn measure(&self, orientation: gtk::Orientation, _for_size: i32) -> (i32, i32, i32, i32) {
            let metrics = self.metrics();
            let options = self.options.get();
            let (minimum, natural) = if orientation == gtk::Orientation::Horizontal {
                (
                    metrics.cell_width * 4.0 + options.padding_x * 2.0,
                    metrics.cell_width * 80.0 + options.padding_x * 2.0,
                )
            } else {
                (
                    metrics.cell_height * 2.0 + options.padding_y * 2.0,
                    metrics.cell_height * 24.0 + options.padding_y * 2.0,
                )
            };
            (minimum.ceil() as i32, natural.ceil() as i32, -1, -1)
        }

        fn unmap(&self) {
            // Nothing moves on while nobody sees it.
            self.stop_scrolling();
            self.parent_unmap();
        }

        fn size_allocate(&self, width: i32, height: i32, _baseline: i32) {
            let Some((cols, rows)) = self.grid_for(width, height) else {
                return;
            };
            self.reflow(cols, rows);
            if self.requested.get() == (cols, rows) {
                return;
            }
            // Wait for the size to settle, so that dragging a window edge
            // doesn't ask the server for every size along the way.
            if let Some(timer) = self.resize_timer.take() {
                timer.remove();
            }
            let timer = glib::timeout_add_local_once(
                RESIZE_DELAY,
                glib::clone!(
                    #[weak(rename_to = this)]
                    self,
                    move || {
                        this.resize_timer.take();
                        this.request_size(false);
                    }
                ),
            );
            self.resize_timer.replace(Some(timer));
        }

        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            self.draw(snapshot);
        }
    }

    impl TerminalView {
        fn handlers(&self) -> Option<Rc<Handlers>> {
            self.handlers.borrow().clone()
        }

        fn theme(&self) -> Rc<TerminalTheme> {
            self.theme
                .borrow()
                .clone()
                .unwrap_or_else(|| Rc::new(crate::theme::default_for(false)))
        }

        pub fn invalidate_metrics(&self) {
            self.metrics.set(None);
            self.row_cache.borrow_mut().clear();
            self.requested.set((0, 0));
            self.obj().queue_resize();
        }

        /// The cell size for the widget's font, measured once and kept.
        pub(super) fn metrics(&self) -> Metrics {
            if let Some(metrics) = self.metrics.get() {
                return metrics;
            }
            let context = self.obj().pango_context();
            let font = self.font.borrow();
            let layout = pango::Layout::new(&context);
            layout.set_font_description(font.as_ref());
            // The advance of one cell, averaged over a run so that it keeps
            // the fraction of a pixel that a single glyph would round away.
            layout.set_text("MMMMMMMMMMMMMMMMMMMM");
            let (width, height) = layout.size();
            let glyph_width = (width as f32 / pango::SCALE as f32 / 20.0).max(1.0);
            let options = self.options.get();
            let spacing = match options.spacing {
                Spacing::Pixels(pixels) => pixels,
                Spacing::Fraction(fraction) => glyph_width * fraction,
            };
            let cell_width = (glyph_width + spacing).max(1.0);
            let line = height as f32 / pango::SCALE as f32;
            let cell_height = (line * options.line_height.clamp(0.5, 4.0)).ceil().max(1.0);
            let metrics = Metrics {
                cell_width,
                cell_height,
                text_offset: ((cell_height - line) / 2.0).floor(),
                letter_spacing: cell_width - glyph_width,
            };
            self.metrics.set(Some(metrics));
            metrics
        }

        /// The grid that fits in a widget of this size.
        fn grid_for(&self, width: i32, height: i32) -> Option<(u16, u16)> {
            if width <= 0 || height <= 0 {
                return None;
            }
            let metrics = self.metrics();
            let options = self.options.get();
            let cols = ((width as f32 - options.padding_x * 2.0) / metrics.cell_width).floor();
            let rows = ((height as f32 - options.padding_y * 2.0) / metrics.cell_height).floor();
            Some((cols.clamp(2.0, 2000.0) as u16, rows.clamp(1.0, 1000.0) as u16))
        }

        /// Wraps the text anew for the widget's size, in a copy of the
        /// terminal, while the server does not have that size yet.
        fn reflow(&self, cols: u16, rows: u16) {
            let owns = self.handlers().is_some_and(|handlers| (handlers.owns)());
            let terminal = self.terminal.borrow();
            let Some(terminal) = terminal
                .as_ref()
                .filter(|terminal| (terminal.cols(), terminal.rows()) != (cols, rows))
                .filter(|_| owns && self.options.get().smooth_resizing)
            else {
                self.end_preview();
                return;
            };
            let mut preview = self.preview.borrow_mut();
            if preview.is_none() {
                // The copy is at the bottom, and has no selection or matches.
                let plain = terminal.viewport_at_bottom()
                    && !terminal.has_selection()
                    && !terminal.search_active()
                    && self.copy.borrow().is_none();
                if !plain || terminal.scrollbar().total > PREVIEW_ROWS {
                    return;
                }
                // There is no copy in the middle of an escape sequence.
                let Ok(copy) = terminal.try_copy() else {
                    return;
                };
                *preview = Some(Preview {
                    terminal: copy,
                    render: None,
                });
                self.row_cache.borrow_mut().clear();
            }
            let metrics = self.metrics();
            let resized = preview.as_mut().is_some_and(|preview| {
                let (width, height) = (metrics.cell_width.round() as u32, metrics.cell_height.round() as u32);
                preview.terminal.resize(cols, rows, width, height).is_ok()
            });
            drop(preview);
            if !resized {
                self.end_preview();
                return;
            }
            if let Some(timer) = self.preview_timer.take() {
                timer.remove();
            }
            let timer = glib::timeout_add_local_once(
                PREVIEW_TIME,
                glib::clone!(
                    #[weak(rename_to = this)]
                    self,
                    move || {
                        this.preview_timer.take();
                        this.end_preview();
                    }
                ),
            );
            self.preview_timer.replace(Some(timer));
        }

        /// Shows the terminal as the server has it.
        pub fn end_preview(&self) {
            if let Some(timer) = self.preview_timer.take() {
                timer.remove();
            }
            if self.preview.take().is_some() {
                self.row_cache.borrow_mut().clear();
                self.obj().queue_draw();
            }
        }

        /// Tells the owner the size the widget has room for. With `force`, it
        /// does so even if the size is the one last reported.
        pub fn request_size(&self, force: bool) {
            let widget = self.obj();
            let Some((cols, rows)) = self.grid_for(widget.width(), widget.height()) else {
                return;
            };
            if !force && self.requested.get() == (cols, rows) {
                return;
            }
            self.requested.set((cols, rows));
            let metrics = self.metrics();
            let scale = widget.scale_factor() as f32;
            if let Some(handlers) = self.handlers() {
                (handlers.resize)(
                    cols,
                    rows,
                    (metrics.cell_width * scale).round().max(1.0) as u32,
                    (metrics.cell_height * scale).round().max(1.0) as u32,
                );
            }
        }

        fn committed(&self, text: &str) {
            let Some(handlers) = self.handlers() else {
                return;
            };
            // Take the key, so that a second commit for the same press is
            // sent as plain text instead of repeating the key.
            let event = match self.pending_key.take() {
                Some((key, action)) => keys::key_event(&key, action, Some(text)),
                None => keys::text_event(text),
            };
            (handlers.input)(Input::Key(event));
        }

        fn key_pressed(&self, controller: &gtk::EventControllerKey) -> glib::Propagation {
            let Some(event) = controller
                .current_event()
                .and_then(|event| event.downcast::<gdk::KeyEvent>().ok())
            else {
                return glib::Propagation::Proceed;
            };
            let Some(handlers) = self.handlers() else {
                return glib::Propagation::Proceed;
            };
            // Typing returns the view to the live screen.
            if !event.is_modifier() {
                self.stop_scrolling();
                if let Some(terminal) = self.terminal.borrow_mut().as_mut()
                    && !terminal.viewport_at_bottom()
                {
                    terminal.scroll(Scroll::Bottom);
                    self.obj().queue_draw();
                }
            }

            let action = if self.held_key.replace(Some(event.keycode())) == Some(event.keycode()) {
                keys::Action::Repeat
            } else {
                keys::Action::Press
            };
            let im = self.im.get().expect("set in constructed");
            self.pending_key.replace(Some((event.clone(), action)));
            let filtered = im.filter_keypress(&event);
            let uncommitted = self.pending_key.take().is_some();
            if filtered {
                // The input method took the key. If it committed text, the
                // commit handler sent the key. Otherwise it is composing.
                if !uncommitted {
                    (handlers.key_sent)();
                }
                return glib::Propagation::Stop;
            }
            if uncommitted {
                (handlers.input)(Input::Key(keys::key_event(&event, action, None)));
            }
            self.restart_blink();
            (handlers.key_sent)();
            glib::Propagation::Stop
        }

        fn key_released(&self, controller: &gtk::EventControllerKey) {
            let Some(event) = controller
                .current_event()
                .and_then(|event| event.downcast::<gdk::KeyEvent>().ok())
            else {
                return;
            };
            if self.held_key.get() == Some(event.keycode()) {
                self.held_key.set(None);
            }
            let im = self.im.get().expect("set in constructed");
            if im.filter_keypress(&event) {
                return;
            }
            if let Some(handlers) = self.handlers() {
                (handlers.input)(Input::Key(keys::key_event(&event, keys::Action::Release, None)));
            }
        }

        fn set_focused(&self, focused: bool) {
            if self.focused.replace(focused) == focused {
                return;
            }
            let im = self.im.get().expect("set in constructed");
            if focused {
                im.focus_in();
                self.restart_blink();
            } else {
                im.focus_out();
                if let Some(timer) = self.blink_timer.take() {
                    timer.remove();
                }
            }
            if let Some(handlers) = self.handlers() {
                (handlers.input)(Input::Focus(focused));
            }
            self.obj().queue_draw();
        }

        /// Shows the cursor and starts its blink over, as after typing.
        pub(super) fn restart_blink(&self) {
            self.blink_on.set(true);
            if let Some(timer) = self.blink_timer.take() {
                timer.remove();
            }
            if !self.focused.get() {
                return;
            }
            let timer = glib::timeout_add_local(
                self.options.get().cursor_blink.unwrap_or(CURSOR_BLINK),
                glib::clone!(
                    #[weak(rename_to = this)]
                    self,
                    #[upgrade_or]
                    glib::ControlFlow::Break,
                    move || {
                        this.blink_on.set(!this.blink_on.get());
                        this.obj().queue_draw();
                        glib::ControlFlow::Continue
                    }
                ),
            );
            self.blink_timer.replace(Some(timer));
        }

        /// The cell under a point of the widget.
        fn cell_at(&self, x: f64, y: f64) -> (u16, u16) {
            let metrics = self.metrics();
            let (cols, rows) = self
                .terminal
                .borrow()
                .as_ref()
                .map_or((1, 1), |terminal| (terminal.cols().max(1), terminal.rows().max(1)));
            let options = self.options.get();
            let column = ((x as f32 - options.padding_x) / metrics.cell_width).floor();
            let row = ((y as f32 - options.padding_y + self.scroll_shift()) / metrics.cell_height).floor();
            (
                column.clamp(0.0, f32::from(cols - 1)) as u16,
                row.clamp(0.0, f32::from(rows - 1)) as u16,
            )
        }

        /// A point of the widget as the selection gesture wants it.
        fn pointer_at(&self, x: f64, y: f64) -> Pointer {
            let (column, row) = self.cell_at(x, y);
            let cells = (x as f32 - self.options.get().padding_x) / self.metrics().cell_width;
            Pointer {
                column,
                row,
                x: f64::from(cells.max(0.0)) * f64::from(GESTURE_CELL_WIDTH),
                y,
            }
        }

        /// Whether pointer events go to the program instead of selecting
        /// text. Holding Shift always selects.
        fn reports_mouse(&self, state: gdk::ModifierType) -> bool {
            !state.contains(gdk::ModifierType::SHIFT_MASK)
                && self.terminal.borrow().as_ref().is_some_and(Terminal::mouse_tracking)
        }

        fn send_mouse(
            &self,
            action: &'static str,
            button: Option<&'static str>,
            x: f64,
            y: f64,
            state: gdk::ModifierType,
        ) {
            let (column, row) = self.cell_at(x, y);
            if let Some(handlers) = self.handlers() {
                (handlers.input)(Input::Mouse {
                    action,
                    button,
                    column,
                    row,
                    mods: keys::mods_string(state),
                });
            }
        }

        fn selection_changed(&self) {
            self.row_cache.borrow_mut().clear();
            self.obj().queue_draw();
        }

        fn pressed(&self, gesture: &gtk::GestureDrag, x: f64, y: f64) {
            let widget = self.obj();
            widget.grab_focus();
            let button = gesture.current_button();
            let state = gesture.current_event_state();
            self.press.set(Some((x, y, button)));
            self.selecting.set(false);
            // What was pressed stays under the pointer.
            self.glide.set(None);

            if self.reports_mouse(state) {
                self.send_mouse("press", button_name(button), x, y, state);
                return;
            }
            match button {
                gdk::BUTTON_PRIMARY
                    if state.contains(gdk::ModifierType::CONTROL_MASK) && self.options.get().open_links =>
                {
                    let (column, row) = self.cell_at(x, y);
                    let link = widget.link_at(column, row);
                    if let (Some(link), Some(handlers)) = (link, self.handlers()) {
                        (handlers.open_link)(link);
                    }
                }
                gdk::BUTTON_PRIMARY => {
                    let settings = widget.settings();
                    let interval_ns = u64::try_from(settings.gtk_double_click_time()).unwrap_or(400) * 1_000_000;
                    let distance = f64::from(settings.gtk_double_click_distance().max(1));
                    let time_ns = u64::try_from(glib::monotonic_time()).unwrap_or(0) * 1_000;
                    let pointer = self.pointer_at(x, y);
                    if let Some(terminal) = self.terminal.borrow_mut().as_mut() {
                        terminal.select_press(pointer, time_ns, interval_ns, distance);
                    }
                    self.selecting.set(true);
                    self.selection_changed();
                }
                gdk::BUTTON_SECONDARY => {
                    let (column, row) = self.cell_at(x, y);
                    let link = widget.link_at(column, row);
                    if let Some(handlers) = self.handlers() {
                        (handlers.context_menu)(x, y, link);
                    }
                }
                gdk::BUTTON_MIDDLE => {
                    // A middle click pastes the selection, as on any Linux
                    // terminal.
                    let handlers = self.handlers();
                    widget
                        .primary_clipboard()
                        .read_text_async(gtk::gio::Cancellable::NONE, move |text| {
                            if let (Ok(Some(text)), Some(handlers)) = (text, handlers)
                                && !text.is_empty()
                            {
                                (handlers.input)(Input::Paste(text.to_string()));
                            }
                        });
                }
                _ => {}
            }
        }

        fn dragged(&self, gesture: &gtk::GestureDrag, dx: f64, dy: f64) {
            let Some((start_x, start_y, button)) = self.press.get() else {
                return;
            };
            let (x, y) = (start_x + dx, start_y + dy);
            let state = gesture.current_event_state();
            if self.selecting.get() {
                let pointer = self.pointer_at(x, y);
                let rectangle = state.contains(gdk::ModifierType::ALT_MASK);
                if let Some(terminal) = self.terminal.borrow_mut().as_mut() {
                    let geometry = Geometry {
                        columns: u32::from(terminal.cols().max(1)),
                        cell_width: GESTURE_CELL_WIDTH,
                        padding_left: 0,
                        surface_height: u32::try_from(self.obj().height()).unwrap_or(1).max(1),
                    };
                    terminal.select_drag(pointer, geometry, rectangle);
                }
                self.selection_changed();
            } else if self.reports_mouse(state) {
                let cell = self.cell_at(x, y);
                if self.pointer_cell.replace(cell) != cell {
                    self.send_mouse("motion", button_name(button), x, y, state);
                }
            }
        }

        fn released(&self, gesture: &gtk::GestureDrag, dx: f64, dy: f64) {
            let Some((start_x, start_y, button)) = self.press.take() else {
                return;
            };
            let (x, y) = (start_x + dx, start_y + dy);
            let state = gesture.current_event_state();
            self.settle();
            if self.selecting.replace(false) {
                let pointer = self.pointer_at(x, y);
                let text = self.terminal.borrow_mut().as_mut().and_then(|terminal| {
                    terminal.select_release(pointer);
                    terminal.selection_text()
                });
                // Selected text goes to the primary selection, for a middle
                // click to paste.
                if let Some(text) = text {
                    self.obj().primary_clipboard().set_text(&text);
                    if self.options.get().copy_on_select {
                        self.obj().clipboard().set_text(&text);
                        self.flash_selection();
                    }
                }
                self.selection_changed();
            } else if self.reports_mouse(state) {
                self.send_mouse("release", button_name(button), x, y, state);
            }
        }

        /// The pointer moved with no button held.
        fn moved(&self, state: gdk::ModifierType, x: f64, y: f64) {
            if self.press.get().is_some() {
                return;
            }
            let cell = self.cell_at(x, y);
            if self.pointer_cell.replace(cell) != cell && self.reports_mouse(state) {
                self.send_mouse("motion", None, x, y, state);
            }
        }

        fn scrolled(&self, controller: &gtk::EventControllerScroll, dx: f64, dy: f64) -> glib::Propagation {
            let Some(scrolls) = self.scrolls() else {
                return glib::Propagation::Proceed;
            };
            let pixels = controller.unit() == gdk::ScrollUnit::Surface;
            let rows = dy * self.rows_per_unit(controller);
            if scrolls != Scrolls::History {
                // Fingers on the touchpad stop a scroll that runs on.
                self.glide.set(None);
                let (columns, rows) = match scrolls {
                    _ if pixels => (dx * TOUCHPAD_SPEED / f64::from(self.metrics().cell_width), rows),
                    // The program has its own idea of a notch of the wheel.
                    Scrolls::Program => (dx, dy),
                    _ => (dx, rows),
                };
                self.scroll_program(
                    scrolls,
                    columns,
                    rows,
                    &keys::mods_string(controller.current_event_state()),
                );
                return glib::Propagation::Stop;
            }
            if self.options.get().smooth_scrolling && (pixels || self.animates()) {
                if pixels {
                    // The view follows the fingers.
                    self.glide.set(None);
                    self.move_view(rows);
                } else {
                    self.wheel_turned.set(glib::monotonic_time());
                    self.glide_by(rows);
                }
                return glib::Propagation::Stop;
            }
            let whole = whole_steps(&self.scroll_remainder, rows);
            if whole != 0
                && let Some(terminal) = self.terminal.borrow_mut().as_mut()
            {
                terminal.scroll(Scroll::Delta(whole as isize));
                self.obj().queue_draw();
            }
            glib::Propagation::Stop
        }

        /// What a scroll over the terminal moves now.
        fn scrolls(&self) -> Option<Scrolls> {
            let terminal = self.terminal.borrow();
            let terminal = terminal.as_ref()?;
            Some(if terminal.mouse_tracking() {
                Scrolls::Program
            } else if terminal.alternate_screen() {
                Scrolls::Pager
            } else {
                Scrolls::History
            })
        }

        /// Scrolls a full-screen program. It takes whole steps only, so what
        /// is left of one waits for the next movement.
        fn scroll_program(&self, scrolls: Scrolls, columns: f64, rows: f64, mods: &str) {
            let Some(handlers) = self.handlers() else {
                return;
            };
            // A swipe is never quite straight. Only its main direction counts.
            let sideways = columns.abs() > rows.abs();
            let steps = if sideways {
                whole_steps(&self.scroll_remainder_x, columns)
            } else {
                whole_steps(&self.scroll_remainder, rows)
            };
            let step = steps.signum();
            for _ in 0..steps.unsigned_abs().min(MOST_STEPS) {
                if scrolls == Scrolls::Program {
                    let (column, row) = self.pointer_cell.get();
                    (handlers.input)(Input::Wheel {
                        across: if sideways { step } else { 0 },
                        down: if sideways { 0 } else { step },
                        column,
                        row,
                        mods: mods.to_owned(),
                    });
                } else if !sideways {
                    // It has no history here to scroll through, and it does
                    // not ask for the wheel. It gets arrow keys instead, as
                    // terminals do for pagers and editors.
                    let key = if step < 0 { "arrow_up" } else { "arrow_down" };
                    (handlers.input)(Input::Key(keys::plain_key_event(key)));
                }
            }
        }

        /// The rows that a delta of 1 moves.
        fn rows_per_unit(&self, controller: &gtk::EventControllerScroll) -> f64 {
            if controller.unit() == gdk::ScrollUnit::Surface {
                TOUCHPAD_SPEED / f64::from(self.metrics().cell_height)
            } else {
                WHEEL_LINES
            }
        }

        /// The fingers left the touchpad, at a speed in deltas a second.
        fn let_go(&self, controller: &gtk::EventControllerScroll, across: f64, down: f64) {
            let Some(scrolls) = self.scrolls().filter(|_| self.options.get().smooth_scrolling) else {
                return;
            };
            let speed = down * self.rows_per_unit(controller);
            if scrolls == Scrolls::History {
                self.start_glide(Glide::coast(self.scroll_part.get(), speed));
                return;
            }
            // With a key held, the wheel does something else in many
            // programs, such as zoom. That ends with the fingers.
            let held = keys::mods_string(controller.current_event_state() - gdk::ModifierType::LOCK_MASK);
            if down.abs() > across.abs() && held.is_empty() {
                self.start_glide(Glide::run_on(speed));
                self.glide_scrolls.set(scrolls);
            }
        }

        fn animates(&self) -> bool {
            self.obj().settings().is_gtk_enable_animations()
        }

        /// Moves the view by some rows, over a few frames.
        pub fn glide_by(&self, rows: f64) {
            match self.glide.get().filter(|glide| !glide.is_coasting()) {
                Some(mut glide) => {
                    glide.add(rows);
                    self.start_glide(glide);
                }
                None => self.start_glide(Glide::by(rows)),
            }
        }

        /// Moves a view that rests between two rows to the nearest one.
        fn settle(&self) {
            if self.scroll_part.get() != 0.0 {
                self.start_glide(Glide::settle(self.scroll_part.get()));
            }
        }

        fn start_glide(&self, glide: Glide) {
            self.glide.set(Some(glide));
            self.glide_scrolls.set(Scrolls::History);
            if !self.gliding.replace(true) {
                self.obj()
                    .add_tick_callback(|widget, clock| widget.imp().glide_on(clock.frame_time()));
            }
        }

        /// Moves the glide on by a frame.
        fn glide_on(&self, now: i64) -> glib::ControlFlow {
            let scrolls = self.glide_scrolls.get();
            let next = self.glide.get().and_then(|mut glide| {
                // The program can end, or start another one, on the way.
                if self.scrolls() != Some(scrolls) {
                    return None;
                }
                if scrolls != Scrolls::History {
                    self.scroll_program(scrolls, 0.0, glide.step(now), "");
                    return (!glide.has_arrived()).then_some(glide);
                }
                let inside = self.move_view(glide.step(now));
                let part = self.scroll_part.get();
                if !inside || (glide.has_arrived() && part == 0.0) {
                    None
                } else if !glide.has_arrived() || now - self.wheel_turned.get() < WHEEL_REST.as_micros() as i64 {
                    Some(glide)
                } else {
                    Some(Glide::settle(part))
                }
            });
            self.glide.set(next);
            if next.is_some() {
                return glib::ControlFlow::Continue;
            }
            self.gliding.set(false);
            glib::ControlFlow::Break
        }

        /// Ends smooth scrolling where the viewport is, before something
        /// else moves the viewport.
        pub fn stop_scrolling(&self) {
            self.glide.set(None);
            if self.scroll_part.replace(0.0) != 0.0 {
                self.obj().queue_draw();
            }
        }

        /// Moves the view by rows and parts of rows. Returns false at the
        /// end of the history.
        fn move_view(&self, rows: f64) -> bool {
            let mut terminal = self.terminal.borrow_mut();
            let Some(terminal) = terminal.as_mut() else {
                return false;
            };
            let bar = terminal.scrollbar();
            let bottom = bar.total.saturating_sub(bar.len) as f64;
            let from = if terminal.viewport_at_bottom() {
                bottom
            } else {
                bar.offset as f64 + self.scroll_part.get()
            };
            let mut to = from + rows;
            // Sums of parts miss a whole row by a hair.
            if (to - to.round()).abs() < 1e-6 {
                to = to.round();
            }
            let inside = to > 0.0 && to < bottom;
            let to = to.clamp(0.0, bottom);
            let row = to.floor();
            self.scroll_part.set(to - row);
            if row >= bottom {
                terminal.scroll(Scroll::Bottom);
            } else if row as u64 != bar.offset || from >= bottom {
                terminal.scroll(Scroll::Row(row as usize));
            }
            if to != from {
                self.obj().queue_draw();
            }
            inside
        }

        /// How far the rows are drawn above their places, in pixels.
        pub fn scroll_shift(&self) -> f32 {
            let part = self.scroll_part.get();
            // A program can clear the history under a scrolled view, which
            // leaves the viewport at the bottom.
            if part == 0.0 || self.terminal.borrow().as_ref().is_none_or(Terminal::viewport_at_bottom) {
                return 0.0;
            }
            // Whole pixels of the screen, so that text stays sharp.
            let scale = self
                .obj()
                .native()
                .and_then(|native| native.surface())
                .map_or(1.0, |surface| surface.scale());
            ((part * f64::from(self.metrics().cell_height) * scale).round() / scale) as f32
        }

        /// Applies one part of the block's data stream.
        pub fn apply(&self, item: TerminalItem) {
            match item {
                TerminalItem::Snapshot(snapshot) => match Terminal::from_snapshot(&snapshot) {
                    Ok(terminal) => {
                        self.terminal.replace(Some(terminal));
                        self.end_preview();
                        self.stop_scrolling();
                        self.row_cache.borrow_mut().clear();
                        self.exit_code.set(None);
                    }
                    Err(error) => tracing::error!(%error, "could not restore the terminal snapshot"),
                },
                TerminalItem::Output(bytes) => {
                    if let Some(terminal) = self.terminal.borrow_mut().as_mut() {
                        terminal.write(&bytes);
                    }
                    if let Some(preview) = self.preview.borrow_mut().as_mut() {
                        preview.terminal.write(&bytes);
                    }
                }
                TerminalItem::Message(RexMessage::Resize(resize)) => {
                    if let Some(terminal) = self.terminal.borrow_mut().as_mut()
                        && let Err(error) =
                            terminal.resize(resize.cols, resize.rows, resize.cell_width_px, resize.cell_height_px)
                    {
                        tracing::warn!(%error, "could not resize the terminal");
                    }
                    let agrees = self.preview.borrow().as_ref().is_some_and(|preview| {
                        (preview.terminal.cols(), preview.terminal.rows()) == (resize.cols, resize.rows)
                    });
                    if agrees {
                        self.end_preview();
                    }
                }
                TerminalItem::Message(RexMessage::Theme(theme)) => {
                    if let Some(terminal) = self.terminal.borrow_mut().as_mut() {
                        apply_theme(terminal, &theme);
                    }
                    if let Some(preview) = self.preview.borrow_mut().as_mut() {
                        apply_theme(&mut preview.terminal, &theme);
                    }
                    self.row_cache.borrow_mut().clear();
                }
                TerminalItem::Message(RexMessage::ChildExited { exit_code }) => {
                    self.exit_code.set(Some(exit_code));
                }
                TerminalItem::Message(RexMessage::Unknown(_)) => {}
            }
        }

        fn draw(&self, snapshot: &gtk::Snapshot) {
            let widget = self.obj();
            let (width, height) = (widget.width() as f32, widget.height() as f32);
            let theme = self.theme();
            let shift = self.scroll_shift();

            let (mut terminal, mut render) = (self.terminal.borrow_mut(), self.render.borrow_mut());
            let mut preview = self.preview.borrow_mut();
            let (terminal, render) = match preview.as_mut() {
                Some(preview) => (Some(&mut preview.terminal), &mut preview.render),
                None => (terminal.as_mut(), &mut *render),
            };
            let Some(terminal) = terminal else {
                // Nothing has arrived yet. Show the theme's background.
                if !self.options.get().clear_background {
                    snapshot.append_color(
                        &rgba(theme.background, 1.0),
                        &graphene::Rect::new(0.0, 0.0, width, height),
                    );
                }
                return;
            };
            if render.is_none() {
                // The row below the viewport shows in part while the view is
                // between two rows.
                *render = RenderState::new()
                    .and_then(|mut render| render.set_rows_below(1).map(|()| render))
                    .ok();
            }
            let Some(render) = render.as_mut() else {
                return;
            };
            if let Err(error) = render.update(terminal) {
                tracing::warn!(%error, "could not read the terminal's frame");
                return;
            }

            let metrics = self.metrics();
            let options = self.options.get();
            let (padding_x, padding_y) = (options.padding_x, options.padding_y);
            let colors = render.colors();
            let mut cursor = render.cursor();
            let extend = match options.padding_color {
                PaddingColor::Off => false,
                PaddingColor::Automatic => terminal.alternate_screen(),
                PaddingColor::Always => true,
            };
            let (grid_columns, grid_rows) = (render.cols(), render.rows());
            let grid = (grid_columns, grid_rows);
            if self.grid_for(widget.width(), widget.height()) != Some(grid) {
                self.count_frame(|frames| &mut frames.misfit);
            }
            let jumps = self.drawn_grid.replace(grid) != grid || !terminal.viewport_at_bottom();
            let text_options = TextOptions {
                bold: options.bold,
                italic: options.italic,
                ligatures: options.ligatures,
                letter_spacing: (metrics.letter_spacing * pango::SCALE as f32).round() as i32,
            };
            // The colors text may have when it is held to the theme.
            let theme_colors: Vec<Rgb> = if options.force_palette {
                let mut known = colors.palette[..16].to_vec();
                known.extend([colors.foreground, colors.background]);
                known
            } else {
                Vec::new()
            };
            // A background that a program set is always drawn.
            if !options.clear_background || colors.background != theme.background {
                snapshot.append_color(
                    &rgba(colors.background, 1.0),
                    &graphene::Rect::new(0.0, 0.0, width, height),
                );
            }

            let mut cache = self.row_cache.borrow_mut();
            let all_dirty = render.dirty() == Dirty::Full;
            let bar = terminal.scrollbar();
            if shift > 0.0 && cursor.position.is_none() {
                // The frame has no cursor for the row below the viewport.
                let point = terminal.cursor_point();
                if u64::from(point.y) == bar.offset + bar.len {
                    cursor.position = Some((point.x, grid_rows));
                }
            }
            let cursor_row = cursor.position.map(|(_, y)| y);
            let highlights = terminal.search_highlights();
            // A found match is marked in the theme's yellow, and the one
            // that find-next chose in full strength.
            let match_background = crate::theme::mix(theme.ansi[3], colors.background, 0.55);
            let mut next_cache = HashMap::with_capacity(cache.len());
            let mut cursor_cell: Option<CellData> = None;
            let context = widget.pango_context();
            let font = self.font.borrow();

            // The rows of the grid, and what is above and below them.
            let mut rows: Vec<(f32, RowDraw)> = Vec::with_capacity(usize::from(grid_rows) + 1);
            let (mut above, mut below) = (None, None);
            render.for_each_row(|row| {
                if row.y() >= grid_rows && shift == 0.0 {
                    return;
                }
                let id = row.id();
                let is_cursor_row = cursor_row == Some(row.y());
                // The cursor's row is always redrawn, to read the cell under
                // the cursor.
                let row_highlights: Vec<_> = highlights.iter().filter(|highlight| highlight.row == row.y()).collect();
                // A row with matches is redrawn too, because the matches
                // change without the row changing.
                let dirty = all_dirty || row.dirty();
                let drawn = match cache.remove(&id) {
                    Some(drawn) if !dirty && !is_cursor_row && row_highlights.is_empty() => drawn,
                    before => {
                        let mut cells = Vec::with_capacity(usize::from(terminal_cols_hint(width, metrics)));
                        let selection = row.selection();
                        row.for_each_cell(|cell| {
                            let mut text = String::new();
                            cell.push_text(&mut text);
                            let style = cell.style();
                            let mut foreground = cell.foreground().unwrap_or(colors.foreground);
                            let mut background = cell.background();
                            if options.bold_bright
                                && style.bold
                                && let Some(index) = colors.palette[..8].iter().position(|color| *color == foreground)
                            {
                                foreground = colors.palette[index + 8];
                            }
                            if options.force_palette {
                                foreground = nearest(foreground, &theme_colors);
                            }
                            if style.inverse {
                                let swapped = background.unwrap_or(colors.background);
                                background = Some(foreground);
                                foreground = swapped;
                            }
                            if options.contrast || options.force_palette {
                                foreground = with_contrast(foreground, background.unwrap_or(colors.background));
                            }
                            if selection.is_some_and(|(start, end)| (start..=end).contains(&cell.x())) {
                                let (cell_foreground, cell_background) =
                                    (foreground, background.unwrap_or(colors.background));
                                let pick = |from: SelectionColor, theme_color: Rgb| match from {
                                    SelectionColor::Theme => theme_color,
                                    SelectionColor::CellForeground => cell_foreground,
                                    SelectionColor::CellBackground => cell_background,
                                };
                                background = Some(pick(options.selection_background, theme.selection_background));
                                foreground = pick(options.selection_foreground, theme.selection_foreground);
                            }
                            if let Some(highlight) = row_highlights
                                .iter()
                                .find(|highlight| (highlight.start..=highlight.end).contains(&cell.x()))
                            {
                                if highlight.selected {
                                    background = Some(theme.ansi[3]);
                                    foreground = colors.background;
                                } else {
                                    background = Some(match_background);
                                }
                            }
                            cells.push(CellData {
                                text,
                                foreground,
                                background,
                                style,
                                wide: cell.wide(),
                            });
                        });
                        let first = cells.first().and_then(|cell| cell.background);
                        // Every row is dirty when the view moves, but most
                        // have the same cells. To shape their text again
                        // takes most of the time of a frame.
                        let hash = BuildHasherDefault::<DefaultHasher>::default().hash_one(&cells);
                        let drawn = RowDraw {
                            node: match before {
                                Some(before) if before.cells == hash => before.node,
                                _ => {
                                    self.count_frame(|frames| &mut frames.shaped);
                                    draw_row(&cells, metrics, &context, font.as_ref(), text_options)
                                }
                            },
                            cells: hash,
                            left: first,
                            right: cells.last().and_then(|cell| cell.background),
                            uniform: first.filter(|first| cells.iter().all(|cell| cell.background == Some(*first))),
                        };
                        if is_cursor_row && let Some((x, _)) = cursor.position {
                            cursor_cell = cells.into_iter().nth(usize::from(x));
                        }
                        drawn
                    }
                };
                let top = padding_y - shift + f32::from(row.y()) * metrics.cell_height;
                if row.y() == 0 {
                    above = drawn.uniform;
                }
                below = drawn.uniform;
                rows.push((top, drawn.clone()));
                // Don't keep a row drawn with matches: it would outlive them.
                if row_highlights.is_empty() {
                    next_cache.insert(id, drawn);
                }
            });
            *cache = next_cache;
            render.mark_clean();

            let grid_right = padding_x + f32::from(grid_columns) * metrics.cell_width;
            let grid_height = f32::from(grid_rows) * metrics.cell_height;
            let fill = |color: Option<Rgb>, x: f32, y: f32, width: f32, height: f32| {
                if let Some(color) = color
                    && width > 0.0
                    && height > 0.0
                {
                    snapshot.append_color(&rgba(color, 1.0), &graphene::Rect::new(x, y, width, height));
                }
            };
            if extend {
                // The first and last rows color the space above and below
                // the grid.
                let bottom = padding_y + grid_height;
                fill(above, 0.0, 0.0, width, padding_y);
                fill(below, 0.0, bottom, width, height - bottom);
            }
            // Between two rows, the first and last ones show in part.
            if shift > 0.0 {
                snapshot.push_clip(&graphene::Rect::new(0.0, padding_y, width, grid_height));
            }
            for (top, drawn) in &rows {
                if extend {
                    // The cells at the grid's edge color the space beside
                    // them.
                    fill(drawn.left, 0.0, *top, padding_x, metrics.cell_height);
                    fill(drawn.right, grid_right, *top, width - grid_right, metrics.cell_height);
                }
                if let Some(node) = &drawn.node {
                    snapshot.save();
                    snapshot.translate(&graphene::Point::new(padding_x, *top));
                    snapshot.append_node(node);
                    snapshot.restore();
                }
            }
            snapshot.save();
            snapshot.translate(&graphene::Point::new(0.0, -shift));
            self.draw_over(
                snapshot,
                terminal,
                &Over {
                    theme: &theme,
                    colors: &colors,
                    cursor,
                    cursor_cell,
                    shift,
                    jumps,
                },
            );
            if let Some(flash) = self.flash.borrow().as_ref() {
                flash.draw(snapshot, self.now(), colors.foreground);
                self.count_frame(|frames| &mut frames.flash);
            }
            snapshot.restore();
            if shift > 0.0 {
                snapshot.pop();
            }
        }

        /// Draws what goes over the rows: copy mode's cursor, the text an
        /// input method composes, or the terminal's cursor.
        fn draw_over(&self, snapshot: &gtk::Snapshot, terminal: &Terminal, over: &Over<'_>) {
            let Over {
                theme,
                colors,
                cursor,
                cursor_cell,
                shift,
                jumps,
            } = over;
            let metrics = self.metrics();
            let options = self.options.get();
            let (padding_x, padding_y) = (options.padding_x, options.padding_y);

            // Copy mode draws its own cursor, wherever it is in the history.
            if let Some(copy) = self.copy.borrow().as_ref() {
                let bar = terminal.scrollbar();
                let y = u64::from(copy.cursor.y);
                let shown = bar.len + u64::from(*shift > 0.0);
                if y >= bar.offset && y < bar.offset + shown {
                    let rect = graphene::Rect::new(
                        padding_x + f32::from(copy.cursor.x) * metrics.cell_width,
                        padding_y + (y - bar.offset) as f32 * metrics.cell_height,
                        metrics.cell_width,
                        metrics.cell_height,
                    );
                    let color = colors.cursor.unwrap_or(theme.cursor);
                    snapshot.append_color(&rgba(color, 0.45), &rect);
                    draw_hollow_cursor(snapshot, &rect, &rgba(color, 1.0));
                }
                return;
            }
            if let Some((x, y)) = cursor.position {
                self.place_im_cursor(&graphene::Rect::new(
                    padding_x + f32::from(x) * metrics.cell_width,
                    padding_y - shift + f32::from(y) * metrics.cell_height,
                    metrics.cell_width,
                    metrics.cell_height,
                ));
            }
            if let Some((x, y)) = cursor.position
                && !self.preedit.borrow().is_empty()
            {
                self.draw_preedit(snapshot, x, y, colors.foreground, colors.background);
                return;
            }
            if let Some((x, y)) = cursor.position
                && cursor.visible
            {
                let color = colors.cursor.unwrap_or(theme.cursor);
                let wide = cursor_cell.as_ref().is_some_and(|cell| cell.wide == Wide::Wide);
                let rect = graphene::Rect::new(
                    padding_x + f32::from(x) * metrics.cell_width,
                    padding_y + f32::from(y) * metrics.cell_height,
                    metrics.cell_width * if wide { 2.0 } else { 1.0 },
                    metrics.cell_height,
                );
                // A program's own choice stands, unless the settings say
                // not. Otherwise the settings' shape replaces the built-in
                // steady block.
                let default = (options.cursor_style, options.cursor_blink.is_some());
                let chosen = cursor.style != CursorStyle::Block || cursor.blinking;
                let (style, blinking) = if chosen && !options.cursor_force {
                    (cursor.style, cursor.blinking)
                } else {
                    default
                };
                let shown = !blinking || self.blink_on.get();
                let place = [rect.x(), rect.y(), rect.width(), rect.height()];
                let way = self.follow_cursor(place, *jumps || !self.focused.get());
                if !self.focused.get() {
                    draw_hollow_cursor(snapshot, &rect, &rgba(color, 1.0));
                } else if shown {
                    let now = self.now();
                    let head = way.area(now);
                    if let Some(trail) = options.cursor_trail {
                        let shape = |area| cursor_shape(style, area);
                        if way.draw_trail(snapshot, trail, now, head, shape, (color, &colors.palette[..])) {
                            self.count_frame(|frames| &mut frames.trail);
                        }
                    }
                    if head == place {
                        self.draw_cursor(snapshot, style, &rect, color, colors.background, cursor_cell.as_ref());
                    } else {
                        // The character belongs to the cell, not to a cursor
                        // on its way there.
                        self.count_frame(|frames| &mut frames.glide);
                        let [x, y, width, height] = head;
                        let rect = graphene::Rect::new(x, y, width, height);
                        self.draw_cursor(snapshot, style, &rect, color, colors.background, None);
                    }
                }
            }
        }

        /// The time of the frame, in microseconds.
        fn now(&self) -> i64 {
            self.obj().frame_clock().map_or(0, |clock| clock.frame_time())
        }

        fn count_frame(&self, what: impl Fn(&mut Frames) -> &mut u32) {
            let mut frames = self.frames.get();
            *what(&mut frames) += 1;
            self.frames.set(frames);
        }

        /// The cursor's way to its cell. With `jumps`, it is there at once.
        fn follow_cursor(&self, place: Area, jumps: bool) -> Way {
            let options = self.options.get();
            let moves = (options.smooth_cursor || options.cursor_trail.is_some()) && !jumps && self.animates();
            let way = match self.way.get() {
                Some(way) if moves && way.ends_at(place) => way,
                Some(way) if moves => way.go(place, self.now(), options.smooth_cursor),
                _ => Way::at_rest(place),
            };
            self.way.set(Some(way));
            if !way.is_over(self.now()) {
                self.keep_drawing();
            }
            way
        }

        /// Draws each frame until nothing over the rows moves any more.
        fn keep_drawing(&self) {
            if self.ticking.replace(true) {
                return;
            }
            self.obj().add_tick_callback(|widget, clock| {
                let (this, now) = (widget.imp(), clock.frame_time());
                if this.flash.borrow().as_ref().is_some_and(|flash| flash.is_over(now)) {
                    this.flash.take();
                }
                widget.queue_draw();
                if this.way.get().is_some_and(|way| !way.is_over(now)) || this.flash.borrow().is_some() {
                    return glib::ControlFlow::Continue;
                }
                this.ticking.set(false);
                glib::ControlFlow::Break
            });
        }

        /// Lights up the selected text, which was just copied.
        pub fn flash_selection(&self) {
            if !self.options.get().copy_flash || !self.animates() {
                return;
            }
            let (mut terminal, mut render) = (self.terminal.borrow_mut(), self.render.borrow_mut());
            let (Some(terminal), Some(render)) = (terminal.as_mut(), render.as_mut()) else {
                return;
            };
            if render.update(terminal).is_err() {
                return;
            }
            let (metrics, options, rows) = (self.metrics(), self.options.get(), render.rows());
            let mut areas: Vec<Area> = Vec::new();
            render.for_each_row(|row| {
                if let Some((start, end)) = row.selection().filter(|_| row.y() < rows) {
                    areas.push([
                        options.padding_x + f32::from(start) * metrics.cell_width,
                        options.padding_y + f32::from(row.y()) * metrics.cell_height,
                        f32::from(end.saturating_sub(start) + 1) * metrics.cell_width,
                        metrics.cell_height,
                    ]);
                }
            });
            let began = self.now();
            self.flash.replace(Some(Flash { areas, began }));
            self.keep_drawing();
        }

        /// Tells the input method where the cursor is, when it moved.
        fn place_im_cursor(&self, rect: &graphene::Rect) {
            let place = (
                rect.x().round() as i32,
                rect.y().round() as i32,
                rect.width().round() as i32,
                rect.height().round() as i32,
            );
            if self.im_cursor.replace(Some(place)) == Some(place) {
                return;
            }
            let im = self.im.get().expect("set in constructed");
            im.set_cursor_location(&gdk::Rectangle::new(place.0, place.1, place.2, place.3));
        }

        /// Draws the text an input method is composing over the cells from
        /// the cursor on, underlined, with a bar where its cursor is.
        fn draw_preedit(&self, snapshot: &gtk::Snapshot, x: u16, y: u16, foreground: Rgb, background: Rgb) {
            let metrics = self.metrics();
            let layout = pango::Layout::new(&self.obj().pango_context());
            layout.set_font_description(self.font.borrow().as_ref());
            layout.set_text(&self.preedit.borrow());
            let (width, _) = layout.pixel_size();
            // Whole cells, so the composing text covers what it overlaps.
            let cells = (width as f32 / metrics.cell_width).ceil().max(1.0);
            let options = self.options.get();
            let left = options.padding_x + f32::from(x) * metrics.cell_width;
            let top = options.padding_y + f32::from(y) * metrics.cell_height;
            let area = graphene::Rect::new(left, top, cells * metrics.cell_width, metrics.cell_height);
            snapshot.append_color(&rgba(background, 1.0), &area);
            snapshot.save();
            snapshot.translate(&graphene::Point::new(left, top + metrics.text_offset));
            snapshot.append_layout(&layout, &rgba(foreground, 1.0));
            snapshot.restore();
            let thickness = (metrics.cell_height / 16.0).round().max(1.0);
            snapshot.append_color(
                &rgba(foreground, 1.0),
                &graphene::Rect::new(left, top + metrics.cell_height - thickness, area.width(), thickness),
            );
            if self.focused.get() {
                let im = self.im.get().expect("set in constructed");
                let (_, _, index) = im.preedit_string();
                let text = self.preedit.borrow();
                let byte = text
                    .char_indices()
                    .nth(usize::try_from(index).unwrap_or(0))
                    .map_or(text.len(), |(byte, _)| byte);
                let (strong, _) = layout.cursor_pos(i32::try_from(byte).unwrap_or(0));
                let bar_x = left + strong.x() as f32 / pango::SCALE as f32;
                let bar = (metrics.cell_width / 6.0).round().max(1.0);
                snapshot.append_color(
                    &rgba(foreground, 1.0),
                    &graphene::Rect::new(bar_x, top, bar, metrics.cell_height),
                );
            }
        }

        fn draw_cursor(
            &self,
            snapshot: &gtk::Snapshot,
            style: CursorStyle,
            rect: &graphene::Rect,
            color: Rgb,
            background: Rgb,
            cell: Option<&CellData>,
        ) {
            let fill = rgba(color, 1.0);
            match style {
                CursorStyle::Bar | CursorStyle::Underline => {
                    let [x, y, width, height] = cursor_shape(style, [rect.x(), rect.y(), rect.width(), rect.height()]);
                    snapshot.append_color(&fill, &graphene::Rect::new(x, y, width, height));
                }
                CursorStyle::BlockHollow => draw_hollow_cursor(snapshot, rect, &fill),
                CursorStyle::Block => {
                    snapshot.append_color(&fill, rect);
                    // Redraw the character under the block in the background
                    // color, so that it stays readable.
                    if let Some(cell) = cell.filter(|cell| !cell.text.is_empty() && !cell.style.invisible) {
                        let metrics = self.metrics();
                        let layout = pango::Layout::new(&self.obj().pango_context());
                        layout.set_font_description(self.font.borrow().as_ref());
                        layout.set_text(&cell.text);
                        let options = self.options.get();
                        layout.set_attributes(Some(&attributes(
                            cell.style.bold && options.bold,
                            cell.style.italic && options.italic,
                        )));
                        snapshot.save();
                        snapshot.translate(&graphene::Point::new(rect.x(), rect.y() + metrics.text_offset));
                        snapshot.append_layout(&layout, &rgba(background, 1.0));
                        snapshot.restore();
                    }
                }
            }
        }
    }

    /// A guess at the row length, to size the cell buffer once.
    fn terminal_cols_hint(width: f32, metrics: Metrics) -> u16 {
        (width / metrics.cell_width).ceil().clamp(1.0, 2000.0) as u16
    }

    fn apply_theme(terminal: &mut Terminal, theme: &Theme) {
        let convert = |color: rex_protocol::stream::Rgb| Rgb::new(color.r, color.g, color.b);
        terminal.set_default_foreground(theme.foreground.map(convert));
        terminal.set_default_background(theme.background.map(convert));
        terminal.set_default_cursor(theme.cursor.map(convert));
        if theme.palette.is_empty() {
            terminal.set_default_palette(None);
        } else {
            let mut palette = ghostty_vt::default_palette();
            for (index, color) in &theme.palette {
                palette[usize::from(*index)] = convert(*color);
            }
            terminal.set_default_palette(Some(&palette));
        }
    }

    fn attributes(bold: bool, italic: bool) -> pango::AttrList {
        let attributes = pango::AttrList::new();
        if bold {
            attributes.insert(pango::AttrInt::new_weight(pango::Weight::Bold));
        }
        if italic {
            attributes.insert(pango::AttrInt::new_style(pango::Style::Italic));
        }
        attributes
    }

    /// The part of a cell that a cursor of this style fills.
    fn cursor_shape(style: CursorStyle, [x, y, width, height]: Area) -> Area {
        let thickness = (width / 6.0).round().max(1.0);
        match style {
            CursorStyle::Bar => [x, y, thickness, height],
            CursorStyle::Underline => [x, y + height - thickness, width, thickness],
            CursorStyle::Block | CursorStyle::BlockHollow => [x, y, width, height],
        }
    }

    fn draw_hollow_cursor(snapshot: &gtk::Snapshot, rect: &graphene::Rect, color: &gdk::RGBA) {
        let rounded = gsk::RoundedRect::from_rect(*rect, 0.0);
        snapshot.append_border(&rounded, &[1.0; 4], &[*color; 4]);
    }

    /// Draws one row at the origin and returns it as a node, or `None` for a
    /// row with nothing to draw.
    fn draw_row(
        cells: &[CellData],
        metrics: Metrics,
        context: &pango::Context,
        font: Option<&pango::FontDescription>,
        options: TextOptions,
    ) -> Option<gsk::RenderNode> {
        let snapshot = gtk::Snapshot::new();
        let cell_x = |x: usize| x as f32 * metrics.cell_width;

        // Backgrounds first, joining neighbors of one color into one
        // rectangle.
        let mut x = 0;
        while x < cells.len() {
            let Some(background) = cells[x].background else {
                x += 1;
                continue;
            };
            let start = x;
            while x < cells.len() && cells[x].background == Some(background) {
                x += 1;
            }
            snapshot.append_color(
                &rgba(background, 1.0),
                &graphene::Rect::new(cell_x(start), 0.0, cell_x(x) - cell_x(start), metrics.cell_height),
            );
        }

        let draw_text = |start: usize, text: &str, style: RunStyle| {
            let layout = pango::Layout::new(context);
            layout.set_font_description(font);
            layout.set_text(text);
            let attributes = attributes(style.bold && options.bold, style.italic && options.italic);
            if !options.ligatures {
                attributes.insert(pango::AttrFontFeatures::new("\"liga\" 0, \"calt\" 0, \"dlig\" 0"));
            }
            if options.letter_spacing != 0 {
                attributes.insert(pango::AttrInt::new_letter_spacing(options.letter_spacing));
            }
            let underline = match style.underline {
                Underline::None => None,
                Underline::Single | Underline::Dotted | Underline::Dashed => Some(pango::Underline::Single),
                Underline::Double => Some(pango::Underline::Double),
                Underline::Curly => Some(pango::Underline::Error),
            };
            if let Some(underline) = underline {
                attributes.insert(pango::AttrInt::new_underline(underline));
            }
            if style.strikethrough {
                attributes.insert(pango::AttrInt::new_strikethrough(true));
            }
            layout.set_attributes(Some(&attributes));
            snapshot.save();
            snapshot.translate(&graphene::Point::new(cell_x(start), metrics.text_offset));
            snapshot.append_layout(&layout, &rgba(style.color, if style.faint { 0.5 } else { 1.0 }));
            snapshot.restore();
        };

        // Then text. Neighboring cells of plain ASCII in one style share a
        // layout. Anything else gets its own, placed at its cell, so that a
        // glyph from a fallback font can't push the rest of the row off the
        // grid.
        let mut run: Option<(usize, String, RunStyle)> = None;
        for (x, cell) in cells.iter().enumerate() {
            let style = RunStyle {
                color: cell.foreground,
                faint: cell.style.faint,
                bold: cell.style.bold,
                italic: cell.style.italic,
                underline: cell.style.underline,
                strikethrough: cell.style.strikethrough,
            };
            let decorated = style.underline != Underline::None || style.strikethrough;
            let blank = cell.text.is_empty() || cell.text == " ";
            let drawable = !cell.style.invisible && cell.wide != Wide::SpacerTail && cell.wide != Wide::SpacerHead;

            // A blank cell continues a run only to carry its underline.
            let joins = drawable && (is_simple(&cell.text) || (blank && decorated));
            if let Some((start, text, run_style)) = &mut run {
                if joins && *run_style == style && *start + text.len() == x {
                    text.push_str(if blank { " " } else { &cell.text });
                    continue;
                }
                draw_text(*start, text, *run_style);
                run = None;
            }
            if !drawable || (blank && !decorated) {
                continue;
            }
            if joins {
                run = Some((x, if blank { " ".to_owned() } else { cell.text.clone() }, style));
                continue;
            }

            let mut characters = cell.text.chars();
            let first = characters.next().unwrap_or(' ');
            let width = metrics.cell_width * if cell.wide == Wide::Wide { 2.0 } else { 1.0 };
            let color = rgba(style.color, if style.faint { 0.5 } else { 1.0 });
            let single = characters.next().is_none();
            if !(single && boxdraw::draw(&snapshot, first, cell_x(x), width, metrics.cell_height, &color)) {
                draw_text(x, &cell.text, style);
            }
        }
        if let Some((start, text, style)) = &run {
            draw_text(*start, text, *style);
        }

        snapshot.to_node()
    }
}

glib::wrapper! {
    pub struct TerminalView(ObjectSubclass<imp::TerminalView>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for TerminalView {
    fn default() -> Self {
        Self::new()
    }
}

impl TerminalView {
    pub fn new() -> Self {
        glib::Object::new()
    }

    pub fn set_handlers(&self, handlers: Handlers) {
        self.imp().handlers.replace(Some(Rc::new(handlers)));
    }

    /// Sets the theme the widget falls back on before the stream sets the
    /// terminal's colors, and the selection colors.
    pub fn set_theme(&self, theme: Rc<TerminalTheme>) {
        self.imp().theme.replace(Some(theme));
        self.imp().row_cache.borrow_mut().clear();
        self.queue_draw();
    }

    pub fn set_font(&self, font: &pango::FontDescription) {
        self.imp().font.replace(Some(font.clone()));
        self.imp().invalidate_metrics();
        self.queue_draw();
    }

    /// Starts a new data stream. The stream begins with a snapshot that
    /// replaces the terminal's contents.
    pub fn begin_stream(&self, nonce: u64) {
        self.imp().demux.replace(Some(TerminalDemux::new(nonce)));
    }

    /// Takes the next bytes of the data stream. Returns false when the stream
    /// is damaged and a new one must be started.
    pub fn feed(&self, bytes: &[u8]) -> bool {
        let mut items = Vec::new();
        let mut intact = true;
        if let Some(demux) = self.imp().demux.borrow_mut().as_mut() {
            intact = demux.push(bytes, &mut items).is_ok();
        }
        if !intact {
            self.imp().demux.replace(None);
        }
        if items.is_empty() {
            return intact;
        }
        for item in items {
            self.imp().apply(item);
        }
        // A search in progress takes in the new output.
        if let Some(terminal) = self.imp().terminal.borrow_mut().as_mut()
            && terminal.search_active()
        {
            terminal.search_refresh();
        }
        self.queue_draw();
        intact
    }

    /// Puts the settings into effect.
    pub fn set_options(&self, options: Options) {
        let previous = self.imp().options.replace(options);
        if previous == options {
            return;
        }
        if previous.smoothing != options.smoothing {
            let mut font_options = gtk::cairo::FontOptions::new().ok();
            if let Some(font_options) = &mut font_options {
                font_options.set_antialias(if options.smoothing {
                    gtk::cairo::Antialias::Default
                } else {
                    gtk::cairo::Antialias::None
                });
            }
            // GTK has no newer way to turn smoothing off for one widget.
            #[allow(deprecated)]
            self.set_font_options(font_options.as_ref());
        }
        // The grid's place and the size of its cells may have changed.
        let layout_changed = (
            previous.padding_x,
            previous.padding_y,
            previous.line_height,
            previous.spacing,
        ) != (
            options.padding_x,
            options.padding_y,
            options.line_height,
            options.spacing,
        );
        if layout_changed {
            self.imp().invalidate_metrics();
        } else {
            self.imp().row_cache.borrow_mut().clear();
        }
        if !options.smooth_scrolling {
            self.imp().stop_scrolling();
        }
        if !options.smooth_resizing {
            self.imp().end_preview();
        }
        if previous.cursor_blink != options.cursor_blink {
            self.imp().restart_blink();
        }
        self.queue_draw();
    }

    pub fn options(&self) -> Options {
        self.imp().options.get()
    }

    /// Searches the screen and its history, and selects the newest match.
    /// Returns the selected match's place and the number of matches. An
    /// empty needle ends the search.
    pub fn search(&self, needle: &str) -> (Option<usize>, usize) {
        let position = match self.imp().terminal.borrow_mut().as_mut() {
            Some(terminal) => {
                if terminal.search(needle) > 0 {
                    terminal.search_next();
                }
                terminal.search_position()
            }
            None => (None, 0),
        };
        self.search_changed();
        position
    }

    /// The selected match's place and the number of matches.
    pub fn search_position(&self) -> (Option<usize>, usize) {
        match self.imp().terminal.borrow().as_ref() {
            Some(terminal) => terminal.search_position(),
            None => (None, 0),
        }
    }

    /// Selects the next match toward older output, or with `backward` the
    /// one toward newer output, and scrolls it into view.
    pub fn search_step(&self, backward: bool) -> (Option<usize>, usize) {
        let position = match self.imp().terminal.borrow_mut().as_mut() {
            Some(terminal) => {
                if backward {
                    terminal.search_previous();
                } else {
                    terminal.search_next();
                }
                terminal.search_position()
            }
            None => (None, 0),
        };
        self.search_changed();
        position
    }

    /// Ends the search and returns to the live screen.
    pub fn end_search(&self) {
        if let Some(terminal) = self.imp().terminal.borrow_mut().as_mut() {
            terminal.clear_search();
            terminal.scroll(Scroll::Bottom);
        }
        self.search_changed();
    }

    fn search_changed(&self) {
        self.imp().stop_scrolling();
        self.imp().row_cache.borrow_mut().clear();
        self.queue_draw();
    }

    /// Lights up the selected text, which was just copied.
    pub fn flash_selection(&self) {
        self.imp().flash_selection();
    }

    /// How many frames showed something short, for tests.
    pub fn frames(&self) -> Frames {
        self.imp().frames.get()
    }

    /// The terminal's size in columns and rows, once the stream has started.
    pub fn grid(&self) -> Option<(u16, u16)> {
        self.imp()
            .terminal
            .borrow()
            .as_ref()
            .map(|terminal| (terminal.cols(), terminal.rows()))
    }

    /// The size of a cell, in pixels.
    pub fn cell_size(&self) -> (f32, f32) {
        let metrics = self.imp().metrics();
        (metrics.cell_width, metrics.cell_height)
    }

    /// The first row in view, counted from the start of the history. Smooth
    /// scrolling can stop between two rows.
    pub fn first_row(&self) -> f64 {
        let imp = self.imp();
        let offset = imp
            .terminal
            .borrow()
            .as_ref()
            .map_or(0, |terminal| terminal.scrollbar().offset);
        offset as f64 + imp.scroll_part.get()
    }

    /// Whether the view shows the live screen, not the history.
    pub fn at_bottom(&self) -> bool {
        self.imp()
            .terminal
            .borrow()
            .as_ref()
            .is_none_or(Terminal::viewport_at_bottom)
    }

    /// The screen and its history as plain text, as this app has it.
    pub fn text(&self) -> String {
        self.imp()
            .terminal
            .borrow()
            .as_ref()
            .and_then(|terminal| terminal.plain_text().ok())
            .unwrap_or_default()
    }

    /// Reports the size the widget has room for again, as after the client
    /// became the block's owner.
    pub fn request_size(&self) {
        self.imp().request_size(true);
    }

    /// The selected text, if any is selected.
    pub fn selection_text(&self) -> Option<String> {
        self.imp().terminal.borrow().as_ref().and_then(Terminal::selection_text)
    }

    /// Scrolls the view, as the scrolling actions do.
    pub fn scroll(&self, scroll: Scroll) {
        let imp = self.imp();
        if let Scroll::Delta(rows) = scroll
            && imp.options.get().smooth_scrolling
            && self.settings().is_gtk_enable_animations()
        {
            imp.glide_by(rows as f64);
            return;
        }
        imp.stop_scrolling();
        if let Some(terminal) = self.imp().terminal.borrow_mut().as_mut() {
            terminal.scroll(scroll);
        }
        self.queue_draw();
    }

    /// Rows the view shows at once.
    pub fn visible_rows(&self) -> u16 {
        self.grid().map_or(0, |(_, rows)| rows)
    }

    /// Selects the screen and its history.
    pub fn select_all(&self) {
        if let Some(terminal) = self.imp().terminal.borrow_mut().as_mut() {
            terminal.select_all();
        }
        self.search_changed();
    }

    /// The link under a cell of the view: one a program made with OSC 8, or
    /// a URL in the text.
    pub fn link_at(&self, column: u16, row: u16) -> Option<String> {
        let terminal = self.imp().terminal.borrow();
        let terminal = terminal.as_ref()?;
        if let Some(uri) = terminal.hyperlink_at(column, row) {
            return Some(uri);
        }
        let offset = u32::try_from(terminal.scrollbar().offset).ok()?;
        let cells = terminal.row_cells(offset + u32::from(row));
        crate::links::url_in_row(&cells, usize::from(column))
    }

    /// The links in the view, in reading order, without repeats.
    pub fn visible_links(&self) -> Vec<String> {
        let terminal = self.imp().terminal.borrow();
        let Some(terminal) = terminal.as_ref() else {
            return Vec::new();
        };
        let bar = terminal.scrollbar();
        let mut links: Vec<String> = Vec::new();
        for row in 0..bar.len {
            let y = u32::try_from(bar.offset + row).unwrap_or(0);
            let cells = terminal.row_cells(y);
            for column in 0..cells.len() {
                let link = u16::try_from(row)
                    .ok()
                    .and_then(|row| terminal.hyperlink_at(column as u16, row))
                    .or_else(|| crate::links::url_starting_at(&cells, column));
                if let Some(link) = link
                    && !links.contains(&link)
                {
                    links.push(link);
                }
            }
        }
        links
    }

    pub fn copy_mode_active(&self) -> bool {
        self.imp().copy.borrow().is_some()
    }

    /// Starts copy mode at the terminal's cursor.
    pub fn copy_mode_enter(&self) {
        let imp = self.imp();
        let Some(copy) = imp.terminal.borrow().as_ref().map(CopyMode::new) else {
            return;
        };
        imp.copy.replace(Some(copy));
        self.copy_changed();
    }

    /// Ends copy mode and scrolls back to where the view was.
    pub fn copy_mode_exit(&self) {
        let imp = self.imp();
        let Some(copy) = imp.copy.take() else {
            return;
        };
        if let Some(terminal) = imp.terminal.borrow_mut().as_mut() {
            terminal.clear_selection();
            terminal.clear_search();
            if copy.was_at_bottom {
                terminal.scroll(Scroll::Bottom);
            } else {
                terminal.scroll(Scroll::Row(copy.saved_offset as usize));
            }
        }
        self.search_changed();
    }

    fn copy_changed(&self) {
        let imp = self.imp();
        if let (Some(copy), Some(terminal)) = (imp.copy.borrow().as_ref(), imp.terminal.borrow_mut().as_mut()) {
            copy.sync(terminal);
        }
        self.search_changed();
    }

    /// Moves copy mode's cursor. `select` starts a character selection
    /// first when there is none. Returns false for an unknown motion.
    pub fn copy_mode_move(&self, to: &str, count: Option<u32>, select: bool) -> bool {
        let imp = self.imp();
        let moved = {
            let mut copy = imp.copy.borrow_mut();
            let mut terminal = imp.terminal.borrow_mut();
            let (Some(copy), Some(terminal)) = (copy.as_mut(), terminal.as_mut()) else {
                return true;
            };
            // `0` adds to a count that has begun, and moves otherwise.
            if to == "line_start" && count.is_none() && copy.count > 0 {
                copy.count = copy.count.saturating_mul(10).min(99_999);
                return true;
            }
            if select && copy.selection.is_none() {
                copy.selection = Some((copy.cursor, SelectKind::Char));
            }
            let count = copy.take_count(count);
            copy.apply(terminal, to, count)
        };
        self.copy_changed();
        moved
    }

    /// Starts a selection of a kind at the cursor, changes the kind of the
    /// one there is, or ends it when it is that kind already.
    pub fn copy_mode_select(&self, kind: SelectKind) {
        if let Some(copy) = self.imp().copy.borrow_mut().as_mut() {
            copy.selection = match copy.selection {
                Some((_, current)) if current == kind => None,
                Some((anchor, _)) => Some((anchor, kind)),
                None => Some((copy.cursor, kind)),
            };
        }
        self.copy_changed();
    }

    pub fn copy_mode_swap_ends(&self) {
        if let Some(copy) = self.imp().copy.borrow_mut().as_mut()
            && let Some((anchor, kind)) = copy.selection
        {
            copy.selection = Some((copy.cursor, kind));
            copy.cursor = anchor;
            copy.goal_x = anchor.x;
        }
        self.copy_changed();
    }

    /// The selected text, or the cursor's line when nothing is selected.
    pub fn copy_mode_yank(&self) -> Option<String> {
        let imp = self.imp();
        let line = imp
            .copy
            .borrow()
            .as_ref()
            .filter(|copy| copy.selection.is_none())
            .map(|copy| copy.cursor);
        if let (Some(cursor), Some(terminal)) = (line, imp.terminal.borrow_mut().as_mut()) {
            terminal.select_line(cursor);
        }
        imp.flash_selection();
        self.selection_text()
    }

    /// The text from the cursor to the end of its line.
    pub fn copy_mode_copy_to_line_end(&self) -> Option<String> {
        let imp = self.imp();
        let cursor = imp.copy.borrow().as_ref().map(|copy| copy.cursor)?;
        let mut borrowed = imp.terminal.borrow_mut();
        let terminal = borrowed.as_mut()?;
        let end = copy_mode::line_end(terminal, cursor.y).max(cursor.x);
        terminal.select_range(cursor, ghostty_vt::ScreenPoint { x: end, y: cursor.y }, false);
        let text = terminal.selection_text();
        drop(borrowed);
        imp.flash_selection();
        text
    }

    /// Adds a digit to the count for the next motion.
    pub fn copy_mode_count(&self, digit: u32) {
        if let Some(copy) = self.imp().copy.borrow_mut().as_mut() {
            copy.count = copy.count.saturating_mul(10).saturating_add(digit).min(99_999);
        }
    }

    /// Waits for the character of a character search.
    pub fn copy_mode_begin_find(&self, find: FindChar) {
        if let Some(copy) = self.imp().copy.borrow_mut().as_mut() {
            copy.pending_find = Some(find);
        }
    }

    pub fn copy_mode_wants_char(&self) -> bool {
        self.imp()
            .copy
            .borrow()
            .as_ref()
            .is_some_and(|copy| copy.pending_find.is_some())
    }

    /// Finishes a character search with the character typed, or with
    /// `None` gives it up.
    pub fn copy_mode_find(&self, target: Option<char>) {
        let imp = self.imp();
        {
            let mut copy = imp.copy.borrow_mut();
            let terminal = imp.terminal.borrow();
            let (Some(copy), Some(terminal)) = (copy.as_mut(), terminal.as_ref()) else {
                return;
            };
            let Some(find) = copy.pending_find.take() else {
                return;
            };
            let Some(target) = target else {
                copy.count = 0;
                return;
            };
            copy.last_find = Some((target, find));
            for _ in 0..copy.take_count(None) {
                if let Some(point) = copy_mode::find_char(terminal, copy.cursor, target, find) {
                    copy.cursor = point;
                    copy.goal_x = point.x;
                }
            }
        }
        self.copy_changed();
    }

    /// Repeats the last character search, the same way or the other way.
    pub fn copy_mode_find_again(&self, opposite: bool) {
        let imp = self.imp();
        {
            let mut copy = imp.copy.borrow_mut();
            let terminal = imp.terminal.borrow();
            let (Some(copy), Some(terminal)) = (copy.as_mut(), terminal.as_ref()) else {
                return;
            };
            let Some((target, mut find)) = copy.last_find else {
                return;
            };
            if opposite {
                find.forward = !find.forward;
            }
            for _ in 0..copy.take_count(None) {
                if let Some(point) = copy_mode::find_char(terminal, copy.cursor, target, find) {
                    copy.cursor = point;
                    copy.goal_x = point.x;
                }
            }
        }
        self.copy_changed();
    }

    /// Moves copy mode's cursor to the nearest match after it, or before it
    /// when not `forward`, going round the ends as Vim does.
    pub fn copy_search_go(&self, forward: bool) {
        let imp = self.imp();
        let Some(cursor) = imp.copy.borrow().as_ref().map(|copy| copy.cursor) else {
            return;
        };
        let found = {
            let mut terminal = imp.terminal.borrow_mut();
            let Some(terminal) = terminal.as_mut() else {
                return;
            };
            let total = terminal.search_position().1;
            // Where the selected match is, once the step has scrolled it in.
            let selected = |terminal: &Terminal| {
                let offset = u32::try_from(terminal.scrollbar().offset).unwrap_or(0);
                terminal
                    .search_highlights()
                    .into_iter()
                    .find(|highlight| highlight.selected)
                    .map(|highlight| ghostty_vt::ScreenPoint {
                        x: highlight.start,
                        y: offset + u32::from(highlight.row),
                    })
            };
            let mut first = None;
            let mut best: Option<ghostty_vt::ScreenPoint> = None;
            for _ in 0..total.max(1) {
                // Older output is up, so going forward is going newer.
                if forward {
                    terminal.search_previous();
                } else {
                    terminal.search_next();
                }
                let Some(point) = selected(terminal) else {
                    break;
                };
                if first == Some(point) {
                    break;
                }
                first.get_or_insert(point);
                let beyond = if forward { point > cursor } else { point < cursor };
                if beyond {
                    best = Some(point);
                    break;
                }
                // Past the end, go round to the far end.
                let far = match best {
                    None => true,
                    Some(best) if forward => point < best,
                    Some(best) => point > best,
                };
                if far {
                    best = Some(point);
                }
            }
            // Going round leaves another match selected: step on to the
            // one the cursor goes to, so the find bar shows that one.
            if best.is_some() {
                for _ in 0..total {
                    if selected(terminal) == best {
                        break;
                    }
                    if forward {
                        terminal.search_previous();
                    } else {
                        terminal.search_next();
                    }
                }
            }
            best
        };
        if let Some(point) = found {
            // Select that match, so n and N go on from it.
            if let Some(copy) = imp.copy.borrow_mut().as_mut() {
                copy.cursor = point;
                copy.goal_x = point.x;
            }
            self.copy_changed();
        }
    }

    /// Copy mode's cursor and whether it is selecting, for the state dump.
    /// The text an input method is composing, for tests.
    pub fn preedit(&self) -> String {
        self.imp().preedit.borrow().clone()
    }

    /// Where the input method was told the cursor is, for tests.
    pub fn im_cursor(&self) -> Option<(i32, i32, i32, i32)> {
        self.imp().im_cursor.get()
    }

    pub fn copy_mode_state(&self) -> Option<(u16, u32, bool)> {
        self.imp()
            .copy
            .borrow()
            .as_ref()
            .map(|copy| (copy.cursor.x, copy.cursor.y, copy.selection.is_some()))
    }

    /// The exit code of the terminal's program, once it has exited.
    pub fn exit_code(&self) -> Option<i64> {
        self.imp().exit_code.get()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_character_spacing() {
        assert_eq!(Spacing::parse("1px"), Spacing::Pixels(1.0));
        assert_eq!(Spacing::parse(" -0.5 "), Spacing::Pixels(-0.5));
        assert_eq!(Spacing::parse("5%"), Spacing::Fraction(0.05));
        assert_eq!(Spacing::parse(""), Spacing::Pixels(0.0));
        assert_eq!(Spacing::parse("wide"), Spacing::Pixels(0.0));
        // A wild value is held to what still reads.
        assert_eq!(Spacing::parse("900px"), Spacing::Pixels(40.0));
    }

    #[test]
    fn adjusts_text_that_is_too_close_to_its_background() {
        let black = Rgb::new(0, 0, 0);
        let white = Rgb::new(255, 255, 255);
        let dim = Rgb::new(40, 40, 40);
        // Readable text is left alone.
        assert_eq!(with_contrast(white, black), white);
        assert_eq!(with_contrast(black, white), black);
        // Dark gray on black moves toward white until it reads.
        let adjusted = with_contrast(dim, black);
        assert_ne!(adjusted, dim);
        assert!(contrast_ratio(adjusted, black) >= MINIMUM_CONTRAST);
        // On a light background it moves toward black.
        let pale = Rgb::new(230, 230, 230);
        let adjusted = with_contrast(pale, white);
        assert!(luminance(adjusted) < luminance(pale));
        assert!(contrast_ratio(adjusted, white) >= MINIMUM_CONTRAST);
    }

    #[test]
    fn finds_the_nearest_theme_color() {
        let theme = [Rgb::new(0, 0, 0), Rgb::new(200, 0, 0), Rgb::new(0, 0, 200)];
        assert_eq!(nearest(Rgb::new(180, 20, 10), &theme), Rgb::new(200, 0, 0));
        assert_eq!(nearest(Rgb::new(10, 10, 30), &theme), Rgb::new(0, 0, 0));
        // With no theme colors, the color stays.
        assert_eq!(nearest(Rgb::new(1, 2, 3), &[]), Rgb::new(1, 2, 3));
    }

    #[test]
    fn names_selection_and_padding_choices() {
        assert_eq!(SelectionColor::parse("cell_foreground"), SelectionColor::CellForeground);
        assert_eq!(SelectionColor::parse("anything"), SelectionColor::Theme);
        assert_eq!(PaddingColor::parse("always"), PaddingColor::Always);
        assert_eq!(PaddingColor::parse(""), PaddingColor::Off);
        assert_eq!(Options::cursor_style("bar"), CursorStyle::Bar);
        assert_eq!(Options::cursor_style("wedge"), CursorStyle::Block);
    }
}
