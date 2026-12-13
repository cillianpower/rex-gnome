//! The main window: hosts and sessions in a sidebar, a session's tabs in the
//! toolbar, and the active tab's panes below.
//!
//! This file builds the window and keeps it in step with the hosts. What
//! the app does when asked, by a key, the palette, or another client, is in
//! `perform.rs`.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib, pango};
use rex_protocol::types::{Rect, WindowView};
use rex_protocol::{ClientInfo, ControlClient, Endpoint, TERMINAL_CREATOR};
use serde_json::{Value, json};

use crate::host::{Address, Change, ConnectionState, Host, Session, display_path};
use crate::keymap::{Keymap, Lookup};
use crate::keys::{self, Spelling};
use crate::layout::{FloatFrame, PaneLayout, SplitHandle};
use crate::palette::Palette;
use crate::pane::{Pane, PaneAction};
use crate::settings::{ColorScheme, Settings};
use crate::style;
use crate::terminal::{Handlers, Input};
use crate::theme::{self, TerminalTheme};

/// Space between panes and around them, in pixels.
const PANE_GAP: f64 = 8.0;

const DEFAULT_FONT: &str = "Monospace 11";
const MIN_FONT_SIZE: i32 = 6;
const MAX_FONT_SIZE: i32 = 40;

thread_local! {
    /// The open windows, the one used most recently last.
    static WINDOWS: RefCell<Vec<Rc<App>>> = const { RefCell::new(Vec::new()) };
}

/// The window in use: the active one, or the one used last.
pub fn current() -> Option<Rc<App>> {
    WINDOWS.with_borrow(|windows| {
        windows
            .iter()
            // A hidden quick terminal can still think it is active.
            .find(|app| app.window.is_active() && app.window.is_visible())
            .or_else(|| windows.iter().rev().find(|app| app.window.is_visible()))
            .or_else(|| windows.last())
            .cloned()
    })
}

/// Every open window.
pub fn all() -> Vec<Rc<App>> {
    WINDOWS.with_borrow(Clone::clone)
}

/// Opens a window connected to the server on this machine.
pub fn open_window(application: &adw::Application) -> Rc<App> {
    let app = App::new(application);
    match local_address() {
        Some(address) => app.add_host("This Computer", address, None),
        None => tracing::error!("no local server: set REX_SERVER or XDG_RUNTIME_DIR"),
    }
    WINDOWS.with_borrow_mut(|windows| windows.push(app.clone()));
    app
}

/// The session the window shows.
#[derive(Clone)]
pub(crate) struct Selection {
    pub host: Rc<Host>,
    pub session_id: String,
}

pub struct App {
    pub(crate) window: adw::ApplicationWindow,
    pub(crate) split: adw::OverlaySplitView,
    sidebar: gtk::ListBox,
    /// Narrows the sidebar to the sessions and tabs whose names match.
    pub(crate) sidebar_filter: gtk::SearchEntry,
    session_label: gtk::Label,
    host_label: gtk::Label,
    tabs: gtk::Box,
    tab_scroller: gtk::ScrolledWindow,
    title: gtk::Label,
    stack: gtk::Stack,
    status: adw::StatusPage,
    pub(crate) layout: PaneLayout,
    /// The window IDs of the tabs in the toolbar, in order.
    tab_ids: RefCell<Vec<String>>,
    /// The tab being dragged to a new place, by its index.
    tab_drag: Cell<Option<usize>>,
    /// The tab a press on the tray began on, until it becomes a drag.
    tab_drag_start: Cell<Option<usize>>,
    /// What each row of the sidebar stands for, in order.
    sidebar_items: RefCell<Vec<SidebarItem>>,
    /// The sidebar tab row being dragged, by its index.
    sidebar_drag: Cell<Option<usize>>,
    /// The sidebar tab row a press began on, until it becomes a drag.
    sidebar_drag_start: Cell<Option<usize>>,
    /// Chips for the tab's minimized floating panes.
    pub(crate) chips: gtk::Box,
    attention_dot: gtk::Box,
    pub(crate) palette: Palette,
    pub(crate) toasts: adw::ToastOverlay,
    /// The text of the last toast, for the state dump.
    last_toast: RefCell<String>,

    pub(crate) hosts: RefCell<Vec<Rc<Host>>>,
    pub(crate) selection: RefCell<Option<Selection>>,
    /// The panes of the selected session, by block ID.
    pub(crate) panes: RefCell<HashMap<String, Rc<Pane>>>,
    /// The block that last had the server's focus, to move the keyboard
    /// focus only when it changes.
    pub(crate) focused_block: RefCell<Option<String>>,
    pub(crate) settings: RefCell<Settings>,
    theme: RefCell<Rc<TerminalTheme>>,
    font: RefCell<pango::FontDescription>,
    /// How much the font size is changed from the settings, in Pango units.
    pub(crate) font_zoom: Cell<i32>,
    /// The keys of a sequence pressed so far.
    pending_keys: RefCell<Vec<Spelling>>,
    /// The key modes entered, innermost last, and whether each ends after
    /// one action.
    pub(crate) modes: RefCell<Vec<(String, bool)>>,
    /// Whether the selected session has had a tab since it was selected,
    /// to tell a session that lost its last tab from one that never had one.
    selected_had_tabs: Cell<bool>,
    /// The question from a script that the palette is showing, by its call.
    pub(crate) prompt: RefCell<Option<String>>,
    refresh_queued: Cell<bool>,
    /// Each block's last program status, to notice when one changes.
    pub(crate) last_status: RefCell<HashMap<String, String>>,
    /// Tabs that raise no notifications, by window ID.
    pub(crate) muted: RefCell<std::collections::HashSet<String>>,
    /// Tabs marked to look at later, by window ID, until they are shown.
    pub(crate) unread: RefCell<std::collections::HashSet<String>>,
    /// Sessions whose tabs the sidebar hides, by session ID.
    pub(crate) collapsed: RefCell<std::collections::HashSet<String>>,
    /// Where Navigate Back left from, for Navigate Forward: session, window,
    /// and block, on the selected host.
    pub(crate) nav_forward: RefCell<Vec<(String, String, String)>>,
    /// Where the last Navigate Back stopped in the server's focus history.
    pub(crate) nav_cursor: Cell<Option<i64>>,
    /// Ports forwarded with the `rex` command line, which run as long as
    /// the window does.
    pub(crate) forwards: RefCell<Vec<(String, tokio::process::Child)>>,
    /// Whether this is the quick terminal's window.
    pub(crate) quick_terminal: Cell<bool>,
    /// The toast on screen, for dismissing it.
    pub(crate) current_toast: RefCell<Option<adw::Toast>>,
}

