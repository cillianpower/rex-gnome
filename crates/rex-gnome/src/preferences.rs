//! The Settings dialog: a list of sections beside the section's settings,
//! as in Rex for Mac.
//!
//! Most rows are made from the table in `settings.rs`. The lists below say
//! which settings each section shows.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use serde_json::{Value, json};

use crate::app::App;
use crate::desktop_keys::DesktopKeys;
use crate::host::{Address, ConnectionState};
use crate::keymap::Clash;
use crate::keys::Spelling;
use crate::settings::{self, Kind, Settings, StatusActivity};
use crate::theme;

/// One row of a section.
enum Entry {
    /// A setting, by its action's name after `client.setting.`, or by its
    /// group and key in the file for a setting without an action.
    Setting(&'static str),
    /// A row that is made by hand.
    Custom(fn(&Rc<App>, &adw::Dialog) -> gtk::Widget),
}

struct Group {
    title: &'static str,
    description: &'static str,
    entries: &'static [Entry],
}

struct Section {
    name: &'static str,
    title: &'static str,
    icon: &'static str,
    groups: &'static [Group],
    /// Adds what the lists can't describe, such as the hosts.
    more: Option<fn(&Rc<App>, &adw::Dialog, &adw::PreferencesPage)>,
}

use Entry::{Custom, Setting};

const SECTIONS: &[Section] = &[
    Section {
        name: "server",
        title: "Server",
        icon: "network-server-symbolic",
        groups: &[],
        more: Some(crate::server_settings::add),
    },
    Section {
        name: "general",
        title: "General",
        icon: "preferences-system-symbolic",
        groups: &[
            Group {
                title: "Client Info",
                description: "How this app appears to Rex servers and the rex command.",
                entries: &[Setting("general/client-label"), Setting("general/remote-control")],
            },
            Group {
                title: "Closing",
                description: "",
                entries: &[
                    Setting("interface.undo_close.confirm"),
                    Setting("general/undo-close-seconds"),
                ],
            },
        ],
        more: None,
    },
    Section {
        name: "hosts",
        title: "Remote Hosts",
        icon: "network-workgroup-symbolic",
        groups: &[Group {
            title: "SSH",
            description: "How ssh reaches hosts with an ssh:// address.",
            entries: &[
                Setting("remote_hosts.ssh.agent"),
                Setting("remote_hosts.ssh.custom_path"),
            ],
        }],
        more: Some(add_hosts),
    },
    Section {
        name: "interface",
        title: "Interface",
        icon: "applications-graphics-symbolic",
        groups: &[
            Group {
                title: "Appearance",
                description: "",
                entries: &[
                    Setting("interface.appearance.scheme"),
                    Setting("interface.appearance.tint"),
                    Setting("interface.appearance.system_colors"),
                ],
            },
            Group {
                title: "Toolbar",
                description: "",
                entries: &[
                    Setting("interface.toolbar.layout"),
                    Setting("interface.toolbar.size"),
                    Setting("interface.toolbar.auto_hide_toolbar"),
                ],
            },
            Group {
                title: "Tabs",
                description: "",
                entries: &[
                    Setting("interface.tabs.count"),
                    Setting("interface.tabs.color"),
                    Setting("interface.tab_behavior.fill"),
                    Setting("interface.tab_closing.last_tab"),
                ],
            },
            Group {
                title: "Panes",
                description: "",
                entries: &[
                    Setting("interface.panes.density"),
                    Setting("interface.panes.headers"),
                    Setting("interface.pane_padding.horizontal"),
                    Setting("interface.pane_padding.vertical"),
                    Setting("interface.pane_padding.color"),
                ],
            },
            Group {
                title: "Animation",
                description: "",
                entries: &[Setting("interface.animation.style")],
            },
            Group {
                title: "Active Pane",
                description: "",
                entries: &[
                    Setting("interface.active_panes.active_border"),
                    Setting("interface.active_panes.active_border_color"),
                    Setting("interface.active_panes.active_border_opacity"),
                    Setting("interface.active_panes.active_border_animation"),
                ],
            },
            Group {
                title: "Inactive Panes",
                description: "",
                entries: &[
                    Setting("interface.inactive_panes.content_opacity"),
                    Setting("interface.inactive_panes.surface_opacity"),
                ],
            },
            Group {
                title: "Splits and Focus",
                description: "",
                entries: &[
                    Setting("interface.splits_focus.autobalance"),
                    Setting("interface.splits_focus.focus_follows_mouse"),
                ],
            },
            Group {
                title: "Floating Panes",
                description: "",
                entries: &[Setting("panes/chip-corner")],
            },
            Group {
                title: "Window",
                description: "",
                entries: &[
                    Setting("interface.window.sidebar_text_size"),
                    Setting("interface.window.sidebar_swipe"),
                ],
            },
            Group {
                title: "Keyboard and Trackpad",
                description: "",
                entries: &[
                    Setting("interface/list-vim-keys"),
                    Setting("interface.keyboard_trackpad.use_gestures"),
                ],
            },
            Group {
                title: "Quick Terminal",
                description: "A window on the session named “quick”. Bind a desktop shortcut to “gapplication action io.github.grikomsn.RexGnome do \"'client.quick_terminal.toggle'\"” to show it from any app.",
                entries: &[
                    Setting("quick-terminal/host"),
                    Setting("quick-terminal/hide-on-blur"),
                    Setting("quick-terminal/width"),
                    Setting("quick-terminal/height"),
                ],
            },
        ],
        more: None,
    },
    Section {
        name: "themes",
        title: "Themes",
        icon: "preferences-color-symbolic",
        groups: &[
            Group {
                title: "Light Mode",
                description: "",
                entries: &[Custom(light_theme_row)],
            },
            Group {
                title: "Dark Mode",
                description: "",
                entries: &[Custom(dark_theme_row)],
            },
            Group {
                title: "Import Theme",
                description: "Rex also reads Ghostty themes from ~/.config/rex-gnome/themes and ~/.config/ghostty/themes.",
                entries: &[Custom(import_theme_row)],
            },
        ],
        more: None,
    },
    Section {
        name: "terminal",
        title: "Terminal",
        icon: "utilities-terminal-symbolic",
        groups: &[
            Group {
                title: "Typography",
                description: "",
                entries: &[
                    Custom(font_row),
                    Setting("terminal.typography.size"),
                    Setting("terminal.typography.line_height"),
                    Setting("terminal.advanced_fonts.character_spacing"),
                    Setting("terminal.advanced_fonts.ligatures"),
                    Setting("terminal.advanced_fonts.bold_italic"),
                    Setting("terminal.advanced_fonts.smoothing"),
                    Setting("terminal.advanced_fonts.fallback_fonts"),
                ],
            },
            Group {
                title: "Colors",
                description: "",
                entries: &[
                    Setting("terminal.colors.contrast"),
                    Setting("terminal.colors.palette"),
                    Setting("terminal.colors.bold_bright"),
                ],
            },
            Group {
                title: "Cursor",
                description: "Programs can choose their own cursor. These apply when they don’t.",
                entries: &[
                    Setting("terminal.cursor.style"),
                    Setting("terminal.cursor.blink"),
                    Setting("terminal.cursor.interval"),
                    Setting("terminal.cursor.force"),
                    Setting("terminal.cursor.smooth"),
                    Setting("terminal.cursor.shaders"),
                    Setting("terminal.cursor.shader"),
                ],
            },
            Group {
                title: "Keyboard",
                description: "",
                entries: &[Setting("terminal.keyboard.sequence_hints")],
            },
            Group {
                title: "Scrolling",
                description: "",
                entries: &[Setting("terminal.scrolling.smooth")],
            },
            Group {
                title: "Resizing",
                description: "",
                entries: &[Setting("terminal.resizing.smooth")],
            },
            Group {
                title: "Selection",
                description: "",
                entries: &[
                    Setting("terminal.selection.copy_on_select"),
                    Setting("terminal.selection.play_animation_on_copy"),
                    Setting("terminal.selection.foreground"),
                    Setting("terminal.selection.background"),
                    Setting("general/clipboard-write"),
                ],
            },
            Group {
                title: "Links",
                description: "",
                entries: &[Setting("terminal/open-links"), Setting("terminal.links.custom_schemes")],
            },
            Group {
                title: "Integrated Path Browser",
                description: "",
                entries: &[Setting("terminal.path_browser.recent_paths")],
            },
            Group {
                title: "Titles",
                description: "",
                entries: &[Setting("terminal.titles.prefer_generated")],
            },
            Group {
                title: "New Sessions",
                description: "",
                entries: &[
                    Setting("terminal.new_sessions.default_folder"),
                    Setting("terminal.shell.command"),
                ],
            },
        ],
        more: None,
    },
    Section {
        name: "shortcuts",
        title: "Shortcuts",
        icon: "preferences-desktop-keyboard-shortcuts-symbolic",
        groups: &[Group {
            title: "",
            description: "",
            entries: &[Setting("interface.keyboard_trackpad.super_shortcuts")],
        }],
        more: Some(add_shortcuts),
    },
    Section {
        name: "integrations",
        title: "Integrations",
        icon: "application-x-addon-symbolic",
        groups: &[Group {
            title: "Coding Agents",
            description: "Teach Claude Code, Codex, and other agents how to use Rex. This installs Rex’s skill and its session hooks with “rex skill setup”.",
            entries: &[Custom(agents_row)],
        }],
        more: None,
    },
    Section {
        name: "notifications",
        title: "Notifications",
        icon: "preferences-system-notifications-symbolic",
        groups: &[
            Group {
                title: "Program Activity",
                description: "What Rex does when a program reports its status. Muted tabs never notify.",
                entries: &[
                    Setting("notifications.activity.tab_activity"),
                    Setting("notifications.activity.idle_in_activity"),
                    Setting("general/activity-by-session"),
                    Setting("notifications.activity.system_notifications"),
                    Setting("notifications.activity.sounds"),
                    Setting("notifications.activity.sound_volume"),
                    Setting("notifications.activity.status_working"),
                    Setting("notifications.activity.status_blocked"),
                    Setting("notifications.activity.status_error"),
                    Setting("notifications.activity.status_done"),
                ],
            },
            Group {
                title: "Desktop Notifications",
                description: "",
                entries: &[Setting("notifications.macos.terminal_notifications")],
            },
        ],
        more: None,
    },
];

/// The setting an entry names.
fn find_setting(id: &str) -> Option<&'static settings::SettingDef> {
    match id.split_once('/') {
        Some((group, key)) => settings::find_key(group, key),
        None => settings::find(id),
    }
}

