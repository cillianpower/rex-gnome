//! The Settings dialog.

use std::rc::Rc;

use adw::prelude::*;
use gtk::pango;
use serde_json::Value;

use crate::app::App;
use crate::host::{Address, ConnectionState};
use crate::settings::{ColorScheme, Settings};
use crate::theme;

/// Changes the settings, saves them, and puts them into effect.
fn change(app: &Rc<App>, update: impl FnOnce(&mut Settings)) {
    update(&mut app.settings.borrow_mut());
    app.settings.borrow().save();
    app.apply_settings_everywhere();
}

fn switch_row(
    app: &Rc<App>,
    title: &str,
    subtitle: &str,
    active: bool,
    update: fn(&mut Settings, bool),
) -> adw::SwitchRow {
    let row = adw::SwitchRow::builder()
        .title(title)
        .subtitle(subtitle)
        .active(active)
        .build();
    let weak = Rc::downgrade(app);
    row.connect_active_notify(move |row| {
        if let Some(app) = weak.upgrade() {
            let active = row.is_active();
            change(&app, |settings| update(settings, active));
        }
    });
    row
}

fn spin_row(
    app: &Rc<App>,
    title: &str,
    subtitle: &str,
    (minimum, maximum, step): (f64, f64, f64),
    value: f64,
    update: fn(&mut Settings, f64),
) -> adw::SpinRow {
    let row = adw::SpinRow::with_range(minimum, maximum, step);
    row.set_title(title);
    row.set_subtitle(subtitle);
    row.set_digits(2);
    row.set_value(value);
    let weak = Rc::downgrade(app);
    row.connect_value_notify(move |row| {
        if let Some(app) = weak.upgrade() {
            let value = row.value();
            change(&app, |settings| update(settings, value));
        }
    });
    row
}

fn theme_row(
    app: &Rc<App>,
    title: &str,
    names: &[String],
    current: &str,
    update: fn(&mut Settings, String),
) -> adw::ComboRow {
    let model = gtk::StringList::new(&names.iter().map(String::as_str).collect::<Vec<_>>());
    let row = adw::ComboRow::builder().title(title).model(&model).build();
    if let Some(position) = names.iter().position(|name| name == current) {
        row.set_selected(position as u32);
    }
    let weak = Rc::downgrade(app);
    let names = names.to_vec();
    row.connect_selected_notify(move |row| {
        if let (Some(app), Some(name)) = (weak.upgrade(), names.get(row.selected() as usize)) {
            let name = name.clone();
            change(&app, |settings| update(settings, name));
        }
    });
    row
}

fn general_page(app: &Rc<App>, settings: &Settings) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::builder()
        .title("General")
        .icon_name("preferences-system-symbolic")
        .build();

    let control = adw::PreferencesGroup::builder().title("Remote Control").build();
    control.add(&switch_row(
        app,
        "Let Other Clients Run Actions",
        "Scripts and agents can drive this window, as with “rex -C CLIENT do ACTION”.",
        settings.remote_control,
        |settings, active| settings.remote_control = active,
    ));
    page.add(&control);

    let selection = adw::PreferencesGroup::builder().title("Selection").build();
    selection.add(&switch_row(
        app,
        "Copy on Select",
        "Selecting text also copies it to the clipboard.",
        settings.copy_on_select,
        |settings, active| settings.copy_on_select = active,
    ));
    selection.add(&switch_row(
        app,
        "Let Programs Copy",
        "Programs in a terminal, also on other machines, can put text on the clipboard with OSC 52.",
        settings.clipboard_write,
        |settings, active| settings.clipboard_write = active,
    ));
    page.add(&selection);

    let sessions = adw::PreferencesGroup::builder().title("Sessions").build();
    sessions.add(&switch_row(
        app,
        "Close a Session with Its Last Tab",
        "Otherwise the session stays, with no tabs.",
        settings.close_empty_sessions,
        |settings, active| settings.close_empty_sessions = active,
    ));
    page.add(&sessions);
    page
}