impl App {
    pub fn new(application: &adw::Application) -> Rc<Self> {
        let window = adw::ApplicationWindow::new(application);
        window.set_title(Some("Rex"));
        window.add_css_class("rex-window");
        window.set_default_size(1100, 720);

        // The sidebar: hosts, their sessions, and each session's tabs.
        let sidebar = gtk::ListBox::new();
        sidebar.add_css_class("sidebar-list");
        sidebar.set_selection_mode(gtk::SelectionMode::None);
        let sidebar_scroller = gtk::ScrolledWindow::new();
        sidebar_scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        sidebar_scroller.set_vexpand(true);
        sidebar_scroller.set_child(Some(&sidebar));

        let sidebar_header = adw::HeaderBar::new();
        sidebar_header.set_show_title(false);
        let sidebar_filter = gtk::SearchEntry::new();
        sidebar_filter.set_placeholder_text(Some("Filter"));
        sidebar_filter.add_css_class("sidebar-filter");
        let sidebar_view = adw::ToolbarView::new();
        sidebar_view.add_css_class("sidebar-pane");
        sidebar_view.add_top_bar(&sidebar_header);
        sidebar_view.add_top_bar(&sidebar_filter);
        sidebar_view.set_content(Some(&sidebar_scroller));

        // The toolbar: the session switcher, then the session's tabs.
        let header = adw::HeaderBar::new();
        header.add_css_class("rex-toolbar");

        let sidebar_button = gtk::Button::from_icon_name("sidebar-show-symbolic");
        sidebar_button.set_tooltip_text(Some("Toggle Sidebar"));
        header.pack_start(&sidebar_button);

        let session_label = gtk::Label::new(None);
        session_label.add_css_class("session-name");
        let host_label = gtk::Label::new(None);
        host_label.add_css_class("session-host");
        let session_text = gtk::Box::new(gtk::Orientation::Vertical, 0);
        session_text.set_valign(gtk::Align::Center);
        session_label.set_xalign(0.0);
        host_label.set_xalign(0.0);
        session_text.append(&session_label);
        session_text.append(&host_label);
        let session_content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        session_content.append(&gtk::Image::from_icon_name("rex-session-symbolic"));
        session_content.append(&session_text);
        let session_button = gtk::Button::new();
        session_button.add_css_class("flat");
        session_button.add_css_class("session-button");
        session_button.set_child(Some(&session_content));
        session_button.set_tooltip_text(Some("Change Session…"));
        header.pack_start(&session_button);

        let tabs = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        tabs.add_css_class("tab-tray");
        tabs.set_valign(gtk::Align::Center);
        // The tray is as wide as its tabs, not the whole toolbar.
        tabs.set_halign(gtk::Align::Start);
        let tab_scroller = gtk::ScrolledWindow::new();
        tab_scroller.set_policy(gtk::PolicyType::External, gtk::PolicyType::Never);
        tab_scroller.set_hexpand(true);
        tab_scroller.set_child(Some(&tabs));
        let title = gtk::Label::new(None);
        title.add_css_class("heading");
        title.set_ellipsize(pango::EllipsizeMode::End);
        let center = gtk::Stack::new();
        center.set_hexpand(true);
        center.add_named(&tab_scroller, Some("tabs"));
        center.add_named(&title, Some("title"));
        header.set_title_widget(Some(&center));

        let new_tab_button = gtk::Button::from_icon_name("list-add-symbolic");
        new_tab_button.set_tooltip_text(Some("New Tab"));
        header.pack_end(&new_tab_button);
        let palette_button = gtk::Button::from_icon_name("system-search-symbolic");
        palette_button.set_tooltip_text(Some("Command Palette…"));
        header.pack_end(&palette_button);

        // The Activity button, with a dot when a program needs the user.
        let attention_dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        attention_dot.add_css_class("attention-dot");
        attention_dot.set_halign(gtk::Align::End);
        attention_dot.set_valign(gtk::Align::Start);
        attention_dot.set_can_target(false);
        attention_dot.set_visible(false);
        let activity_button = gtk::Button::from_icon_name("view-reveal-symbolic");
        activity_button.set_tooltip_text(Some("Activity"));
        let activity = gtk::Overlay::new();
        activity.set_child(Some(&activity_button));
        activity.add_overlay(&attention_dot);
        header.pack_end(&activity);

        // The content: the active tab's panes, or a note when there are none.
        let layout = PaneLayout::new();
        layout.set_gap(PANE_GAP);
        layout.set_margin_start((PANE_GAP / 2.0) as i32);
        layout.set_margin_end((PANE_GAP / 2.0) as i32);
        layout.set_margin_bottom((PANE_GAP / 2.0) as i32);
        let chips = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        chips.add_css_class("floating-chips");
        chips.set_halign(gtk::Align::End);
        chips.set_valign(gtk::Align::End);
        chips.set_visible(false);
        let panes_overlay = gtk::Overlay::new();
        panes_overlay.set_child(Some(&layout));
        panes_overlay.add_overlay(&chips);
        let status = adw::StatusPage::new();
        let stack = gtk::Stack::new();
        stack.add_named(&panes_overlay, Some("panes"));
        stack.add_named(&status, Some("status"));

        let content_view = adw::ToolbarView::new();
        content_view.add_top_bar(&header);
        content_view.set_content(Some(&stack));

        let settings = Settings::load();
        let split = adw::OverlaySplitView::new();
        split.set_sidebar(Some(&sidebar_view));
        split.set_content(Some(&content_view));
        split.set_show_sidebar(settings.show_sidebar);
        split.set_min_sidebar_width(200.0);
        split.set_max_sidebar_width(240.0);
        center.set_visible_child_name(if settings.show_sidebar { "title" } else { "tabs" });

        let palette = Palette::new();
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&split));
        overlay.add_overlay(&palette.root);
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&overlay));
        window.set_content(Some(&toasts));

        let app = Rc::new(Self {
            window,
            split,
            sidebar,
            sidebar_filter,
            session_label,
            host_label,
            tabs,
            tab_scroller,
            title,
            stack,
            status,
            layout,
            tab_ids: RefCell::default(),
            tab_drag: Cell::new(None),
            tab_drag_start: Cell::new(None),
            sidebar_items: RefCell::default(),
            sidebar_drag: Cell::new(None),
            sidebar_drag_start: Cell::new(None),
            chips,
            attention_dot,
            palette,
            toasts,
            last_toast: RefCell::default(),
            hosts: RefCell::new(Vec::new()),
            selection: RefCell::new(None),
            panes: RefCell::new(HashMap::new()),
            focused_block: RefCell::new(None),
            settings: RefCell::new(settings),
            theme: RefCell::new(Rc::new(theme::default_for(false))),
            font: RefCell::new(pango::FontDescription::from_string(DEFAULT_FONT)),
            font_zoom: Cell::new(0),
            pending_keys: RefCell::new(Vec::new()),
            modes: RefCell::new(Vec::new()),
            selected_had_tabs: Cell::new(false),
            prompt: RefCell::new(None),
            refresh_queued: Cell::new(false),
            last_status: RefCell::default(),
            muted: RefCell::default(),
            unread: RefCell::default(),
            collapsed: RefCell::default(),
            nav_forward: RefCell::default(),
            nav_cursor: Cell::new(None),
            forwards: RefCell::default(),
            quick_terminal: Cell::new(false),
            current_toast: RefCell::default(),
        });

        for (button, action) in [
            (&sidebar_button, "client.sidebar.toggle"),
            (&session_button, "session.switch"),
            (&new_tab_button, "client.tab.new"),
            (&palette_button, "client.palette.toggle"),
            (&activity_button, "client.sidebar.activity.toggle"),
        ] {
            let weak = Rc::downgrade(&app);
            button.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.run(action, &Value::Null);
                }
            });
        }

        app.split.connect_show_sidebar_notify(glib::clone!(
            #[weak]
            app,
            #[weak]
            center,
            move |split| {
                // With the sidebar open the tabs are listed there, so the
                // toolbar shows the tab's name instead.
                center.set_visible_child_name(if split.shows_sidebar() { "title" } else { "tabs" });
                let changed = {
                    let mut settings = app.settings.borrow_mut();
                    let changed = settings.show_sidebar != split.shows_sidebar();
                    settings.show_sidebar = split.shows_sidebar();
                    changed
                };
                if changed {
                    app.settings.borrow().save();
                }
                app.queue_refresh();
            }
        ));

        // Shortcuts are read before the terminal sees the key, because the
        // terminal takes every key it is given.
        let keys = gtk::EventControllerKey::new();
        keys.set_propagation_phase(gtk::PropagationPhase::Capture);
        keys.connect_key_pressed(glib::clone!(
            #[weak]
            app,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |controller, _, _, _| app.key_pressed(controller)
        ));
        app.window.add_controller(keys);

        // Scrolling over the tabs moves through them.
        let tab_scroll = gtk::EventControllerScroll::new(
            gtk::EventControllerScrollFlags::BOTH_AXES | gtk::EventControllerScrollFlags::DISCRETE,
        );
        tab_scroll.connect_scroll(glib::clone!(
            #[weak]
            app,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, dx, dy| {
                let adjustment = app.tab_scroller.hadjustment();
                adjustment.set_value(adjustment.value() + (dx + dy) * 60.0);
                glib::Propagation::Stop
            }
        ));
        app.tab_scroller.add_controller(tab_scroll);

        // Dragging a tab moves it among the others. The gesture sits on
        // the tray, ahead of the tabs and the header bar's window handle.
        let tab_drag = gtk::GestureDrag::new();
        tab_drag.set_propagation_phase(gtk::PropagationPhase::Capture);
        tab_drag.connect_drag_begin(glib::clone!(
            #[weak]
            app,
            move |_, x, _| {
                app.tab_drag.set(None);
                app.tab_drag_start.set(app.tab_index_at(x));
            }
        ));
        tab_drag.connect_drag_update(glib::clone!(
            #[weak]
            app,
            move |gesture, dx, _| {
                let Some(index) = app.tab_drag_start.get() else {
                    return;
                };
                if app.tab_drag.get().is_none() && dx.abs() > TAB_DRAG_THRESHOLD {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    app.tab_drag.set(Some(index));
                    if let Some(tab) = app.tab_widget(index) {
                        tab.add_css_class("dragging");
                    }
                }
            }
        ));
        tab_drag.connect_drag_end(glib::clone!(
            #[weak]
            app,
            move |gesture, dx, _| {
                app.tab_drag_start.set(None);
                let Some(index) = app.tab_drag.take() else {
                    return;
                };
                if let Some(tab) = app.tab_widget(index) {
                    tab.remove_css_class("dragging");
                }
                let Some((start, _)) = gesture.start_point() else {
                    return;
                };
                let ids = app.tab_ids.borrow().clone();
                let Some(dragged) = ids.get(index).cloned() else {
                    return;
                };
                // It goes before the first other tab whose middle is past
                // where it was dropped.
                let drop_x = start + dx;
                let before = (0..ids.len())
                    .filter(|&other| other != index)
                    .find(|&other| app.tab_middle(other).is_some_and(|middle| middle > drop_x))
                    .map(|other| ids[other].clone());
                app.place_tab(&dragged, before.as_deref());
            }
        ));
        app.tabs.add_controller(tab_drag);

        // Dragging a tab in the sidebar moves it among its session's tabs,
        // or to another session of the same host.
        let sidebar_drag = gtk::GestureDrag::new();
        sidebar_drag.set_propagation_phase(gtk::PropagationPhase::Capture);
        sidebar_drag.connect_drag_begin(glib::clone!(
            #[weak]
            app,
            move |_, _, y| {
                app.sidebar_drag.set(None);
                let index = app
                    .sidebar
                    .row_at_y(y as i32)
                    .and_then(|row| usize::try_from(row.index()).ok());
                let is_tab = index.is_some_and(|index| {
                    matches!(app.sidebar_items.borrow().get(index), Some(SidebarItem::Tab { .. }))
                });
                app.sidebar_drag_start.set(index.filter(|_| is_tab));
            }
        ));
        sidebar_drag.connect_drag_update(glib::clone!(
            #[weak]
            app,
            move |gesture, _, dy| {
                let Some(index) = app.sidebar_drag_start.get() else {
                    return;
                };
                if app.sidebar_drag.get().is_none() && dy.abs() > TAB_DRAG_THRESHOLD {
                    gesture.set_state(gtk::EventSequenceState::Claimed);
                    app.sidebar_drag.set(Some(index));
                    if let Some(row) = app.sidebar.row_at_index(index as i32) {
                        row.add_css_class("dragging");
                    }
                }
                if app.sidebar_drag.get().is_some()
                    && let Some((_, start_y)) = gesture.start_point()
                {
                    match app.sidebar.row_at_y((start_y + dy) as i32) {
                        Some(row) => app.sidebar.drag_highlight_row(&row),
                        None => app.sidebar.drag_unhighlight_row(),
                    }
                }
            }
        ));
        sidebar_drag.connect_drag_end(glib::clone!(
            #[weak]
            app,
            move |gesture, _, dy| {
                app.sidebar_drag_start.set(None);
                app.sidebar.drag_unhighlight_row();
                let Some(index) = app.sidebar_drag.take() else {
                    return;
                };
                if let Some(row) = app.sidebar.row_at_index(index as i32) {
                    row.remove_css_class("dragging");
                }
                if let Some((_, start_y)) = gesture.start_point() {
                    app.drop_sidebar_tab(index, start_y + dy);
                }
            }
        ));
        app.sidebar.add_controller(sidebar_drag);

        app.layout.connect_resize(glib::clone!(
            #[weak]
            app,
            move |handle, ratio| {
                if let Some((client, session_id)) = app.target() {
                    // The server orders these by arrival, so a later ratio
                    // always wins.
                    drop(client.request(
                        "session.resize_pane",
                        json!({
                            "session_id": session_id,
                            "direction": if handle.vertical { "vertical" } else { "horizontal" },
                            "before_block_id": handle.before_block_id,
                            "after_block_id": handle.after_block_id,
                            "ratio": ratio,
                        }),
                    ));
                }
            }
        ));

        app.sidebar_filter.connect_search_changed(glib::clone!(
            #[weak]
            app,
            move |_| app.queue_refresh()
        ));
        app.sidebar_filter.connect_stop_search(glib::clone!(
            #[weak]
            app,
            move |entry| {
                entry.set_text("");
                app.focus_terminal();
            }
        ));

        app.layout.connect_layer_bounds(glib::clone!(
            #[weak]
            app,
            move |layer_id, bounds| app.move_layer(layer_id, bounds)
        ));
        app.layout.connect_layer_press(glib::clone!(
            #[weak]
            app,
            move |layer_id| app.raise_layer(layer_id)
        ));

        app.palette.set_on_close(glib::clone!(
            #[weak]
            app,
            move || app.focus_terminal()
        ));

        app.window.connect_is_active_notify(glib::clone!(
            #[weak]
            app,
            move |window| {
                if window.is_active() {
                    app.claim_visible_blocks(false);
                    // The active window is the one actions go to.
                    WINDOWS.with_borrow_mut(|windows| {
                        if let Some(position) = windows.iter().position(|other| Rc::ptr_eq(other, &app)) {
                            let this = windows.remove(position);
                            windows.push(this);
                        }
                    });
                }
            }
        ));
        // A closed window lets go of its hosts, which ends its connections.
        app.window.connect_close_request(glib::clone!(
            #[weak]
            app,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_| {
                if app.quick_terminal.get() {
                    // The quick terminal hides, to come back as it was.
                    app.window.set_visible(false);
                    return glib::Propagation::Stop;
                }
                for host in app.hosts.borrow().iter() {
                    host.stop();
                }
                let forwards = app.forwards.take();
                crate::runtime::enter(move || drop(forwards));
                WINDOWS.with_borrow_mut(|windows| windows.retain(|other| !Rc::ptr_eq(other, &app)));
                glib::Propagation::Proceed
            }
        ));

        adw::StyleManager::default().connect_dark_notify(glib::clone!(
            #[weak]
            app,
            move |_| app.apply_settings()
        ));

        if application.lookup_action("do").is_none() {
            app.install_actions(application);
        }
        app.apply_settings();
        app.refresh();
        app
    }

    pub fn present(&self) {
        self.window.present();
    }

    /// Whether the app is in its dark appearance right now.
    pub(crate) fn is_dark(&self) -> bool {
        adw::StyleManager::default().is_dark()
    }

    pub(crate) fn theme(&self) -> Rc<TerminalTheme> {
        self.theme.borrow().clone()
    }

    /// Puts the settings into effect: the appearance, the theme and its
    /// window colors, the font, and how panes look.
    pub(crate) fn apply_settings(self: &Rc<Self>) {
        let settings = self.settings.borrow().clone();
        let style_manager = adw::StyleManager::default();
        let scheme = match settings.color_scheme {
            ColorScheme::System => adw::ColorScheme::Default,
            ColorScheme::Light => adw::ColorScheme::ForceLight,
            ColorScheme::Dark => adw::ColorScheme::ForceDark,
        };
        if style_manager.color_scheme() != scheme {
            // This comes back through the dark-changed handler if the
            // appearance changes.
            style_manager.set_color_scheme(scheme);
        }
        let dark = style_manager.is_dark();
        let name = if dark {
            &settings.theme_dark
        } else {
            &settings.theme_light
        };
        let theme = Rc::new(theme::find(name, dark));
        let theme_changed = **self.theme.borrow() != *theme;
        self.theme.replace(theme.clone());
        style::load(&theme, settings.inactive_pane_opacity);

        let mut font = if settings.font.is_empty() {
            system_monospace_font()
        } else {
            pango::FontDescription::from_string(&settings.font)
        };
        if font.size() <= 0 {
            font.set_size(11 * pango::SCALE);
        }
        let size =
            (font.size() + self.font_zoom.get()).clamp(MIN_FONT_SIZE * pango::SCALE, MAX_FONT_SIZE * pango::SCALE);
        font.set_size(size);
        self.font.replace(font);

        for pane in self.panes.borrow().values() {
            self.style_pane(pane);
        }
        if theme_changed {
            self.retheme_owned_blocks();
            if self.window.is_active() {
                self.claim_visible_blocks(true);
            }
        }
    }

    /// Sends the theme to every terminal this app owns, on every host,
    /// including those in tabs that are not on screen. A terminal keeps its
    /// owner's colors, so they would otherwise stay on the old theme.
    fn retheme_owned_blocks(&self) {
        let theme = self.theme().set_theme_args();
        for host in self.hosts.borrow().iter() {
            let (Some(client), Some(client_id)) = (host.client(), host.client_id()) else {
                continue;
            };
            for session in host.sessions().iter() {
                let owned = session
                    .view
                    .windows
                    .iter()
                    .flat_map(WindowView::blocks)
                    .filter(|block| {
                        block.creator_name == TERMINAL_CREATOR && block.owner.as_deref() == Some(&client_id)
                    });
                for block in owned {
                    drop(client.call_block::<Value>(
                        "com.superlogical.terminal.set_theme",
                        &session.id,
                        &block.block_id,
                        &theme,
                    ));
                }
            }
        }
    }

    /// Gives a pane the current theme, font, and settings.
    fn style_pane(&self, pane: &Pane) {
        let settings = self.settings.borrow();
        pane.terminal.set_theme(self.theme());
        pane.terminal.set_font(&self.font.borrow());
        pane.terminal.set_line_height(settings.line_height);
        pane.terminal.set_copy_on_select(settings.copy_on_select);
        pane.terminal
            .set_cursor_default(&settings.cursor_style, settings.cursor_blink);
        pane.terminal.set_open_links(settings.open_links);
        pane.set_header_visible(settings.pane_headers);
    }

    /// Connects to a server and shows what is on it.
    pub fn add_host(self: &Rc<Self>, label: &str, address: Address, list_id: Option<String>) {
        let info = ClientInfo {
            kind: "app".to_owned(),
            platform: "linux".to_owned(),
            name: "Rex for GNOME (unofficial)".to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            label: glib::host_name().to_string().into(),
        };
        let host = Host::new(label, address, list_id, info);
        self.hosts.borrow_mut().push(host.clone());
        let weak = Rc::downgrade(self);
        host.start(move |host, change| {
            if let Some(app) = weak.upgrade() {
                app.host_changed(host, change);
            }
        });
        self.queue_refresh();
    }

    /// The server on this machine, which keeps the list of other hosts.
    pub(crate) fn local_host(&self) -> Option<Rc<Host>> {
        self.hosts.borrow().iter().find(|host| host.is_local()).cloned()
    }

    /// Brings the hosts in step with the local server's list of other
    /// hosts, such as the ones added with `rex hosts add`. Only the local
    /// server's list counts, so that a remote host can't make the app
    /// connect elsewhere.
    fn sync_hosts(self: &Rc<Self>, host: &Rc<Host>) {
        if !host.is_local() {
            return;
        }
        let Some(client) = host.client() else {
            return;
        };
        let list = client.call::<Value>("hosts.list", json!({}));
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let (Ok(list), Some(app)) = (list.await, weak.upgrade()) else {
                return;
            };
            let entries = list.get("hosts").and_then(Value::as_array).cloned().unwrap_or_default();
            let mut listed: Vec<(String, String, Address)> = Vec::new();
            for entry in &entries {
                let text = |name: &str| entry.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
                // The first address this app can use.
                let address = entry
                    .get("endpoints")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .find_map(Address::parse);
                match address {
                    Some(address) => listed.push((text("id"), text("label"), address)),
                    None => tracing::info!(host = %text("label"), "skipping a host with no address this app can use"),
                }
            }

            // Hosts that left the list, or whose address changed, go.
            let removed: Vec<Rc<Host>> = app
                .hosts
                .borrow()
                .iter()
                .filter(|host| {
                    host.list_id.as_ref().is_some_and(|id| {
                        !listed
                            .iter()
                            .any(|(listed_id, _, address)| listed_id == id && *address == host.address)
                    })
                })
                .cloned()
                .collect();
            for host in &removed {
                host.stop();
            }
            app.hosts
                .borrow_mut()
                .retain(|host| !removed.iter().any(|removed| Rc::ptr_eq(removed, host)));

            for (id, label, address) in listed {
                let known = app.hosts.borrow().iter().any(|host| host.address == address);
                if !known {
                    app.add_host(&label, address, Some(id));
                }
            }
            app.queue_refresh();
        });
    }

    fn host_changed(self: &Rc<Self>, host: &Rc<Host>, change: Change) {
        match change {
            Change::State => {
                // After a reconnect this app is a new client to the server,
                // so it claims its panes again.
                if host.state() == ConnectionState::Connected && self.window.is_active() {
                    self.claim_visible_blocks(true);
                }
                self.queue_refresh();
            }
            Change::Sessions | Change::View | Change::Block | Change::Keymap => self.queue_refresh(),
            Change::Bell => gtk::prelude::WidgetExt::display(&self.window).beep(),
            Change::Clipboard {
                session_id,
                block_id,
                id,
                text,
            } => self.program_copied(host, session_id, block_id, id, text),
            Change::OpenUrl(url) => {
                gtk::UriLauncher::new(&url).launch(Some(&self.window), gio::Cancellable::NONE, |_| {});
            }
            Change::Notify {
                title,
                body,
                session_id,
                block_id,
            } => self.program_notified(host, &title, &body, &session_id, &block_id),
            Change::Prompt(request) => self.show_prompt(host, request),
            Change::PromptEnded(call_id) => self.end_prompt(&call_id),
            Change::Hosts => self.sync_hosts(host),
            Change::Perform(request) => self.perform_for_client(host, request),
        }
    }

    /// Redraws from the hosts' state soon, once for any number of changes.
    pub(crate) fn queue_refresh(self: &Rc<Self>) {
        if self.refresh_queued.replace(true) {
            return;
        }
        let app = self.clone();
        glib::idle_add_local_once(move || {
            app.refresh_queued.set(false);
            app.refresh();
        });
    }

    pub(crate) fn selected(&self) -> Option<(Rc<Host>, String)> {
        let selection = self.selection.borrow();
        let selection = selection.as_ref()?;
        Some((selection.host.clone(), selection.session_id.clone()))
    }

    /// The connection and session for an action on the selected session.
    pub(crate) fn target(&self) -> Option<(ControlClient, String)> {
        let (host, session_id) = self.selected()?;
        Some((host.client()?, session_id))
    }

    /// The key bindings that apply: the selected session's host's, or the
    /// first host's.
    pub(crate) fn keymap(&self) -> Rc<Keymap> {
        self.selected()
            .map(|(host, _)| host)
            .or_else(|| self.hosts.borrow().first().cloned())
            .map_or_else(|| Rc::new(Keymap::defaults()), |host| host.keymap())
    }

    /// Forgets the panes, which belong to one session. Dropping them closes
    /// their streams.
    fn drop_panes(&self) {
        self.layout.set_panes(Vec::new());
        self.panes.borrow_mut().clear();
        self.focused_block.replace(None);
        self.selected_had_tabs.set(false);
    }

    pub(crate) fn select(self: &Rc<Self>, host: &Rc<Host>, session_id: &str) {
        let same = self
            .selection
            .borrow()
            .as_ref()
            .is_some_and(|selection| Rc::ptr_eq(&selection.host, host) && selection.session_id == session_id);
        if same {
            return;
        }
        self.selection.replace(Some(Selection {
            host: host.clone(),
            session_id: session_id.to_owned(),
        }));
        self.drop_panes();
        self.refresh();
        self.claim_visible_blocks(false);
    }

    /// Keeps the selection on a session that exists, choosing one if needed.
    fn fix_selection(&self) {
        let hosts = self.hosts.borrow();
        let valid = self.selection.borrow().as_ref().is_some_and(|selection| {
            hosts.iter().any(|host| Rc::ptr_eq(host, &selection.host))
                && selection.host.session(&selection.session_id).is_some()
        });
        if valid {
            return;
        }
        // While the selected host is only reconnecting, keep waiting for
        // its session rather than jumping to another host's.
        let reconnecting = self.selection.borrow().as_ref().is_some_and(|selection| {
            hosts.iter().any(|host| Rc::ptr_eq(host, &selection.host))
                && selection.host.state() != ConnectionState::Connected
        });
        if reconnecting {
            return;
        }
        let first = hosts.iter().find_map(|host| {
            host.sessions().first().map(|session| Selection {
                host: host.clone(),
                session_id: session.id.clone(),
            })
        });
        let had_selection = self.selection.borrow().is_some();
        if first.is_some() || had_selection {
            self.selection.replace(first);
            self.drop_panes();
        }
    }

    pub(crate) fn refresh(self: &Rc<Self>) {
        self.fix_selection();
        self.refresh_sidebar();
        self.refresh_toolbar();
        self.refresh_panes();
        self.refresh_attention();
    }

    /// Shows a dot on the Activity button while a program is waiting on
    /// the user or has failed.
    fn refresh_attention(self: &Rc<Self>) {
        self.notify_status_changes();
        let worst = self
            .hosts
            .borrow()
            .iter()
            .flat_map(|host| {
                host.sessions()
                    .iter()
                    .flat_map(|session| session.blocks.values())
                    .filter_map(|meta| meta.status().map(|status| status.state.clone()))
                    .collect::<Vec<_>>()
            })
            .filter(|state| state == "blocked" || state == "error")
            // A program waiting on the person outranks one that failed.
            .max_by_key(|state| u8::from(state == "blocked"));
        self.attention_dot.set_visible(worst.is_some());
        if worst.as_deref() == Some("error") {
            self.attention_dot.add_css_class("error");
        } else {
            self.attention_dot.remove_css_class("error");
        }
    }

    fn refresh_sidebar(self: &Rc<Self>) {
        if !self.split.shows_sidebar() {
            return;
        }
        while let Some(row) = self.sidebar.row_at_index(0) {
            self.sidebar.remove(&row);
        }
        let mut items = Vec::new();
        let selection = self.selection.borrow().clone();
        for host in self.hosts.borrow().iter() {
            let state = match host.state() {
                ConnectionState::Connected => String::new(),
                ConnectionState::Connecting => "Connecting…".to_owned(),
                ConnectionState::Disconnected(_) => "Offline".to_owned(),
            };
            self.sidebar.append(&sidebar_host_row(&host.label, &state));
            items.push(SidebarItem::Other);

            let filter = self.sidebar_filter.text().to_lowercase();
            let sessions = host.sessions();
            for session in sessions.iter() {
                let is_selected = selection
                    .as_ref()
                    .is_some_and(|selection| Rc::ptr_eq(&selection.host, host) && selection.session_id == session.id);
                let session_matches = filter.is_empty() || session.label.to_lowercase().contains(&filter);
                let matching_tabs: Vec<&WindowView> = session
                    .view
                    .windows
                    .iter()
                    .filter(|window| session_matches || session.window_title(window).to_lowercase().contains(&filter))
                    .collect();
                if !session_matches && matching_tabs.is_empty() {
                    continue;
                }
                let collapsed = filter.is_empty() && self.collapsed.borrow().contains(&session.id);
                let header = sidebar_session_row(&session.label, collapsed);
                self.on_row_click(&header, {
                    let host = host.clone();
                    let session_id = session.id.clone();
                    move |app| app.select(&host, &session_id)
                });
                self.sidebar.append(&header);
                items.push(SidebarItem::Session {
                    host: host.clone(),
                    session_id: session.id.clone(),
                });

                if collapsed {
                    continue;
                }
                for window in matching_tabs {
                    let is_active =
                        is_selected && session.view.active_window_id.as_deref() == Some(window.window_id.as_str());
                    let status = tab_status(session, window)
                        .or_else(|| self.unread.borrow().contains(&window.window_id).then_some("unread"));
                    let row = sidebar_tab_row(&session.window_title(window), is_active, status);
                    self.on_row_click(&row, {
                        let host = host.clone();
                        let session_id = session.id.clone();
                        let window_id = window.window_id.clone();
                        move |app| {
                            app.select(&host, &session_id);
                            app.focus_tab(&window_id);
                        }
                    });
                    self.sidebar.append(&row);
                    items.push(SidebarItem::Tab {
                        host: host.clone(),
                        session_id: session.id.clone(),
                        window_id: window.window_id.clone(),
                    });
                }
            }
            if host.state() == ConnectionState::Connected {
                let row = sidebar_action_row("list-add-symbolic", "New Session");
                self.on_row_click(&row, {
                    let host = host.clone();
                    move |app| app.new_session(&host, None)
                });
                self.sidebar.append(&row);
                items.push(SidebarItem::Other);
            }
        }
        self.sidebar_items.replace(items);
    }

    /// Drops the sidebar tab at `from` where the pointer let go: among its
    /// session's tabs, or on another session of the same host.
    fn drop_sidebar_tab(self: &Rc<Self>, from: usize, y: f64) {
        let items = self.sidebar_items.borrow().clone();
        let Some(SidebarItem::Tab {
            host,
            session_id,
            window_id,
        }) = items.get(from)
        else {
            return;
        };
        let Some(row) = self.sidebar.row_at_y(y as i32) else {
            return;
        };
        let Some(to) = usize::try_from(row.index()).ok() else {
            return;
        };
        let Some(client) = host.client() else {
            return;
        };
        let upper_half = row
            .compute_bounds(&self.sidebar)
            .is_none_or(|bounds| y < f64::from(bounds.y() + bounds.height() / 2.0));
        let target_session = match items.get(to) {
            Some(SidebarItem::Tab {
                host: other_host,
                session_id: other_session,
                window_id: other_window,
            }) if Rc::ptr_eq(other_host, host) => {
                if other_session != session_id {
                    other_session.clone()
                } else {
                    // Above a tab's middle it goes before that tab, below it
                    // before the session's next tab, or last.
                    let before = if upper_half {
                        Some(other_window.clone())
                    } else {
                        items[to + 1..]
                            .iter()
                            .map_while(|item| match item {
                                SidebarItem::Tab {
                                    session_id: next_session,
                                    window_id: next,
                                    ..
                                } if next_session == session_id => Some(next.clone()),
                                _ => None,
                            })
                            .find(|next| next != window_id)
                    };
                    if before.as_deref() == Some(window_id.as_str()) {
                        return;
                    }
                    let mut payload = json!({"session_id": session_id, "window_id": window_id});
                    if let Some(before) = before {
                        payload["before_window_id"] = Value::String(before);
                    }
                    self.send(&client, "session.move_window", payload);
                    return;
                }
            }
            Some(SidebarItem::Session {
                host: other_host,
                session_id: other_session,
            }) if Rc::ptr_eq(other_host, host) && other_session != session_id => other_session.clone(),
            _ => return,
        };
        self.send(
            &client,
            "session.transfer_window",
            json!({
                "session_id": session_id,
                "window_id": window_id,
                "to_session_id": target_session,
                "focus": false,
            }),
        );
    }

    fn on_row_click(self: &Rc<Self>, row: &gtk::ListBoxRow, action: impl Fn(&Rc<App>) + 'static) {
        let click = gtk::GestureClick::new();
        let weak = Rc::downgrade(self);
        click.connect_released(move |_, _, _, _| {
            if let Some(app) = weak.upgrade() {
                action(&app);
            }
        });
        row.add_controller(click);
    }

    fn refresh_toolbar(self: &Rc<Self>) {
        while let Some(child) = self.tabs.first_child() {
            self.tabs.remove(&child);
        }
        let Some((host, session_id)) = self.selected() else {
            self.session_label.set_text("No Session");
            self.host_label.set_text("");
            self.title.set_text("");
            self.tabs.set_visible(false);
            self.window.set_title(Some("Rex"));
            return;
        };
        let host_text = match host.state() {
            ConnectionState::Connected => host.label.clone(),
            ConnectionState::Connecting => format!("{} · Connecting…", host.label),
            ConnectionState::Disconnected(_) => format!("{} · Offline", host.label),
        };
        self.host_label.set_text(&host_text);
        let Some(session) = host.session(&session_id) else {
            return;
        };
        self.session_label.set_text(&session.label);
        if self.quick_terminal.get() {
            self.window.set_title(Some("Quick Terminal"));
        } else {
            self.window.set_title(Some(&format!("{} — Rex", session.label)));
        }
        self.title.set_text(
            &session
                .active_window()
                .map(|window| session.window_title(window))
                .unwrap_or_default(),
        );

        self.tabs.set_visible(!session.view.windows.is_empty());
        let windows = &session.view.windows;
        self.tab_ids
            .replace(windows.iter().map(|window| window.window_id.clone()).collect());
        for window in windows {
            let is_active = session.view.active_window_id.as_deref() == Some(window.window_id.as_str());
            if is_active {
                // A tab that is shown has been seen.
                self.unread.borrow_mut().remove(&window.window_id);
            }
            let status = tab_status(&session, window)
                .or_else(|| self.unread.borrow().contains(&window.window_id).then_some("unread"));
            let process = window
                .focused_block_id
                .as_ref()
                .and_then(|block_id| session.blocks.get(block_id))
                .map(|meta| meta.process.clone())
                .unwrap_or_default();
            let tab = self.tab_button(&TabInfo {
                title: session.window_title(window),
                active: is_active,
                status,
                muted: self.muted.borrow().contains(&window.window_id),
                icon: program_icon(&process),
                window_id: window.window_id.clone(),
                preview_block: window.focused_block_id.clone(),
            });
            self.tabs.append(&tab);
        }
    }

    fn tab_button(self: &Rc<Self>, info: &TabInfo) -> gtk::Widget {
        let (title, active, status, window_id) =
            (info.title.as_str(), info.active, info.status, info.window_id.as_str());
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let icon = gtk::Image::from_icon_name(info.icon);
        icon.add_css_class("tab-icon");
        content.append(&icon);
        let label = gtk::Label::new(Some(title));
        label.set_ellipsize(pango::EllipsizeMode::End);
        label.set_width_chars(5);
        label.set_max_width_chars(26);
        label.set_xalign(0.0);
        content.append(&label);
        if info.muted {
            let muted = gtk::Image::from_icon_name("notifications-disabled-symbolic");
            muted.add_css_class("tab-muted");
            muted.set_tooltip_text(Some("Muted"));
            content.append(&muted);
        }
        match status {
            // A program at work shows a spinner, as on the Mac.
            Some("working") if !active => {
                let spinner = adw::Spinner::new();
                spinner.add_css_class("tab-spinner");
                spinner.set_valign(gtk::Align::Center);
                content.append(&spinner);
            }
            Some(status) => {
                let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                dot.add_css_class("status-dot");
                dot.add_css_class(status);
                dot.set_valign(gtk::Align::Center);
                content.append(&dot);
            }
            None => {}
        }

        let close = gtk::Button::from_icon_name("window-close-symbolic");
        close.add_css_class("flat");
        close.add_css_class("tab-close");
        close.set_tooltip_text(Some("Close Tab"));
        close.set_focus_on_click(false);
        close.set_can_focus(false);
        close.set_valign(gtk::Align::Center);
        content.append(&close);

        let button = gtk::Button::new();
        button.add_css_class("flat");
        button.add_css_class("tab");
        if active {
            button.add_css_class("active");
        }
        button.set_child(Some(&content));
        button.set_focus_on_click(false);
        button.set_can_focus(false);
        self.add_tab_preview(&button, title, info.preview_block.clone());

        let weak = Rc::downgrade(self);
        button.connect_clicked({
            let weak = weak.clone();
            let window_id = window_id.to_owned();
            move |_| {
                if let Some(app) = weak.upgrade() {
                    app.focus_tab(&window_id);
                    app.focus_terminal();
                }
            }
        });
        close.connect_clicked({
            let weak = weak.clone();
            let window_id = window_id.to_owned();
            move |_| {
                if let Some(app) = weak.upgrade() {
                    app.close_tab(Some(&window_id));
                }
            }
        });
        let middle = gtk::GestureClick::new();
        middle.set_button(gdk::BUTTON_MIDDLE);
        middle.connect_released({
            let window_id = window_id.to_owned();
            move |_, _, _, _| {
                if let Some(app) = weak.upgrade() {
                    app.close_tab(Some(&window_id));
                }
            }
        });
        button.add_controller(middle);
        button.upcast()
    }

    /// Shows the tab's title and the end of its focused pane's text when
    /// the pointer rests on it.
    fn add_tab_preview(self: &Rc<Self>, button: &gtk::Button, title: &str, block_id: Option<String>) {
        button.set_has_tooltip(true);
        let weak = Rc::downgrade(self);
        let title = title.to_owned();
        button.connect_query_tooltip(move |_, _, _, _, tooltip| {
            let Some(app) = weak.upgrade() else {
                return false;
            };
            let preview = block_id
                .as_ref()
                .and_then(|block_id| app.panes.borrow().get(block_id).map(|pane| pane.terminal.text()))
                .map(|text| {
                    let lines: Vec<&str> = text.trim_end().lines().collect();
                    lines[lines.len().saturating_sub(TAB_PREVIEW_LINES)..]
                        .iter()
                        .map(|line| line.chars().take(TAB_PREVIEW_COLUMNS).collect::<String>())
                        .collect::<Vec<_>>()
                        .join("\n")
                })
                .filter(|text| !text.is_empty());
            let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
            let heading = gtk::Label::new(Some(&title));
            heading.add_css_class("heading");
            heading.set_xalign(0.0);
            content.append(&heading);
            if let Some(preview) = preview {
                let text = gtk::Label::new(Some(&preview));
                text.add_css_class("tab-preview");
                text.set_xalign(0.0);
                content.append(&text);
            }
            tooltip.set_custom(Some(&content));
            true
        });
    }

    fn show_status(&self, icon: &str, title: &str, description: &str) {
        self.status.set_icon_name(Some(icon));
        self.status.set_title(title);
        self.status.set_description(Some(description));
        self.stack.set_visible_child_name("status");
    }

    fn refresh_panes(self: &Rc<Self>) {
        let Some((host, session_id)) = self.selected() else {
            let hosts = self.hosts.borrow();
            let new_session = self.keymap().shortcut_for("session.new", &Value::Null);
            match hosts.first().map(|host| host.state()) {
                Some(ConnectionState::Connected) => self.show_status(
                    "utilities-terminal-symbolic",
                    "No Sessions",
                    &format!("Press {new_session} to start a session."),
                ),
                Some(ConnectionState::Connecting) | None => self.show_status(
                    "network-transmit-receive-symbolic",
                    "Connecting…",
                    "Looking for the Rex server.",
                ),
                Some(ConnectionState::Disconnected(reason)) => self.show_status(
                    "network-offline-symbolic",
                    "Can’t Reach the Rex Server",
                    &format!("{reason}\n\nStart it with “rex server start”. Rex will keep trying."),
                ),
            }
            return;
        };
        let Some(session) = host.session(&session_id) else {
            // The host is reconnecting. Leave the panes as they were.
            return;
        };
        let Some(window) = session.active_window() else {
            // The session's last tab just closed, as when its shell exits.
            // Rex for Mac ends such a session, and so does this window when
            // it is the one in use.
            if session.view.windows.is_empty()
                && self.selected_had_tabs.replace(false)
                && self.window.is_active()
                && self.settings.borrow().close_empty_sessions
                && let Some(client) = host.client()
            {
                drop(session);
                self.send(&client, "session.destroy", json!({"session_id": session_id}));
                return;
            }
            let new_tab = self.keymap().shortcut_for("client.tab.new", &Value::Null);
            self.show_status(
                "tab-new-symbolic",
                "No Tabs",
                &format!("Open a new tab to start a terminal. Press {new_tab}."),
            );
            return;
        };

        self.selected_had_tabs.set(true);

        // Where each block of the active tab sits.
        let mut placed: Vec<(String, Rect)> = Vec::new();
        let mut floating: Vec<String> = Vec::new();
        let zoomed = window
            .tiled_zoomed_block_id
            .as_ref()
            .or(window.zoomed_block_id.as_ref());
        if let Some(zoomed) = zoomed {
            placed.push((zoomed.clone(), [0.0, 0.0, 1.0, 1.0]));
        } else {
            for layer in window.layers.iter().filter(|layer| !layer.is_minimized()) {
                if let Some(layout) = &layer.layout {
                    layout.for_each_block(&mut |block_id, rect| {
                        placed.push((block_id.to_owned(), rect));
                        if layer.is_floating() {
                            floating.push(block_id.to_owned());
                        }
                    });
                }
            }
        }
        // The floating layers the pointer can move, and chips for those
        // that are minimized.
        let mut floats = Vec::new();
        let mut chips = Vec::new();
        for layer in window.layers.iter().filter(|layer| layer.is_floating()) {
            if layer.is_minimized() {
                let title = layer
                    .blocks
                    .first()
                    .and_then(|block| session.blocks.get(&block.block_id))
                    .map(|meta| {
                        if meta.process.is_empty() {
                            meta.title.clone()
                        } else {
                            meta.process.clone()
                        }
                    })
                    .filter(|title| !title.is_empty())
                    .unwrap_or_else(|| "shell".to_owned());
                chips.push((layer.layer_id.clone(), title));
            } else if zoomed.is_none() {
                floats.push(FloatFrame {
                    layer_id: layer.layer_id.clone(),
                    rect: layer.bounds,
                });
            }
        }
        self.layout.set_floats(floats);
        self.refresh_chips(&chips);

        // The borders between panes, for dragging. A zoomed pane has none.
        let mut handles = Vec::new();
        if zoomed.is_none()
            && let Some(layout) = window.tiled_layer().and_then(|layer| layer.layout.as_ref())
        {
            layout.for_each_split(&mut |split, rect| {
                if let (Some(before), Some(after)) = (split.before.last_block(), split.after.first_block()) {
                    handles.push(SplitHandle {
                        rect,
                        vertical: split.is_vertical(),
                        ratio: split.ratio,
                        before_block_id: before.to_owned(),
                        after_block_id: after.to_owned(),
                    });
                }
            });
        }
        self.layout.set_handles(handles);

        let terminals: Vec<&str> = window
            .blocks()
            .filter(|block| block.creator_name == TERMINAL_CREATOR)
            .map(|block| block.block_id.as_str())
            .collect();
        placed.retain(|(block_id, _)| terminals.contains(&block_id.as_str()));

        // Drop the panes of blocks that are gone from the session.
        let alive: Vec<&str> = session
            .view
            .windows
            .iter()
            .flat_map(WindowView::blocks)
            .map(|block| block.block_id.as_str())
            .collect();
        self.panes
            .borrow_mut()
            .retain(|block_id, _| alive.contains(&block_id.as_str()));

        let focused = window.focused_block_id.clone();
        let mut widgets = Vec::with_capacity(placed.len());
        for (block_id, rect) in &placed {
            let pane = self.pane(&host, &session_id, block_id);
            let meta = session.blocks.get(block_id);
            let process = meta
                .map(|meta| meta.process.as_str())
                .filter(|process| !process.is_empty());
            let title = meta.map(|meta| meta.title.as_str()).filter(|title| !title.is_empty());
            pane.set_icon(program_icon(process.unwrap_or_default()));
            pane.set_title(
                process.or(title).unwrap_or("shell"),
                &meta.map(|meta| display_path(&meta.pwd)).unwrap_or_default(),
            );
            pane.set_focused(focused.as_deref() == Some(block_id.as_str()));
            pane.set_floating(floating.contains(block_id));
            widgets.push((pane.root.clone().upcast::<gtk::Widget>(), *rect));
        }
        self.layout.set_panes(widgets);
        self.stack.set_visible_child_name("panes");
        drop(session);

        // Follow the server's focus with the keyboard focus, but only when
        // it moves, so that a refresh doesn't take the focus from a dialog.
        if *self.focused_block.borrow() != focused {
            self.focused_block.replace(focused);
            if !self.palette.is_open() {
                self.focus_terminal();
            }
        }
    }

    /// The pane for a block, made and connected on first use.
    fn pane(self: &Rc<Self>, host: &Rc<Host>, session_id: &str, block_id: &str) -> Rc<Pane> {
        if let Some(pane) = self.panes.borrow().get(block_id) {
            return pane.clone();
        }
        let weak = Rc::downgrade(self);
        let pane = Pane::new(session_id, block_id, {
            let weak = weak.clone();
            let block_id = block_id.to_owned();
            move |action| {
                if let Some(app) = weak.upgrade() {
                    app.pane_action(&block_id, action);
                }
            }
        });
        self.style_pane(&pane);

        let input = {
            let host = host.clone();
            let session_id = session_id.to_owned();
            let block_id = block_id.to_owned();
            let weak = Rc::downgrade(self);
            move |input: Input| match input {
                // A paste can fail on its own, such as for being too large,
                // and the person should hear of it.
                Input::Paste(text) => {
                    if let (Some(app), Some(client)) = (weak.upgrade(), host.client()) {
                        app.send_paste(&client, &session_id, &block_id, &text);
                    }
                }
                input => send_input(&host, &session_id, &block_id, input),
            }
        };
        let resize = {
            let host = host.clone();
            let session_id = session_id.to_owned();
            let block_id = block_id.to_owned();
            move |columns: u16, rows: u16, cell_width_px: u32, cell_height_px: u32| {
                if let Some(client) = host.client() {
                    drop(client.call_block::<Value>(
                        "com.superlogical.terminal.resize",
                        &session_id,
                        &block_id,
                        json!({
                            "columns": columns,
                            "rows": rows,
                            "cell_width_px": cell_width_px,
                            "cell_height_px": cell_height_px,
                        }),
                    ));
                }
            }
        };
        let weak = Rc::downgrade(self);
        pane.terminal.set_handlers(Handlers {
            input: Box::new(input),
            resize: Box::new(resize),
            open_link: Box::new(move |link| {
                if let Some(app) = weak.upgrade() {
                    app.open_url(&link);
                }
            }),
        });
        pane.start_stream(host);
        self.panes.borrow_mut().insert(block_id.to_owned(), pane.clone());

        // A terminal follows its owner's size and colors, so take the block
        // when this window is the one in use.
        if self.window.is_active() {
            self.claim_blocks(host, session_id, vec![block_id.to_owned()]);
        }
        pane
    }

    /// Makes this client the owner of the panes on screen, so that their
    /// terminals take this window's size and colors. Blocks it already owns
    /// are left alone unless `all` is set, as after the theme changed.
    pub(crate) fn claim_visible_blocks(self: &Rc<Self>, all: bool) {
        let Some((host, session_id)) = self.selected() else {
            return;
        };
        let client_id = host.client_id();
        let visible: Vec<String> = host
            .session(&session_id)
            .and_then(|session| {
                session.active_window().map(|window| {
                    window
                        .blocks()
                        .filter(|block| block.creator_name == TERMINAL_CREATOR)
                        .filter(|block| all || block.owner.is_none() || block.owner != client_id)
                        .map(|block| block.block_id.clone())
                        .collect()
                })
            })
            .unwrap_or_default();
        if !visible.is_empty() {
            self.claim_blocks(&host, &session_id, visible);
        }
    }

    fn claim_blocks(self: &Rc<Self>, host: &Rc<Host>, session_id: &str, block_ids: Vec<String>) {
        let Some(client) = host.client() else {
            return;
        };
        let claim = client.call::<Value>(
            "session.own_block",
            json!({"session_id": session_id, "block_ids": block_ids, "mode": "take"}),
        );
        let theme = self.theme().set_theme_args();
        for block_id in &block_ids {
            drop(client.call_block::<Value>("com.superlogical.terminal.set_theme", session_id, block_id, &theme));
        }
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            if let Err(error) = claim.await {
                tracing::debug!(%error, "could not claim blocks");
                return;
            }
            // The size asked for before the claim only applies to an owner,
            // so ask again.
            if let Some(app) = weak.upgrade() {
                for block_id in &block_ids {
                    if let Some(pane) = app.panes.borrow().get(block_id) {
                        pane.terminal.request_size();
                    }
                }
            }
        });
    }

    /// The pane that has the session's focus.
    pub(crate) fn focused_pane(&self) -> Option<Rc<Pane>> {
        let panes = self.panes.borrow();
        let focused = self.focused_block.borrow();
        focused
            .as_ref()
            .and_then(|block_id| panes.get(block_id))
            // Panes of other tabs are kept, so look only at those on screen.
            .or_else(|| {
                panes
                    .values()
                    .find(|pane| pane.is_focused() && pane.root.parent().is_some())
            })
            .cloned()
    }

    /// The pane on screen whose terminal has the keyboard focus, or else the
    /// pane that has the session's focus.
    pub(crate) fn keyboard_pane(&self) -> Option<Rc<Pane>> {
        let typing = self
            .panes
            .borrow()
            .values()
            .find(|pane| pane.terminal.has_focus() && pane.root.parent().is_some())
            .cloned();
        typing.or_else(|| self.focused_pane())
    }

    /// Puts the keyboard focus on the pane that has the session's focus, or
    /// in its find bar while that is open.
    pub(crate) fn focus_terminal(&self) {
        if let Some(pane) = self.focused_pane() {
            if pane.is_finding() {
                pane.focus_find();
            } else {
                pane.terminal.grab_focus();
            }
        }
    }

    /// The active key mode, if one was entered.
    fn active_mode(&self) -> Option<String> {
        self.modes.borrow().last().map(|(name, _)| name.clone())
    }

    fn key_pressed(self: &Rc<Self>, controller: &gtk::EventControllerKey) -> glib::Propagation {
        // A dialog has the keyboard to itself.
        if self.window.visible_dialog().is_some() {
            return glib::Propagation::Proceed;
        }
        let Some(event) = controller
            .current_event()
            .and_then(|event| event.downcast::<gdk::KeyEvent>().ok())
        else {
            return glib::Propagation::Proceed;
        };
        let Some(spelling) = keys::spelling(&event) else {
            return glib::Propagation::Proceed;
        };
        // A character search in copy mode takes the next key's character.
        if let Some(pane) = self.focused_pane()
            && pane.terminal.copy_mode_wants_char()
        {
            if !event.is_modifier() {
                let character = event.keyval().to_unicode().filter(|c| !c.is_control());
                pane.terminal.copy_mode_find(character);
            }
            return glib::Propagation::Stop;
        }
        // So does the palette, except for the key that toggles it.
        if self.palette.is_open() {
            return match self.keymap().lookup(None, std::slice::from_ref(&spelling)) {
                Lookup::Run(binding) if binding.action == "client.palette.toggle" => {
                    self.run(&binding.action, &binding.args);
                    glib::Propagation::Stop
                }
                _ => glib::Propagation::Proceed,
            };
        }

        let mut pressed = self.pending_keys.borrow().clone();
        pressed.push(spelling);
        let keymap = self.keymap();
        // Keys typed into a text field, such as the find bar that copy
        // mode's search opens, aren't for a key mode.
        let typing = gtk::prelude::GtkWindowExt::focus(&self.window)
            .is_some_and(|widget| widget.is::<gtk::Text>() || widget.is::<gtk::Entry>());
        let mode = if typing { None } else { self.active_mode() };
        match keymap.lookup(mode.as_deref(), &pressed) {
            Lookup::Unbound if pressed.len() > 1 => {
                // The sequence came to nothing. Its keys are dropped.
                self.pending_keys.borrow_mut().clear();
                glib::Propagation::Stop
            }
            Lookup::Unbound => glib::Propagation::Proceed,
            Lookup::Ignored => glib::Propagation::Stop,
            Lookup::Pending => {
                self.pending_keys.replace(pressed);
                glib::Propagation::Stop
            }
            Lookup::Run(binding) => {
                self.pending_keys.borrow_mut().clear();
                if binding.action == "client.key.forward" {
                    // A key bound to a Lua function goes to the server,
                    // which runs the function.
                    if pressed.len() == 1 {
                        return glib::Propagation::Proceed;
                    }
                    self.forward_sequence(&event, &pressed);
                    return glib::Propagation::Stop;
                }
                // A mode entered for one action ends with it.
                let once = self.modes.borrow().last().is_some_and(|(_, once)| *once);
                if keymap.is_server_action(&binding.action) {
                    self.run_server_action(&binding.action, &binding.args, "key");
                } else {
                    self.run(&binding.action, &binding.args);
                }
                if once && !binding.action.starts_with("client.mode.") {
                    self.modes.borrow_mut().pop();
                }
                glib::Propagation::Stop
            }
        }
    }

    /// Sends the last key of a sequence bound to a Lua function, with the
    /// keys before it.
    fn forward_sequence(&self, event: &gdk::KeyEvent, pressed: &[Spelling]) {
        let Some((client, session_id)) = self.target() else {
            return;
        };
        let prefix: Vec<&str> = pressed[..pressed.len() - 1]
            .iter()
            .filter_map(Spelling::preferred)
            .collect();
        drop(client.request(
            "client.key",
            json!({
                "session_id": session_id,
                "key": keys::key_event(event, keys::Action::Press, None),
                "prefix": prefix,
            }),
        ));
    }

    /// Sends a request whose only result of interest is an error.
    pub(crate) fn send(self: &Rc<Self>, client: &ControlClient, method: &'static str, payload: Value) {
        let call = client.request(method, payload);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            if let Err(error) = call.await
                && let Some(app) = weak.upgrade()
            {
                tracing::warn!(%error, method, "request failed");
                app.toast(&format!("{method}: {error}"));
            }
        });
    }

    /// Puts text a program copied with OSC 52 on the clipboard, reading a
    /// large copy from the server in parts.
    fn program_copied(
        self: &Rc<Self>,
        host: &Rc<Host>,
        session_id: String,
        block_id: String,
        id: u64,
        text: Option<String>,
    ) {
        if !self.settings.borrow().clipboard_write {
            tracing::info!(block = %block_id, "a program's copy was refused by the settings");
            return;
        }
        if let Some(text) = text {
            self.window.clipboard().set_text(&text);
            return;
        }
        let Some(client) = host.client() else {
            return;
        };
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let mut text = String::new();
            loop {
                let part = client
                    .call_block::<Value>(
                        "com.superlogical.terminal.clipboard_read",
                        &session_id,
                        &block_id,
                        json!({"id": id, "offset": text.len(), "max_bytes": 983_040}),
                    )
                    .await;
                let part = match part {
                    Ok(part) => part,
                    Err(error) => {
                        tracing::warn!(%error, "can't read a program's copy");
                        return;
                    }
                };
                let data = part.get("data").and_then(Value::as_str).unwrap_or_default();
                text.push_str(data);
                if part.get("eof").and_then(Value::as_bool).unwrap_or(true) || data.is_empty() {
                    break;
                }
            }
            if let Some(app) = weak.upgrade() {
                app.window.clipboard().set_text(&text);
            }
        });
    }

    pub(crate) fn toast(&self, text: &str) {
        self.last_toast.replace(text.to_owned());
        let toast = adw::Toast::new(text);
        self.current_toast.replace(Some(toast.clone()));
        self.toasts.add_toast(toast);
    }

    fn pane_action(self: &Rc<Self>, block_id: &str, action: PaneAction) {
        match action {
            PaneAction::SplitRight => self.split_pane(Some(block_id), "right"),
            PaneAction::SplitDown => self.split_pane(Some(block_id), "down"),
            PaneAction::Zoom => {
                if let Some((client, session_id)) = self.target() {
                    self.send(
                        &client,
                        "session.zoom_block",
                        json!({"session_id": session_id, "block_id": block_id}),
                    );
                }
            }
            PaneAction::Close => self.close_pane(Some(block_id)),
            PaneAction::Float => {
                if let Err(error) = self.toggle_float(Some(block_id)) {
                    self.toast(&error.message);
                }
            }
            PaneAction::Minimize => {
                if let Err(error) = self.minimize_floating(Some(block_id)) {
                    self.toast(&error.message);
                }
            }
        }
    }

    fn tab_widget(&self, index: usize) -> Option<gtk::Widget> {
        let mut child = self.tabs.first_child();
        for _ in 0..index {
            child = child?.next_sibling();
        }
        child
    }

    /// The middle of a tab, across the tray.
    fn tab_middle(&self, index: usize) -> Option<f64> {
        let bounds = self.tab_widget(index)?.compute_bounds(&self.tabs)?;
        Some(f64::from(bounds.x() + bounds.width() / 2.0))
    }

    /// The tab under a point across the tray.
    fn tab_index_at(&self, x: f64) -> Option<usize> {
        let mut index = 0;
        let mut child = self.tabs.first_child();
        while let Some(tab) = child {
            if let Some(bounds) = tab.compute_bounds(&self.tabs)
                && x >= f64::from(bounds.x())
                && x <= f64::from(bounds.x() + bounds.width())
            {
                return Some(index);
            }
            index += 1;
            child = tab.next_sibling();
        }
        None
    }

    /// Where each tab of the toolbar is, in the window, for tests.
    fn tab_bounds(&self) -> Vec<[f64; 4]> {
        let (offset_x, offset_y) = self.window.surface_transform();
        let mut bounds = Vec::new();
        let mut child = self.tabs.first_child();
        while let Some(tab) = child {
            if let Some(rect) = tab.compute_bounds(&self.window) {
                bounds.push([
                    f64::from(rect.x()) + offset_x,
                    f64::from(rect.y()) + offset_y,
                    f64::from(rect.width()),
                    f64::from(rect.height()),
                ]);
            }
            child = tab.next_sibling();
        }
        bounds
    }

    /// Where each tab row of the sidebar is, in the window, for tests.
    fn sidebar_tab_bounds(&self) -> Vec<Value> {
        if !self.split.shows_sidebar() {
            return Vec::new();
        }
        let (offset_x, offset_y) = self.window.surface_transform();
        let items = self.sidebar_items.borrow();
        let mut bounds = Vec::new();
        for (index, item) in items.iter().enumerate() {
            let SidebarItem::Tab { window_id, .. } = item else {
                continue;
            };
            let Some(row) = self.sidebar.row_at_index(index as i32) else {
                continue;
            };
            if let Some(rect) = row.compute_bounds(&self.window) {
                bounds.push(json!({
                    "window_id": window_id,
                    "bounds": [
                        f64::from(rect.x()) + offset_x,
                        f64::from(rect.y()) + offset_y,
                        f64::from(rect.width()),
                        f64::from(rect.height()),
                    ],
                }));
            }
        }
        bounds
    }

    fn chip_titles(&self) -> Vec<String> {
        let mut titles = Vec::new();
        let mut child = self.chips.first_child();
        while let Some(chip) = child {
            titles.push(chip.tooltip_text().map(|text| text.to_string()).unwrap_or_default());
            child = chip.next_sibling();
        }
        titles
    }

    /// What the window shows, for tests and for looking into problems.
    pub(crate) fn state(&self) -> Value {
        let selection = self.selection.borrow();
        let hosts: Vec<Value> = self
            .hosts
            .borrow()
            .iter()
            .map(|host| {
                let sessions: Vec<Value> = host
                    .sessions()
                    .iter()
                    .map(|session| {
                        let tabs: Vec<Value> = session
                            .view
                            .windows
                            .iter()
                            .map(|window| {
                                json!({
                                    "window_id": window.window_id,
                                    "title": session.window_title(window),
                                    "active": session.view.active_window_id.as_deref() == Some(window.window_id.as_str()),
                                    "status": tab_status(session, window),
                                })
                            })
                            .collect();
                        json!({"session_id": session.id, "label": session.label, "tabs": tabs})
                    })
                    .collect();
                json!({
                    "label": host.label,
                    "local": host.is_local(),
                    "state": match host.state() {
                        ConnectionState::Connected => "connected",
                        ConnectionState::Connecting => "connecting",
                        ConnectionState::Disconnected(_) => "disconnected",
                    },
                    "sessions": sessions,
                })
            })
            .collect();
        let panes: Vec<Value> = self
            .panes
            .borrow()
            .values()
            .map(|pane| {
                let grid = pane.terminal.grid();
                // Where the terminal is on the window's surface, which is
                // where pointer events land. The surface is larger than the
                // window by the shadow around it.
                let (offset_x, offset_y) = self.window.surface_transform();
                let bounds = pane.terminal.compute_bounds(&self.window).map(|bounds| {
                    [
                        f64::from(bounds.x()) + offset_x,
                        f64::from(bounds.y()) + offset_y,
                        f64::from(bounds.width()),
                        f64::from(bounds.height()),
                    ]
                });
                let (cell_width, cell_height) = pane.terminal.cell_size();
                json!({
                    "bounds": bounds,
                    "cell_width": cell_width,
                    "cell_height": cell_height,
                    "at_bottom": pane.terminal.at_bottom(),
                    "find_status": pane.find_status(),
                    "block_id": pane.block_id,
                    "focused": pane.is_focused(),
                    "has_keyboard_focus": pane.terminal.has_focus(),
                    "on_screen": pane.root.parent().is_some(),
                    "columns": grid.map(|(columns, _)| columns),
                    "rows": grid.map(|(_, rows)| rows),
                    "finding": pane.is_finding(),
                    "floating": pane.is_floating(),
                    "copy_mode": pane.terminal.copy_mode_state(),
                    "preedit": pane.terminal.preedit(),
                    "im_cursor": pane.terminal.im_cursor(),
                    "header_icon": pane.icon_name(),
                    "selection": pane.terminal.selection_text(),
                    "text": pane.terminal.text(),
                })
            })
            .collect();
        let settings = self.settings.borrow();
        json!({
            "hosts": hosts,
            "selection": selection.as_ref().map(|selection| json!({
                "host": selection.host.label,
                "session_id": selection.session_id,
            })),
            "panes": panes,
            "palette_open": self.palette.is_open(),
            "dialog_open": self.window.visible_dialog().is_some(),
            "sidebar": self.split.shows_sidebar(),
            "theme": self.theme().name,
            "dark": self.is_dark(),
            "font": self.font.borrow().to_string(),
            "modes": self.modes.borrow().iter().map(|(name, _)| name.clone()).collect::<Vec<_>>(),
            "pending_keys": self.pending_keys.borrow().len(),
            "attention": self.attention_dot.is_visible(),
            "chips": self.chip_titles(),
            "active": self.window.is_active(),
            "sidebar_filter": self.sidebar_filter.text().to_string(),
            "collapsed": self.collapsed.borrow().iter().cloned().collect::<Vec<_>>(),
            "tab_bounds": self.tab_bounds(),
            "sidebar_tab_bounds": self.sidebar_tab_bounds(),
            "windows": all().len(),
            "visible_windows": all().iter().filter(|app| app.window.is_visible()).count(),
            "quick_terminal": self.quick_terminal.get(),
            "palette_rows": self.palette.row_titles(),
            "muted": self.muted.borrow().iter().cloned().collect::<Vec<_>>(),
            "unread": self.unread.borrow().iter().cloned().collect::<Vec<_>>(),
            "last_toast": *self.last_toast.borrow(),
            "remote_control": settings.remote_control,
            "scale": self.window.scale_factor(),
        })
    }
}

