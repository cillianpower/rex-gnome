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
use gtk::{gdk, glib, pango};
use rex_protocol::types::{Rect, WindowView};
use rex_protocol::{ClientInfo, ControlClient, Endpoint, TERMINAL_CREATOR};
use serde_json::{Value, json};

use crate::host::{Address, Change, ConnectionState, Host, Session, display_path};
use crate::keymap::{Keymap, Lookup};
use crate::keys::{self, Spelling};
use crate::layout::{FloatFrame, PaneLayout, Place, SplitHandle, Tile};
use crate::motion;
use crate::palette::Palette;
use crate::pane::{Pane, PaneAction};
use crate::rows::{self, SidebarItem, SidebarLook, SidebarRow, TabButton, TabInfo, TabKey};
use crate::settings::{ColorScheme, SIDEBAR_WIDTHS, Settings};
use crate::style;
use crate::terminal::cursor::Trail;
use crate::terminal::{Handlers, Input, Options, PaddingColor, SelectionColor, Spacing};
use crate::theme::{self, TerminalTheme};

/// Space between panes and around them, in pixels.
const PANE_GAP: f64 = 8.0;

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
        Some(address) => {
            app.add_host("This Computer", address, None);
        }
        None => tracing::error!("no local server: set REX_SERVER or XDG_RUNTIME_DIR"),
    }
    // The hosts the app keeps itself, for a machine with no Rex server.
    for host in crate::own_hosts::load() {
        match Address::parse(&host.address) {
            Some(address) => {
                app.add_host(&host.label, address, Some(host.list_id()))
                    .set_look(&host.label, &host.icon);
            }
            None => tracing::warn!(address = %host.address, "skipping a host with an address this app can't use"),
        }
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
    pub(crate) sidebar: gtk::ListBox,
    /// Narrows the sidebar to the sessions and tabs whose names match.
    pub(crate) sidebar_filter: gtk::SearchEntry,
    /// A hidden widget whose text color is the background of a pane.
    pane_color: gtk::Box,
    session_label: gtk::Label,
    host_label: gtk::Label,
    host_state_label: gtk::Label,
    pub(crate) session_button: gtk::MenuButton,
    pub(crate) activity_button: gtk::MenuButton,
    /// The toolbar, and the view that holds it above or below the panes.
    header: adw::HeaderBar,
    content_view: adw::ToolbarView,
    /// The toolbar layout that is in effect, to act only when the setting
    /// changes.
    applied_layout: RefCell<String>,
    /// Whether the layout was put into effect at least once.
    layout_applied: Cell<bool>,
    /// Whether the pointer or Reveal Toolbar is showing a toolbar that the
    /// settings hide.
    toolbar_revealed: Cell<bool>,
    tabs: gtk::Box,
    pub(crate) tab_scroller: gtk::ScrolledWindow,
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
    /// Where a dragged pane is on the tabs, and the timer that shows the tab
    /// it stays over.
    pub(crate) pane_over: RefCell<Option<crate::pane_drop::TabTarget>>,
    pub(crate) pane_hold: RefCell<Option<glib::SourceId>>,
    /// The point where a dragged pane scrolls the tabs, while it does.
    pub(crate) pane_outside_at: Cell<Option<(f64, f64)>>,
    /// The tabs of the toolbar, in order.
    pub(crate) tab_buttons: RefCell<Vec<TabButton>>,
    /// The active tab and the number of tabs that the tray last scrolled to.
    revealed_tab: RefCell<Option<(String, usize)>>,
    /// Whether the tray keeps the active tab in view. A person who scrolls
    /// the tab away stops it.
    pub(crate) tray_follows: Cell<bool>,
    /// The drag of the sidebar's edge that is under way.
    sidebar_resize: RefCell<Option<EdgeDrag>>,
    /// The rows of the sidebar, in order.
    sidebar_kept: RefCell<Vec<SidebarRow>>,
    /// The sidebar tab row being dragged, by its index.
    sidebar_drag: Cell<Option<usize>>,
    /// The sidebar tab row a press began on, until it becomes a drag.
    sidebar_drag_start: Cell<Option<usize>>,
    /// Chips for the tab's minimized floating panes.
    pub(crate) chips: gtk::Box,
    attention_dot: gtk::Box,
    /// A card that lists the keys that can come next in a key sequence.
    key_hints: gtk::Box,
    /// What the card lists, for the state dump.
    shown_hints: RefCell<Vec<String>>,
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
    /// The labels of the hosts whose sessions the sidebar hides.
    collapsed_hosts: RefCell<std::collections::HashSet<String>>,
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
    /// The rows of the menu that is open, for the state dump.
    pub(crate) open_menu: RefCell<Option<crate::menus::OpenMenu>>,
    /// Whether the sidebar lists Activity in place of the sessions.
    pub(crate) sidebar_activity: Cell<bool>,
    /// Which hosts the sidebar leaves out.
    host_filter: RefCell<HostFilter>,
    /// The links opened, for the state dump.
    pub(crate) opened_links: RefCell<Vec<String>>,
    /// A link to a session that no host has yet, and when the link came.
    pub(crate) session_link: RefCell<Option<(crate::links::RexLink, std::time::Instant)>>,
    /// How many panes each tab had when it was last shown, by window ID.
    pane_counts: RefCell<HashMap<String, usize>>,
    /// The client label that the hosts were last told.
    applied_label: RefCell<String>,
    /// Whether the hosts were last told the shortcuts on Super.
    applied_super: Cell<bool>,
    /// The toasts that are not gone yet, oldest first. The overlay shows
    /// one at a time, so the first is the one on screen.
    pub(crate) live_toasts: Rc<RefCell<Vec<adw::Toast>>>,
    /// The window ID of the tab whose panes show, and whether one of them is
    /// zoomed.
    shown_tab: RefCell<Option<(String, bool)>>,
    /// The rows of the Shortcuts section, while Settings shows it.
    pub(crate) shortcut_rows: RefCell<Vec<crate::preferences::ShortcutRow>>,
    /// The rows of settings, while Settings shows them.
    pub(crate) setting_rows: RefCell<Vec<crate::preferences::SettingRow>>,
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
        let sidebar_filter = gtk::SearchEntry::new();
        sidebar_filter.set_placeholder_text(Some("Filter"));
        sidebar_filter.set_hexpand(true);
        // At its own height, as the buttons of a header bar are. A theme's
        // bar can be higher than its fields.
        sidebar_filter.set_valign(gtk::Align::Center);
        // It shares the row with the window's buttons, which many desktops
        // don't have on this side, or not at all.
        sidebar_header.set_title_widget(Some(&sidebar_filter));
        let sidebar_view = adw::ToolbarView::new();
        sidebar_view.add_css_class("sidebar-pane");
        sidebar_view.add_top_bar(&sidebar_header);
        sidebar_view.set_content(Some(&sidebar_scroller));
        // Under the list: which hosts it shows, and buttons that add to it.
        let host_filter_button = gtk::MenuButton::new();
        host_filter_button.set_icon_name("view-list-symbolic");
        host_filter_button.set_tooltip_text(Some("Filter Hosts"));
        host_filter_button.add_css_class("flat");
        let new_session_button = gtk::Button::from_icon_name("tab-new-symbolic");
        new_session_button.set_tooltip_text(Some("New Session"));
        new_session_button.add_css_class("flat");
        let add_host_button = gtk::Button::from_icon_name("list-add-symbolic");
        add_host_button.set_tooltip_text(Some("Add Remote Host…"));
        add_host_button.add_css_class("flat");
        let sidebar_bar = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        sidebar_bar.add_css_class("sidebar-bar");
        let sidebar_bar_space = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        sidebar_bar_space.set_hexpand(true);
        sidebar_bar.append(&host_filter_button);
        sidebar_bar.append(&sidebar_bar_space);
        sidebar_bar.append(&new_session_button);
        sidebar_bar.append(&add_host_button);
        sidebar_view.add_bottom_bar(&sidebar_bar);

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
        // Its own label, so that a long name never hides it.
        let host_state_label = gtk::Label::new(None);
        host_state_label.add_css_class("session-host");
        let host_text = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        host_text.append(&host_label);
        host_text.append(&host_state_label);
        // One line, so that the toolbar can be as short as other header bars.
        let session_text = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        session_text.set_valign(gtk::Align::Center);
        session_label.set_valign(gtk::Align::Baseline);
        host_text.set_valign(gtk::Align::Baseline);
        host_label.set_valign(gtk::Align::Baseline);
        host_state_label.set_valign(gtk::Align::Baseline);
        // Long names leave room for the tabs.
        session_label.set_ellipsize(pango::EllipsizeMode::End);
        session_label.set_max_width_chars(26);
        host_label.set_ellipsize(pango::EllipsizeMode::End);
        host_label.set_max_width_chars(26);
        session_text.append(&session_label);
        session_text.append(&host_text);
        let session_content = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        session_content.append(&gtk::Image::from_icon_name("rex-session-symbolic"));
        session_content.append(&session_text);
        let session_button = gtk::MenuButton::new();
        session_button.add_css_class("flat");
        session_button.add_css_class("session-button");
        session_button.set_child(Some(&session_content));
        header.pack_start(&session_button);

        let tabs = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        tabs.add_css_class("tab-tray");
        tabs.set_valign(gtk::Align::Center);
        // The tray is as wide as its tabs, not the whole toolbar.
        tabs.set_halign(gtk::Align::Start);
        let tab_scroller = gtk::ScrolledWindow::new();
        tab_scroller.set_policy(gtk::PolicyType::External, gtk::PolicyType::Never);
        tab_scroller.set_hexpand(true);
        // Else the header bar keeps the tray in its middle, with no use for
        // the room beside it.
        tab_scroller.set_propagate_natural_width(true);
        // In a narrow window, the names on the session button give way first.
        tab_scroller.set_min_content_width(160);
        tab_scroller.set_child(Some(&tabs));
        let title = gtk::Label::new(None);
        title.add_css_class("heading");
        title.set_ellipsize(pango::EllipsizeMode::End);
        // As with the tabs, the names on the session button give way first.
        title.set_width_chars(10);
        let center = gtk::Stack::new();
        center.set_hexpand(true);
        // The title needs no more room than it has when the tabs are hidden.
        center.set_hhomogeneous(false);
        center.add_named(&tab_scroller, Some("tabs"));
        center.add_named(&title, Some("title"));
        header.set_title_widget(Some(&center));

        let new_tab_button = gtk::Button::from_icon_name("list-add-symbolic");
        new_tab_button.set_tooltip_text(Some("New Tab"));
        header.pack_end(&new_tab_button);
        let palette_button = gtk::MenuButton::new();
        palette_button.set_icon_name("system-search-symbolic");
        palette_button.set_tooltip_text(Some("Command Palette…"));
        header.pack_end(&palette_button);

        // The Activity button, with a dot when a program needs the user.
        let attention_dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        attention_dot.add_css_class("attention-dot");
        attention_dot.set_halign(gtk::Align::End);
        attention_dot.set_valign(gtk::Align::Start);
        attention_dot.set_can_target(false);
        attention_dot.set_visible(false);
        let activity_button = gtk::MenuButton::new();
        activity_button.set_icon_name("view-reveal-symbolic");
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
        split.set_min_sidebar_width(SIDEBAR_WIDTHS.0);
        // However wide it is set, it leaves half of the window to the panes.
        split.set_sidebar_width_fraction(0.5);
        center.set_visible_child_name(if settings.show_sidebar { "title" } else { "tabs" });

        let key_hints = gtk::Box::new(gtk::Orientation::Vertical, 6);
        key_hints.add_css_class("key-hints");
        key_hints.set_halign(gtk::Align::Center);
        key_hints.set_valign(gtk::Align::End);
        key_hints.set_margin_bottom(28);
        key_hints.set_can_target(false);
        key_hints.set_visible(false);
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&split));
        overlay.add_overlay(&key_hints);
        let pane_color = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        pane_color.add_css_class("pane-color");
        pane_color.set_visible(false);
        overlay.add_overlay(&pane_color);
        let palette = Palette::new(&palette_button);
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&overlay));
        window.set_content(Some(&toasts));

        let applied_label = settings.client_label.clone();
        let applied_super = settings.super_shortcuts;
        let app = Rc::new(Self {
            window,
            split,
            sidebar,
            sidebar_filter,
            pane_color,
            session_label,
            host_label,
            host_state_label,
            session_button: session_button.clone(),
            activity_button: activity_button.clone(),
            header,
            content_view,
            applied_layout: RefCell::new("above".to_owned()),
            layout_applied: Cell::new(false),
            toolbar_revealed: Cell::new(false),
            tabs,
            tab_scroller,
            title,
            stack,
            status,
            layout,
            tab_ids: RefCell::default(),
            tab_drag: Cell::new(None),
            tab_drag_start: Cell::new(None),
            pane_over: RefCell::new(None),
            pane_hold: RefCell::new(None),
            pane_outside_at: Cell::new(None),
            tab_buttons: RefCell::default(),
            revealed_tab: RefCell::default(),
            tray_follows: Cell::new(true),
            sidebar_resize: RefCell::default(),
            sidebar_kept: RefCell::default(),
            sidebar_drag: Cell::new(None),
            sidebar_drag_start: Cell::new(None),
            chips,
            attention_dot,
            key_hints,
            shown_hints: RefCell::default(),
            palette,
            toasts,
            last_toast: RefCell::default(),
            hosts: RefCell::new(Vec::new()),
            selection: RefCell::new(None),
            panes: RefCell::new(HashMap::new()),
            focused_block: RefCell::new(None),
            settings: RefCell::new(settings),
            theme: RefCell::new(Rc::new(theme::default_for(false))),
            font: RefCell::new(pango::FontDescription::from_string("Monospace 11")),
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
            collapsed_hosts: RefCell::default(),
            nav_forward: RefCell::default(),
            nav_cursor: Cell::new(None),
            forwards: RefCell::default(),
            quick_terminal: Cell::new(false),
            open_menu: RefCell::default(),
            sidebar_activity: Cell::new(false),
            host_filter: RefCell::default(),
            opened_links: RefCell::default(),
            session_link: RefCell::default(),
            pane_counts: RefCell::default(),
            applied_label: RefCell::new(applied_label),
            applied_super: Cell::new(applied_super),
            live_toasts: Rc::default(),
            shown_tab: RefCell::default(),
            shortcut_rows: RefCell::default(),
            setting_rows: RefCell::default(),
        });

        // The list of hosts to show is made each time the button opens it.
        host_filter_button.set_create_popup_func({
            let weak = Rc::downgrade(&app);
            move |button| {
                if let Some(app) = weak.upgrade() {
                    button.set_popover(Some(&app.host_filter_popover()));
                }
            }
        });
        for (button, action) in [
            (&new_session_button, "session.new"),
            (&add_host_button, "client.host.add"),
            (&sidebar_button, "client.sidebar.toggle"),
            (&new_tab_button, "client.tab.new"),
        ] {
            let weak = Rc::downgrade(&app);
            button.connect_clicked(move |_| {
                if let Some(app) = weak.upgrade() {
                    app.run(action, &Value::Null);
                }
            });
        }
        // These hold the palette. A click fills it first, and an action has
        // filled it by the time it opens the button's menu.
        for (button, action) in [
            (&session_button, "session.switch"),
            (&palette_button, "client.palette.toggle"),
            (&activity_button, "client.sidebar.activity.toggle"),
        ] {
            let weak = Rc::downgrade(&app);
            button.set_create_popup_func(move |_| {
                if let Some(app) = weak.upgrade()
                    && !app.palette.is_open()
                {
                    app.run(action, &Value::Null);
                }
            });
            // A toolbar that hides stays while one of its menus is open.
            button.connect_active_notify(glib::clone!(
                #[weak]
                app,
                move |_| app.update_toolbar_visibility()
            ));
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

        app.connect_sidebar_edge();

        // A toolbar that shows on hover comes when the pointer reaches the
        // edge of the window it is at, and goes when the pointer leaves it.
        let pointer = gtk::EventControllerMotion::new();
        pointer.set_propagation_phase(gtk::PropagationPhase::Capture);
        pointer.connect_motion(glib::clone!(
            #[weak]
            app,
            move |_, _, y| app.pointer_moved(y)
        ));
        app.window.add_controller(pointer);

        // Shortcuts are read before the terminal sees the key, because the
        // terminal takes every key it is given.
        // The keys of a menu do not pass through the window, and the palette
        // is one.
        for widget in [app.window.upcast_ref::<gtk::Widget>(), app.palette.menu().upcast_ref()] {
            let keys = gtk::EventControllerKey::new();
            keys.set_propagation_phase(gtk::PropagationPhase::Capture);
            keys.connect_key_pressed(glib::clone!(
                #[weak]
                app,
                #[upgrade_or]
                glib::Propagation::Proceed,
                move |controller, _, _, _| app.key_pressed(controller)
            ));
            widget.add_controller(keys);
        }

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
                let before = adjustment.value();
                adjustment.set_value(before + (dx + dy) * 60.0);
                let moved = adjustment.value() - before;
                app.tray_follows.set(
                    app.active_tab_place().is_some_and(|(x, width)| {
                        x - moved >= -1.0 && x - moved + width <= adjustment.page_size() + 1.0
                    }),
                );
                glib::Propagation::Stop
            }
        ));
        app.tab_scroller.add_controller(tab_scroll);
        app.tab_scroller.hadjustment().connect_page_size_notify(glib::clone!(
            #[weak]
            app,
            move |_| app.reveal_active_tab()
        ));
        // Tabs that get wider or narrower, as with a new title, move the
        // ones after them.
        app.tab_scroller.hadjustment().connect_upper_notify(glib::clone!(
            #[weak]
            app,
            move |_| {
                if app.tray_follows.get() {
                    app.reveal_active_tab();
                }
            }
        ));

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
                // The tabs can have changed since the drag began, so the
                // index can be another tab's by now.
                for tab in app.tab_buttons.borrow().iter() {
                    tab.item.remove_css_class("dragging");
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
                let movable = index.is_some_and(|index| {
                    matches!(
                        app.sidebar_items().get(index),
                        Some(SidebarItem::Tab { .. } | SidebarItem::Session { .. })
                    )
                });
                app.sidebar_drag_start.set(index.filter(|_| movable));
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
                for row in app.sidebar_kept.borrow().iter() {
                    row.row.remove_css_class("dragging");
                }
                if let Some((_, start_y)) = gesture.start_point() {
                    let session = matches!(app.sidebar_items().get(index), Some(SidebarItem::Session { .. }));
                    if session {
                        app.drop_sidebar_session(index, start_y + dy);
                    } else {
                        app.drop_sidebar_tab(index, start_y + dy);
                    }
                }
            }
        ));
        app.sidebar.add_controller(sidebar_drag);

        app.add_toolbar_menu(&app.header);
        // The rows of the sidebar have menus of their own.
        crate::menus::on_right_click(&sidebar_scroller, {
            let weak = Rc::downgrade(&app);
            move |sidebar, x, y| {
                if let Some(app) = weak.upgrade() {
                    app.show_menu(sidebar, x, y, app.window_menu());
                }
            }
        });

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
        app.layout.connect_pane_drop(glib::clone!(
            #[weak]
            app,
            move |block_id, other, placement| app.drop_pane(block_id, other, placement)
        ));
        app.layout.connect_pane_outside(glib::clone!(
            #[weak]
            app,
            move |block_id, what| app.pane_outside(block_id, what)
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
        // High contrast can change the system's colors.
        adw::StyleManager::default().connect_high_contrast_notify(glib::clone!(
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
        let mut theme = theme::find(name, dark);
        style::load(
            &theme,
            &style::Look {
                system_colors: settings.system_colors,
                tint: settings.tint,
                inactive_opacity: settings.inactive_pane_opacity,
                inactive_surface: settings.inactive_surface_opacity,
                active_border: settings
                    .active_border
                    .then(|| (settings.active_border_color.clone(), settings.active_border_opacity)),
                animate_border: settings.active_border_animation != "off",
                sidebar_text_size: settings.sidebar_text_size,
            },
        );
        if settings.system_colors {
            // The background on screen is the system's. The terminals and
            // their programs have to know it, to choose colors that read
            // well on it.
            theme.background = theme::from_rgba(&self.pane_color.color());
        }
        let theme_changed = **self.theme.borrow() != theme;
        self.theme.replace(Rc::new(theme));
        self.apply_layout(&settings);
        crate::preferences::refresh_settings(self);

        let mut font = settings.font_description();
        // Pango takes the fonts to fall back on as more families.
        let fallbacks: Vec<&str> = settings
            .fallback_fonts
            .split(',')
            .map(str::trim)
            .filter(|family| !family.is_empty())
            .collect();
        if !fallbacks.is_empty() {
            let family = font.family().map(|family| family.to_string()).unwrap_or_default();
            font.set_family(&format!("{family},{}", fallbacks.join(",")));
        }
        let size =
            (font.size() + self.font_zoom.get()).clamp(MIN_FONT_SIZE * pango::SCALE, MAX_FONT_SIZE * pango::SCALE);
        font.set_size(size);
        self.font.replace(font);

        for pane in self.panes.borrow().values() {
            self.style_pane(pane);
        }
        self.palette.set_vim_keys(settings.list_vim_keys);
        crate::ssh::set_agent_socket(
            (settings.ssh_agent == "custom" && !settings.ssh_agent_socket.trim().is_empty())
                .then(|| settings.ssh_agent_socket.trim().to_owned()),
        );
        // Tell the servers when the app's label changed.
        if self.applied_super.replace(settings.super_shortcuts) != settings.super_shortcuts {
            for host in self.hosts.borrow().iter() {
                host.reload_keymap();
            }
        }
        if *self.applied_label.borrow() != settings.client_label {
            self.applied_label.replace(settings.client_label.clone());
            for host in self.hosts.borrow().iter() {
                if let Some(client) = host.client() {
                    drop(client.request("client.set_label", json!({"label": self.client_label()})));
                }
            }
        }
        if theme_changed {
            self.retheme_owned_blocks();
            if self.window.is_active() {
                self.claim_visible_blocks(true);
            }
        }
    }

    /// Puts the toolbar and the sidebar where the settings say, and sets
    /// how panes are set apart.
    fn apply_layout(self: &Rc<Self>, settings: &Settings) {
        let layout = settings.toolbar_layout.as_str();
        let changed = *self.applied_layout.borrow() != layout;
        // When the window opens, the sidebar is as it was left, whatever
        // the layout.
        let first = !self.layout_applied.replace(true);
        if changed {
            let was_below = *self.applied_layout.borrow() == "below";
            self.applied_layout.replace(layout.to_owned());
            // The toolbar goes above the panes or below them.
            if (layout == "below") != was_below {
                self.content_view.remove(&self.header);
                if layout == "below" {
                    self.content_view.add_bottom_bar(&self.header);
                } else {
                    self.content_view.add_top_bar(&self.header);
                }
            }
            // A layout with a sidebar shows it, and one without hides it.
            // The sidebar button still shows and hides it after that.
            self.split.set_sidebar_position(if layout == "right" {
                gtk::PackType::End
            } else {
                gtk::PackType::Start
            });
            if !self.quick_terminal.get() && !first {
                self.split.set_show_sidebar(layout == "left" || layout == "right");
            }
        }
        self.split.set_max_sidebar_width(settings.sidebar_width);
        let swipe = settings.sidebar_swipe != "off";
        self.split.set_enable_show_gesture(swipe);
        self.split.set_enable_hide_gesture(swipe);
        self.update_toolbar_visibility();

        let compact = settings.pane_density == "compact";
        let gap = if compact { 1.0 } else { PANE_GAP };
        let margin = if compact { 0 } else { (PANE_GAP / 2.0) as i32 };
        self.layout
            .set_motion_style(motion::Style::from_name(&settings.animation_style));
        self.layout.set_gap(gap);
        self.layout.set_margin_start(margin);
        self.layout.set_margin_end(margin);
        self.layout.set_margin_bottom(margin);
        // The toolbar is the space above the panes, unless it is below.
        self.layout.set_margin_top(if layout == "below" { margin } else { 0 });
        if compact {
            self.layout.add_css_class("compact");
        } else {
            self.layout.remove_css_class("compact");
        }

        let (horizontal, vertical) = match settings.chip_corner.as_str() {
            "bottom_left" => (gtk::Align::Start, gtk::Align::End),
            "top_right" => (gtk::Align::End, gtk::Align::Start),
            "top_left" => (gtk::Align::Start, gtk::Align::Start),
            _ => (gtk::Align::End, gtk::Align::End),
        };
        self.chips.set_halign(horizontal);
        self.chips.set_valign(vertical);
    }

    /// Whether a pane is one that the tab on screen shows.
    pub(crate) fn is_on_screen(&self, pane: &Pane) -> bool {
        self.layout.shown_rect(pane.root.upcast_ref()).is_some()
    }

    /// Lets the pointer drag the edge between the sidebar and the panes.
    fn connect_sidebar_edge(self: &Rc<Self>) {
        // The edge has no widget of its own, so the split looks at the
        // pointer first. It takes a press at once, because the scrollbar of
        // a long list ends at the edge and takes it too.
        let drag = gtk::GestureDrag::new();
        drag.set_propagation_phase(gtk::PropagationPhase::Capture);
        drag.connect_drag_begin(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |gesture, x, y| {
                let pressed = app
                    .sidebar_edge_side(x)
                    .and_then(|_| app.split.pick(x, y, gtk::PickFlags::DEFAULT));
                let (Some(pressed), Some(sidebar)) = (pressed, app.split.sidebar()) else {
                    gesture.set_state(gtk::EventSequenceState::Denied);
                    return;
                };
                gesture.set_state(gtk::EventSequenceState::Claimed);
                let cursor = pressed.cursor();
                // While a button is down, GTK shows the cursor of the
                // widget it went down on, and no other.
                pressed.set_cursor_from_name(Some("col-resize"));
                app.sidebar_resize.replace(Some(EdgeDrag {
                    width: f64::from(sidebar.width()),
                    pressed,
                    cursor,
                }));
            }
        ));
        drag.connect_drag_update(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |_, dx, _| {
                let width = app.sidebar_resize.borrow().as_ref().map(|drag| drag.width);
                let (Some(width), Some(outward)) = (width, app.sidebar_side()) else {
                    return;
                };
                app.split
                    .set_max_sidebar_width(app.sidebar_width_from(width + dx * outward));
            }
        ));
        drag.connect_drag_end(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |_, _, _| {
                let Some(drag) = app.sidebar_resize.take() else {
                    return;
                };
                drag.pressed.set_cursor(drag.cursor.as_ref());
                let width = app.split.max_sidebar_width();
                if app.settings.borrow().sidebar_width == width {
                    return;
                }
                for window in all() {
                    window.settings.borrow_mut().sidebar_width = width;
                    window.split.set_max_sidebar_width(width);
                }
                app.settings.borrow().save();
            }
        ));
        self.split.add_controller(drag);

        let motion = gtk::EventControllerMotion::new();
        motion.set_propagation_phase(gtk::PropagationPhase::Capture);
        motion.connect_motion(glib::clone!(
            #[weak(rename_to = app)]
            self,
            move |_, x, _| {
                let over = app.sidebar_resize.borrow().is_some() || app.sidebar_edge_side(x).is_some();
                if over != app.split.cursor().is_some() {
                    app.split.set_cursor_from_name(over.then_some("col-resize"));
                }
            }
        ));
        self.split.add_controller(motion);
    }

    /// Which way the sidebar grows: 1 to the right, or -1 to the left.
    fn sidebar_side(&self) -> Option<f64> {
        let bounds = self.split.sidebar()?.compute_bounds(&self.split)?;
        let middle = f64::from(self.split.width()) / 2.0;
        Some(if f64::from(bounds.center().x()) < middle {
            1.0
        } else {
            -1.0
        })
    }

    /// The same, if a point of the split is on the sidebar's edge.
    fn sidebar_edge_side(&self, x: f64) -> Option<f64> {
        if !self.split.shows_sidebar() || self.split.is_collapsed() {
            return None;
        }
        let bounds = self.split.sidebar()?.compute_bounds(&self.split)?;
        let outward = self.sidebar_side()?;
        let left = f64::from(bounds.x());
        let edge = if outward > 0.0 {
            left + f64::from(bounds.width())
        } else {
            left
        };
        let beyond = (x - edge) * outward;
        (-EDGE_INSIDE..=EDGE_OUTSIDE).contains(&beyond).then_some(outward)
    }

    /// The width to set for the sidebar to be this wide on screen, in
    /// pixels, as far as it can be.
    fn sidebar_width_from(&self, pixels: f64) -> f64 {
        let pixels = pixels.min(f64::from(self.split.width()) / 2.0);
        let settings = gtk::prelude::WidgetExt::settings(&self.split);
        let (least, most) = SIDEBAR_WIDTHS;
        adw::LengthUnit::Sp
            .from_px(pixels, Some(&settings))
            .round()
            .clamp(least, most)
    }

    /// Shows the toolbar when the settings say to, or while it is revealed.
    fn update_toolbar_visibility(&self) {
        let always = self.settings.borrow().toolbar_behavior == "always_show";
        let shown = always || self.toolbar_revealed.get() || self.palette.is_open();
        self.content_view.set_reveal_top_bars(shown);
        self.content_view.set_reveal_bottom_bars(shown);
    }

    /// Shows a toolbar that the settings hide, for a few seconds.
    pub(crate) fn reveal_toolbar(self: &Rc<Self>) {
        self.toolbar_revealed.set(true);
        self.update_toolbar_visibility();
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(std::time::Duration::from_secs(3), move || {
            if let Some(app) = weak.upgrade() {
                app.toolbar_revealed.set(false);
                app.update_toolbar_visibility();
            }
        });
    }

    /// Shows a toolbar that shows on hover while the pointer is at its
    /// edge of the window, or over it.
    fn pointer_moved(&self, y: f64) {
        if self.settings.borrow().toolbar_behavior != "on_hover" {
            return;
        }
        const EDGE: f64 = 4.0;
        let below = *self.applied_layout.borrow() == "below";
        let bar = f64::from(self.header.height().max(1));
        // The distance from the edge the toolbar is at.
        let distance = if below { f64::from(self.window.height()) - y } else { y };
        let revealed = self.toolbar_revealed.get();
        let wanted = if revealed {
            distance <= bar + EDGE
        } else {
            distance <= EDGE
        };
        if wanted != revealed {
            self.toolbar_revealed.set(wanted);
            self.update_toolbar_visibility();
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
        pane.terminal.set_options(self.terminal_options(&settings));
        pane.set_header_behavior(&settings.pane_headers);
    }

    /// The settings that a terminal draws and behaves by.
    fn terminal_options(&self, settings: &Settings) -> Options {
        let dark = self.theme().is_dark();
        let (bold, italic) = match settings.bold_italic.as_str() {
            "bold_only" => (true, false),
            "italic_only" => (false, true),
            "neither" => (false, false),
            _ => (true, true),
        };
        Options {
            padding_x: settings.padding_x as f32,
            padding_y: settings.padding_y as f32,
            padding_color: PaddingColor::parse(&settings.padding_color),
            line_height: settings.line_height as f32,
            spacing: Spacing::parse(&settings.character_spacing),
            ligatures: settings.ligatures,
            bold,
            italic,
            smoothing: settings.font_smoothing,
            contrast: settings.contrast,
            force_palette: settings.force_palette,
            clear_background: settings.system_colors,
            bold_bright: match settings.bold_bright.as_str() {
                "always" => true,
                "light_themes" => !dark,
                "dark_themes" => dark,
                _ => false,
            },
            cursor_style: Options::cursor_style(&settings.cursor_style),
            cursor_blink: settings.cursor_blink_interval(),
            cursor_force: settings.cursor_force,
            selection_foreground: SelectionColor::parse(&settings.selection_foreground),
            selection_background: SelectionColor::parse(&settings.selection_background),
            copy_on_select: settings.copy_on_select,
            open_links: settings.open_links,
            smooth_scrolling: settings.smooth_scrolling,
            smooth_resizing: settings.smooth_resizing,
            smooth_cursor: settings.smooth_cursor,
            cursor_trail: settings
                .cursor_effects
                .then(|| Trail::from_name(&settings.cursor_effect)),
            copy_flash: settings.copy_flash,
        }
    }

    /// Connects to a server and shows what is on it.
    pub fn add_host(self: &Rc<Self>, label: &str, address: Address, list_id: Option<String>) -> Rc<Host> {
        let info = ClientInfo {
            kind: "app".to_owned(),
            platform: "linux".to_owned(),
            name: "Rex for GNOME (unofficial)".to_owned(),
            version: env!("CARGO_PKG_VERSION").to_owned(),
            label: Some(self.client_label()),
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
        host
    }

    /// The name other clients know this app by: the one in the settings,
    /// or the computer's name.
    pub(crate) fn client_label(&self) -> String {
        match self.settings.borrow().client_label.trim() {
            "" => glib::host_name().to_string(),
            label => label.to_owned(),
        }
    }

    /// The server on this machine, which keeps the list of other hosts.
    pub(crate) fn local_host(&self) -> Option<Rc<Host>> {
        self.hosts.borrow().iter().find(|host| host.is_local()).cloned()
    }

    /// Brings the hosts in step with the local server's list of other
    /// hosts, such as the ones added with `rex hosts add`. Only the local
    /// server's list counts, so that a remote host can't make the app
    /// connect elsewhere.
    pub(crate) fn sync_hosts(self: &Rc<Self>, host: &Rc<Host>) {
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
            // The ID, the name, the icon, and the address of each host.
            let mut listed: Vec<(String, String, String, Address)> = Vec::new();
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
                    Some(address) => listed.push((text("id"), text("label"), text("icon"), address)),
                    None => tracing::info!(host = %text("label"), "skipping a host with no address this app can use"),
                }
            }

            // Hosts that left the list, or whose address changed, go.
            let removed: Vec<Rc<Host>> = app
                .hosts
                .borrow()
                .iter()
                .filter(|host| {
                    // A host the app keeps itself is not the server's to
                    // remove.
                    host.list_id.as_ref().is_some_and(|id| {
                        !id.starts_with(crate::own_hosts::ID_PREFIX)
                            && !listed
                                .iter()
                                .any(|(listed_id, _, _, address)| listed_id == id && *address == host.address)
                    })
                })
                .cloned()
                .collect();
            // Where each one was, so that a host with a new address
            // keeps its place.
            let places: Vec<(Option<String>, usize)> = app
                .hosts
                .borrow()
                .iter()
                .enumerate()
                .filter(|(_, host)| removed.iter().any(|removed| Rc::ptr_eq(removed, host)))
                .map(|(place, host)| (host.list_id.clone(), place))
                .collect();
            for host in &removed {
                host.stop();
            }
            app.hosts
                .borrow_mut()
                .retain(|host| !removed.iter().any(|removed| Rc::ptr_eq(removed, host)));

            for (id, label, icon, address) in listed {
                let known = app.hosts.borrow().iter().find(|host| host.address == address).cloned();
                match known {
                    // The list can give a host a new name or icon.
                    Some(host) if host.list_id.as_deref() == Some(id.as_str()) => {
                        host.set_look(&label, &icon);
                    }
                    Some(_) => {}
                    None => {
                        let place = places.iter().find(|(old, _)| old.as_deref() == Some(id.as_str()));
                        app.add_host(&label, address, Some(id.clone())).set_look(&label, &icon);
                        let mut hosts = app.hosts.borrow_mut();
                        if let Some((_, place)) = place
                            && *place < hosts.len()
                            && let Some(added) = hosts.pop()
                        {
                            hosts.insert(*place, added);
                        }
                    }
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
            Change::Sessions | Change::View | Change::Block => self.queue_refresh(),
            Change::Keymap => {
                self.queue_refresh();
                crate::preferences::refresh_shortcuts(self);
            }
            Change::KeymapProblems => {
                // The window in use says so, not every window at once.
                let problems = host.keymap_problems();
                if let (true, Some(first)) = (self.window.is_active() || all().len() == 1, problems.first()) {
                    self.toast(&match problems.len() {
                        1 => format!("Key bindings: {first}"),
                        count => format!("Key bindings: {first} And {} more, in Diagnostics.", count - 1),
                    });
                }
            }
            Change::Bell => gtk::prelude::WidgetExt::display(&self.window).beep(),
            Change::Clipboard {
                session_id,
                block_id,
                id,
                text,
            } => self.program_copied(host, session_id, block_id, id, text),
            Change::OpenUrl(url) => self.open_link(&url),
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
        self.layout.set_panes(Vec::new(), motion::Change::Cut);
        self.shown_tab.replace(None);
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
        self.follow_session_link();
        self.fix_selection();
        self.refresh_sidebar();
        self.refresh_toolbar();
        self.refresh_panes();
        self.refresh_attention();
    }

    /// What a tab shows about its programs, as far as the settings let
    /// tabs show it, or that the tab is marked to look at later.
    pub(crate) fn tab_status(&self, session: &Session, window: &WindowView) -> Option<TabStatus> {
        let settings = self.settings.borrow();
        let status = window
            .blocks()
            .filter_map(|block| session.blocks.get(&block.block_id))
            .filter_map(|meta| meta.status())
            .filter(|status| settings.tab_activity && settings.status_activity(&status.state).tabs)
            .max_by_key(|status| status.urgency())
            .and_then(|status| {
                let state = match status.state.as_str() {
                    "blocked" => "blocked",
                    "error" => "error",
                    "working" => "working",
                    "done" => "done",
                    _ => return None,
                };
                Some(TabStatus {
                    state,
                    kind: status.kind.clone(),
                    progress: status.progress,
                    message: status.message.clone(),
                })
            });
        status.or_else(|| {
            self.unread.borrow().contains(&window.window_id).then(|| TabStatus {
                state: "unread",
                kind: String::new(),
                progress: None,
                message: String::new(),
            })
        })
    }

    /// A tab's title: the one the session gives it, or with Prefer
    /// Generated Titles the program in front and its directory.
    pub(crate) fn window_title(&self, session: &Session, window: &WindowView) -> String {
        session.window_title_with(window, self.settings.borrow().prefer_generated_titles)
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

    /// The check boxes that choose which hosts the sidebar shows.
    fn host_filter_popover(self: &Rc<Self>) -> gtk::Popover {
        let content = gtk::Box::new(gtk::Orientation::Vertical, 2);
        content.set_margin_top(6);
        content.set_margin_bottom(6);
        content.set_margin_start(6);
        content.set_margin_end(6);
        let filter = self.host_filter.borrow().clone();
        let all = gtk::CheckButton::with_label("All Hosts");
        let online = gtk::CheckButton::with_label("Online Hosts");
        online.set_group(Some(&all));
        all.set_active(!filter.online_only);
        online.set_active(filter.online_only);
        let weak = Rc::downgrade(self);
        online.connect_toggled(move |online| {
            if let Some(app) = weak.upgrade() {
                app.host_filter.borrow_mut().online_only = online.is_active();
                app.queue_refresh();
            }
        });
        content.append(&all);
        content.append(&online);
        content.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        for host in self.hosts.borrow().iter() {
            let check = gtk::CheckButton::with_label(&host.label());
            check.set_active(!filter.hidden.contains(&host.label()));
            let weak = Rc::downgrade(self);
            let label = host.label();
            check.connect_toggled(move |check| {
                if let Some(app) = weak.upgrade() {
                    {
                        let mut filter = app.host_filter.borrow_mut();
                        if check.is_active() {
                            filter.hidden.remove(&label);
                        } else {
                            filter.hidden.insert(label.clone());
                        }
                    }
                    app.queue_refresh();
                }
            });
            content.append(&check);
        }
        let popover = gtk::Popover::new();
        popover.set_child(Some(&content));
        popover
    }

    /// Leaves a host out of the sidebar, or shows it again.
    pub(crate) fn set_host_shown(self: &Rc<Self>, label: &str, shown: bool) {
        {
            let mut filter = self.host_filter.borrow_mut();
            if shown {
                filter.hidden.remove(label);
            } else {
                filter.hidden.insert(label.to_owned());
            }
        }
        self.queue_refresh();
    }

    /// Shows only the hosts that are connected, or every host.
    pub(crate) fn set_online_hosts_only(self: &Rc<Self>, online_only: bool) {
        self.host_filter.borrow_mut().online_only = online_only;
        self.queue_refresh();
    }

    /// The text of each row of the sidebar and where it is in the window,
    /// for tests.
    fn sidebar_rows(&self) -> Vec<Value> {
        if !self.split.shows_sidebar() {
            return Vec::new();
        }
        let (offset_x, offset_y) = self.window.surface_transform();
        let mut rows = Vec::new();
        let mut index = 0;
        while let Some(row) = self.sidebar.row_at_index(index) {
            let bounds = row.compute_bounds(&self.window).map(|bounds| {
                [
                    f64::from(bounds.x()) + offset_x,
                    f64::from(bounds.y()) + offset_y,
                    f64::from(bounds.width()),
                    f64::from(bounds.height()),
                ]
            });
            rows.push(json!({"text": row.widget_name().to_string(), "bounds": bounds}));
            index += 1;
        }
        rows
    }

    /// What each row of the sidebar stands for, in order.
    pub(crate) fn sidebar_items(&self) -> Vec<SidebarItem> {
        self.sidebar_kept.borrow().iter().map(|row| row.item.clone()).collect()
    }

    /// The rows for the programs that report a status.
    fn sidebar_activity_rows(self: &Rc<Self>) -> Vec<(SidebarItem, SidebarLook)> {
        let line = |text: &str| SidebarLook {
            text: text.to_owned(),
            ..SidebarLook::default()
        };
        let mut rows = vec![(SidebarItem::Heading("Activity".to_owned()), line("Activity"))];
        let entries = self.activity_entries();
        if entries.is_empty() {
            let text = "No processes are reporting activity";
            rows.push((SidebarItem::Note(text.to_owned()), line(text)));
        }
        let mut group = String::new();
        for entry in entries {
            if entry.group != group {
                group.clone_from(&entry.group);
                rows.push((SidebarItem::Note(group.clone()), line(&group)));
            }
            rows.push((
                SidebarItem::Activity {
                    host: entry.host,
                    session_id: entry.session_id,
                    block_id: entry.block_id,
                },
                SidebarLook {
                    detail: match entry.note.is_empty() {
                        true => entry.place,
                        false => format!("{} · {}", entry.note, entry.place),
                    },
                    ..line(&entry.title)
                },
            ));
        }
        rows
    }

    /// The rows for the hosts, their sessions, and the tabs of those.
    fn sidebar_host_rows(self: &Rc<Self>) -> Vec<(SidebarItem, SidebarLook)> {
        let mut rows = Vec::new();
        let selection = self.selection.borrow().clone();
        let host_filter = self.host_filter.borrow().clone();
        let filter = self.sidebar_filter.text().to_lowercase();
        let hosts = self.hosts.borrow().clone();
        let shown: Vec<&Rc<Host>> = hosts
            .iter()
            .filter(|host| !host_filter.hidden.contains(&host.label()))
            .filter(|host| !host_filter.online_only || host.state() == ConnectionState::Connected)
            .collect();
        if shown.is_empty() && !hosts.is_empty() {
            let text = if hosts.iter().all(|host| host_filter.hidden.contains(&host.label())) {
                "No hosts are selected"
            } else {
                "All hosts are offline"
            };
            rows.push((
                SidebarItem::Note(text.to_owned()),
                SidebarLook {
                    text: text.to_owned(),
                    ..SidebarLook::default()
                },
            ));
        }
        for host in shown {
            let connected = host.state() == ConnectionState::Connected;
            // A filter looks in every host, collapsed or not.
            let host_collapsed = filter.is_empty() && self.collapsed_hosts.borrow().contains(&host.label());
            rows.push((
                SidebarItem::Host(host.clone()),
                SidebarLook {
                    text: host.label(),
                    detail: match host.state() {
                        ConnectionState::Connected => String::new(),
                        ConnectionState::Connecting => "Connecting…".to_owned(),
                        ConnectionState::Disconnected(_) if host.is_paused() => "Disconnected".to_owned(),
                        ConnectionState::Disconnected(_) => "Offline".to_owned(),
                    },
                    icon: host_icon(&host.icon()),
                    button: connected,
                    collapsed: host_collapsed,
                    ..SidebarLook::default()
                },
            ));
            if host_collapsed {
                continue;
            }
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
                    .filter(|window| {
                        session_matches || self.window_title(session, window).to_lowercase().contains(&filter)
                    })
                    .collect();
                if !session_matches && matching_tabs.is_empty() {
                    continue;
                }
                let collapsed = filter.is_empty() && self.collapsed.borrow().contains(&session.id);
                rows.push((
                    SidebarItem::Session {
                        host: host.clone(),
                        session_id: session.id.clone(),
                    },
                    SidebarLook {
                        text: session.label.clone(),
                        collapsed,
                        button: true,
                        ..SidebarLook::default()
                    },
                ));
                if collapsed {
                    continue;
                }
                for window in matching_tabs {
                    rows.push((
                        SidebarItem::Tab {
                            host: host.clone(),
                            session_id: session.id.clone(),
                            window_id: window.window_id.clone(),
                        },
                        SidebarLook {
                            text: self.window_title(session, window),
                            icon: window
                                .focused_block_id
                                .as_ref()
                                .and_then(|block_id| session.blocks.get(block_id))
                                .map_or("utilities-terminal-symbolic", |meta| program_icon(&meta.process)),
                            active: is_selected
                                && session.view.active_window_id.as_deref() == Some(window.window_id.as_str()),
                            status: self.tab_status(session, window),
                            ..SidebarLook::default()
                        },
                    ));
                }
            }
            // A host with no sessions has a row that makes the first.
            if connected && sessions.is_empty() {
                rows.push((
                    SidebarItem::NewSession(host.clone()),
                    SidebarLook {
                        text: "New Session".to_owned(),
                        icon: "list-add-symbolic",
                        ..SidebarLook::default()
                    },
                ));
            }
        }
        rows
    }

    fn refresh_sidebar(self: &Rc<Self>) {
        if !self.split.shows_sidebar() {
            return;
        }
        let wanted = if self.sidebar_activity.get() {
            self.sidebar_activity_rows()
        } else {
            self.sidebar_host_rows()
        };
        let kept = self.sidebar_kept.take();
        let mut kept = rows::sync(
            kept,
            &wanted,
            |row, (item, _)| row.item.is_same(item),
            |(item, _)| self.sidebar_row(item),
            |row, index| self.sidebar.insert(&row.row, index as i32),
            |row| {
                self.close_menu_of(&row.row);
                self.sidebar.remove(&row.row);
            },
        );
        for (row, (_, look)) in kept.iter_mut().zip(&wanted) {
            row.show(look);
        }
        self.sidebar_kept.replace(kept);
    }

    /// Makes a row of the sidebar, and says what clicks on it do.
    fn sidebar_row(self: &Rc<Self>, item: &SidebarItem) -> SidebarRow {
        let row = SidebarRow::new(item.clone());
        let weak = Rc::downgrade(self);
        row.button.connect_clicked({
            let (weak, item) = (weak.clone(), item.clone());
            move |_| match (weak.upgrade(), &item) {
                (Some(app), SidebarItem::Host(host)) => app.new_session(host, None),
                (Some(app), SidebarItem::Session { host, session_id }) => {
                    app.select(host, session_id);
                    app.run("client.tab.new", &Value::Null);
                }
                _ => {}
            }
        });
        row.fold.connect_clicked({
            let (weak, item) = (weak.clone(), item.clone());
            move |_| {
                let Some(app) = weak.upgrade() else {
                    return;
                };
                let (mut folded, id) = match &item {
                    SidebarItem::Host(host) => (app.collapsed_hosts.borrow_mut(), host.label()),
                    SidebarItem::Session { session_id, .. } => (app.collapsed.borrow_mut(), session_id.clone()),
                    _ => return,
                };
                if !folded.remove(&id) {
                    folded.insert(id);
                }
                drop(folded);
                app.queue_refresh();
            }
        });
        if let SidebarItem::Tab {
            host,
            session_id,
            window_id,
        } = item
        {
            let close = {
                let (weak, host) = (weak.clone(), host.clone());
                let (session_id, window_id) = (session_id.clone(), window_id.clone());
                move || {
                    if let Some(app) = weak.upgrade() {
                        app.close_tab_of(&host, &session_id, &window_id);
                    }
                }
            };
            row.close.connect_clicked({
                let close = close.clone();
                move |_| close()
            });
            rows::on_middle_click(&row.row, close);
        }
        let item = item.clone();
        self.on_row_click(&row.row, {
            let item = item.clone();
            move |app| match &item {
                SidebarItem::Session { host, session_id } => app.select(host, session_id),
                SidebarItem::Tab {
                    host,
                    session_id,
                    window_id,
                } => {
                    app.select(host, session_id);
                    app.focus_tab(window_id);
                }
                SidebarItem::NewSession(host) => app.new_session(host, None),
                SidebarItem::Activity {
                    host,
                    session_id,
                    block_id,
                } => app.go_to_activity(host, session_id, block_id),
                SidebarItem::Heading(_) | SidebarItem::Note(_) | SidebarItem::Host(_) => {}
            }
        });
        crate::menus::on_right_click(&row.row, move |row, x, y| {
            let Some(app) = weak.upgrade() else {
                return;
            };
            let menu = match &item {
                SidebarItem::Host(host) => app.host_menu(host),
                SidebarItem::Session { host, session_id } => app.session_menu(host, session_id),
                SidebarItem::Tab {
                    host,
                    session_id,
                    window_id,
                } => app.tab_menu(host, session_id, window_id, true),
                SidebarItem::Heading(_) | SidebarItem::Note(_) => app.window_menu(),
                SidebarItem::NewSession(_) | SidebarItem::Activity { .. } => return,
            };
            app.show_menu(row, x, y, menu);
        });
        row
    }

    /// Drops the sidebar session at `from` where the pointer let go, among
    /// the sessions of its host.
    fn drop_sidebar_session(self: &Rc<Self>, from: usize, y: f64) {
        let items = self.sidebar_items();
        let Some(SidebarItem::Session { host, session_id }) = items.get(from) else {
            return;
        };
        let Some(row) = self.sidebar.row_at_y(y as i32) else {
            return;
        };
        let Some(to) = usize::try_from(row.index()).ok() else {
            return;
        };
        // The session the pointer is over: its heading or one of its tabs.
        let over = match items.get(to) {
            Some(
                SidebarItem::Session {
                    host: other,
                    session_id: over,
                }
                | SidebarItem::Tab {
                    host: other,
                    session_id: over,
                    ..
                },
            ) if Rc::ptr_eq(other, host) => over.clone(),
            _ => return,
        };
        if over == *session_id {
            return;
        }
        let order: Vec<String> = host.sessions().iter().map(|session| session.id.clone()).collect();
        let (Some(from_place), Some(over_place)) = (
            order.iter().position(|id| id == session_id),
            order.iter().position(|id| *id == over),
        ) else {
            return;
        };
        // Dragged down, it goes after the session it is dropped on, and
        // dragged up, before it.
        let before = if from_place < over_place {
            order.get(over_place + 1).cloned()
        } else {
            Some(over)
        };
        self.move_session(host, session_id, before);
    }

    /// Moves a session before another in its host's order, or to the end.
    pub(crate) fn move_session(self: &Rc<Self>, host: &Rc<Host>, session_id: &str, before: Option<String>) {
        let Some(client) = host.client() else {
            return;
        };
        let mut payload = json!({"session_id": session_id});
        if let Some(before) = before {
            payload["before_session_id"] = Value::String(before);
        }
        self.send(&client, "session.move", payload);
    }

    /// Drops the sidebar tab at `from` where the pointer let go: among its
    /// session's tabs, or on another session of the same host.
    fn drop_sidebar_tab(self: &Rc<Self>, from: usize, y: f64) {
        let items = self.sidebar_items();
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

    /// Shows a session and its host on the session button. The button can
    /// shorten them, so its tooltip has them in full. Without a session, the
    /// button keeps the last name until the host lists its sessions.
    fn show_session_name(&self, session: Option<&str>, host: &str, state: &str) {
        if let Some(session) = session {
            self.session_label.set_text(session);
        }
        self.host_label.set_text(host);
        self.host_state_label.set_text(state);
        // An empty box would still take the space before it.
        if let Some(host_text) = self.host_label.parent() {
            host_text.set_visible(!host.is_empty());
        }
        let session = if host.is_empty() {
            Default::default()
        } else {
            self.session_label.text()
        };
        let names = [session.as_str(), &format!("{host}{state}"), "Change Session…"];
        let tooltip = names
            .into_iter()
            .filter(|name| !name.is_empty())
            .collect::<Vec<_>>()
            .join("\n");
        if self.session_button.tooltip_text().as_deref() != Some(tooltip.as_str()) {
            self.session_button.set_tooltip_text(Some(&tooltip));
        }
    }

    fn refresh_toolbar(self: &Rc<Self>) {
        let Some((host, session_id)) = self.selected() else {
            self.show_tabs(&[]);
            self.show_session_name(Some("No Session"), "", "");
            self.title.set_text("");
            self.tabs.set_visible(false);
            self.window.set_title(Some("Rex"));
            return;
        };
        let state = match host.state() {
            ConnectionState::Connected => "",
            ConnectionState::Connecting => " · Connecting…",
            ConnectionState::Disconnected(_) => " · Offline",
        };
        let Some(session) = host.session(&session_id) else {
            self.show_session_name(None, &host.label(), state);
            self.show_tabs(&[]);
            return;
        };
        self.show_session_name(Some(&session.label), &host.label(), state);
        if self.quick_terminal.get() {
            self.window.set_title(Some("Quick Terminal"));
        } else {
            self.window.set_title(Some(&format!("{} — Rex", session.label)));
        }
        self.title.set_text(
            &session
                .active_window()
                .map(|window| self.window_title(&session, window))
                .unwrap_or_default(),
        );

        self.tabs.set_visible(!session.view.windows.is_empty());
        self.tabs.set_halign(if self.settings.borrow().tabs_fill {
            gtk::Align::Fill
        } else {
            gtk::Align::Start
        });
        let windows = &session.view.windows;
        self.tab_ids
            .replace(windows.iter().map(|window| window.window_id.clone()).collect());
        let mut tabs = Vec::new();
        for window in windows {
            let is_active = session.view.active_window_id.as_deref() == Some(window.window_id.as_str());
            if is_active {
                // A tab that is shown has been seen.
                self.unread.borrow_mut().remove(&window.window_id);
            }
            let status = self.tab_status(&session, window);
            // An icon for each pane, the focused one's first.
            let settings = self.settings.borrow();
            let count = settings.tab_icon_count as usize;
            let focused = window.focused_block_id.as_deref();
            let mut icons: Vec<&'static str> = window
                .blocks()
                .filter(|block| Some(block.block_id.as_str()) != focused)
                .filter_map(|block| session.blocks.get(&block.block_id))
                .map(|meta| program_icon(&meta.process))
                .collect();
            let front = focused
                .and_then(|block_id| session.blocks.get(block_id))
                .map_or("utilities-terminal-symbolic", |meta| program_icon(&meta.process));
            icons.insert(0, front);
            icons.truncate(count);
            tabs.push((
                TabKey {
                    host: host.clone(),
                    session_id: session_id.clone(),
                    window_id: window.window_id.clone(),
                },
                TabInfo {
                    title: self.window_title(&session, window),
                    active: is_active,
                    status,
                    muted: self.muted.borrow().contains(&window.window_id),
                    icons,
                    icon_color: settings.tab_icon_color.clone(),
                    fill: settings.tabs_fill,
                    preview_block: window.focused_block_id.clone(),
                },
            ));
        }
        self.show_tabs(&tabs);
    }

    fn show_tabs(self: &Rc<Self>, wanted: &[(TabKey, TabInfo)]) {
        let kept = rows::sync(
            self.tab_buttons.take(),
            wanted,
            |tab, (key, _)| tab.key.is_same(key),
            |(key, _)| self.tab_button(key),
            |tab, index| {
                let before = index.checked_sub(1).and_then(|index| self.tab_widget(index));
                self.tabs.insert_child_after(&tab.item, before.as_ref());
            },
            |tab| {
                self.close_menu_of(&tab.item);
                self.tabs.remove(&tab.item);
            },
        );
        for (tab, (_, info)) in kept.iter().zip(wanted) {
            tab.show(info);
        }
        self.tab_buttons.replace(kept);
        // A new active tab or a new number of tabs moves the tray, also when
        // a person scrolled it away from the active tab.
        let active = wanted
            .iter()
            .find(|(_, info)| info.active)
            .map(|(key, _)| (key.window_id.clone(), wanted.len()));
        if self.revealed_tab.replace(active.clone()) != active {
            self.reveal_active_tab();
        }
    }

    /// The active tab's place in the tray's view, as it was last laid out.
    fn active_tab_place(&self) -> Option<(f64, f64)> {
        let tabs = self.tab_buttons.borrow();
        let active = tabs
            .iter()
            .find(|tab| tab.info.borrow().as_ref().is_some_and(|info| info.active))?;
        let bounds = active.item.compute_bounds(&self.tab_scroller)?;
        Some((f64::from(bounds.x()), f64::from(bounds.width())))
    }

    /// Scrolls the tray so that the active tab shows, and keeps it in view
    /// until a person scrolls it away.
    fn reveal_active_tab(self: &Rc<Self>) {
        self.tray_follows.set(true);
        let weak = Rc::downgrade(self);
        let laid_out = Cell::new(false);
        self.tabs.add_tick_callback(move |_, _| {
            // The first call comes before the frame's layout, so a new tab
            // has no place yet.
            if !laid_out.replace(true) {
                return glib::ControlFlow::Continue;
            }
            if let Some(app) = weak.upgrade()
                && app.tray_follows.get()
                && let Some((x, width)) = app.active_tab_place()
            {
                let adjustment = app.tab_scroller.hadjustment();
                let start = adjustment.value() + x;
                adjustment.clamp_page(start, start + width);
            }
            glib::ControlFlow::Break
        });
    }

    /// Makes a tab of the toolbar, and says what clicks on it do.
    fn tab_button(self: &Rc<Self>, key: &TabKey) -> TabButton {
        let tab = TabButton::new(key.clone());
        self.add_tab_preview(&tab);
        let weak = Rc::downgrade(self);
        tab.button.connect_clicked({
            let (weak, window_id) = (weak.clone(), key.window_id.clone());
            move |_| {
                if let Some(app) = weak.upgrade() {
                    app.focus_tab(&window_id);
                    app.focus_terminal();
                }
            }
        });
        tab.close.connect_clicked({
            let (weak, window_id) = (weak.clone(), key.window_id.clone());
            move |_| {
                if let Some(app) = weak.upgrade() {
                    app.close_tab(Some(&window_id));
                }
            }
        });
        crate::menus::on_right_click(&tab.item, {
            let (weak, key) = (weak.clone(), key.clone());
            move |item, x, y| {
                if let Some(app) = weak.upgrade() {
                    let menu = app.tab_menu(&key.host, &key.session_id, &key.window_id, false);
                    app.show_menu(item, x, y, menu);
                }
            }
        });
        rows::on_middle_click(&tab.item, {
            let window_id = key.window_id.clone();
            move || {
                if let Some(app) = weak.upgrade() {
                    app.close_tab(Some(&window_id));
                }
            }
        });
        tab
    }

    /// Shows the tab's title and the end of its focused pane's text when
    /// the pointer rests on it.
    fn add_tab_preview(self: &Rc<Self>, tab: &TabButton) {
        tab.item.set_has_tooltip(true);
        let weak = Rc::downgrade(self);
        let info = tab.info.clone();
        tab.item.connect_query_tooltip(move |_, _, _, _, tooltip| {
            let (Some(app), Some(info)) = (weak.upgrade(), info.borrow().clone()) else {
                return false;
            };
            let message = info.status.map(|status| status.message).unwrap_or_default();
            let preview = info
                .preview_block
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
            let heading = gtk::Label::new(Some(&info.title));
            heading.add_css_class("heading");
            heading.set_xalign(0.0);
            content.append(&heading);
            // What the tab's program says it is doing or waiting for.
            if !message.is_empty() {
                let says = gtk::Label::new(Some(&message));
                says.set_xalign(0.0);
                says.set_wrap(true);
                says.set_max_width_chars(60);
                content.append(&says);
            }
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
        // A zoomed pane has no other to go beside.
        let tiles = placed.iter().filter(|_| zoomed.is_none()).map(|(block_id, rect)| Tile {
            block_id: block_id.clone(),
            rect: *rect,
            layer_id: window
                .layers
                .iter()
                .filter(|layer| layer.is_floating())
                .find(|layer| layer.blocks.iter().any(|block| block.block_id == *block_id))
                .map(|layer| layer.layer_id.clone()),
        });

        // Drop the panes of blocks that are gone from the session.
        let alive: Vec<&str> = session
            .view
            .windows
            .iter()
            .flat_map(WindowView::blocks)
            .map(|block| block.block_id.as_str())
            .collect();
        self.layout.set_tiles(tiles.collect(), &alive);
        self.panes
            .borrow_mut()
            .retain(|block_id, _| alive.contains(&block_id.as_str()));

        // A tab whose panes changed in number gets even panes again, when
        // the settings ask for that.
        let count = placed.len();
        let previous = self.pane_counts.borrow_mut().insert(window.window_id.clone(), count);
        let rebalance = self.settings.borrow().autobalance
            && zoomed.is_none()
            && self.window.is_active()
            && previous.is_some_and(|previous| previous != count && count > 1);

        let focused = window.focused_block_id.clone();
        let prefer_generated = self.settings.borrow().prefer_generated_titles;
        let mut widgets = Vec::with_capacity(placed.len());
        for (block_id, rect) in &placed {
            let pane = self.pane(&host, &session_id, block_id);
            let meta = session.blocks.get(block_id);
            let process = meta
                .map(|meta| meta.process.as_str())
                .filter(|process| !process.is_empty());
            let title = meta.map(|meta| meta.title.as_str()).filter(|title| !title.is_empty());
            pane.set_icon(program_icon(process.unwrap_or_default()));
            let path = meta.map(|meta| display_path(&meta.pwd)).unwrap_or_default();
            match title.filter(|_| !prefer_generated) {
                // The title a program set stands for the program and where
                // it runs.
                Some(title) => pane.set_title(title, ""),
                None => pane.set_title(process.or(title).unwrap_or("shell"), &path),
            }
            pane.set_focused(focused.as_deref() == Some(block_id.as_str()));
            pane.set_floating(floating.contains(block_id));
            widgets.push(Place {
                widget: pane.root.clone().upcast(),
                rect: *rect,
                floating: floating.contains(block_id),
            });
        }
        let shown = (window.window_id.clone(), zoomed.is_some());
        let change = match self.shown_tab.replace(Some(shown.clone())) {
            Some((tab, was_zoomed)) if tab == shown.0 => {
                if was_zoomed == shown.1 {
                    motion::Change::Panes
                } else {
                    motion::Change::Zoom
                }
            }
            _ => motion::Change::Cut,
        };
        self.layout.set_panes(widgets, change);
        self.stack.set_visible_child_name("panes");
        drop(session);
        if rebalance {
            self.run("pane.balance", &Value::Null);
        }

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
            key_sent: Box::new({
                let pane = Rc::downgrade(&pane);
                move || {
                    if let Some(pane) = pane.upgrade() {
                        pane.wait_for_echo();
                    }
                }
            }),
            resize: Box::new(resize),
            owns: Box::new({
                let (host, session_id, block_id) = (host.clone(), session_id.to_owned(), block_id.to_owned());
                move || {
                    let client_id = host.client_id();
                    let session = host.session(&session_id);
                    client_id.is_some()
                        && session.is_some_and(|session| {
                            let mut blocks = session.view.windows.iter().flat_map(WindowView::blocks);
                            blocks.any(|block| block.block_id == block_id && block.owner == client_id)
                        })
                }
            }),
            open_link: Box::new({
                let weak = weak.clone();
                move |link| {
                    if let Some(app) = weak.upgrade() {
                        app.open_link(&link);
                    }
                }
            }),
            context_menu: Box::new({
                let (weak, block_id, terminal) = (weak.clone(), block_id.to_owned(), pane.terminal.downgrade());
                move |x, y, link| {
                    if let (Some(app), Some(terminal)) = (weak.upgrade(), terminal.upgrade()) {
                        app.show_menu(&terminal, x, y, app.terminal_menu(&block_id, link));
                    }
                }
            }),
            drop_files: Box::new({
                let (weak, host, session_id, block_id) =
                    (weak.clone(), host.clone(), session_id.to_owned(), block_id.to_owned());
                move |paths| {
                    if let Some(app) = weak.upgrade() {
                        app.insert_files(&host, &session_id, &block_id, paths);
                    }
                }
            }),
        });
        crate::menus::on_right_click(pane.header(), {
            let (weak, block_id) = (weak.clone(), block_id.to_owned());
            move |header, x, y| {
                if let Some(app) = weak.upgrade() {
                    app.show_menu(header, x, y, app.pane_menu(&block_id));
                }
            }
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
            .or_else(|| panes.values().find(|pane| pane.is_focused() && self.is_on_screen(pane)))
            .cloned()
    }

    /// The pane on screen whose terminal has the keyboard focus, or else the
    /// pane that has the session's focus.
    pub(crate) fn keyboard_pane(&self) -> Option<Rc<Pane>> {
        let typing = self
            .panes
            .borrow()
            .values()
            .find(|pane| pane.terminal.has_focus() && self.is_on_screen(pane))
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
    pub(crate) fn active_mode(&self) -> Option<String> {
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
        if event.keyval() == gdk::Key::Escape && self.layout.cancel_pane_drag() {
            return glib::Propagation::Stop;
        }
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
        // Hints are for one key. The next key takes them away, or brings
        // the hints for what it leads to.
        self.hide_key_hints();
        // So does the palette, except for the key that toggles it.
        if self.palette.has_focus() {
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
                if self.settings.borrow().key_hints {
                    self.show_key_hints(mode.as_deref(), &pressed);
                }
                self.pending_keys.replace(pressed);
                glib::Propagation::Stop
            }
            Lookup::Run(binding) if binding.action == "client.key_hints.show" => {
                // The key asks what can follow the keys before it, and the
                // sequence goes on from there.
                let prefix = pressed[..pressed.len() - 1].to_vec();
                self.show_key_hints(mode.as_deref(), &prefix);
                self.pending_keys.replace(prefix);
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

    /// Lists the keys that can follow the keys pressed so far, in a card
    /// over the bottom of the window, until the next key.
    pub(crate) fn show_key_hints(&self, mode: Option<&str>, pressed: &[Spelling]) {
        const ROWS: usize = 8;
        const MOST: usize = ROWS * 3;
        let hints = self.keymap().hints(mode, pressed);
        self.hide_key_hints();
        if hints.is_empty() {
            return;
        }
        let prefix: Vec<String> = pressed
            .iter()
            .filter_map(Spelling::preferred)
            .map(keys::display_key)
            .collect();
        let heading = match (prefix.is_empty(), mode) {
            (false, _) => format!("{} …", prefix.join(" ")),
            (true, Some(mode)) => format!("Mode: {mode}"),
            (true, None) => "Key Sequences".to_owned(),
        };
        let title = gtk::Label::new(Some(&heading));
        title.add_css_class("key-hints-title");
        title.set_xalign(0.0);
        self.key_hints.append(&title);

        let grid = gtk::Grid::new();
        grid.set_column_spacing(10);
        grid.set_row_spacing(3);
        for (index, hint) in hints.iter().take(MOST).enumerate() {
            let (column, row) = ((index / ROWS) as i32 * 2, (index % ROWS) as i32);
            let key = gtk::Label::new(Some(&hint.keys));
            key.add_css_class("key-hints-key");
            key.set_xalign(1.0);
            let what = gtk::Label::new(Some(&hint.title));
            what.set_xalign(0.0);
            what.set_margin_end(14);
            what.set_ellipsize(pango::EllipsizeMode::End);
            what.set_max_width_chars(32);
            grid.attach(&key, column, row, 1, 1);
            grid.attach(&what, column + 1, row, 1, 1);
        }
        self.key_hints.append(&grid);
        if hints.len() > MOST {
            let more = gtk::Label::new(Some(&format!("and {} more", hints.len() - MOST)));
            more.add_css_class("dim-label");
            more.set_xalign(0.0);
            self.key_hints.append(&more);
        }
        self.shown_hints.replace(
            hints
                .iter()
                .map(|hint| format!("{} {}", hint.keys, hint.title))
                .collect(),
        );
        self.key_hints.set_visible(true);
    }

    fn hide_key_hints(&self) {
        if !self.key_hints.is_visible() {
            return;
        }
        self.key_hints.set_visible(false);
        self.shown_hints.borrow_mut().clear();
        while let Some(child) = self.key_hints.first_child() {
            self.key_hints.remove(&child);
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
        self.live_toasts.borrow_mut().push(toast.clone());
        let live = Rc::downgrade(&self.live_toasts);
        toast.connect_dismissed(move |gone| {
            if let Some(live) = live.upgrade() {
                live.borrow_mut().retain(|toast| toast != gone);
            }
        });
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
            PaneAction::Hover => {
                let follows = self.settings.borrow().focus_follows_mouse;
                let focused = self.focused_block.borrow().as_deref() == Some(block_id);
                // A list or a dialog over the panes keeps the focus.
                let covered = self.palette.is_open() || self.window.visible_dialog().is_some();
                if follows
                    && !focused
                    && !covered
                    && let Some((client, session_id)) = self.target()
                {
                    drop(client.request(
                        "session.focus_block",
                        json!({"session_id": session_id, "block_id": block_id}),
                    ));
                }
            }
            PaneAction::Pinch(spread) => {
                if !self.settings.borrow().use_gestures {
                    return;
                }
                let zoomed = self.selected().is_some_and(|(host, session_id)| {
                    host.session(&session_id).is_some_and(|session| {
                        session.active_window().is_some_and(|window| {
                            window.zoomed_block_id.is_some() || window.tiled_zoomed_block_id.is_some()
                        })
                    })
                });
                // Spreading zooms a pane that isn't, and pinching restores
                // one that is.
                if spread != zoomed {
                    self.pane_action(block_id, PaneAction::Zoom);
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

    /// Where a widget is in the window, without the shadow around it.
    fn bounds_in_window(&self, widget: &impl IsA<gtk::Widget>) -> Option<[f32; 4]> {
        let bounds = widget.compute_bounds(&self.window)?;
        Some([bounds.x(), bounds.y(), bounds.width(), bounds.height()])
    }

    /// Where the content of each tab of the toolbar ends, and where its
    /// close button starts, for tests.
    fn tab_ends(&self) -> Vec<[f32; 2]> {
        let tabs = self.tab_buttons.borrow();
        tabs.iter()
            .filter_map(|tab| {
                let content = tab.content.compute_bounds(&self.window)?;
                let close = tab.close.compute_bounds(&self.window)?;
                Some([content.x() + content.width(), close.x()])
            })
            .collect()
    }

    /// Where each tab row of the sidebar is, in the window, for tests.
    fn sidebar_tab_bounds(&self) -> Vec<Value> {
        if !self.split.shows_sidebar() {
            return Vec::new();
        }
        let (offset_x, offset_y) = self.window.surface_transform();
        let items = self.sidebar_items();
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
                                let status = self.tab_status(session, window);
                                json!({
                                    "window_id": window.window_id,
                                    "title": self.window_title(session, window),
                                    "active": session.view.active_window_id.as_deref() == Some(window.window_id.as_str()),
                                    "status": status.as_ref().map(|status| status.state),
                                    "status_kind": status.as_ref().map(|status| status.kind.clone()),
                                    "progress": status.as_ref().and_then(|status| status.progress),
                                    "message": status.as_ref().map(|status| status.message.clone()),
                                })
                            })
                            .collect();
                        json!({"session_id": session.id, "label": session.label, "tabs": tabs})
                    })
                    .collect();
                json!({
                    "label": host.label(),
                    "icon": host.icon(),
                    "tunnel": host.tunnel_kind(),
                    "local": host.is_local(),
                    "keymap_problems": host.keymap_problems(),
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
                let frames = pane.terminal.frames();
                json!({
                    "frames": {
                        "misfit": frames.misfit,
                        "glide": frames.glide,
                        "trail": frames.trail,
                        "flash": frames.flash,
                        "shaped": frames.shaped,
                    },
                    "bounds": bounds,
                    "cell_width": cell_width,
                    "cell_height": cell_height,
                    "at_bottom": pane.terminal.at_bottom(),
                    "first_row": pane.terminal.first_row(),
                    "find_status": pane.find_status(),
                    "block_id": pane.block_id,
                    "focused": pane.is_focused(),
                    "has_keyboard_focus": pane.terminal.has_focus(),
                    "on_screen": self.is_on_screen(pane),
                    "shown": self.layout.shown_rect(pane.root.upcast_ref()),
                    "columns": grid.map(|(columns, _)| columns),
                    "rows": grid.map(|(_, rows)| rows),
                    "finding": pane.is_finding(),
                    "floating": pane.is_floating(),
                    "copy_mode": pane.terminal.copy_mode_state(),
                    "preedit": pane.terminal.preedit(),
                    "im_cursor": pane.terminal.im_cursor(),
                    "header_icon": pane.icon_name(),
                    "header": pane.header_visible(),
                    "exited": pane.exited_text(),
                    "padding": [pane.terminal.options().padding_x, pane.terminal.options().padding_y],
                    "selection": pane.terminal.selection_text(),
                    "text": pane.terminal.text(),
                })
            })
            .collect();
        let settings = self.settings.borrow();
        // Each setting that has an action, as its row in Settings reads.
        let setting_values: serde_json::Map<String, Value> = crate::settings::DEFS
            .iter()
            .filter(|def| !def.name.is_empty())
            .map(|def| (def.name.to_owned(), Value::String(def.describe(&settings))))
            .collect();
        let mut state = json!({
            "settings": setting_values,
            "hosts": hosts,
            "selection": selection.as_ref().map(|selection| json!({
                "host": selection.host.label(),
                "session_id": selection.session_id,
            })),
            "panes": panes,
            "palette_open": self.palette.is_open(),
            "dialog_open": self.window.visible_dialog().is_some(),
            "sidebar": self.split.shows_sidebar(),
            "sidebar_side": if self.split.sidebar_position() == gtk::PackType::End { "right" } else { "left" },
            "toolbar": {
                "below": *self.applied_layout.borrow() == "below",
                "shown": self.content_view.reveals_top_bars(),
                "tabs": self.tab_scroller.compute_bounds(&self.window).map(|bounds| {
                    [bounds.x() + self.window.surface_transform().0 as f32, bounds.width()]
                }),
                "tab_ends": self.tab_ends(),
                "tabs_width": self.tabs.ancestor(gtk::ScrolledWindow::static_type()).map(|tabs| tabs.width()),
                "session_tooltip": self.session_button.tooltip_text().map(|text| text.to_string()),
                "title": self.bounds_in_window(&self.title),
                "session_name": self.bounds_in_window(&self.session_label),
                "session_host": self.bounds_in_window(&self.host_label),
                "host_state": self.host_state_label.text().to_string(),
                "host_state_shortened": self.host_state_label.layout().is_ellipsized(),
                "bounds": self.bounds_in_window(&self.header),
            },
            // Where the window's content starts on its surface, which is
            // larger by the shadow around the window.
            "surface_offset": [self.window.surface_transform().0, self.window.surface_transform().1],
            "pane_gap": self.layout.gap(),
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
            "palette_query": self.palette.query(),
            "palette_checked": self.palette.checked_titles(),
            "key_hints": *self.shown_hints.borrow(),
            "opened_links": *self.opened_links.borrow(),
            "sounds": crate::sound::played(),
            "palette_footer": self.palette.footer_text(),
            "menu": self.open_menu.borrow().as_ref().map(crate::menus::OpenMenu::labels).unwrap_or_default(),
            "sidebar_activity": self.sidebar_activity.get(),
            "sidebar_rows": self.sidebar_rows(),
            "muted": self.muted.borrow().iter().cloned().collect::<Vec<_>>(),
            "unread": self.unread.borrow().iter().cloned().collect::<Vec<_>>(),
            "last_toast": *self.last_toast.borrow(),
            "remote_control": settings.remote_control,
            "scale": self.window.scale_factor(),
        });
        // The macro can't take one more line above.
        state["toasts"] = self
            .live_toasts
            .borrow()
            .iter()
            .map(|toast| toast.title().map(String::from).unwrap_or_default())
            .collect();
        state["pane_over"] = self.pane_over_state();
        state["panes_moving"] = json!(self.layout.is_moving());
        state["panes_leaving"] = json!(self.layout.leaving());
        state["dialog_title"] = json!(self.window.visible_dialog().map(|dialog| dialog.title().to_string()));
        state["dialog_text"] = json!(
            self.window
                .visible_dialog()
                .and_downcast::<adw::AlertDialog>()
                .map(|dialog| [
                    dialog.heading().unwrap_or_default().to_string(),
                    dialog.body().to_string()
                ])
        );
        state["switches"] = crate::preferences::switches_state(self);
        state["shortcut_rows"] = crate::preferences::shortcut_rows_state(self);
        let place = |widget: &gtk::Widget| {
            let bounds = widget.compute_bounds(&self.window)?;
            Some([bounds.x(), bounds.y(), bounds.width(), bounds.height()])
        };
        let (offset_x, offset_y) = self.window.surface_transform();
        state["sidebar_bounds"] = json!(self.split.sidebar().and_then(|sidebar| {
            let [x, y, width, height] = place(&sidebar)?.map(f64::from);
            Some([x + offset_x, y + offset_y, width, height])
        }));
        state["pane_drop"] = json!(self.layout.drop_rect());
        state["sidebar_filter_bounds"] = json!(place(self.sidebar_filter.upcast_ref()));
        state["palette_bounds"] = json!(place(self.palette.card()));
        // The buttons that the palette hangs from.
        let buttons = [&self.palette.button, &self.session_button, &self.activity_button];
        state["toolbar"]["menu_buttons"] = json!(buttons.map(|button| place(button.upcast_ref())));
        state["tabs_cut"] = json!(
            self.tab_buttons
                .borrow()
                .iter()
                .map(TabButton::is_cut)
                .collect::<Vec<_>>()
        );
        state["collapsed_hosts"] = json!(self.collapsed_hosts.borrow().iter().cloned().collect::<Vec<_>>());
        state["menu_checked"] = json!(
            self.open_menu
                .borrow()
                .as_ref()
                .map(crate::menus::OpenMenu::checked)
                .unwrap_or_default()
        );
        state["menu_disabled"] = json!(
            self.open_menu
                .borrow()
                .as_ref()
                .map(crate::menus::OpenMenu::disabled)
                .unwrap_or_default()
        );
        state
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
        // The server gives the program one step for each event, however
        // large its delta is.
        Input::Wheel {
            across,
            down,
            column,
            row,
            mods,
        } => event(
            "wheel",
            json!({
                "delta_x": across,
                "delta_y": down,
                "delta_mode": 1,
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

/// How far from the sidebar's edge the pointer can take it, in pixels. It is
/// less in the sidebar, where the list has its scrollbar.
const EDGE_INSIDE: f64 = 3.0;
const EDGE_OUTSIDE: f64 = 8.0;

/// A drag of the sidebar's edge.
struct EdgeDrag {
    /// How wide the sidebar was, in pixels.
    width: f64,
    /// The widget under the pointer when the drag began, and its cursor.
    pressed: gtk::Widget,
    cursor: Option<gtk::gdk::Cursor>,
}

/// Which hosts the sidebar leaves out.
#[derive(Clone, Debug, Default)]
struct HostFilter {
    /// Whether only connected hosts show.
    online_only: bool,
    /// The hosts that don't show, by their labels.
    hidden: std::collections::HashSet<String>,
}

/// How much of a pane a tab's preview shows.
const TAB_PREVIEW_LINES: usize = 12;
const TAB_PREVIEW_COLUMNS: usize = 80;

/// The icon for a tab or pane, from the program in front.
/// The names that Rex for Mac gives the icons of hosts, each with what
/// Edit Host calls it. The list of hosts keeps a name, so that every client
/// shows the same kind of machine.
pub(crate) const HOST_ICONS: &[(&str, &str)] = &[
    ("globe", "Network"),
    ("server.rack", "Server"),
    ("cloud", "Cloud"),
    ("macbook", "Laptop"),
    ("macmini", "Mac mini"),
    ("macstudio", "Mac Studio"),
    ("desktopcomputer", "Desktop"),
];

/// The icon of this desktop for a host's icon in the list.
pub(crate) fn host_icon(name: &str) -> &'static str {
    match name {
        "globe" => "network-workgroup-symbolic",
        "server.rack" => "network-server-symbolic",
        "cloud" => "weather-overcast-symbolic",
        _ => "computer-symbolic",
    }
}

pub(crate) fn program_icon(process: &str) -> &'static str {
    let name = process.rsplit('/').next().unwrap_or(process).trim_start_matches('-');
    // A versioned name such as python3.13 counts as its program.
    let name = name.trim_end_matches(|character: char| character.is_ascii_digit() || character == '.');
    match name {
        "vim" | "nvim" | "vi" | "nano" | "emacs" | "emacsclient" | "hx" | "helix" | "micro" | "kak" | "ed" | "joe"
        | "ne" | "code" | "zed" => "document-edit-symbolic",
        "ssh" | "mosh" | "mosh-client" | "et" | "telnet" | "sftp" | "scp" | "rsync" | "rex" | "tailscale" | "nc"
        | "ncat" | "socat" => "network-server-symbolic",
        "curl" | "wget" | "http" | "https" | "xh" | "ping" | "dig" | "nslookup" | "traceroute" | "mtr" | "nmap"
        | "w3m" | "lynx" | "caddy" | "nginx" => "rex-globe-symbolic",
        "top" | "htop" | "btop" | "btm" | "atop" | "glances" | "iotop" | "nvtop" | "watch" | "vmstat" | "iostat"
        | "dmesg" | "journalctl" | "strace" | "perf" => "utilities-system-monitor-symbolic",
        "less" | "more" | "man" | "bat" | "most" | "cat" | "tail" | "head" | "glow" | "mdcat" | "info" => {
            "x-office-document-symbolic"
        }
        "git" | "lazygit" | "tig" | "gitui" | "gh" | "glab" | "jj" | "hg" | "svn" | "delta" => "rex-git-symbolic",
        "claude" | "codex" | "aider" | "opencode" | "gemini" | "copilot" | "cursor-agent" | "goose" | "amp" | "pi"
        | "crush" | "qwen" | "ollama" | "llm" => "rex-agent-symbolic",
        "docker" | "podman" | "kubectl" | "k9s" | "helm" | "nerdctl" | "docker-compose" | "toolbox" | "distrobox"
        | "flatpak" | "dnf" | "apt" | "apt-get" | "pacman" | "apk" | "brew" | "nix" | "rpm" | "dpkg" | "zypper"
        | "snap" | "pip" | "pipx" | "uv" | "gem" => "package-x-generic-symbolic",
        "python" | "ipython" | "node" | "ruby" | "irb" | "pry" | "ghci" | "lua" | "luajit" | "deno" | "bun" | "php"
        | "perl" | "R" | "julia" | "iex" | "erl" | "clj" | "scala" | "jshell" | "racket" | "guile" | "sbcl"
        | "ocaml" | "utop" | "swift" | "bc" | "gdb" | "lldb" | "pdb" => "rex-repl-symbolic",
        "psql" | "sqlite" | "mysql" | "mariadb" | "redis-cli" | "mongosh" | "duckdb" | "clickhouse" | "pgcli"
        | "litecli" | "usql" => "rex-database-symbolic",
        "make" | "cargo" | "rustc" | "npm" | "npx" | "pnpm" | "yarn" | "go" | "gradle" | "mvn" | "ninja" | "cmake"
        | "meson" | "bazel" | "buck" | "just" | "gcc" | "cc" | "clang" | "zig" | "tsc" | "vite" | "webpack"
        | "esbuild" | "turbo" | "nx" | "dotnet" | "javac" | "ant" | "sbt" | "mix" | "rake" | "pytest" | "jest"
        | "vitest" | "terraform" | "tofu" | "ansible" | "ansible-playbook" | "pulumi" => "rex-build-symbolic",
        "ls" | "eza" | "lsd" | "tree" | "fd" | "find" | "ranger" | "nnn" | "lf" | "yazi" | "mc" | "broot" | "du"
        | "ncdu" | "df" => "folder-symbolic",
        "rg" | "grep" | "ag" | "ack" | "fzf" | "sk" | "jq" | "yq" | "awk" | "sed" => "system-search-symbolic",
        "tmux" | "screen" | "zellij" | "byobu" => "rex-session-symbolic",
        "sleep" | "at" | "cron" | "crontab" | "timeout" | "caffeinate" => "document-open-recent-symbolic",
        "sudo" | "su" | "doas" | "pass" | "gpg" | "age" | "ssh-add" | "ssh-keygen" | "op" | "bw" => {
            "dialog-password-symbolic"
        }
        _ => "utilities-terminal-symbolic",
    }
}

/// A class for the color of a program's icon.
pub(crate) fn program_color(icon: &str) -> &'static str {
    match icon {
        "rex-agent-symbolic" => "tint-magenta",
        "rex-git-symbolic" | "rex-build-symbolic" => "tint-yellow",
        "rex-repl-symbolic" | "document-edit-symbolic" => "tint-blue",
        "network-server-symbolic" | "package-x-generic-symbolic" => "tint-cyan",
        "utilities-system-monitor-symbolic" | "dialog-password-symbolic" => "tint-red",
        "rex-globe-symbolic" | "rex-database-symbolic" => "tint-cyan",
        "folder-symbolic" | "system-search-symbolic" | "x-office-document-symbolic" => "tint-blue",
        "rex-session-symbolic" | "document-open-recent-symbolic" => "tint-yellow",
        _ => "tint-green",
    }
}

/// What a tab shows about its programs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TabStatus {
    /// `working`, `blocked`, `error`, `done`, or `unread`.
    pub state: &'static str,
    /// What a blocked program waits for, if it said.
    pub kind: String,
    /// How far along the work is, from 0 to 100.
    pub progress: Option<u8>,
    /// What the program says about it, in one line.
    pub message: String,
}

/// The mark a tab shows for its status: a spinner or a pie for work, a
/// symbol for a program that waits, failed, or finished, and a dot for a
/// tab to look at later.
pub(crate) fn status_indicator(status: &TabStatus, active: bool) -> gtk::Widget {
    let widget: gtk::Widget = match (status.state, status.progress) {
        ("working", Some(progress)) => progress_pie(progress).upcast(),
        // A program at work shows a spinner, as on the Mac.
        ("working", None) if !active => {
            let spinner = adw::Spinner::new();
            spinner.add_css_class("tab-spinner");
            spinner.upcast()
        }
        ("blocked" | "error" | "done", _) => {
            let icon = match (status.state, status.kind.as_str()) {
                ("blocked", "question") => "dialog-question-symbolic",
                ("blocked", "auth") => "dialog-password-symbolic",
                ("blocked", _) => "dialog-warning-symbolic",
                ("error", _) => "dialog-error-symbolic",
                _ => "object-select-symbolic",
            };
            let image = gtk::Image::from_icon_name(icon);
            image.add_css_class("status-icon");
            image.add_css_class(status.state);
            image.upcast()
        }
        _ => {
            let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
            dot.add_css_class("status-dot");
            dot.add_css_class(status.state);
            dot.upcast()
        }
    };
    widget.set_valign(gtk::Align::Center);
    if !status.message.is_empty() {
        widget.set_tooltip_text(Some(&status.message));
    }
    widget
}

/// A small pie that fills as work goes on.
fn progress_pie(progress: u8) -> gtk::DrawingArea {
    let pie = gtk::DrawingArea::new();
    pie.add_css_class("status-pie");
    pie.set_content_width(12);
    pie.set_content_height(12);
    let part = f64::from(progress.min(100)) / 100.0;
    pie.set_draw_func(move |area, context, width, height| {
        let color = area.color();
        let (center_x, center_y) = (f64::from(width) / 2.0, f64::from(height) / 2.0);
        let radius = center_x.min(center_y) - 1.0;
        let start = -std::f64::consts::FRAC_PI_2;
        context.set_source_rgba(
            f64::from(color.red()),
            f64::from(color.green()),
            f64::from(color.blue()),
            f64::from(color.alpha()),
        );
        context.set_line_width(1.5);
        context.arc(center_x, center_y, radius, 0.0, std::f64::consts::TAU);
        let _ = context.stroke();
        context.move_to(center_x, center_y);
        context.arc(center_x, center_y, radius, start, start + part * std::f64::consts::TAU);
        context.close_path();
        let _ = context.fill();
    });
    pie
}

/// The desktop's monospace font, from GNOME's interface settings.
/// The local server's address: `$REX_SERVER` if set, else the default socket.
pub fn local_address() -> Option<Address> {
    Endpoint::local().map(Address::Direct)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_an_icon_for_a_program() {
        assert_eq!(program_icon("nvim"), "document-edit-symbolic");
        assert_eq!(program_icon("/usr/bin/git"), "rex-git-symbolic");
        // A login shell's name starts with a dash.
        assert_eq!(program_icon("-bash"), "utilities-terminal-symbolic");
        // A versioned name counts as its program.
        assert_eq!(program_icon("python3.13"), "rex-repl-symbolic");
        assert_eq!(program_icon("sqlite3"), "rex-database-symbolic");
        assert_eq!(program_icon("k9s"), "package-x-generic-symbolic");
        assert_eq!(program_icon(""), "utilities-terminal-symbolic");
        // Every icon has a color.
        assert_eq!(program_color("rex-agent-symbolic"), "tint-magenta");
        assert_eq!(program_color("utilities-terminal-symbolic"), "tint-green");
    }
}
