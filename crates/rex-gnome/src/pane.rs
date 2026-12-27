//! A pane: one block's header and terminal, and the stream that feeds it.

use std::cell::{Cell, RefCell};
use std::future::poll_fn;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use gtk::glib;
use gtk::prelude::*;
use rex_protocol::data::CloseReason;
use rex_protocol::types::DataTicket;
use rex_protocol::{DataEvent, DataStream, TERMINAL_SUBPROTOCOL};
use serde_json::json;

use crate::host::Host;
use crate::runtime;
use crate::terminal::TerminalView;

const RETRY_MIN: Duration = Duration::from_millis(500);
const RETRY_MAX: Duration = Duration::from_secs(10);

/// The data connection REJECT reason for a client that already has a
/// connection to the block. It clears once the old connection is gone.
const REJECT_ALREADY_CONNECTED: u8 = 0x02;

/// How long a key press may wait for its echo. An echo that takes longer is
/// drawn when it comes.
const ECHO_WAIT: Duration = Duration::from_millis(3);

/// The data stream that is open now. Its task reads it, and so does a key
/// press that waits for its echo.
#[derive(Default)]
struct OpenStream {
    stream: Option<DataStream>,
    /// An event that a key press read and left to the task.
    held: Option<DataEvent>,
    /// Wakes the task.
    task: Option<Waker>,
}

impl OpenStream {
    /// The next event, for the task.
    fn poll(&mut self, context: &mut Context<'_>) -> Poll<Option<DataEvent>> {
        self.task = Some(context.waker().clone());
        if let Some(event) = self.held.take() {
            return Poll::Ready(Some(event));
        }
        match &mut self.stream {
            Some(stream) => stream.events.poll_recv(context),
            None => Poll::Ready(None),
        }
    }
}

/// What a pane's header buttons do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaneAction {
    SplitRight,
    SplitDown,
    /// Float a pane of the layout, or put a floating one back in it.
    Float,
    Minimize,
    Zoom,
    Close,
    /// The pointer came over the pane.
    Hover,
    /// Two fingers spread over the pane, or with `false` pinched.
    Pinch(bool),
}

pub struct Pane {
    pub root: gtk::Box,
    pub terminal: TerminalView,
    pub session_id: String,
    pub block_id: String,
    header: gtk::Box,
    /// Holds the terminal, with the find bar and a header that isn't
    /// always shown over it.
    overlay: gtk::Overlay,
    /// When the header shows: `always_show`, `on_hover`, or `hidden`.
    header_behavior: RefCell<String>,
    /// Whether the pointer is over the pane.
    hovered: Cell<bool>,
    /// Whether Reveal Pane Headers is showing the header for a moment.
    revealed: Cell<bool>,
    icon: gtk::Image,
    title: gtk::Label,
    path: gtk::Label,
    controls: gtk::Box,
    float_button: gtk::Button,
    minimize_button: gtk::Button,
    /// Says that the terminal's program ended, in a pane that stays open.
    exited: gtk::Label,
    find_bar: gtk::Revealer,
    find_entry: gtk::Entry,
    find_count: gtk::Label,
    focused: Cell<bool>,
    /// While the find bar searches for copy mode: whether it goes back.
    copy_search: Cell<Option<bool>>,
    stream: RefCell<Option<glib::JoinHandle<()>>>,
    open_stream: Rc<RefCell<OpenStream>>,
    /// When the last key press was sent, until output follows it.
    key_sent: Cell<Option<Instant>>,
    /// Whether output followed the last key press within `ECHO_WAIT`.
    quick_echo: Cell<bool>,
}