/// Sends a terminal's input to the server.
fn send_input(host: &Rc<Host>, session_id: &str, block_id: &str, input: Input) {
    let Some(client) = host.client() else {
        return;
    };
    // The server orders input by arrival, so nothing waits for a response.
    let event = |kind: &str, payload: Value| {
        drop(client.request(
            "block.event",
            json!({
                "session_id": session_id,
                "block_id": block_id,
                "event": {"type": kind, "payload": payload},
            }),
        ));
    };
    match input {
        Input::Key(key) => drop(client.request(
            "client.key",
            json!({"session_id": session_id, "block_id": block_id, "key": key}),
        )),
        Input::Mouse {
            action,
            button,
            column,
            row,
            mods,
        } => {
            let mut payload = json!({"action": action, "x": column, "y": row, "mods": mods});
            if let Some(button) = button {
                payload["button"] = Value::String(button.to_owned());
            }
            event("mouse", payload);
        }
        Input::Wheel {
            delta_x,
            delta_y,
            pixels,
            column,
            row,
            mods,
        } => event(
            "wheel",
            json!({
                "delta_x": delta_x,
                "delta_y": delta_y,
                "delta_mode": if pixels { 0 } else { 1 },
                "x": column,
                "y": row,
                "mods": mods,
            }),
        ),
        Input::Paste(text) => event("paste", json!({"text": text})),
        Input::Focus(focused) => {
            // Tell the program, for those that ask to hear about focus.
            event("focus", json!({"action": if focused { "in" } else { "out" }}));
            if !focused {
                return;
            }
            // A click on a pane moves the session's focus to it.
            let is_focused = host
                .session(session_id)
                .and_then(|session| {
                    session
                        .active_window()
                        .and_then(|window| window.focused_block_id.clone())
                })
                .as_deref()
                == Some(block_id);
            if !is_focused {
                drop(client.request(
                    "session.focus_block",
                    json!({"session_id": session_id, "block_id": block_id}),
                ));
            }
        }
    }
}

