//! The menus that a right click opens: on a tab, a pane's header, a
//! terminal, and the rows of the sidebar.

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use rex_protocol::types::WindowView;
use serde_json::{Value, json};

use crate::app::App;
use crate::floating::layer_of;
use crate::host::{ConnectionState, Host};
use crate::settings::{self, Kind};

/// What a row of a menu does.
type Run = Rc<dyn Fn(&Rc<App>)>;

#[derive(Clone)]
struct Row {
    label: String,
    run: Run,
    /// A row that can't do anything now shows dimmed, so that the menu keeps
    /// its shape.
    enabled: bool,
    /// Whether a row that turns something on has a mark. Other rows have
    /// `None`.
    checked: Option<bool>,
}

#[derive(Clone)]
enum Entry {
    Row(Row),
    Submenu(String, Menu),
}

/// The menu that is open.
pub(crate) struct OpenMenu {
    rows: Vec<Row>,
    popover: gtk::PopoverMenu,
}

impl OpenMenu {
    /// The rows on screen, for tests. There are none if the menu's window
    /// went away. A row of a submenu has the submenu's name before its own.
    pub fn labels(&self) -> Vec<String> {
        self.labels_where(|_| true)
    }

    pub fn disabled(&self) -> Vec<String> {
        self.labels_where(|row| !row.enabled)
    }

    /// The rows with a mark.
    pub fn checked(&self) -> Vec<String> {
        self.labels_where(|row| row.checked == Some(true))
    }

    fn labels_where(&self, matches: impl Fn(&Row) -> bool) -> Vec<String> {
        if !self.popover.is_mapped() {
            return Vec::new();
        }
        self.rows
            .iter()
            .filter(|row| matches(row))
            .map(|row| row.label.clone())
            .collect()
    }
}

/// A menu: sections of rows, each a label and what it does, or a submenu.
#[derive(Clone, Default)]
pub(crate) struct Menu {
    sections: Vec<Vec<Entry>>,
}

impl Menu {
    pub fn new() -> Self {
        Self::default()
    }

    /// Starts a new section, which a line sets apart from the last.
    pub fn section(mut self) -> Self {
        self.sections.push(Vec::new());
        self
    }

    /// Adds a row that runs a closure.
    pub fn row(self, label: &str, run: impl Fn(&Rc<App>) + 'static) -> Self {
        self.row_enabled(true, label, run)
    }

    /// Adds a row that is dimmed unless a condition holds.
    pub fn row_enabled(self, enabled: bool, label: &str, run: impl Fn(&Rc<App>) + 'static) -> Self {
        self.entry(Entry::Row(Row {
            label: label.to_owned(),
            run: Rc::new(run),
            enabled,
            checked: None,
        }))
    }

    /// Adds a row with a mark when what it chooses is in effect.
    pub fn check(self, checked: bool, label: &str, run: impl Fn(&Rc<App>) + 'static) -> Self {
        self.entry(Entry::Row(Row {
            label: label.to_owned(),
            run: Rc::new(run),
            enabled: true,
            checked: Some(checked),
        }))
    }

    /// Adds a row for each value of a setting that is one of a few, or one
    /// row for a setting that is on or off. The names come from Settings.
    pub fn setting(mut self, app: &App, name: &str) -> Self {
        let Some(def) = settings::DEFS.iter().find(|def| def.name == name) else {
            return self;
        };
        let current = app.settings.borrow();
        let change = |value: Value| {
            let action = format!("client.setting.{name}");
            move |app: &Rc<App>| app.run(&action, &json!({"value": value}))
        };
        match &def.kind {
            Kind::Choice { choices, get, .. } => {
                let now = get(&current);
                for (value, label) in *choices {
                    self = self.check(now == *value, label, change(json!(value)));
                }
            }
            Kind::Bool { get, .. } => {
                let on = get(&current);
                self = self.check(on, def.title, change(json!(!on)));
            }
            Kind::Number { .. } | Kind::Text { .. } | Kind::Status(_) => {}
        }
        self
    }

    /// Adds a row that opens another menu, unless that menu has no rows.
    pub fn submenu(self, label: &str, menu: Menu) -> Self {
        if menu.rows().is_empty() {
            return self;
        }
        self.entry(Entry::Submenu(label.to_owned(), menu))
    }