fn appearance_page(app: &Rc<App>, settings: &Settings) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::builder()
        .title("Appearance")
        .icon_name("applications-graphics-symbolic")
        .build();

    let colors = adw::PreferencesGroup::builder().title("Colors").build();
    let scheme = adw::ComboRow::builder()
        .title("Color Scheme")
        .model(&gtk::StringList::new(&["Follow the Desktop", "Light", "Dark"]))
        .build();
    scheme.set_selected(match settings.color_scheme {
        ColorScheme::System => 0,
        ColorScheme::Light => 1,
        ColorScheme::Dark => 2,
    });
    let weak = Rc::downgrade(app);
    scheme.connect_selected_notify(move |row| {
        if let Some(app) = weak.upgrade() {
            let scheme = match row.selected() {
                1 => ColorScheme::Light,
                2 => ColorScheme::Dark,
                _ => ColorScheme::System,
            };
            change(&app, |settings| settings.color_scheme = scheme);
        }
    });
    colors.add(&scheme);

    let names: Vec<String> = theme::all().into_iter().map(|theme| theme.name).collect();
    colors.add(&theme_row(
        app,
        "Light Theme",
        &names,
        &settings.theme_light,
        |settings, name| {
            settings.theme_light = name;
        },
    ));
    colors.add(&theme_row(
        app,
        "Dark Theme",
        &names,
        &settings.theme_dark,
        |settings, name| {
            settings.theme_dark = name;
        },
    ));
    page.add(&colors);

    let terminal = adw::PreferencesGroup::builder()
        .title("Terminal")
        .description("More themes are read from ~/.config/rex-gnome/themes and ~/.config/ghostty/themes.")
        .build();
    let font_button = gtk::FontDialogButton::new(Some(gtk::FontDialog::new()));
    font_button.set_valign(gtk::Align::Center);
    if !settings.font.is_empty() {
        font_button.set_font_desc(&pango::FontDescription::from_string(&settings.font));
    }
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
    let font_row = adw::ActionRow::builder()
        .title("Font")
        .subtitle("The desktop’s monospace font, unless you choose one.")
        .build();
    font_row.add_suffix(&font_button);
    font_row.add_suffix(&system_font);
    terminal.add(&font_row);
    terminal.add(&spin_row(
        app,
        "Line Height",
        "A row’s height, as a multiple of the font’s line.",
        (1.0, 2.0, 0.05),
        settings.line_height,
        |settings, value| settings.line_height = value,
    ));
    page.add(&terminal);

    let panes = adw::PreferencesGroup::builder().title("Panes").build();
    panes.add(&switch_row(
        app,
        "Pane Headers",
        "Show each pane’s title and buttons above it.",
        settings.pane_headers,
        |settings, active| settings.pane_headers = active,
    ));
    panes.add(&spin_row(
        app,
        "Inactive Pane Opacity",
        "How strongly panes without the focus are drawn.",
        (0.3, 1.0, 0.05),
        settings.inactive_pane_opacity,
        |settings, value| settings.inactive_pane_opacity = value,
    ));
    page.add(&panes);
    page
}

fn hosts_page(app: &Rc<App>, dialog: &adw::PreferencesDialog) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::builder()
        .title("Hosts")
        .name("hosts")
        .icon_name("network-server-symbolic")
        .build();
    let group = adw::PreferencesGroup::builder()
        .title("Hosts")
        .description("The local server keeps this list, and every Rex client on this computer shares it.")
        .build();
    for host in app.hosts.borrow().iter() {
        let address = match &host.address {
            Address::Direct(endpoint) => endpoint.to_string(),
            Address::Ssh(target) => match target.port {
                Some(port) => format!("ssh://{}:{port}", target.destination),
                None => format!("ssh://{}", target.destination),
            },
        };
        let state = match host.state() {
            ConnectionState::Connected => "Connected".to_owned(),
            ConnectionState::Connecting => "Connecting…".to_owned(),
            ConnectionState::Disconnected(reason) => format!("Offline: {reason}"),
        };
        let row = adw::ActionRow::builder()
            .title(glib_escape(&host.label))
            .subtitle(glib_escape(&format!("{address}\n{state}")))
            .build();
        row.add_prefix(&gtk::Image::from_icon_name("computer-symbolic"));
        group.add(&row);
    }
    page.add(&group);

    let actions = adw::PreferencesGroup::new();
    for (title, action) in [
        ("Add Remote Host…", "client.host.add"),
        ("Remove Host…", "client.host.remove"),
        ("Pair a Device…", "client.pair_device"),
    ] {
        let row = adw::ButtonRow::builder().title(title).build();
        let weak = Rc::downgrade(app);
        row.connect_activated(glib::clone!(
            #[weak]
            dialog,
            move |_| {
                // The palette asks the question, so the dialog steps aside.
                dialog.close();
                if let Some(app) = weak.upgrade() {
                    app.run(action, &Value::Null);
                }
            }
        ));
        actions.add(&row);
    }
    page.add(&actions);
    page
}

/// Escapes text for a row's title, which reads Pango markup.
fn glib_escape(text: &str) -> String {
    gtk::glib::markup_escape_text(text).to_string()
}

use gtk::glib;