/// How far a tab must be dragged before it moves, in pixels.
const TAB_DRAG_THRESHOLD: f64 = 8.0;

/// What a row of the sidebar stands for.
#[derive(Clone)]
enum SidebarItem {
    Other,
    Session {
        host: Rc<Host>,
        session_id: String,
    },
    Tab {
        host: Rc<Host>,
        session_id: String,
        window_id: String,
    },
}

/// What a tab in the toolbar shows.
struct TabInfo {
    title: String,
    active: bool,
    status: Option<&'static str>,
    muted: bool,
    icon: &'static str,
    window_id: String,
    /// The block whose text the tab's preview shows.
    preview_block: Option<String>,
}

/// How much of a pane a tab's preview shows.
const TAB_PREVIEW_LINES: usize = 12;
const TAB_PREVIEW_COLUMNS: usize = 80;

/// The icon for a tab or pane, from the program in front.
pub(crate) fn program_icon(process: &str) -> &'static str {
    let name = process.rsplit('/').next().unwrap_or(process).trim_start_matches('-');
    match name {
        "vim" | "nvim" | "vi" | "nano" | "emacs" | "hx" | "helix" | "micro" | "kak" => "document-edit-symbolic",
        "ssh" | "mosh" | "mosh-client" | "et" => "network-server-symbolic",
        "top" | "htop" | "btop" | "atop" | "glances" => "utilities-system-monitor-symbolic",
        "less" | "more" | "man" | "bat" | "most" => "x-office-document-symbolic",
        "git" | "lazygit" | "tig" | "gitui" => "rex-git-symbolic",
        "claude" | "codex" | "aider" | "opencode" | "gemini" | "copilot" | "cursor-agent" | "goose" => {
            "rex-agent-symbolic"
        }
        "docker" | "podman" | "kubectl" | "k9s" => "package-x-generic-symbolic",
        "python" | "python3" | "node" | "ruby" | "irb" | "ghci" | "lua" | "deno" | "bun" | "psql" | "sqlite3"
        | "mysql" | "redis-cli" => "rex-repl-symbolic",
        "make" | "cargo" | "npm" | "pnpm" | "yarn" | "go" | "gradle" | "mvn" | "ninja" | "cmake" => {
            "rex-build-symbolic"
        }
        _ => "utilities-terminal-symbolic",
    }
}