    fn entry(mut self, entry: Entry) -> Self {
        match self.sections.last_mut() {
            Some(section) => section.push(entry),
            None => self.sections.push(vec![entry]),
        }
        self
    }

    /// Adds a row that runs one of the app's actions.
    pub fn action(self, label: &str, action: &'static str, args: Value) -> Self {
        self.row(label, move |app| app.run(action, &args))
    }

    /// Adds a row that runs one of the app's actions, dimmed unless a
    /// condition holds.
    pub fn action_enabled(self, enabled: bool, label: &str, action: &'static str) -> Self {
        self.row_enabled(enabled, label, move |app| app.run(action, &Value::Null))
    }

    /// Adds a row only when a condition holds.
    pub fn row_if(self, condition: bool, label: &str, run: impl Fn(&Rc<App>) + 'static) -> Self {
        if condition { self.row(label, run) } else { self }
    }

    fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        for entry in self.sections.iter().flatten() {
            match entry {
                Entry::Row(row) => rows.push(row.clone()),
                Entry::Submenu(label, menu) => rows.extend(menu.rows().into_iter().map(|row| Row {
                    label: format!("{label} › {}", row.label),
                    ..row
                })),
            }
        }
        rows
    }

    /// The menu as GTK takes it. Each row gets an action in `actions`.
    fn model(&self, app: &Rc<App>, actions: &gio::SimpleActionGroup) -> gio::Menu {
        let model = gio::Menu::new();
        for section in self.sections.iter().filter(|section| !section.is_empty()) {
            let part = gio::Menu::new();
            for entry in section {
                let row = match entry {
                    Entry::Row(row) => row,
                    Entry::Submenu(label, menu) => {
                        part.append_submenu(Some(label), &menu.model(app, actions));
                        continue;
                    }
                };
                let name = format!("row{}", actions.list_actions().len());
                let action = match row.checked {
                    Some(checked) => gio::SimpleAction::new_stateful(&name, None, &checked.to_variant()),
                    None => gio::SimpleAction::new(&name, None),
                };
                action.set_enabled(row.enabled);
                let (weak, run) = (Rc::downgrade(app), row.run.clone());
                action.connect_activate(move |_, _| {
                    if let Some(app) = weak.upgrade() {
                        run(&app);
                    }
                });
                actions.add_action(&action);
                part.append(Some(&row.label), Some(&format!("menu.{name}")));
            }
            model.append_section(None, &part);
        }
        model
    }
}

/// Calls `open` with a widget and the point of each right click on it.
pub(crate) fn on_right_click(widget: &impl IsA<gtk::Widget>, open: impl Fn(&gtk::Widget, f64, f64) + 'static) {
    let click = gtk::GestureClick::new();
    click.set_button(gdk::BUTTON_SECONDARY);
    click.connect_pressed(move |gesture, _, x, y| {
        gesture.set_state(gtk::EventSequenceState::Claimed);
        // The widget comes from the gesture, because a closure that held it
        // would keep it from ever going away.
        if let Some(widget) = gesture.widget() {
            open(&widget, x, y);
        }
    });
    widget.add_controller(click);
}

/// The link that Rex for Mac copies for a session. A session's ID already
/// starts with `session:`, and the link keeps that.
fn session_link(session_id: &str) -> String {
    format!("rex://session/{session_id}")
}

/// Resets a terminal, which the server does.
fn reset_terminal(block_id: &str) -> impl Fn(&Rc<App>) + 'static {
    let block_id = block_id.to_owned();
    move |app| {
        app.run_block_action("com.superlogical.terminal.reset", &Value::Null, "api", Some(&block_id));
    }
}

/// What the rows of a pane's menus depend on.
#[derive(Clone, Copy, Default)]
struct PanePlace {
    /// How many panes the tab has, and how many of them don't float.
    panes: usize,
    tiled: usize,
    floating: bool,
    zoomed: bool,
}