/// Changes the settings, saves them, and puts them into effect.
pub(crate) fn change(app: &Rc<App>, update: impl FnOnce(&mut Settings)) {
    update(&mut app.settings.borrow_mut());
    app.settings.borrow().save();
    app.apply_settings_everywhere();
}

/// Escapes text for a row's title, which reads Pango markup.
pub(crate) fn glib_escape(text: &str) -> String {
    glib::markup_escape_text(text).to_string()
}

/// Turns one part of what a status does on or off.
type SetPart = fn(&mut StatusActivity, bool);

/// The row for a setting, made for its kind.
fn setting_row(app: &Rc<App>, def: &'static settings::SettingDef) -> gtk::Widget {
    let row = make_setting_row(app, def);
    app.setting_rows.borrow_mut().push((def, row.downgrade()));
    row
}

/// A row for a setting, for as long as the Settings dialog shows it.
pub(crate) type SettingRow = (&'static settings::SettingDef, glib::WeakRef<gtk::Widget>);

/// Shows the settings that apply now in the rows that are open. A shortcut or
/// another window can change a setting too.
pub(crate) fn refresh_settings(app: &App) {
    app.setting_rows.borrow_mut().retain(|(_, row)| row.upgrade().is_some());
    // A row that changes puts its setting into effect, which comes back here.
    let rows: Vec<_> = app.setting_rows.borrow().iter().cloned().collect();
    for (def, row) in rows {
        let Some(row) = row.upgrade() else {
            continue;
        };
        let current = app.settings.borrow().clone();
        match &def.kind {
            Kind::Bool { get, .. } => {
                if let Some(row) = row.downcast_ref::<adw::SwitchRow>() {
                    row.set_active(get(&current));
                }
            }
            Kind::Choice { choices, get, .. } => {
                let value = get(&current);
                let position = choices.iter().position(|(choice, _)| *choice == value);
                if let (Some(row), Some(position)) = (row.downcast_ref::<adw::ComboRow>(), position) {
                    row.set_selected(position as u32);
                }
            }
            Kind::Number { get, .. } => {
                if let Some(row) = row.downcast_ref::<adw::SpinRow>() {
                    row.set_value(get(&current));
                }
            }
            // Text that a person writes must not change under them.
            Kind::Text { .. } | Kind::Status(_) => {}
        }
    }
}

/// The switches that Settings shows, for the state dump.
pub(crate) fn switches_state(app: &App) -> Value {
    app.setting_rows
        .borrow()
        .iter()
        .filter_map(|(def, row)| {
            let row = row.upgrade()?.downcast::<adw::SwitchRow>().ok()?;
            Some((def.name.to_owned(), Value::Bool(row.is_active())))
        })
        .collect::<serde_json::Map<_, _>>()
        .into()
}

fn make_setting_row(app: &Rc<App>, def: &'static settings::SettingDef) -> gtk::Widget {
    let current = app.settings.borrow().clone();
    let weak = Rc::downgrade(app);
    let title = glib_escape(def.title);
    let subtitle = glib_escape(def.description);
    match &def.kind {
        Kind::Bool { get, set } => {
            let row = adw::SwitchRow::builder()
                .title(title)
                .subtitle(subtitle)
                .active(get(&current))
                .build();
            let set = *set;
            row.connect_active_notify(move |row| {
                if let Some(app) = weak.upgrade() {
                    let active = row.is_active();
                    change(&app, |settings| set(settings, active));
                }
            });
            row.upcast()
        }
        Kind::Choice { choices, get, set } => {
            let labels: Vec<&str> = choices.iter().map(|(_, label)| *label).collect();
            let row = adw::ComboRow::builder()
                .title(title)
                .subtitle(subtitle)
                .model(&gtk::StringList::new(&labels))
                .build();
            let value = get(&current);
            if let Some(position) = choices.iter().position(|(choice, _)| *choice == value) {
                row.set_selected(position as u32);
            }
            let (choices, set) = (*choices, *set);
            row.connect_selected_notify(move |row| {
                if let (Some(app), Some((choice, _))) = (weak.upgrade(), choices.get(row.selected() as usize)) {
                    change(&app, |settings| set(settings, choice));
                }
            });
            row.upcast()
        }
        Kind::Number {
            range,
            step,
            digits,
            get,
            set,
        } => {
            let row = adw::SpinRow::with_range(range.0, range.1, *step);
            row.set_title(&title);
            row.set_subtitle(&subtitle);
            row.set_digits(*digits);
            row.set_value(get(&current));
            let set = *set;
            row.connect_value_notify(move |row| {
                if let Some(app) = weak.upgrade() {
                    let value = row.value();
                    change(&app, |settings| set(settings, value));
                }
            });
            row.upcast()
        }
        Kind::Text { get, set } => {
            let row = adw::EntryRow::builder()
                .title(title)
                .text(get(&current))
                .show_apply_button(true)
                .build();
            row.set_tooltip_text(Some(def.description));
            let set = *set;
            row.connect_apply(move |row| {
                if let Some(app) = weak.upgrade() {
                    let text = row.text().to_string();
                    change(&app, |settings| set(settings, &text));
                }
            });
            row.upcast()
        }
        Kind::Status(index) => {
            let index = *index;
            let row = adw::ExpanderRow::builder().title(title).subtitle(subtitle).build();
            let status = current.status[index];
            let parts: [(&str, bool, SetPart); 3] = [
                ("Show in Tabs", status.tabs, |status, on| status.tabs = on),
                ("Notify", status.notifications, |status, on| status.notifications = on),
                ("Play a Sound", status.sound, |status, on| status.sound = on),
            ];
            for (label, active, set) in parts {
                let part = adw::SwitchRow::builder().title(label).active(active).build();
                let weak = weak.clone();
                part.connect_active_notify(move |part| {
                    if let Some(app) = weak.upgrade() {
                        let active = part.is_active();
                        change(&app, |settings| set(&mut settings.status[index], active));
                    }
                });
                row.add_row(&part);
            }
            row.upcast()
        }
    }
}

fn theme_row(app: &Rc<App>, title: &str, dark: bool) -> gtk::Widget {
    let names: Vec<String> = theme::all().into_iter().map(|theme| theme.name).collect();
    let model = gtk::StringList::new(&names.iter().map(String::as_str).collect::<Vec<_>>());
    let row = adw::ComboRow::builder().title(title).model(&model).build();
    let current = {
        let settings = app.settings.borrow();
        if dark {
            settings.theme_dark.clone()
        } else {
            settings.theme_light.clone()
        }
    };
    if let Some(position) = names.iter().position(|name| *name == current) {
        row.set_selected(position as u32);
    }
    let weak = Rc::downgrade(app);
    row.connect_selected_notify(move |row| {
        if let (Some(app), Some(name)) = (weak.upgrade(), names.get(row.selected() as usize)) {
            let name = name.clone();
            change(&app, |settings| {
                if dark {
                    settings.theme_dark = name;
                } else {
                    settings.theme_light = name;
                }
            });
        }
    });
    row.upcast()
}

fn light_theme_row(app: &Rc<App>, _dialog: &adw::Dialog) -> gtk::Widget {
    theme_row(app, "Light Theme", false)
}

fn dark_theme_row(app: &Rc<App>, _dialog: &adw::Dialog) -> gtk::Widget {
    theme_row(app, "Dark Theme", true)
}

/// A row that closes the dialog and runs one of the app's actions.
fn action_row(app: &Rc<App>, dialog: &adw::Dialog, title: &str, action: &'static str) -> gtk::Widget {
    let row = adw::ButtonRow::builder().title(title).build();
    let weak = Rc::downgrade(app);
    row.connect_activated(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            // The action asks its own questions, so the dialog steps aside.
            dialog.close();
            if let Some(app) = weak.upgrade() {
                app.run(action, &Value::Null);
            }
        }
    ));
    row.upcast()
}