impl Pane {
    pub fn new(session_id: &str, block_id: &str, on_action: impl Fn(PaneAction) + 'static) -> Rc<Self> {
        let root = gtk::Box::new(gtk::Orientation::Vertical, 0);
        root.add_css_class("pane");
        root.set_overflow(gtk::Overflow::Hidden);

        let header = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        header.add_css_class("pane-header");

        let icon = gtk::Image::from_icon_name("utilities-terminal-symbolic");
        icon.add_css_class("pane-icon");
        header.append(&icon);

        let title = gtk::Label::new(None);
        title.add_css_class("pane-title");
        title.set_ellipsize(gtk::pango::EllipsizeMode::End);
        header.append(&title);

        let path = gtk::Label::new(None);
        path.add_css_class("pane-path");
        path.set_ellipsize(gtk::pango::EllipsizeMode::Start);
        path.set_hexpand(true);
        path.set_xalign(0.0);
        header.append(&path);

        let controls = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        controls.add_css_class("pane-controls");
        let on_action = Rc::new(on_action);
        let mut buttons = Vec::new();
        for (icon, tooltip, action) in [
            ("rex-split-right-symbolic", "Split Right", PaneAction::SplitRight),
            ("rex-split-down-symbolic", "Split Down", PaneAction::SplitDown),
            ("rex-float-symbolic", "Float Pane", PaneAction::Float),
            ("window-minimize-symbolic", "Minimize Pane", PaneAction::Minimize),
            ("rex-zoom-symbolic", "Zoom Pane", PaneAction::Zoom),
            ("window-close-symbolic", "Close Pane", PaneAction::Close),
        ] {
            let button = gtk::Button::from_icon_name(icon);
            button.add_css_class("flat");
            button.add_css_class("pane-button");
            button.set_tooltip_text(Some(tooltip));
            button.set_focus_on_click(false);
            button.set_can_focus(false);
            let on_action = on_action.clone();
            button.connect_clicked(move |_| on_action(action));
            controls.append(&button);
            buttons.push(button);
        }
        let float_button = buttons[2].clone();
        let minimize_button = buttons[3].clone();
        minimize_button.set_visible(false);
        header.append(&controls);
        root.append(&header);

        let terminal = TerminalView::new();

        // The find bar sits over the terminal's top right corner.
        let find_entry = gtk::Entry::new();
        find_entry.set_placeholder_text(Some("Find"));
        find_entry.set_width_chars(18);
        let find_count = gtk::Label::new(None);
        find_count.add_css_class("find-count");
        let find_previous = gtk::Button::from_icon_name("go-up-symbolic");
        find_previous.set_tooltip_text(Some("Find Previous"));
        let find_next = gtk::Button::from_icon_name("go-down-symbolic");
        find_next.set_tooltip_text(Some("Find Next"));
        let find_close = gtk::Button::from_icon_name("window-close-symbolic");
        find_close.set_tooltip_text(Some("Close"));
        let find_box = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        find_box.add_css_class("find-bar");
        find_box.append(&find_entry);
        find_box.append(&find_count);
        for button in [&find_previous, &find_next, &find_close] {
            button.add_css_class("flat");
            button.set_focus_on_click(false);
            find_box.append(button);
        }
        let find_bar = gtk::Revealer::new();
        find_bar.set_transition_type(gtk::RevealerTransitionType::Crossfade);
        find_bar.set_transition_duration(120);
        find_bar.set_halign(gtk::Align::End);
        find_bar.set_valign(gtk::Align::Start);
        find_bar.set_child(Some(&find_box));
        // A hidden revealer must not take the pointer from the terminal.
        find_bar.set_visible(false);

        let exited = gtk::Label::new(None);
        exited.add_css_class("pane-exited");
        exited.set_halign(gtk::Align::End);
        exited.set_valign(gtk::Align::Start);
        exited.set_can_target(false);
        exited.set_visible(false);

        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&terminal));
        overlay.add_overlay(&exited);
        overlay.add_overlay(&find_bar);
        root.append(&overlay);

        let pane = Rc::new(Self {
            root,
            terminal,
            session_id: session_id.to_owned(),
            block_id: block_id.to_owned(),
            header,
            overlay,
            header_behavior: RefCell::new("always_show".to_owned()),
            hovered: Cell::new(false),
            revealed: Cell::new(false),
            icon,
            title,
            path,
            controls,
            float_button,
            minimize_button,
            exited,
            find_bar,
            find_entry,
            find_count,
            focused: Cell::new(false),
            copy_search: Cell::new(None),
            stream: RefCell::new(None),
            open_stream: Rc::default(),
            key_sent: Cell::new(None),
            quick_echo: Cell::new(false),
        });

        let weak = Rc::downgrade(&pane);
        let hover = gtk::EventControllerMotion::new();
        hover.connect_enter({
            let weak = weak.clone();
            let on_action = on_action.clone();
            move |_, _, _| {
                if let Some(pane) = weak.upgrade() {
                    pane.hovered.set(true);
                    pane.update_header();
                    on_action(PaneAction::Hover);
                }
            }
        });
        // A pointer that was already over the pane when focus began to
        // follow it has no enter to report, so its moves count too.
        hover.connect_motion({
            let on_action = on_action.clone();
            move |_, _, _| on_action(PaneAction::Hover)
        });
        // Spreading two fingers zooms the pane, and pinching puts it back.
        // One gesture does one of them, however far the fingers go.
        let pinch = gtk::GestureZoom::new();
        let pinched = Rc::new(Cell::new(false));
        pinch.connect_begin({
            let pinched = pinched.clone();
            move |_, _| pinched.set(false)
        });
        pinch.connect_scale_changed({
            let on_action = on_action.clone();
            move |_, scale| {
                if !pinched.get() && !(0.75..=1.3).contains(&scale) {
                    pinched.set(true);
                    on_action(PaneAction::Pinch(scale > 1.0));
                }
            }
        });
        pane.root.add_controller(pinch);
        hover.connect_leave({
            let weak = weak.clone();
            move |_| {
                if let Some(pane) = weak.upgrade() {
                    pane.hovered.set(false);
                    pane.update_header();
                }
            }
        });
        pane.root.add_controller(hover);
        pane.find_entry.connect_changed({
            let weak = weak.clone();
            move |entry| {
                if let Some(pane) = weak.upgrade() {
                    let position = pane.terminal.search(&entry.text());
                    pane.show_find_position(position);
                }
            }
        });
        pane.find_entry.connect_activate({
            let weak = weak.clone();
            move |_| {
                if let Some(pane) = weak.upgrade() {
                    match pane.copy_search.take() {
                        // Copy mode's search moves its cursor to the match
                        // and gives the keyboard back to copy mode.
                        Some(backward) => {
                            pane.copy_search.set(Some(backward));
                            pane.terminal.copy_search_go(!backward);
                            pane.show_find_position(pane.terminal.search_position());
                            pane.hide_find();
                        }
                        None => pane.find_step(false),
                    }
                }
            }
        });
        // Escape closes the bar, and Shift+Return goes back a match.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed({
            let weak = weak.clone();
            move |_, key, _, state| {
                let Some(pane) = weak.upgrade() else {
                    return glib::Propagation::Proceed;
                };
                let shift = state.contains(gtk::gdk::ModifierType::SHIFT_MASK);
                match key {
                    gtk::gdk::Key::Escape => pane.close_find(),
                    gtk::gdk::Key::Return | gtk::gdk::Key::KP_Enter if shift => pane.find_step(true),
                    _ => return glib::Propagation::Proceed,
                }
                glib::Propagation::Stop
            }
        });
        pane.find_entry.add_controller(keys);
        find_previous.connect_clicked({
            let weak = weak.clone();
            move |_| {
                if let Some(pane) = weak.upgrade() {
                    pane.find_step(true);
                }
            }
        });
        find_next.connect_clicked({
            let weak = weak.clone();
            move |_| {
                if let Some(pane) = weak.upgrade() {
                    pane.find_step(false);
                }
            }
        });
        find_close.connect_clicked(move |_| {
            if let Some(pane) = weak.upgrade() {
                pane.close_find();
            }
        });
        pane
    }

    /// Sets when the header shows: `always_show` above the terminal, or
    /// over its top `on_hover`, or only when revealed for `hidden`. A
    /// header that comes and goes lies over the terminal, so that the
    /// terminal keeps its size.
    pub fn set_header_behavior(&self, behavior: &str) {
        if *self.header_behavior.borrow() == behavior {
            return;
        }
        let was_above = *self.header_behavior.borrow() == "always_show";
        let above = behavior == "always_show";
        self.header_behavior.replace(behavior.to_owned());
        if was_above != above {
            if above {
                self.overlay.remove_overlay(&self.header);
                self.header.remove_css_class("over");
                self.header.set_valign(gtk::Align::Fill);
                self.root.prepend(&self.header);
            } else {
                self.root.remove(&self.header);
                self.header.add_css_class("over");
                self.header.set_valign(gtk::Align::Start);
                self.overlay.add_overlay(&self.header);
            }
        }
        self.update_header();
    }

    /// Shows a header that isn't always shown, or stops showing it.
    pub fn reveal_header(&self, revealed: bool) {
        self.revealed.set(revealed);
        self.update_header();
    }

    pub fn header_visible(&self) -> bool {
        self.header.is_visible()
    }

    fn update_header(&self) {
        let visible = match self.header_behavior.borrow().as_str() {
            "always_show" => true,
            "on_hover" => self.hovered.get() || self.revealed.get(),
            _ => self.revealed.get(),
        };
        self.header.set_visible(visible);
    }

    /// Opens the find bar and puts the keyboard focus in it.
    pub fn open_find(&self) {
        self.find_bar.set_visible(true);
        self.find_bar.set_reveal_child(true);
        self.find_entry.grab_focus();
        self.find_entry.select_region(0, -1);
        // Text left from the last search is searched for again.
        let position = self.terminal.search(&self.find_entry.text());
        self.show_find_position(position);
    }

    /// Puts the keyboard focus in the open find bar, keeping its text.
    pub fn focus_find(&self) {
        self.find_entry.grab_focus_without_selecting();
    }

    pub fn is_finding(&self) -> bool {
        self.find_bar.reveals_child()
    }

    /// Goes to the next match toward older output, or with `backward` the
    /// one toward newer output.
    pub fn find_step(&self, backward: bool) {
        if !self.is_finding() {
            self.open_find();
            return;
        }
        let position = self.terminal.search_step(backward);
        self.show_find_position(position);
    }

    /// Opens the find bar for copy mode's search, which goes forward or
    /// back from copy mode's cursor.
    pub fn open_find_from_copy_mode(&self, backward: bool) {
        self.copy_search.set(Some(backward));
        self.find_bar.set_visible(true);
        self.find_bar.set_reveal_child(true);
        self.find_entry.grab_focus();
        self.find_entry.select_region(0, -1);
    }

    /// Goes to the next match of copy mode's last search, or the one the
    /// other way.
    pub fn copy_search_again(&self, opposite: bool) {
        let backward = self.copy_search.get().unwrap_or(false) != opposite;
        self.terminal.copy_search_go(!backward);
        self.show_find_position(self.terminal.search_position());
    }

    /// Hides the find bar but keeps its matches, for copy mode.
    fn hide_find(&self) {
        self.find_bar.set_reveal_child(false);
        self.find_bar.set_visible(false);
        self.terminal.grab_focus();
    }

    /// Closes the find bar and returns the focus to the terminal.
    pub fn close_find(&self) {
        self.copy_search.set(None);
        self.find_bar.set_reveal_child(false);
        self.find_bar.set_visible(false);
        self.terminal.end_search();
        self.terminal.grab_focus();
    }

    /// What the find bar says about the matches, such as `2 of 7`.
    pub fn find_status(&self) -> String {
        self.find_count.text().to_string()
    }

    fn show_find_position(&self, (selected, total): (Option<usize>, usize)) {
        let text = match (selected, total) {
            _ if self.find_entry.text().is_empty() => String::new(),
            (_, 0) => "No matches".to_owned(),
            (Some(selected), total) => format!("{selected} of {total}"),
            (None, total) => format!("{total} found"),
        };
        self.find_count.set_text(&text);
    }

    /// The bar above the terminal, for the menu a right click opens on it.
    pub fn header(&self) -> &gtk::Box {
        &self.header
    }

    /// Shows whether the terminal's program has ended, and how.
    pub fn update_exited(&self) {
        let code = self.terminal.exit_code();
        match code {
            Some(0) => self.exited.set_text("Exited"),
            Some(code) => self.exited.set_text(&format!("Exited with {code}")),
            None => {}
        }
        if code.is_some_and(|code| code != 0) {
            self.exited.add_css_class("failed");
        } else {
            self.exited.remove_css_class("failed");
        }
        self.exited.set_visible(code.is_some());
    }

    /// What the pane says about a program that ended. Empty while it runs.
    pub fn exited_text(&self) -> String {
        if self.exited.is_visible() {
            self.exited.text().to_string()
        } else {
            String::new()
        }
    }

    pub fn icon_name(&self) -> String {
        self.icon.icon_name().map(|name| name.to_string()).unwrap_or_default()
    }

    /// Sets the header's icon, for the program in front.
    pub fn set_icon(&self, icon: &str) {
        if self.icon.icon_name().as_deref() != Some(icon) {
            self.icon.set_icon_name(Some(icon));
        }
    }

    /// Sets the header's text: what the terminal runs, and where.
    pub fn set_title(&self, title: &str, path: &str) {
        if self.title.text() != title {
            self.title.set_text(title);
        }
        if self.path.text() != path {
            self.path.set_text(path);
        }
    }

    /// Marks the pane as the one that receives typing.
    pub fn set_focused(&self, focused: bool) {
        self.focused.set(focused);
        if focused {
            self.root.add_css_class("focused");
        } else {
            self.root.remove_css_class("focused");
        }
        self.controls.set_visible(focused);
    }

    /// Marks the pane as one that floats over the tab's layout.
    pub fn set_floating(&self, floating: bool) {
        if floating {
            self.root.add_css_class("floating");
            self.float_button.set_icon_name("rex-dock-symbolic");
            self.float_button.set_tooltip_text(Some("Dock Pane"));
        } else {
            self.root.remove_css_class("floating");
            self.float_button.set_icon_name("rex-float-symbolic");
            self.float_button.set_tooltip_text(Some("Float Pane"));
        }
        self.minimize_button.set_visible(floating);
    }

    pub fn is_floating(&self) -> bool {
        self.root.has_css_class("floating")
    }

    pub fn is_focused(&self) -> bool {
        self.focused.get()
    }

    /// Gives the terminal the next bytes of the stream. Returns false when
    /// the stream is damaged and a new one must be started.
    fn take_output(&self, bytes: &[u8]) -> bool {
        if let Some(sent) = self.key_sent.take() {
            self.quick_echo.set(sent.elapsed() <= ECHO_WAIT);
        }
        if !self.terminal.feed(bytes) {
            return false;
        }
        self.update_exited();
        // New output can add matches to a search.
        if self.is_finding() {
            self.show_find_position(self.terminal.search_position());
        }
        true
    }

    /// After a key press, waits a moment for the program to answer it.
    ///
    /// GTK runs the frame clock once right after a key press, and counts that
    /// as a frame. So a redraw that is asked for later, even half a
    /// millisecond later, waits for up to one and a half refreshes of the
    /// screen. An echo from this machine is quick enough to be drawn at once.
    ///
    /// It waits only when the last key press was answered in time, so a
    /// remote host or a slow program holds nothing up.
    pub fn wait_for_echo(&self) {
        // The key press before this one got no answer.
        let unanswered = self.key_sent.replace(Some(Instant::now())).is_some();
        if unanswered {
            self.quick_echo.set(false);
        }
        if !self.quick_echo.get() {
            return;
        }
        let event = match &mut self.open_stream.borrow_mut().stream {
            Some(stream) => stream.recv_within(ECHO_WAIT),
            None => return,
        };
        let left = match event {
            Some(DataEvent::Bytes(bytes)) if self.take_output(&bytes) => None,
            Some(DataEvent::Bytes(_)) => Some(DataEvent::Closed(CloseReason::ReconnectRequired(
                "the terminal stream is damaged".to_owned(),
            ))),
            other => other,
        };
        let mut open = self.open_stream.borrow_mut();
        open.held = left;
        // The wait took the task's place in the queue.
        if let Some(task) = &open.task {
            task.wake_by_ref();
        }
    }

    /// Starts the block's data stream, and keeps it going until the pane is
    /// dropped or the block closes.
    pub fn start_stream(self: &Rc<Self>, host: &Rc<Host>) {
        let host = host.clone();
        let terminal = self.terminal.clone();
        let pane = Rc::downgrade(self);
        let session_id = self.session_id.clone();
        let block_id = self.block_id.clone();
        let open_stream = self.open_stream.clone();
        let task = glib::spawn_future_local(async move {
            let mut delay = RETRY_MIN;
            loop {
                let Some(client) = host.client() else {
                    glib::timeout_future(RETRY_MIN).await;
                    continue;
                };
                let ticket = client
                    .call::<DataTicket>(
                        "data.connect",
                        json!({
                            "session_id": session_id,
                            "block_id": block_id,
                            "data_ref_id": "terminal",
                            "subprotocol": TERMINAL_SUBPROTOCOL,
                        }),
                    )
                    .await;
                let ticket = match ticket {
                    Ok(ticket) => ticket,
                    // The block or its session is gone.
                    Err(error) if matches!(error.code(), Some("not_found" | "session_not_found")) => return,
                    Err(error) => {
                        tracing::debug!(%error, block = %block_id, "no data ticket yet");
                        glib::timeout_future(delay).await;
                        delay = (delay * 2).min(RETRY_MAX);
                        continue;
                    }
                };

                let Some(endpoint) = host.endpoint() else {
                    glib::timeout_future(RETRY_MIN).await;
                    continue;
                };
                let stream = runtime::enter(|| DataStream::open(endpoint, &ticket.ticket, TERMINAL_SUBPROTOCOL));
                open_stream.replace(OpenStream {
                    stream: Some(stream),
                    ..OpenStream::default()
                });
                loop {
                    let event = poll_fn(|context| open_stream.borrow_mut().poll(context)).await;
                    match event {
                        Some(DataEvent::Started { nonce }) => {
                            delay = RETRY_MIN;
                            terminal.begin_stream(nonce);
                        }
                        Some(DataEvent::Bytes(bytes)) => {
                            let Some(pane) = pane.upgrade() else {
                                return;
                            };
                            if !pane.take_output(&bytes) {
                                tracing::warn!(block = %block_id, "terminal stream damaged; reopening");
                                break;
                            }
                        }
                        Some(DataEvent::Closed(CloseReason::Ended | CloseReason::BlockClosed)) => return,
                        Some(DataEvent::Closed(reason)) => {
                            if reason != CloseReason::Rejected(REJECT_ALREADY_CONNECTED) {
                                tracing::info!(?reason, block = %block_id, "data stream closed; reopening");
                            }
                            break;
                        }
                        None => break,
                    }
                }
                // Dropping the stream closes its connection.
                open_stream.take();
                glib::timeout_future(delay).await;
                delay = (delay * 2).min(RETRY_MAX);
            }
        });
        if let Some(previous) = self.stream.replace(Some(task)) {
            previous.abort();
        }
    }
}

impl Drop for Pane {
    fn drop(&mut self) {
        // Aborting drops the stream, which closes the data connection.
        if let Some(task) = self.stream.take() {
            task.abort();
        }
    }
}