fn combo_row(
    app: &Rc<App>,
    title: &str,
    choices: &[(&'static str, &'static str)],
    current: &str,
    update: fn(&mut Settings, String),
) -> adw::ComboRow {
    let model = gtk::StringList::new(&choices.iter().map(|(_, label)| *label).collect::<Vec<_>>());
    let row = adw::ComboRow::builder().title(title).model(&model).build();
    if let Some(position) = choices.iter().position(|(value, _)| *value == current) {
        row.set_selected(position as u32);
    }
    let weak = Rc::downgrade(app);
    let values: Vec<&'static str> = choices.iter().map(|(value, _)| *value).collect();
    row.connect_selected_notify(move |row| {
        if let (Some(app), Some(value)) = (weak.upgrade(), values.get(row.selected() as usize)) {
            let value = (*value).to_owned();
            change(&app, |settings| update(settings, value));
        }
    });
    row
}

fn terminal_page(app: &Rc<App>, settings: &Settings, dialog: &adw::PreferencesDialog) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::builder()
        .title("Terminal")
        .name("terminal")
        .icon_name("utilities-terminal-symbolic")
        .build();
    let cursor = adw::PreferencesGroup::builder()
        .title("Cursor")
        .description("Programs can choose their own cursor. These apply when they don’t.")
        .build();
    cursor.add(&combo_row(
        app,
        "Shape",
        &[("block", "Block"), ("bar", "Bar"), ("underline", "Underline")],
        &settings.cursor_style,
        |settings, value| settings.cursor_style = value,
    ));
    cursor.add(&switch_row(
        app,
        "Blink",
        "",
        settings.cursor_blink,
        |settings, active| settings.cursor_blink = active,
    ));
    page.add(&cursor);

    let links = adw::PreferencesGroup::builder().title("Links").build();
    links.add(&switch_row(
        app,
        "Open Links with Ctrl+Click",
        "Links that programs mark, and web addresses in the text.",
        settings.open_links,
        |settings, active| settings.open_links = active,
    ));
    page.add(&links);

    let themes = adw::PreferencesGroup::builder()
        .title("Themes")
        .description("Rex reads Ghostty themes from ~/.config/rex-gnome/themes and ~/.config/ghostty/themes.")
        .build();
    let import = adw::ButtonRow::builder().title("Import Theme…").build();
    let weak = Rc::downgrade(app);
    import.connect_activated(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            dialog.close();
            if let Some(app) = weak.upgrade() {
                app.run("client.theme.import", &Value::Null);
            }
        }
    ));
    themes.add(&import);
    page.add(&themes);
    page
}

fn notifications_page(app: &Rc<App>, settings: &Settings) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::builder()
        .title("Notifications")
        .name("notifications")
        .icon_name("preferences-system-notifications-symbolic")
        .build();
    let group = adw::PreferencesGroup::builder()
        .title("Desktop Notifications")
        .description("Shown while Rex is in the background. Muted tabs never notify.")
        .build();
    group.add(&switch_row(
        app,
        "Notify",
        "When a program asks to, or is waiting on you, or fails.",
        settings.notifications,
        |settings, active| settings.notifications = active,
    ));
    group.add(&switch_row(
        app,
        "Notify When Work Is Done",
        "When a program reports that it finished.",
        settings.notify_done,
        |settings, active| settings.notify_done = active,
    ));
    page.add(&group);

    let activity = adw::PreferencesGroup::builder().title("Activity").build();
    activity.add(&switch_row(
        app,
        "Group by Session",
        "Otherwise, the programs that most need you come first.",
        settings.activity_by_session,
        |settings, active| settings.activity_by_session = active,
    ));
    page.add(&activity);
    page
}