impl PanePlace {
    /// Adds the rows that float and zoom a pane.
    fn rows(self, menu: Menu) -> Menu {
        // The layout keeps a pane, for the others to dock beside.
        let can_float = if self.floating { self.tiled > 0 } else { self.tiled > 1 };
        let menu = menu.action_enabled(
            can_float,
            if self.floating { "Dock Pane" } else { "Float Pane" },
            "pane.float",
        );
        let menu = if self.floating {
            menu.action("Minimize Floating Pane", "pane.minimize_floating", Value::Null)
        } else {
            menu
        };
        menu.action_enabled(
            self.zoomed || self.panes > 1,
            if self.zoomed { "Restore Pane" } else { "Zoom Pane" },
            "pane.zoom",
        )
    }
}

impl App {
    /// Opens a menu at a point of a widget.
    pub(crate) fn show_menu(self: &Rc<Self>, parent: &impl IsA<gtk::Widget>, x: f64, y: f64, menu: Menu) {
        if menu.rows().is_empty() {
            return;
        }
        let popover = self.menu_popover(menu);
        popover.set_parent(parent);
        popover.set_halign(gtk::Align::Start);
        popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
        popover.connect_closed(|popover| {
            // The row's action runs after the menu closes, so let go of
            // the menu a moment later.
            let popover = popover.clone();
            glib::idle_add_local_once(move || {
                if popover.parent().is_some() {
                    popover.unparent();
                }
            });
        });
        popover.popup();
    }

    /// Makes the popover of a menu that is about to open.
    pub(crate) fn menu_popover(self: &Rc<Self>, menu: Menu) -> gtk::PopoverMenu {
        let rows = menu.rows();
        let actions = gio::SimpleActionGroup::new();
        let model = menu.model(self, &actions);

        let popover = gtk::PopoverMenu::from_model(Some(&model));
        popover.insert_action_group("menu", Some(&actions));
        popover.set_has_arrow(false);
        self.open_menu.replace(Some(OpenMenu {
            rows,
            popover: popover.clone(),
        }));
        let weak = Rc::downgrade(self);
        popover.connect_closed(move |popover| {
            if let Some(app) = weak.upgrade() {
                // Another menu can be open by now.
                let is_this = |menu: &mut OpenMenu| menu.popover == *popover;
                app.open_menu.borrow_mut().take_if(is_this);
                if !app.palette.is_open() && app.window.visible_dialog().is_none() {
                    app.focus_terminal();
                }
            }
        });
        popover
    }

    /// Closes the menu that is open on a widget, before the widget goes away.
    pub(crate) fn close_menu_of(&self, widget: &impl IsA<gtk::Widget>) {
        let popover = self.open_menu.borrow().as_ref().map(|menu| menu.popover.clone());
        if let Some(popover) = popover.filter(|popover| popover.is_ancestor(widget)) {
            popover.popdown();
            popover.unparent();
        }
    }

    /// Runs a row of the open menu by its label, as a click on it would.
    /// Tests use this, because a menu is a window of its own that their
    /// keys don't reach.
    pub(crate) fn activate_menu_row(self: &Rc<Self>, label: &str) {
        let Some(menu) = self.open_menu.take() else {
            return;
        };
        let run = menu
            .rows
            .iter()
            .find(|row| row.label == label && row.enabled)
            .map(|row| row.run.clone());
        menu.popover.popdown();
        if let Some(run) = run {
            run(self);
        }
    }