fn import_theme_row(app: &Rc<App>, dialog: &adw::Dialog) -> gtk::Widget {
    action_row(app, dialog, "Import Theme…", "client.theme.import")
}

fn agents_row(app: &Rc<App>, dialog: &adw::Dialog) -> gtk::Widget {
    action_row(app, dialog, "Integrate with Available Agents…", "client.agents.setup")
}

fn font_row(app: &Rc<App>, _dialog: &adw::Dialog) -> gtk::Widget {
    let font_button = gtk::FontDialogButton::new(Some(gtk::FontDialog::new()));
    font_button.set_valign(gtk::Align::Center);
    // With no font chosen, the button shows the desktop's, which is in use.
    font_button.set_font_desc(&app.settings.borrow().font_description());
    let weak = Rc::downgrade(app);
    font_button.connect_font_desc_notify(move |button| {
        if let (Some(app), Some(font)) = (weak.upgrade(), button.font_desc()) {
            change(&app, |settings| settings.font = font.to_string());
        }
    });
    let system_font = gtk::Button::builder()
        .icon_name("edit-undo-symbolic")
        .tooltip_text("Use the Desktop’s Monospace Font")
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    let weak = Rc::downgrade(app);
    system_font.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            change(&app, |settings| settings.font.clear());
        }
    });
    let row = adw::ActionRow::builder()
        .title("Terminal Font")
        .subtitle("The desktop’s monospace font, unless you choose one.")
        .build();
    row.add_suffix(&font_button);
    row.add_suffix(&system_font);
    row.upcast()
}