/// The Shortcuts page: each action's keys, and a button to record new
/// ones.
fn shortcuts_page(app: &Rc<App>, dialog: &adw::PreferencesDialog) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::builder()
        .title("Shortcuts")
        .name("shortcuts")
        .icon_name("preferences-desktop-keyboard-shortcuts-symbolic")
        .build();
    let intro = adw::PreferencesGroup::builder()
        .description("Keys bound in ~/.config/rex/init.lua apply too. A key recorded here takes the place of the app’s own keys for the action.")
        .build();
    page.add(&intro);
    let keymap = app.keymap();
    let recorded = crate::shortcuts::load();
    let mut groups: Vec<(&str, adw::PreferencesGroup)> = Vec::new();
    for action in crate::actions::ACTIONS.iter().filter(|action| action.in_palette) {
        let group = match groups.iter().find(|(category, _)| *category == action.category) {
            Some((_, group)) => group.clone(),
            None => {
                let group = adw::PreferencesGroup::builder().title(action.category).build();
                groups.push((action.category, group.clone()));
                group
            }
        };
        let shortcut = keymap.shortcut_for(action.name, &Value::Null);
        let row = adw::ActionRow::builder().title(glib_escape(action.title)).build();
        let label = gtk::Label::new(Some(if shortcut.is_empty() { "None" } else { &shortcut }));
        label.add_css_class("dim-label");
        label.add_css_class("monospace");
        label.set_valign(gtk::Align::Center);
        row.add_suffix(&label);
        if recorded.iter().any(|entry| entry.action == action.name) {
            let reset = gtk::Button::from_icon_name("edit-undo-symbolic");
            reset.add_css_class("flat");
            reset.set_valign(gtk::Align::Center);
            reset.set_tooltip_text(Some("Use the Default Keys"));
            let weak = Rc::downgrade(app);
            let name = action.name;
            reset.connect_clicked(glib::clone!(
                #[weak]
                dialog,
                move |_| {
                    crate::shortcuts::set(name, &Value::Null, "");
                    if let Some(app) = weak.upgrade() {
                        app.reload_keymaps();
                    }
                    dialog.close();
                }
            ));
            row.add_suffix(&reset);
        }
        let record = gtk::Button::with_label("Change");
        record.add_css_class("flat");
        record.set_valign(gtk::Align::Center);
        let weak = Rc::downgrade(app);
        let name = action.name;
        let title = action.title;
        record.connect_clicked(glib::clone!(
            #[weak]
            dialog,
            move |_| {
                if let Some(app) = weak.upgrade() {
                    let close = dialog.clone();
                    record_shortcut(&app, dialog.upcast_ref(), name, title, move || {
                        close.close();
                    });
                }
            }
        ));
        row.add_suffix(&record);
        group.add(&row);
    }
    for (_, group) in groups {
        page.add(&group);
    }
    page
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

/// Waits for a key, and makes it the action's shortcut.
pub fn record_shortcut(
    app: &Rc<App>,
    parent: &gtk::Widget,
    action: &'static str,
    title: &str,
    after: impl Fn() + 'static,
) {
    let prompt = adw::AlertDialog::new(
        Some(&format!("Shortcut for {title}")),
        Some("Press the keys, or Escape to cancel. Backspace removes the recorded keys."),
    );
    prompt.add_response("cancel", "Cancel");
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = Rc::downgrade(app);
    keys.connect_key_pressed(glib::clone!(
        #[weak]
        prompt,
        #[upgrade_or]
        glib::Propagation::Proceed,
        move |controller, key, _, state| {
            let modifiers = state & gtk::accelerator_get_default_mod_mask();
            if is_modifier(key) {
                return glib::Propagation::Stop;
            }
            if modifiers.is_empty() && key == gtk::gdk::Key::Escape {
                prompt.close();
                return glib::Propagation::Stop;
            }
            let spelling = if modifiers.is_empty() && key == gtk::gdk::Key::BackSpace {
                Some(String::new())
            } else {
                controller
                    .current_event()
                    .and_then(|event| event.downcast::<gtk::gdk::KeyEvent>().ok())
                    .and_then(|event| crate::keys::spelling(&event))
                    .and_then(|spelling| spelling.preferred().map(str::to_owned))
            };
            if let Some(spelling) = spelling {
                crate::shortcuts::set(action, &Value::Null, &spelling);
                if let Some(app) = weak.upgrade() {
                    app.reload_keymaps();
                    app.toast(&if spelling.is_empty() {
                        "Removed the recorded shortcut".to_owned()
                    } else {
                        format!("{} now runs {action}", crate::keys::display_key(&spelling))
                    });
                }
                prompt.close();
                after();
            }
            glib::Propagation::Stop
        }
    ));
    prompt.add_controller(keys);
    prompt.present(Some(parent));
}

/// Opens the Settings dialog on one of its pages, by name.
pub fn show_page(app: &Rc<App>, name: &str) {
    let dialog = build(app);
    dialog.set_visible_page_name(name);
    dialog.present(Some(&app.window));
}

/// Opens the Settings dialog over the window.
pub fn show(app: &Rc<App>) {
    build(app).present(Some(&app.window));
}

fn build(app: &Rc<App>) -> adw::PreferencesDialog {
    let settings = app.settings.borrow().clone();
    let dialog = adw::PreferencesDialog::new();
    dialog.set_title("Settings");
    dialog.set_search_enabled(true);
    dialog.add(&general_page(app, &settings));
    dialog.add(&appearance_page(app, &settings));
    dialog.add(&terminal_page(app, &settings, &dialog));
    dialog.add(&shortcuts_page(app, &dialog));
    dialog.add(&notifications_page(app, &settings));
    dialog.add(&hosts_page(app, &dialog));
    dialog.connect_closed(glib::clone!(
        #[weak]
        app,
        move |_| app.focus_terminal()
    ));
    dialog
}