/// The class of the status dot for a tab, from what its terminals report.
pub(crate) fn tab_status(session: &Session, window: &WindowView) -> Option<&'static str> {
    let status = window
        .blocks()
        .filter_map(|block| session.blocks.get(&block.block_id))
        .filter_map(|meta| meta.status())
        .max_by_key(|status| status.urgency())?;
    match status.state.as_str() {
        "blocked" => Some("blocked"),
        "error" => Some("error"),
        "working" => Some("working"),
        "done" => Some("done"),
        _ => None,
    }
}

fn sidebar_host_row(label: &str, state: &str) -> gtk::ListBoxRow {
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    content.add_css_class("sidebar-host");
    content.append(&gtk::Image::from_icon_name("computer-symbolic"));
    let name = gtk::Label::new(Some(label));
    name.set_xalign(0.0);
    name.set_hexpand(true);
    name.set_ellipsize(pango::EllipsizeMode::End);
    content.append(&name);
    if !state.is_empty() {
        let state = gtk::Label::new(Some(state));
        state.add_css_class("dim-label");
        content.append(&state);
    }
    let row = gtk::ListBoxRow::new();
    row.set_activatable(false);
    row.set_child(Some(&content));
    row
}

fn sidebar_session_row(label: &str, collapsed: bool) -> gtk::ListBoxRow {
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    content.add_css_class("sidebar-session");
    let name = gtk::Label::new(Some(label));
    name.set_xalign(0.0);
    name.set_hexpand(true);
    name.set_ellipsize(pango::EllipsizeMode::End);
    content.append(&name);
    if collapsed {
        let more = gtk::Image::from_icon_name("view-more-horizontal-symbolic");
        more.set_tooltip_text(Some("Collapsed"));
        content.append(&more);
    }
    let row = gtk::ListBoxRow::new();
    row.set_child(Some(&content));
    row
}