/// The hosts, and what can be done with them.
fn add_hosts(app: &Rc<App>, dialog: &adw::Dialog, page: &adw::PreferencesPage) {
    let group = adw::PreferencesGroup::builder()
        .title("Hosts")
        .description("The local server keeps this list, and every Rex client on this computer shares it.")
        .build();
    for host in app.hosts.borrow().iter() {
        let address = match &host.address {
            Address::Direct(endpoint) => endpoint.to_string(),
            // The address in use, of the ones the host name stands for.
            Address::Bare(candidates) => host
                .endpoint()
                .or_else(|| candidates.first().cloned())
                .map(|endpoint| endpoint.to_string())
                .unwrap_or_default(),
            Address::Ssh(target) => target.address(),
        };
        let state = match host.state() {
            ConnectionState::Connected => "Connected".to_owned(),
            ConnectionState::Connecting => "Connecting…".to_owned(),
            ConnectionState::Disconnected(_) if host.is_paused() => "Disconnected".to_owned(),
            ConnectionState::Disconnected(reason) => format!("Offline: {reason}"),
        };
        let row = adw::ActionRow::builder()
            .title(glib_escape(&host.label()))
            .subtitle(glib_escape(&format!("{address}\n{state}")))
            .build();
        row.add_prefix(&gtk::Image::from_icon_name(crate::app::host_icon(&host.icon())));
        if !host.is_local() {
            let edit = gtk::Button::from_icon_name("document-edit-symbolic");
            edit.set_tooltip_text(Some("Edit Host…"));
            edit.add_css_class("flat");
            edit.set_valign(gtk::Align::Center);
            edit.connect_clicked(glib::clone!(
                #[weak]
                app,
                #[weak]
                dialog,
                #[strong]
                host,
                move |_| {
                    dialog.close();
                    crate::edit_host::show(&app, &host);
                }
            ));
            row.add_suffix(&edit);
            let connected = !host.is_paused();
            let toggle = gtk::Button::with_label(if connected { "Disconnect" } else { "Connect" });
            toggle.add_css_class("flat");
            toggle.set_valign(gtk::Align::Center);
            let weak = Rc::downgrade(app);
            let host = host.clone();
            toggle.connect_clicked(glib::clone!(
                #[weak]
                dialog,
                move |_| {
                    if let Some(app) = weak.upgrade() {
                        app.set_host_connected(&host, !connected);
                    }
                    dialog.close();
                }
            ));
            row.add_suffix(&toggle);
        }
        group.add(&row);
    }
    page.add(&group);

    let actions = adw::PreferencesGroup::new();
    for (title, action) in [
        ("Add Remote Host…", "client.host.add"),
        ("Remove Host…", "client.host.remove"),
        ("Forward Port…", "client.host.forward_port"),
    ] {
        actions.add(&action_row(app, dialog, title, action));
    }
    page.add(&actions);
}