    /// The menu of a tab in the toolbar or the sidebar. The sidebar lists
    /// tabs from top to bottom, so the rows that move a tab say so there.
    pub(crate) fn tab_menu(
        self: &Rc<Self>,
        host: &Rc<Host>,
        session_id: &str,
        window_id: &str,
        in_sidebar: bool,
    ) -> Menu {
        let (backward, forward) = if in_sidebar {
            ("Move Tab Up", "Move Tab Down")
        } else {
            ("Move Tab Left", "Move Tab Right")
        };
        let (is_first, is_last) = host.session(session_id).map_or((false, false), |session| {
            let is_this = |window: Option<&WindowView>| window.is_some_and(|window| window.window_id == window_id);
            (
                is_this(session.view.windows.first()),
                is_this(session.view.windows.last()),
            )
        });
        let unread = self.unread.borrow().contains(window_id);
        let muted = self.muted.borrow().contains(window_id);
        let id = json!({"window_id": window_id});
        // The rows act on the tab that was clicked, so it comes forward.
        let show = {
            let (host, session_id, window_id) = (host.clone(), session_id.to_owned(), window_id.to_owned());
            move |app: &Rc<App>| {
                app.select(&host, &session_id);
                app.focus_tab(&window_id);
            }
        };
        let then = |action: &'static str, args: Value| {
            let show = show.clone();
            move |app: &Rc<App>| {
                show(app);
                // The server makes the tab the active one first.
                let (weak, args) = (Rc::downgrade(app), args.clone());
                glib::timeout_add_local_once(std::time::Duration::from_millis(120), move || {
                    if let Some(app) = weak.upgrade() {
                        app.run(action, &args);
                    }
                });
            }
        };
        let into_current = {
            let (host, session_id, window_id) = (host.clone(), session_id.to_owned(), window_id.to_owned());
            move |app: &Rc<App>| app.move_tab_into_current(&host, &session_id, &window_id)
        };
        // A tab can only go to a session on its own host.
        let mut sessions = Menu::new();
        for other in host.sessions().iter().filter(|other| other.id != session_id) {
            let (host, from, window_id, to) = (
                host.clone(),
                session_id.to_owned(),
                window_id.to_owned(),
                other.id.clone(),
            );
            sessions = sessions.row(&other.label, move |app| {
                app.move_tab_to(&host, &from, &window_id, &to);
            });
        }
        Menu::new()
            .row("Rename Tab…", then("client.tab.rename", Value::Null))
            .action(
                if muted { "Unmute Tab" } else { "Mute Tab" },
                "client.tab.mute",
                id.clone(),
            )
            .action(
                if unread { "Mark as Read" } else { "Mark as Unread" },
                "client.tab.unread",
                json!({"window_id": window_id, "unread": !unread}),
            )
            .section()
            .row_enabled(!is_first, backward, then("client.tab.move.backward", Value::Null))
            .row_enabled(!is_last, forward, then("client.tab.move.forward", Value::Null))
            .row_if(
                self.can_move_into_current(host, window_id),
                "Move into Current Tab",
                into_current,
            )
            .submenu("Move to Session", sessions)
            .row(
                "Move Tab to New Window",
                then("client.tab.move_to_new_window", id.clone()),
            )
            .section()
            .row("Close Tab", then("client.tab.close", id))
            .row("Close Other Tabs", then("client.tab.close_others", Value::Null))
    }

    /// The menu of a pane's header.
    pub(crate) fn pane_menu(self: &Rc<Self>, block_id: &str) -> Menu {
        let place = self.pane_place(block_id);
        // The rows act on the focused pane, so the clicked one takes it.
        self.focus_block(block_id);
        let menu = Menu::new()
            .action("Rename Pane…", "pane.rename", Value::Null)
            .row("Reset Terminal", reset_terminal(block_id))
            .section()
            .action_enabled(!place.zoomed, "Split Right", "pane.split.right")
            .action_enabled(!place.zoomed, "Split Down", "pane.split.down")
            .section();
        place
            .rows(menu)
            .action("Move Pane to New Tab", "pane.move_to_new_tab", Value::Null)
            .action("Copy Pane ID", "pane.copy_id", Value::Null)
            .section()
            .action("Close Pane", "pane.close", Value::Null)
            .action_enabled(place.panes > 1, "Close Other Panes", "pane.close_others")
    }

    /// The menu of a terminal, with rows for the link under the pointer.
    pub(crate) fn terminal_menu(self: &Rc<Self>, block_id: &str, link: Option<String>) -> Menu {
        let place = self.pane_place(block_id);
        self.focus_block(block_id);
        let has_selection = self
            .panes
            .borrow()
            .get(block_id)
            .is_some_and(|pane| pane.terminal.selection_text().is_some());
        let mut menu = Menu::new().action_enabled(has_selection, "Copy", "pane.copy");
        if let Some(link) = link {
            let copied = link.clone();
            menu = menu
                .row("Copy Link", move |app| app.window.clipboard().set_text(&copied))
                .row("Open Link", move |app| app.open_link(&link));
        }
        let menu = menu
            .action("Paste", "pane.paste", Value::Null)
            .action("Select All", "pane.select_all", Value::Null)
            .section()
            .action("Find…", "client.find.open", Value::Null)
            .action("Copy Mode", "pane.copy_mode.enter", Value::Null)
            .section()
            .action_enabled(!place.zoomed, "Split Right", "pane.split.right")
            .action_enabled(!place.zoomed, "Split Left", "pane.split.left")
            .action_enabled(!place.zoomed, "Split Down", "pane.split.down")
            .action_enabled(!place.zoomed, "Split Up", "pane.split.up");
        place
            .rows(menu)
            .section()
            .action("Close Pane", "pane.close", Value::Null)
            .row("Reset Terminal", reset_terminal(block_id))
    }

    /// Where a pane is in the tab on screen.
    fn pane_place(&self, block_id: &str) -> PanePlace {
        let Some((host, session_id)) = self.selected() else {
            return PanePlace::default();
        };
        let session = host.session(&session_id);
        let Some(window) = session.as_ref().and_then(|session| session.active_window()) else {
            return PanePlace::default();
        };
        let is_this = |zoomed: &Option<String>| zoomed.as_deref() == Some(block_id);
        PanePlace {
            panes: window.blocks().count(),
            tiled: window.tiled_layer().map_or(0, |layer| layer.blocks.len()),
            floating: layer_of(window, block_id).is_some(),
            zoomed: is_this(&window.zoomed_block_id) || is_this(&window.tiled_zoomed_block_id),
        }
    }

    /// The menu of a session in the sidebar.
    pub(crate) fn session_menu(self: &Rc<Self>, host: &Rc<Host>, session_id: &str) -> Menu {
        let collapsed = self.collapsed.borrow().contains(session_id);
        let on_session = |action: &'static str| {
            let (host, session_id) = (host.clone(), session_id.to_owned());
            move |app: &Rc<App>| {
                app.select(&host, &session_id);
                app.run(action, &Value::Null);
            }
        };
        let order: Vec<String> = host.sessions().iter().map(|session| session.id.clone()).collect();
        let place = order.iter().position(|id| id == session_id);
        let move_before = |before: Option<String>| {
            let (host, session_id) = (host.clone(), session_id.to_owned());
            move |app: &Rc<App>| app.move_session(&host, &session_id, before.clone())
        };
        let previous = place
            .and_then(|place| place.checked_sub(1))
            .map(|place| order[place].clone());
        let is_last = place.is_none_or(|place| place + 1 == order.len());
        let after_next = place.and_then(|place| order.get(place + 2).cloned());
        Menu::new()
            .row("New Tab in Session", on_session("client.tab.new"))
            .section()
            .row("Rename Session…", on_session("session.rename"))
            .row("Copy Session Link", {
                let link = session_link(session_id);
                move |app| {
                    app.window.clipboard().set_text(&link);
                    app.toast("Copied the session’s link");
                }
            })
            .action(
                if collapsed {
                    "Expand Session"
                } else {
                    "Collapse Session"
                },
                if collapsed {
                    "session.expand"
                } else {
                    "session.collapse"
                },
                json!({"session_id": session_id}),
            )
            .action(
                "Collapse Other Sessions",
                "session.collapse_others",
                json!({"session_id": session_id}),
            )
            .section()
            .row_enabled(previous.is_some(), "Move Session Up", move_before(previous))
            .row_enabled(!is_last, "Move Session Down", move_before(after_next))
            .section()
            .row("Close Session", on_session("session.close"))
    }

    /// The menu of a host in the sidebar.
    pub(crate) fn host_menu(self: &Rc<Self>, host: &Rc<Host>) -> Menu {
        let connected = host.state() == ConnectionState::Connected;
        let new_session = {
            let host = host.clone();
            move |app: &Rc<App>| app.new_session(&host, None)
        };
        if host.is_local() {
            return Menu::new().row_enabled(connected, "New Local Session", new_session);
        }
        let on_host = |run: fn(&Rc<App>, &Rc<Host>)| {
            let host = host.clone();
            move |app: &Rc<App>| run(app, &host)
        };
        let menu = if host.is_paused() {
            Menu::new()
                .row("Connect", on_host(|app, host| app.set_host_connected(host, true)))
                .section()
        } else {
            let failed = matches!(host.state(), ConnectionState::Disconnected(_));
            Menu::new()
                .row_if(
                    failed,
                    "Retry",
                    on_host(|app, host| {
                        // The app waits longer after each failure. A new
                        // connection tries at once.
                        host.stop();
                        app.set_host_connected(host, true);
                    }),
                )
                .section()
                .row_enabled(connected, "New Session on Host", new_session)
                .section()
                .row("Disconnect", on_host(|app, host| app.set_host_connected(host, false)))
        };
        menu.row("Edit Host…", on_host(crate::edit_host::show))
            .row("Remove Host…", on_host(|app, host| app.confirm_remove_host(host)))
    }

    /// The menu of the sidebar's plus button.
    pub(crate) fn add_menu(self: &Rc<Self>) -> Menu {
        let run = |action: &'static str| move |app: &Rc<App>| app.run(action, &Value::Null);
        Menu::new()
            .row("New Session", run("session.new"))
            .row("Add Remote Host…", run("client.host.add"))
    }

    /// The menu of the empty part of the toolbar and of the sidebar.
    pub(crate) fn window_menu(self: &Rc<Self>) -> Menu {
        let has_session = self.selected().is_some();
        let run = |action: &'static str| move |app: &Rc<App>| app.run(action, &Value::Null);
        let customize = Menu::new()
            .row("Change Theme…", run("client.theme.change"))
            .section()
            .submenu("Color Scheme", Menu::new().setting(self, "interface.appearance.scheme"))
            .submenu(
                "Toolbar Layout",
                Menu::new()
                    .setting(self, "interface.toolbar.layout")
                    .section()
                    .setting(self, "interface.toolbar.auto_hide_toolbar"),
            )
            .submenu(
                "Pane Style",
                Menu::new()
                    .setting(self, "interface.panes.density")
                    .section()
                    .submenu("Pane Headers", Menu::new().setting(self, "interface.panes.headers")),
            );
        // With the system's colors, the theme colors only text.
        let customize = if self.settings.borrow().system_colors {
            customize
        } else {
            customize.setting(self, "interface.appearance.tint")
        };
        Menu::new()
            .row_enabled(has_session, "New Tab", run("client.tab.new"))
            .section()
            .row_if(has_session, "Rename Session…", run("session.rename"))
            .row_if(has_session, "Close Session", run("session.close"))
            .section()
            .row("New Session", run("session.new"))
            .row("Add Remote Host…", run("client.host.add"))
            .section()
            .submenu("Customize View", customize)
    }

    /// Opens a menu on a right click on the empty part of the toolbar. The
    /// tabs and the buttons there keep their own clicks.
    pub(crate) fn add_toolbar_menu(self: &Rc<Self>, toolbar: &impl IsA<gtk::Widget>) {
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_SECONDARY);
        // Ahead of the header bar's window handle, which has the desktop's
        // window menu on this click.
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        let weak = Rc::downgrade(self);
        click.connect_pressed(move |gesture, _, x, y| {
            let (Some(app), Some(toolbar)) = (weak.upgrade(), gesture.widget()) else {
                return;
            };
            let on_button = toolbar.pick(x, y, gtk::PickFlags::DEFAULT).is_some_and(|widget| {
                widget.is::<gtk::Button>() || widget.ancestor(gtk::Button::static_type()).is_some()
            });
            if on_button {
                gesture.set_state(gtk::EventSequenceState::Denied);
                return;
            }
            gesture.set_state(gtk::EventSequenceState::Claimed);
            app.show_menu(&toolbar, x, y, app.window_menu());
        });
        toolbar.add_controller(click);
    }

    /// Gives a block the session's focus.
    pub(crate) fn focus_block(self: &Rc<Self>, block_id: &str) {
        if self.focused_block.borrow().as_deref() == Some(block_id) {
            return;
        }
        if let Some((client, session_id)) = self.target() {
            drop(client.request(
                "session.focus_block",
                json!({"session_id": session_id, "block_id": block_id}),
            ));
        }
    }
}