fn sidebar_tab_row(title: &str, active: bool, status: Option<&'static str>) -> gtk::ListBoxRow {
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    content.add_css_class("sidebar-tab");
    if active {
        content.add_css_class("active");
    }
    let icon = gtk::Image::from_icon_name("utilities-terminal-symbolic");
    icon.add_css_class("tab-icon");
    content.append(&icon);
    let name = gtk::Label::new(Some(title));
    name.set_xalign(0.0);
    name.set_hexpand(true);
    name.set_ellipsize(pango::EllipsizeMode::End);
    content.append(&name);
    if let Some(status) = status {
        let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        dot.add_css_class("status-dot");
        dot.add_css_class(status);
        dot.set_valign(gtk::Align::Center);
        content.append(&dot);
    }
    let row = gtk::ListBoxRow::new();
    row.set_child(Some(&content));
    row
}

fn sidebar_action_row(icon: &str, label: &str) -> gtk::ListBoxRow {
    let content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    content.add_css_class("sidebar-tab");
    content.add_css_class("sidebar-action");
    content.append(&gtk::Image::from_icon_name(icon));
    let name = gtk::Label::new(Some(label));
    name.set_xalign(0.0);
    content.append(&name);
    let row = gtk::ListBoxRow::new();
    row.set_child(Some(&content));
    row
}

/// The desktop's monospace font, from GNOME's interface settings.
fn system_monospace_font() -> pango::FontDescription {
    let name = gio::SettingsSchemaSource::default()
        .and_then(|source| source.lookup("org.gnome.desktop.interface", true))
        .map(|_| gio::Settings::new("org.gnome.desktop.interface").string("monospace-font-name"))
        .filter(|name| !name.is_empty())
        .map_or_else(|| DEFAULT_FONT.to_owned(), |name| name.to_string());
    pango::FontDescription::from_string(&name)
}

/// The local server's address: `$REX_SERVER` if set, else the default socket.
pub fn local_address() -> Option<Address> {
    Endpoint::local().map(Address::Direct)
}