/// The parts of a row in the Shortcuts section that change with the key
/// bindings. The references are weak, so a row ends with its page.
pub(crate) struct ShortcutRow {
    action: &'static str,
    keys: glib::WeakRef<gtk::Label>,
    /// Says that the desktop takes the keys.
    taken: glib::WeakRef<gtk::Image>,
    reset: glib::WeakRef<gtk::Button>,
    record: glib::WeakRef<gtk::Button>,
}

/// Shows the keys that apply now in the Shortcuts section, if it is open.
pub(crate) fn refresh_shortcuts(app: &App) {
    let mut rows = app.shortcut_rows.borrow_mut();
    rows.retain(|row| row.keys.upgrade().is_some());
    if rows.is_empty() {
        return;
    }
    let keymap = app.keymap();
    let recorded = crate::shortcuts::load();
    let desktop = DesktopKeys::load();
    for row in rows.iter() {
        if let (Some(keys), Some(reset), Some(taken)) = (row.keys.upgrade(), row.reset.upgrade(), row.taken.upgrade()) {
            let shortcut = keymap.shortcut_for(row.action, &Value::Null);
            // The first key of a sequence is the one that has to get here.
            let taker = desktop.as_ref().filter(|desktop| {
                keymap
                    .keys_for(row.action, &Value::Null)
                    .and_then(|keys| keys.first())
                    .is_some_and(|key| desktop.takes(key))
            });
            taken.set_visible(taker.is_some());
            taken.set_tooltip_text(
                taker
                    .map(|desktop| format!("{} uses this key, so it does not reach this app", desktop.desktop))
                    .as_deref(),
            );
            keys.set_label(if shortcut.is_empty() { "None" } else { &shortcut });
            reset.set_visible(recorded.iter().any(|entry| entry.action == row.action));
        }
    }
}

/// The rows of the Shortcuts section, for the state dump: each action's
/// keys, and where its buttons are in the window.
pub(crate) fn shortcut_rows_state(app: &App) -> Value {
    let place = |button: Option<gtk::Button>| {
        let bounds = button.filter(gtk::Button::is_mapped)?.compute_bounds(&app.window)?;
        Some([bounds.x(), bounds.y(), bounds.width(), bounds.height()])
    };
    app.shortcut_rows
        .borrow()
        .iter()
        .filter_map(|row| {
            let state = json!({
                "keys": row.keys.upgrade()?.label().as_str(),
                "taken": row.taken.upgrade()?.is_visible(),
                "reset": place(row.reset.upgrade()),
                "change": place(row.record.upgrade()),
            });
            Some((row.action.to_owned(), state))
        })
        .collect::<serde_json::Map<_, _>>()
        .into()
}

/// The Shortcuts section: each action's keys, and a button to record new
/// ones.
fn add_shortcuts(app: &Rc<App>, dialog: &adw::Dialog, page: &adw::PreferencesPage) {
    let intro = adw::PreferencesGroup::builder()
        .description("Keys bound in ~/.config/rex/init.lua apply too. A key recorded here takes the place of the app’s own keys for the action.")
        .build();
    page.add(&intro);
    let mut rows = Vec::new();
    let mut groups: Vec<(&str, adw::PreferencesGroup)> = Vec::new();
    for action in crate::actions::all().filter(|action| action.in_palette) {
        let group = match groups.iter().find(|(category, _)| *category == action.category) {
            Some((_, group)) => group.clone(),
            None => {
                let group = adw::PreferencesGroup::builder().title(action.category).build();
                groups.push((action.category, group.clone()));
                group
            }
        };
        let row = adw::ActionRow::builder().title(glib_escape(action.title)).build();
        let label = gtk::Label::new(None);
        label.add_css_class("dim-label");
        label.add_css_class("monospace");
        label.set_valign(gtk::Align::Center);
        let taken = gtk::Image::from_icon_name("dialog-warning-symbolic");
        taken.add_css_class("warning");
        row.add_suffix(&taken);
        row.add_suffix(&label);
        let reset = gtk::Button::from_icon_name("edit-undo-symbolic");
        reset.add_css_class("flat");
        reset.set_valign(gtk::Align::Center);
        reset.set_tooltip_text(Some("Use the Default Keys"));
        row.add_suffix(&reset);
        let record = gtk::Button::with_label("Change");
        record.add_css_class("flat");
        record.set_valign(gtk::Align::Center);
        let name = action.name;
        let title = action.title;
        let weak = Rc::downgrade(app);
        reset.connect_clicked(glib::clone!(
            #[weak]
            record,
            move |_| {
                // The button hides, and would take the keyboard's place with it.
                record.grab_focus();
                crate::shortcuts::set(name, &Value::Null, "");
                if let Some(app) = weak.upgrade() {
                    app.reload_keymaps();
                }
            }
        ));
        let weak = Rc::downgrade(app);
        record.connect_clicked(glib::clone!(
            #[weak]
            dialog,
            move |_| {
                if let Some(app) = weak.upgrade() {
                    record_shortcut(&app, dialog.upcast_ref(), name, title);
                }
            }
        ));
        row.add_suffix(&record);
        group.add(&row);
        rows.push(ShortcutRow {
            action: name,
            keys: label.downgrade(),
            taken: taken.downgrade(),
            reset: reset.downgrade(),
            record: record.downgrade(),
        });
    }
    for (_, group) in groups {
        page.add(&group);
    }
    app.shortcut_rows.borrow_mut().extend(rows);
    refresh_shortcuts(app);
}

fn is_modifier(key: gtk::gdk::Key) -> bool {
    use gtk::gdk::Key;
    [
        Key::Shift_L,
        Key::Shift_R,
        Key::Control_L,
        Key::Control_R,
        Key::Alt_L,
        Key::Alt_R,
        Key::Super_L,
        Key::Super_R,
        Key::Meta_L,
        Key::Meta_R,
        Key::ISO_Level3_Shift,
        Key::Caps_Lock,
    ]
    .contains(&key)
}

/// Why a key may be a bad choice for an action: the desktop takes it, or it
/// does something else already.
fn shortcut_problem(
    app: &App,
    desktop: Option<&DesktopKeys>,
    event: &gtk::gdk::KeyEvent,
    spelling: &Spelling,
    action: &str,
    title: &str,
) -> Option<String> {
    if let Some(desktop) = desktop
        && let Some(taken) = desktop.find(&[crate::keys::unshifted(event), event.keyval()], event.modifier_state())
    {
        let name = desktop.desktop;
        let purpose = match taken.title.as_str() {
            "" => String::new(),
            title => format!(" for “{title}”"),
        };
        return Some(format!(
            "{name} uses it{purpose}, so it does not reach this app. To use it here, remove it from the settings of {name}."
        ));
    }
    let title = title.trim_end_matches('…');
    match app.keymap().clash(spelling, action, &Value::Null)? {
        Clash::Runs(other) => Some(format!(
            "It runs {other}. If you use it for {title}, it does not run {other} any more."
        )),
        Clash::Starts(other) => Some(format!(
            "It starts a key sequence, such as the one for {other}. If you use it for {title}, the sequence does not work any more."
        )),
    }
}

/// Waits for a key, and makes it the action's shortcut. Asks first when the
/// key is in use.
pub fn record_shortcut(app: &Rc<App>, parent: &gtk::Widget, action: &'static str, title: &'static str) {
    use gtk::gdk;

    let prompt = adw::AlertDialog::new(
        Some(&format!("Shortcut for {title}")),
        Some("Press the keys, or Escape to cancel. Backspace removes the recorded keys."),
    );
    prompt.add_response("cancel", "Cancel");

    // A key that the desktop takes does not come here, and its action runs
    // in the middle of the recording. So the desktop is asked to leave the
    // keys alone, but only where the app can tell which ones it takes.
    // Elsewhere, a key would seem to work here and never work again.
    let desktop = DesktopKeys::load();
    if desktop.is_some()
        && let Some(toplevel) = app.window.surface().and_downcast::<gdk::Toplevel>()
    {
        toplevel.inhibit_system_shortcuts(None::<&gdk::Event>);
        prompt.connect_closed(move |_| toplevel.restore_system_shortcuts());
    }

    let weak = Rc::downgrade(app);
    // In Settings, the row shows the new key. A toast would wait behind the
    // dialog, one for each change.
    let says_so = !parent.is::<adw::Dialog>();
    let save = Rc::new(move |spelling: &str| {
        crate::shortcuts::set(action, &Value::Null, spelling);
        let Some(app) = weak.upgrade() else {
            return;
        };
        app.reload_keymaps();
        if says_so {
            app.toast(&if spelling.is_empty() {
                "Removed the recorded shortcut".to_owned()
            } else {
                format!("{} now runs {action}", crate::keys::display_key(spelling))
            });
        }
    });
    // The key that is in use, until the person decides.
    let asked: Rc<RefCell<Option<String>>> = Rc::default();
    prompt.connect_response(Some("use"), {
        let (asked, save) = (asked.clone(), save.clone());
        move |_, _| {
            if let Some(spelling) = asked.take() {
                save(&spelling);
            }
        }
    });

    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = Rc::downgrade(app);
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        prompt,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |controller, key, _, state| {
            if is_modifier(key) {
                return glib::Propagation::Stop;
            }
            if (state & gtk::accelerator_get_default_mod_mask()).is_empty() {
                match key {
                    gdk::Key::Escape => {
                        prompt.close();
                        return glib::Propagation::Stop;
                    }
                    gdk::Key::BackSpace => {
                        save("");
                        prompt.close();
                        return glib::Propagation::Stop;
                    }
                    gdk::Key::Return | gdk::Key::KP_Enter if asked.borrow().is_some() => {
                        if let Some(spelling) = asked.take() {
                            save(&spelling);
                        }
                        prompt.close();
                        return glib::Propagation::Stop;
                    }
                    _ => {}
                }
            }
            let event = controller
                .current_event()
                .and_then(|event| event.downcast::<gdk::KeyEvent>().ok());
            let Some(event) = event else {
                return glib::Propagation::Stop;
            };
            let Some(spelling) = crate::keys::spelling(&event) else {
                return glib::Propagation::Stop;
            };
            let Some(preferred) = spelling.preferred() else {
                return glib::Propagation::Stop;
            };
            let problem = weak
                .upgrade()
                .and_then(|app| shortcut_problem(&app, desktop.as_ref(), &event, &spelling, action, title));
            if let Some(problem) = problem {
                prompt.set_heading(Some(&format!("{} Is in Use", crate::keys::display_key(preferred))));
                prompt.set_body(&format!(
                    "{problem}\n\nPress Enter to use it anyway, or press other keys."
                ));
                if !prompt.has_response("use") {
                    prompt.add_response("use", "Use Anyway");
                    prompt.set_default_response(Some("use"));
                    // Cancel has the focus, and Enter does not cancel. The new
                    // button can take the focus once it is on screen. It is
                    // before or after Cancel, as the width allows.
                    glib::idle_add_local_once(glib::clone!(
                        #[weak]
                        prompt,
                        move || {
                            if !prompt.child_focus(gtk::DirectionType::TabForward) {
                                prompt.child_focus(gtk::DirectionType::TabBackward);
                            }
                        }
                    ));
                }
                asked.replace(Some(preferred.to_owned()));
            } else {
                save(preferred);
                prompt.close();
            }
            glib::Propagation::Stop
        }
    ));
    prompt.add_controller(keys);
    prompt.present(Some(parent));
}

/// The page of one section.
fn section_page(app: &Rc<App>, dialog: &adw::Dialog, section: &Section) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    for group in section.groups {
        let widget = adw::PreferencesGroup::builder()
            .title(group.title)
            .description(group.description)
            .build();
        for entry in group.entries {
            match entry {
                Setting(id) => match find_setting(id) {
                    Some(def) => widget.add(&setting_row(app, def)),
                    None => tracing::error!(id, "the Settings dialog names an unknown setting"),
                },
                Custom(build) => widget.add(&build(app, dialog)),
            }
        }
        page.add(&widget);
    }
    if let Some(more) = section.more {
        more(app, dialog, &page);
    }
    page
}

/// A page of the settings whose names or descriptions hold the words
/// searched for.
fn search_page(app: &Rc<App>, query: &str) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    let query = query.to_lowercase();
    let mut found = false;
    for section in SECTIONS {
        let ids = section
            .groups
            .iter()
            .flat_map(|group| group.entries)
            .filter_map(|entry| match entry {
                Setting(id) => find_setting(id),
                Custom(_) => None,
            })
            .filter(|def| def.title.to_lowercase().contains(&query) || def.description.to_lowercase().contains(&query));
        let group = adw::PreferencesGroup::builder().title(section.title).build();
        let mut any = false;
        for def in ids {
            group.add(&setting_row(app, def));
            any = true;
        }
        if any {
            page.add(&group);
            found = true;
        }
    }
    if !found {
        let group = adw::PreferencesGroup::builder()
            .description("No setting matches. Shortcuts, themes, and hosts are in their own sections.")
            .build();
        page.add(&group);
    }
    page
}

/// Opens the Settings dialog on one of its sections, by name.
pub fn show_page(app: &Rc<App>, name: &str) {
    build(app, name).present(Some(&app.window));
}

/// Opens the Settings dialog over the window.
pub fn show(app: &Rc<App>) {
    build(app, "general").present(Some(&app.window));
}

fn build(app: &Rc<App>, start: &str) -> adw::Dialog {
    let dialog = adw::Dialog::builder()
        .title("Settings")
        .content_width(860)
        .content_height(620)
        .build();

    let list = gtk::ListBox::new();
    list.add_css_class("navigation-sidebar");
    list.set_selection_mode(gtk::SelectionMode::Browse);
    for section in SECTIONS {
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        content.set_margin_top(8);
        content.set_margin_bottom(8);
        content.append(&gtk::Image::from_icon_name(section.icon));
        content.append(&gtk::Label::new(Some(section.title)));
        let row = gtk::ListBoxRow::new();
        row.set_child(Some(&content));
        row.set_widget_name(section.name);
        list.append(&row);
    }
    let search = gtk::SearchEntry::new();
    search.set_placeholder_text(Some("Search"));
    search.set_margin_start(8);
    search.set_margin_end(8);
    search.set_margin_bottom(6);
    let list_scroller = gtk::ScrolledWindow::new();
    list_scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    list_scroller.set_child(Some(&list));
    let sidebar = adw::ToolbarView::new();
    sidebar.add_top_bar(&adw::HeaderBar::new());
    sidebar.add_top_bar(&search);
    sidebar.set_content(Some(&list_scroller));

    let holder = adw::Bin::new();
    let content = adw::ToolbarView::new();
    content.add_top_bar(&adw::HeaderBar::new());
    content.set_content(Some(&holder));
    let content_page = adw::NavigationPage::builder().title("Settings").child(&content).build();

    let split = adw::NavigationSplitView::new();
    split.set_min_sidebar_width(200.0);
    split.set_max_sidebar_width(240.0);
    split.set_sidebar(Some(
        &adw::NavigationPage::builder().title("Settings").child(&sidebar).build(),
    ));
    split.set_content(Some(&content_page));
    dialog.set_child(Some(&split));

    // The list keeps this closure, and the split view keeps the list. So the
    // references are weak, or a closed dialog would stay in memory.
    let show_section = {
        let weak = Rc::downgrade(app);
        let holder = holder.downgrade();
        let content_page = content_page.downgrade();
        let dialog = dialog.downgrade();
        let split = split.downgrade();
        move |name: &str| {
            let (Some(app), Some(dialog)) = (weak.upgrade(), dialog.upgrade()) else {
                return;
            };
            let (Some(holder), Some(content_page), Some(split)) =
                (holder.upgrade(), content_page.upgrade(), split.upgrade())
            else {
                return;
            };
            let Some(section) = SECTIONS.iter().find(|section| section.name == name) else {
                return;
            };
            holder.set_child(Some(&section_page(&app, &dialog, section)));
            content_page.set_title(section.title);
            split.set_show_content(true);
        }
    };
    list.connect_row_selected({
        let show_section = show_section.clone();
        let search = search.downgrade();
        move |_, row| {
            if let (Some(row), Some(search)) = (row, search.upgrade())
                && search.text().is_empty()
            {
                show_section(&row.widget_name());
            }
        }
    });
    search.connect_search_changed({
        let weak = Rc::downgrade(app);
        let list = list.clone();
        let holder = holder.clone();
        let content_page = content_page.clone();
        move |search| {
            let Some(app) = weak.upgrade() else {
                return;
            };
            let query = search.text();
            if query.trim().is_empty() {
                if let Some(row) = list.selected_row() {
                    show_section(&row.widget_name());
                }
            } else {
                holder.set_child(Some(&search_page(&app, query.trim())));
                content_page.set_title("Search");
            }
        }
    });

    // The search field takes Escape for itself: once to empty it, and
    // then to close the dialog as Escape does anywhere else in it.
    search.connect_stop_search(glib::clone!(
        #[weak]
        dialog,
        move |search| {
            if search.text().is_empty() {
                dialog.close();
            } else {
                search.set_text("");
            }
        }
    ));

    let start = SECTIONS.iter().position(|section| section.name == start).unwrap_or(1);
    if let Some(row) = list.row_at_index(start as i32) {
        list.select_row(Some(&row));
    }
    dialog.connect_closed(glib::clone!(
        #[weak]
        app,
        move |_| app.focus_terminal()
    ));
    dialog
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_listed_setting_exists_and_is_listed_once() {
        let mut seen = Vec::new();
        for section in SECTIONS {
            for entry in section.groups.iter().flat_map(|group| group.entries) {
                if let Setting(id) = entry {
                    assert!(find_setting(id).is_some(), "{id} is not a setting");
                    assert!(!seen.contains(id), "{id} is listed twice");
                    seen.push(id);
                }
            }
        }
    }

    #[test]
    fn every_setting_with_a_place_in_the_file_is_in_the_dialog() {
        // These have a control of their own: the theme and font rows, the
        // sidebar button, and the sidebar's edge.
        let elsewhere = [
            "themes.light.palette",
            "themes.dark.palette",
            "terminal.typography.font",
            "terminal.typography.style",
            "general/show-sidebar",
            "general/sidebar-width",
        ];
        let listed: Vec<&str> = SECTIONS
            .iter()
            .flat_map(|section| section.groups)
            .flat_map(|group| group.entries)
            .filter_map(|entry| match entry {
                Setting(id) => Some(*id),
                Custom(_) => None,
            })
            .collect();
        for def in settings::DEFS {
            let id = if def.name.is_empty() {
                format!("{}/{}", def.group, def.key)
            } else {
                def.name.to_owned()
            };
            assert!(
                listed.contains(&id.as_str()) || elsewhere.contains(&id.as_str()),
                "{id} has no row in the Settings dialog"
            );
        }
    }
}
