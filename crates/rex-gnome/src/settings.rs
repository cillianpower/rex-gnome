//! The app's settings, kept in a file in the user's configuration directory.
//!
//! One table, `DEFS`, describes every setting: its name, where it is kept,
//! and how to read and change it. The file, the Settings dialog, and the
//! `client.setting.*` actions all work from that table.

use std::path::PathBuf;

use gtk::prelude::*;
use gtk::{gio, glib, pango};
use serde_json::Value;

use crate::theme;

const DEFAULT_FONT: &str = "Monospace 11";

/// Which appearance the app uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorScheme {
    /// Whatever the desktop is set to.
    #[default]
    System,
    Light,
    Dark,
}

impl ColorScheme {
    fn name(self) -> &'static str {
        match self {
            Self::System => "auto",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    fn from_name(name: &str) -> Self {
        match name {
            "light" => Self::Light,
            "dark" => Self::Dark,
            _ => Self::System,
        }
    }
}

/// What the app does when programs report one status.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StatusActivity {
    /// Whether the status shows on tabs.
    pub tabs: bool,
    /// Whether the status raises a desktop notification.
    pub notifications: bool,
    /// Whether the status plays a sound.
    pub sound: bool,
}

impl StatusActivity {
    fn any(self) -> bool {
        self.tabs || self.notifications || self.sound
    }

    fn all(on: bool) -> Self {
        Self {
            tabs: on,
            notifications: on,
            sound: on,
        }
    }
}

/// The statuses that have their own activity settings, in the order of
/// `Settings::status`.
pub const STATUSES: [&str; 4] = ["working", "blocked", "error", "done"];

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub color_scheme: ColorScheme,
    /// Whether the theme colors the window as well as the terminals.
    pub tint: bool,
    /// Whether the window has the system's colors, whatever the theme.
    pub system_colors: bool,
    /// The theme for the light appearance, by name.
    pub theme_light: String,
    /// The theme for the dark appearance.
    pub theme_dark: String,
    /// The terminal font, such as `JetBrains Mono 12`. Empty for the
    /// desktop's monospace font.
    pub font: String,
    /// Fonts for characters the terminal font lacks, separated by commas.
    pub fallback_fonts: String,
    /// How tall a row is, as a multiple of the font's line.
    pub line_height: f64,
    /// Space to add between characters: pixels such as `1px`, or a part of
    /// the cell's width such as `5%`.
    pub character_spacing: String,
    /// Whether characters such as `->` join into one symbol.
    pub ligatures: bool,
    /// Which of bold and italic are drawn: `both`, `bold_only`,
    /// `italic_only`, or `neither`.
    pub bold_italic: String,
    /// Whether the edges of text are smoothed.
    pub font_smoothing: bool,
    /// Whether text too close in color to its background is adjusted.
    pub contrast: bool,
    /// Whether colors outside the theme are moved to the nearest theme
    /// color.
    pub force_palette: bool,
    /// When bold text uses the bright colors: `off`, `always`,
    /// `light_themes`, or `dark_themes`.
    pub bold_bright: String,

    /// Where the tabs are: `above` or `below` the panes, or in a sidebar on
    /// the `left` or `right`.
    pub toolbar_layout: String,
    /// How high the toolbar is: `automatic`, `comfortable`, or `compact`.
    pub toolbar_size: String,
    /// When the toolbar shows: `always_show`, `on_hover`, or `hidden`.
    pub toolbar_behavior: String,
    /// Whether the tabs share the whole width of the toolbar.
    pub tabs_fill: bool,
    /// When a tab's icons are in color: `always`, `active_panes`,
    /// `active_tabs`, or `never`.
    pub tab_icon_color: String,
    /// How many pane icons a tab shows.
    pub tab_icon_count: f64,
    /// The size of the sidebar's text, in points.
    pub sidebar_text_size: f64,
    /// Whether a swipe shows and hides the sidebar: `swipe` or `off`.
    pub sidebar_swipe: String,

    /// How panes are set apart: `comfortable` with space between them, or
    /// `compact` with lines.
    pub pane_density: String,
    /// When each pane's header shows: `always_show`, `on_hover`, or
    /// `hidden`.
    pub pane_headers: String,
    /// The space to the left and right of a terminal's text.
    pub padding_x: f64,
    /// The space above and below a terminal's text.
    pub padding_y: f64,
    /// Whether a full-screen program's background fills the padding:
    /// `off`, `automatic`, or `always`.
    pub padding_color: String,
    /// Whether the pane with the focus has a colored border.
    pub active_border: bool,
    /// That border's color: `accent`, `text`, or a terminal color.
    pub active_border_color: String,
    pub active_border_opacity: f64,
    /// How the border goes to another pane: `fade`, `move`, or `off`.
    pub active_border_animation: String,
    /// How panes move, open, and close: `snappy`, `natural`, or `off`.
    pub animation_style: String,
    /// How opaque the content of a pane without the focus is.
    pub inactive_pane_opacity: f64,
    /// How strongly the surface of a pane without the focus is drawn.
    pub inactive_surface_opacity: f64,
    /// Whether a tab's panes are made even when one opens or closes.
    pub autobalance: bool,
    /// Whether moving the pointer over a pane gives it the focus.
    pub focus_follows_mouse: bool,
    /// Whether the keys of Rex for Mac work too, with Super for Command.
    pub super_shortcuts: bool,
    /// Whether pinching a pane zooms it.
    pub use_gestures: bool,
    /// Which corner minimized floating panes sit in.
    pub chip_corner: String,
    /// How many seconds a closed pane or tab can be brought back for. Zero
    /// turns Undo Close off.
    pub undo_close_secs: f64,
    /// When closing a tab, a pane, or a session asks first: `never`,
    /// `automatic` for only while a program there reports a status, or
    /// `always`.
    pub confirm_close: String,
    /// Whether Ctrl+J and Ctrl+K move through lists.
    pub list_vim_keys: bool,

    /// Whether selecting text also copies it to the clipboard.
    pub copy_on_select: bool,
    /// The color of selected text: `theme`, `cell_foreground`, or
    /// `cell_background`.
    pub selection_foreground: String,
    /// The color behind selected text.
    pub selection_background: String,
    /// Whether programs may copy text to the clipboard with OSC 52.
    pub clipboard_write: bool,
    /// Whether other clients may run this app's actions, as with
    /// `rex -C CLIENT do ACTION`.
    pub remote_control: bool,
    /// The name other clients know this app by. Empty for the computer's
    /// name.
    pub client_label: String,
    /// Whether the sidebar is open.
    pub show_sidebar: bool,
    /// How wide the sidebar is, in pixels at the normal text size.
    pub sidebar_width: f64,
    /// Whether Activity groups programs by session, not by how much they
    /// need the person.
    pub activity_by_session: bool,

    /// Whether tabs show what their programs report.
    pub tab_activity: bool,
    /// Whether Activity lists programs that are idle.
    pub idle_in_activity: bool,
    /// Whether programs' status changes show on the desktop while the
    /// window is in the background.
    pub notifications: bool,
    /// Whether programs may raise desktop notifications themselves.
    pub terminal_notifications: bool,
    /// Whether a status change plays a sound.
    pub sounds: bool,
    /// How loud the sounds are, from 0 to 10.
    pub sound_volume: f64,
    /// What each status does, in the order of `STATUSES`.
    pub status: [StatusActivity; 4],

    /// The cursor's shape when a program doesn't choose one: block, bar,
    /// or underline.
    pub cursor_style: String,
    /// How fast the cursor blinks when a program doesn't choose: `off`,
    /// `slow`, `normal`, `fast`, or `custom`.
    pub cursor_blink: String,
    /// The time between blinks for `custom`, in milliseconds.
    pub cursor_interval: f64,
    /// Whether programs' requests for a cursor shape are ignored.
    pub cursor_force: bool,
    /// Whether the keys that can follow the first key of a sequence show.
    pub key_hints: bool,
    /// Whether Ctrl+click opens links.
    pub open_links: bool,
    /// Whether terminals scroll by pixels, not by whole lines.
    pub smooth_scrolling: bool,
    /// Whether text wraps anew in the frame in which a pane changes size.
    pub smooth_resizing: bool,
    /// Whether the cursor glides from one cell to the next.
    pub smooth_cursor: bool,
    /// Whether the cursor leaves a trail, and which.
    pub cursor_effects: bool,
    pub cursor_effect: String,
    /// Whether copied text lights up for a moment.
    pub copy_flash: bool,
    /// What happens to a link that opens another app: `ask`, `always`, or
    /// `never`.
    pub custom_schemes: String,
    /// Whether Insert Path lists the paths chosen before first.
    pub recent_paths: bool,
    /// Whether tabs are named for their program, not the title it sets.
    pub prefer_generated_titles: bool,
    /// The directory new sessions start in. Empty for the server's choice.
    pub default_folder: String,
    /// The command a new terminal runs. Empty for the login shell.
    pub startup_command: String,
    /// Whether a session ends when its last tab closes, as in Rex for Mac.
    /// Otherwise it stays, with no tabs.
    pub close_empty_sessions: bool,

    /// Which agent `ssh` asks for keys: `system` or `custom`.
    pub ssh_agent: String,
    /// The socket of a custom agent.
    pub ssh_agent_socket: String,

    /// The host the quick terminal's session is on. Empty for this
    /// computer.
    pub quick_host: String,
    /// Whether the quick terminal hides when another window takes the
    /// keyboard.
    pub quick_hide_on_blur: bool,
    /// How much of the screen's width the quick terminal takes, in percent.
    pub quick_width: f64,
    /// How much of the screen's height it takes.
    pub quick_height: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            color_scheme: ColorScheme::System,
            tint: true,
            system_colors: false,
            theme_light: theme::DEFAULT_LIGHT.to_owned(),
            theme_dark: theme::DEFAULT_DARK.to_owned(),
            font: String::new(),
            fallback_fonts: String::new(),
            line_height: 1.2,
            character_spacing: String::new(),
            ligatures: true,
            bold_italic: "both".to_owned(),
            font_smoothing: true,
            contrast: false,
            force_palette: false,
            bold_bright: "off".to_owned(),
            toolbar_layout: "above".to_owned(),
            toolbar_size: "automatic".to_owned(),
            toolbar_behavior: "always_show".to_owned(),
            tabs_fill: false,
            tab_icon_color: "always".to_owned(),
            tab_icon_count: 3.0,
            sidebar_text_size: 11.0,
            sidebar_swipe: "swipe".to_owned(),
            pane_density: "comfortable".to_owned(),
            pane_headers: "always_show".to_owned(),
            padding_x: 10.0,
            padding_y: 6.0,
            padding_color: "off".to_owned(),
            active_border: false,
            active_border_color: "accent".to_owned(),
            active_border_opacity: 1.0,
            active_border_animation: "fade".to_owned(),
            animation_style: "snappy".to_owned(),
            inactive_pane_opacity: 0.7,
            inactive_surface_opacity: 1.0,
            autobalance: false,
            focus_follows_mouse: false,
            super_shortcuts: false,
            use_gestures: true,
            chip_corner: "bottom_right".to_owned(),
            undo_close_secs: 60.0,
            confirm_close: "automatic".to_owned(),
            list_vim_keys: true,
            copy_on_select: false,
            selection_foreground: "theme".to_owned(),
            selection_background: "theme".to_owned(),
            clipboard_write: true,
            remote_control: false,
            client_label: String::new(),
            show_sidebar: false,
            sidebar_width: 240.0,
            activity_by_session: false,
            tab_activity: true,
            idle_in_activity: false,
            notifications: true,
            terminal_notifications: true,
            sounds: false,
            sound_volume: 6.0,
            status: [
                StatusActivity {
                    tabs: true,
                    notifications: false,
                    sound: false,
                },
                StatusActivity::all(true),
                StatusActivity::all(true),
                StatusActivity::all(true),
            ],
            cursor_style: "block".to_owned(),
            cursor_blink: "normal".to_owned(),
            cursor_interval: 600.0,
            cursor_force: false,
            key_hints: true,
            open_links: true,
            smooth_scrolling: true,
            smooth_resizing: true,
            smooth_cursor: false,
            cursor_effects: false,
            cursor_effect: "warp".to_owned(),
            copy_flash: false,
            custom_schemes: "ask".to_owned(),
            recent_paths: true,
            prefer_generated_titles: true,
            default_folder: String::new(),
            startup_command: String::new(),
            close_empty_sessions: true,
            ssh_agent: "system".to_owned(),
            ssh_agent_socket: String::new(),
            quick_host: String::new(),
            quick_hide_on_blur: false,
            quick_width: 100.0,
            quick_height: 45.0,
        }
    }
}

/// How one setting is read and changed.
pub enum Kind {
    Bool {
        get: fn(&Settings) -> bool,
        set: fn(&mut Settings, bool),
    },
    /// One of a few values. Each has the value as written and its name for
    /// people.
    Choice {
        choices: &'static [(&'static str, &'static str)],
        get: fn(&Settings) -> String,
        set: fn(&mut Settings, &str),
    },
    Number {
        range: (f64, f64),
        step: f64,
        /// How many digits after the point the Settings dialog shows.
        digits: u32,
        get: fn(&Settings) -> f64,
        set: fn(&mut Settings, f64),
    },
    Text {
        get: fn(&Settings) -> String,
        set: fn(&mut Settings, &str),
    },
    /// What one status does, by its place in `STATUSES`.
    Status(usize),
}

/// One setting.
pub struct SettingDef {
    /// The name of the setting's action, after `client.setting.`. The names
    /// are Rex for Mac's. Empty for a setting that Rex for Mac has no
    /// action for.
    pub name: &'static str,
    pub title: &'static str,
    /// One sentence for the Settings dialog.
    pub description: &'static str,
    /// The group and key the setting has in the file.
    pub group: &'static str,
    pub key: &'static str,
    pub kind: Kind,
}

macro_rules! flag {
    ($name:literal, $title:literal, $description:literal, $group:ident, $key:literal, $field:ident) => {
        SettingDef {
            name: $name,
            title: $title,
            description: $description,
            group: $group,
            key: $key,
            kind: Kind::Bool {
                get: |settings| settings.$field,
                set: |settings, value| settings.$field = value,
            },
        }
    };
}

macro_rules! choice {
    ($name:literal, $title:literal, $description:literal, $group:ident, $key:literal, $field:ident, $choices:expr) => {
        SettingDef {
            name: $name,
            title: $title,
            description: $description,
            group: $group,
            key: $key,
            kind: Kind::Choice {
                choices: $choices,
                get: |settings| settings.$field.clone(),
                set: |settings, value| settings.$field = value.to_owned(),
            },
        }
    };
}

macro_rules! number {
    ($name:literal, $title:literal, $description:literal, $group:ident, $key:literal, $field:ident,
     $range:expr, $step:expr, $digits:expr) => {
        SettingDef {
            name: $name,
            title: $title,
            description: $description,
            group: $group,
            key: $key,
            kind: Kind::Number {
                range: $range,
                step: $step,
                digits: $digits,
                get: |settings| settings.$field,
                set: |settings, value| settings.$field = value,
            },
        }
    };
}

macro_rules! text {
    ($name:literal, $title:literal, $description:literal, $group:ident, $key:literal, $field:ident) => {
        SettingDef {
            name: $name,
            title: $title,
            description: $description,
            group: $group,
            key: $key,
            kind: Kind::Text {
                get: |settings| settings.$field.clone(),
                set: |settings, value| settings.$field = value.to_owned(),
            },
        }
    };
}

/// How narrow and how wide the sidebar can be.
pub const SIDEBAR_WIDTHS: (f64, f64) = (160.0, 480.0);

const APPEARANCE: &str = "appearance";
const INTERFACE: &str = "interface";
const PANES: &str = "panes";
const GENERAL: &str = "general";
const NOTIFICATIONS: &str = "notifications";
const TERMINAL: &str = "terminal";
const HOSTS: &str = "hosts";
const QUICK: &str = "quick-terminal";

const BORDER_COLORS: &[(&str, &str)] = &[
    ("accent", "Accent"),
    ("red", "Red"),
    ("blue", "Blue"),
    ("green", "Green"),
    ("yellow", "Yellow"),
    ("cyan", "Cyan"),
    ("magenta", "Magenta"),
    ("text", "Text"),
];

const SELECTION_COLORS: &[(&str, &str)] = &[
    ("theme", "The Theme’s"),
    ("cell_foreground", "The Text’s Color"),
    ("cell_background", "The Text’s Background"),
];

const SHOW: &[(&str, &str)] = &[
    ("always_show", "Always Show"),
    ("on_hover", "Show on Hover"),
    ("hidden", "Hidden"),
];

/// Every setting. The order has no meaning: the Settings dialog chooses
/// its own.
pub static DEFS: &[SettingDef] = &[
    // Notifications.
    flag!(
        "notifications.activity.tab_activity",
        "Show Activity in Tabs",
        "Tabs show what their programs report: at work, waiting, finished, or failed.",
        NOTIFICATIONS,
        "tab-activity",
        tab_activity
    ),
    flag!(
        "notifications.activity.idle_in_activity",
        "Include Idle Programs in Activity",
        "Activity also lists programs that report that they are idle.",
        NOTIFICATIONS,
        "idle-in-activity",
        idle_in_activity
    ),
    flag!(
        "notifications.activity.system_notifications",
        "Show Desktop Notifications",
        "Notify when a program reports a status while the window is in the background.",
        NOTIFICATIONS,
        "enabled",
        notifications
    ),
    flag!(
        "notifications.macos.terminal_notifications",
        "Terminal Notifications",
        "Programs can raise desktop notifications with OSC 9 or OSC 777.",
        NOTIFICATIONS,
        "terminal",
        terminal_notifications
    ),
    flag!(
        "notifications.activity.sounds",
        "Play Sounds",
        "Play a sound when a program is waiting, fails, or finishes.",
        NOTIFICATIONS,
        "sounds",
        sounds
    ),
    number!(
        "notifications.activity.sound_volume",
        "Sound Volume",
        "How loud the sounds are.",
        NOTIFICATIONS,
        "sound-volume",
        sound_volume,
        (0.0, 10.0),
        1.0,
        0
    ),
    SettingDef {
        name: "notifications.activity.status_working",
        title: "Working Status Activity",
        description: "What happens while a program is at work.",
        group: NOTIFICATIONS,
        key: "working",
        kind: Kind::Status(0),
    },
    SettingDef {
        name: "notifications.activity.status_blocked",
        title: "Blocked Status Activity",
        description: "What happens when a program waits for an answer.",
        group: NOTIFICATIONS,
        key: "blocked",
        kind: Kind::Status(1),
    },
    SettingDef {
        name: "notifications.activity.status_error",
        title: "Error Status Activity",
        description: "What happens when a program reports an error.",
        group: NOTIFICATIONS,
        key: "error",
        kind: Kind::Status(2),
    },
    SettingDef {
        name: "notifications.activity.status_done",
        title: "Done Status Activity",
        description: "What happens when a program finishes.",
        group: NOTIFICATIONS,
        key: "done-status",
        kind: Kind::Status(3),
    },
    // Interface.
    SettingDef {
        name: "interface.appearance.scheme",
        title: "Color Scheme",
        description: "Follow the desktop, or always use the light or the dark appearance.",
        group: APPEARANCE,
        key: "color-scheme",
        kind: Kind::Choice {
            choices: &[("auto", "Follow the Desktop"), ("light", "Light"), ("dark", "Dark")],
            get: |settings| settings.color_scheme.name().to_owned(),
            set: |settings, value| settings.color_scheme = ColorScheme::from_name(value),
        },
    },
    flag!(
        "interface.appearance.tint",
        "Tint with Theme",
        "The theme colors the window too, not only the terminals.",
        APPEARANCE,
        "tint",
        tint
    ),
    flag!(
        "interface.appearance.system_colors",
        "Use System Colors",
        "The window and the terminals look like other apps on this desktop. The theme colors only the text in the terminals.",
        APPEARANCE,
        "system-colors",
        system_colors
    ),
    choice!(
        "interface.toolbar.layout",
        "Toolbar Layout",
        "Tabs above or below the panes, or in a sidebar on the left or right.",
        INTERFACE,
        "toolbar-layout",
        toolbar_layout,
        &[
            ("above", "Above"),
            ("left", "Left"),
            ("right", "Right"),
            ("below", "Below")
        ]
    ),
    choice!(
        "interface.toolbar.size",
        "Toolbar Size",
        "Automatic is compact when the desktop puts no buttons in title bars.",
        INTERFACE,
        "toolbar-size",
        toolbar_size,
        &[
            ("automatic", "Automatic"),
            ("comfortable", "Comfortable"),
            ("compact", "Compact")
        ]
    ),
    choice!(
        "interface.toolbar.auto_hide_toolbar",
        "Toolbar Behavior",
        "Show the toolbar always, when the pointer reaches the window’s edge, or only with Reveal Toolbar.",
        INTERFACE,
        "toolbar-behavior",
        toolbar_behavior,
        SHOW
    ),
    flag!(
        "interface.tab_behavior.fill",
        "Tabs Fill Available Space",
        "Tabs in the toolbar share its whole width.",
        INTERFACE,
        "tabs-fill",
        tabs_fill
    ),
    SettingDef {
        name: "interface.tab_closing.last_tab",
        title: "Closing Last Tab",
        description: "Closing a session’s last tab ends the session, or keeps it with no tabs.",
        group: GENERAL,
        key: "last-tab",
        kind: Kind::Choice {
            choices: &[("close_session", "Close Session"), ("keep_session", "Keep Session")],
            get: |settings| {
                if settings.close_empty_sessions {
                    "close_session".to_owned()
                } else {
                    "keep_session".to_owned()
                }
            },
            set: |settings, value| settings.close_empty_sessions = value != "keep_session",
        },
    },
    choice!(
        "interface.tabs.color",
        "Use Color for Tab Icons",
        "When a tab’s icons are in color.",
        INTERFACE,
        "tab-icon-color",
        tab_icon_color,
        &[
            ("always", "Always"),
            ("active_panes", "For Active Panes"),
            ("active_tabs", "For Active Tabs"),
            ("never", "Never")
        ]
    ),
    number!(
        "interface.tabs.count",
        "Tab Icon Count",
        "How many pane icons a tab shows.",
        INTERFACE,
        "tab-icon-count",
        tab_icon_count,
        (0.0, 5.0),
        1.0,
        0
    ),
    choice!(
        "interface.panes.density",
        "Pane Style",
        "Comfortable panes have space between them. Compact panes have lines.",
        PANES,
        "density",
        pane_density,
        &[("comfortable", "Comfortable"), ("compact", "Compact")]
    ),
    choice!(
        "interface.panes.headers",
        "Pane Header Behavior",
        "Show each pane’s title and buttons always, under the pointer, or never.",
        PANES,
        "header-behavior",
        pane_headers,
        SHOW
    ),
    number!(
        "interface.window.sidebar_text_size",
        "Sidebar Text Size",
        "The size of session and tab names in the sidebar, in points.",
        INTERFACE,
        "sidebar-text-size",
        sidebar_text_size,
        (8.0, 18.0),
        1.0,
        0
    ),
    choice!(
        "interface.window.sidebar_swipe",
        "Sidebar Swipe Gesture",
        "A swipe from the window’s edge shows and hides the sidebar.",
        INTERFACE,
        "sidebar-swipe",
        sidebar_swipe,
        &[("swipe", "Swipe"), ("off", "Off")]
    ),
    number!(
        "interface.pane_padding.horizontal",
        "Padding X",
        "The space to the left and right of terminal text.",
        PANES,
        "padding-x",
        padding_x,
        (0.0, 40.0),
        1.0,
        0
    ),
    number!(
        "interface.pane_padding.vertical",
        "Padding Y",
        "The space above and below terminal text.",
        PANES,
        "padding-y",
        padding_y,
        (0.0, 40.0),
        1.0,
        0
    ),
    choice!(
        "interface.pane_padding.color",
        "Fill Padding with Program Colors",
        "A program that sets its own background colors the padding too.",
        PANES,
        "padding-color",
        padding_color,
        &[("off", "Off"), ("automatic", "Automatic"), ("always", "Always")]
    ),
    flag!(
        "interface.active_panes.active_border",
        "Highlight Active Pane Edges",
        "The pane with the focus has a colored border.",
        PANES,
        "active-border",
        active_border
    ),
    choice!(
        "interface.active_panes.active_border_color",
        "Active Pane Highlight Color",
        "The accent color, a terminal color, or the text color.",
        PANES,
        "active-border-color",
        active_border_color,
        BORDER_COLORS
    ),
    number!(
        "interface.active_panes.active_border_opacity",
        "Active Pane Highlight Opacity",
        "How strongly the highlight is drawn.",
        PANES,
        "active-border-opacity",
        active_border_opacity,
        (0.1, 1.0),
        0.05,
        2
    ),
    choice!(
        "interface.active_panes.active_border_animation",
        "Animate Active Pane Highlight",
        "The highlight fades to the pane that takes the focus, or changes at once.",
        PANES,
        "active-border-animation",
        active_border_animation,
        &[("fade", "Fade"), ("move", "Move"), ("off", "Off")]
    ),
    choice!(
        "interface.animation.style",
        "Animation Style",
        "How panes move, open, and close, and how the sidebar shows and hides. Off when the desktop has animations off.",
        PANES,
        "animation-style",
        animation_style,
        &[("snappy", "Snappy"), ("natural", "Natural"), ("off", "Off")]
    ),
    number!(
        "interface.inactive_panes.content_opacity",
        "Inactive Pane Content Opacity",
        "How strongly the content of panes without the focus is drawn.",
        PANES,
        "inactive-opacity",
        inactive_pane_opacity,
        (0.3, 1.0),
        0.05,
        2
    ),
    number!(
        "interface.inactive_panes.surface_opacity",
        "Inactive Pane Surface Opacity",
        "How strongly the surface of panes without the focus is drawn.",
        PANES,
        "inactive-surface-opacity",
        inactive_surface_opacity,
        (0.3, 1.0),
        0.05,
        2
    ),
    flag!(
        "interface.splits_focus.autobalance",
        "Autobalance Splits",
        "Make a tab’s panes even when one opens or closes.",
        PANES,
        "autobalance",
        autobalance
    ),
    flag!(
        "interface.splits_focus.focus_follows_mouse",
        "Focus Follows Mouse",
        "Moving the pointer over a pane gives it the focus.",
        PANES,
        "focus-follows-mouse",
        focus_follows_mouse
    ),
    flag!(
        "interface.keyboard_trackpad.super_shortcuts",
        "Mac Shortcuts on Super",
        "Adds the keys of Rex for Mac, with Super in place of Command. On niri, the keys that niri takes are left out.",
        INTERFACE,
        "super-shortcuts",
        super_shortcuts
    ),
    flag!(
        "interface.keyboard_trackpad.use_gestures",
        "Use Trackpad Gestures",
        "Spread two fingers over a pane to zoom it, and pinch to put it back.",
        INTERFACE,
        "gestures",
        use_gestures
    ),
    choice!(
        "",
        "Minimized Floating Panes",
        "The corner where minimized floating panes line up.",
        PANES,
        "chip-corner",
        chip_corner,
        &[
            ("bottom_right", "Bottom Right"),
            ("bottom_left", "Bottom Left"),
            ("top_right", "Top Right"),
            ("top_left", "Top Left")
        ]
    ),
    choice!(
        "interface.undo_close.confirm",
        "Confirm Before Closing",
        "Ask before closing a tab, a pane, or a session. Automatic asks only while a program there is working, waits for you, or has just finished.",
        GENERAL,
        "confirm-close",
        confirm_close,
        &[("never", "Never"), ("automatic", "Automatic"), ("always", "Always")]
    ),
    number!(
        "",
        "Undo Close Time Limit",
        "How many seconds a closed pane or tab can be brought back for. Zero turns Undo Close off.",
        GENERAL,
        "undo-close-seconds",
        undo_close_secs,
        (0.0, 600.0),
        10.0,
        0
    ),
    flag!(
        "",
        "Vim Motions in Lists",
        "Ctrl+J and Ctrl+K move through the command palette and other lists.",
        INTERFACE,
        "list-vim-keys",
        list_vim_keys
    ),
    // Themes.
    text!(
        "themes.light.palette",
        "Light Theme",
        "The theme for the light appearance.",
        APPEARANCE,
        "theme-light",
        theme_light
    ),
    text!(
        "themes.dark.palette",
        "Dark Theme",
        "The theme for the dark appearance.",
        APPEARANCE,
        "theme-dark",
        theme_dark
    ),
    // Terminal.
    SettingDef {
        name: "terminal.typography.font",
        title: "Terminal Font",
        description: "The font’s family. Empty for the desktop’s monospace font.",
        group: APPEARANCE,
        key: "font",
        kind: Kind::Text {
            // The file keeps the whole font, with its size and style.
            get: |settings| settings.font.clone(),
            set: |settings, value| {
                let value = value.trim();
                if value.is_empty() {
                    settings.font.clear();
                } else if pango::FontDescription::from_string(value).size() > 0 {
                    value.clone_into(&mut settings.font);
                } else {
                    let mut font = settings.font_description();
                    font.set_family(value);
                    settings.font = font.to_string();
                }
            },
        },
    },
    SettingDef {
        name: "terminal.typography.size",
        title: "Terminal Font Size",
        description: "The size of terminal text, in points.",
        group: "",
        key: "",
        kind: Kind::Number {
            range: (6.0, 40.0),
            step: 1.0,
            digits: 0,
            get: |settings| f64::from(settings.font_description().size()) / f64::from(pango::SCALE),
            set: |settings, value| {
                let mut font = settings.font_description();
                font.set_size((value * f64::from(pango::SCALE)).round() as i32);
                settings.font = font.to_string();
            },
        },
    },
    SettingDef {
        name: "terminal.typography.style",
        title: "Terminal Font Style",
        description: "A face of the terminal font, such as Light or Medium.",
        group: "",
        key: "",
        kind: Kind::Text {
            get: |settings| font_face(&settings.font_description()),
            set: |settings, value| {
                let current = settings.font_description();
                let family = current.family().map(|family| family.to_string()).unwrap_or_default();
                let size = f64::from(current.size()) / f64::from(pango::SCALE);
                settings.font =
                    pango::FontDescription::from_string(&format!("{family} {} {size}", value.trim())).to_string();
            },
        },
    },
    number!(
        "terminal.typography.line_height",
        "Line Height",
        "A row’s height, as a multiple of the font’s line.",
        APPEARANCE,
        "line-height",
        line_height,
        (1.0, 2.0),
        0.05,
        2
    ),
    text!(
        "terminal.advanced_fonts.character_spacing",
        "Character Spacing",
        "Space to add between characters, such as 1px or 5%.",
        APPEARANCE,
        "character-spacing",
        character_spacing
    ),
    flag!(
        "terminal.advanced_fonts.ligatures",
        "Ligatures",
        "Join characters such as -> and != into single symbols, where the font has them.",
        APPEARANCE,
        "ligatures",
        ligatures
    ),
    choice!(
        "terminal.advanced_fonts.bold_italic",
        "Render Bold and Italic",
        "Draw bold and italic text, only one of them, or neither.",
        APPEARANCE,
        "bold-italic",
        bold_italic,
        &[
            ("both", "Both"),
            ("bold_only", "Bold Only"),
            ("italic_only", "Italic Only"),
            ("neither", "Neither")
        ]
    ),
    flag!(
        "terminal.advanced_fonts.smoothing",
        "Font Smoothing",
        "Smooth the edges of terminal text.",
        APPEARANCE,
        "font-smoothing",
        font_smoothing
    ),
    text!(
        "terminal.advanced_fonts.fallback_fonts",
        "Fallback Fonts",
        "Fonts for characters the terminal font lacks, in order, separated by commas.",
        APPEARANCE,
        "fallback-fonts",
        fallback_fonts
    ),
    flag!(
        "terminal.colors.contrast",
        "Improve Text Contrast",
        "Adjust text that is too close in color to its background.",
        APPEARANCE,
        "contrast",
        contrast
    ),
    flag!(
        "terminal.colors.palette",
        "Force Theme Palette for Text",
        "Move text colors outside the theme to the nearest theme color.",
        APPEARANCE,
        "force-palette",
        force_palette
    ),
    choice!(
        "terminal.colors.bold_bright",
        "Bold Text Uses Bright Colors",
        "Draw bold text in the theme’s bright colors.",
        APPEARANCE,
        "bold-bright",
        bold_bright,
        &[
            ("off", "Off"),
            ("always", "Always"),
            ("light_themes", "Light Themes"),
            ("dark_themes", "Dark Themes")
        ]
    ),
    choice!(
        "terminal.cursor.blink",
        "Cursor Blink Speed",
        "How fast the cursor blinks when a program doesn’t choose.",
        TERMINAL,
        "cursor-blink-speed",
        cursor_blink,
        &[
            ("off", "Off"),
            ("slow", "Slow"),
            ("normal", "Normal"),
            ("fast", "Fast"),
            ("custom", "Custom")
        ]
    ),
    number!(
        "terminal.cursor.interval",
        "Cursor Blink Interval",
        "The time between blinks in milliseconds, for the Custom speed.",
        TERMINAL,
        "cursor-interval",
        cursor_interval,
        (100.0, 2000.0),
        50.0,
        0
    ),
    choice!(
        "terminal.cursor.style",
        "Cursor Style",
        "The cursor’s shape when a program doesn’t choose one.",
        TERMINAL,
        "cursor-style",
        cursor_style,
        &[("block", "Block"), ("bar", "Bar"), ("underline", "Underline")]
    ),
    flag!(
        "terminal.cursor.force",
        "Force Cursor Style",
        "Ignore programs’ requests to change the cursor’s shape.",
        TERMINAL,
        "cursor-force",
        cursor_force
    ),
    flag!(
        "terminal.keyboard.sequence_hints",
        "Show Key Sequence Hints",
        "Show the keys that can follow the first key of a sequence.",
        TERMINAL,
        "key-hints",
        key_hints
    ),
    flag!(
        "terminal.selection.copy_on_select",
        "Copy on Selection",
        "Selecting text also copies it to the clipboard.",
        GENERAL,
        "copy-on-select",
        copy_on_select
    ),
    choice!(
        "terminal.selection.foreground",
        "Selection Foreground",
        "The color of selected text.",
        TERMINAL,
        "selection-foreground",
        selection_foreground,
        SELECTION_COLORS
    ),
    choice!(
        "terminal.selection.background",
        "Selection Background",
        "The color behind selected text.",
        TERMINAL,
        "selection-background",
        selection_background,
        SELECTION_COLORS
    ),
    choice!(
        "terminal.links.custom_schemes",
        "Links That Open Apps",
        "Ask before, always, or never open links that start another app, such as ssh:// links.",
        TERMINAL,
        "custom-schemes",
        custom_schemes,
        &[("ask", "Ask"), ("always", "Always Open"), ("never", "Never Open")]
    ),
    flag!(
        "terminal.cursor.smooth",
        "Smooth Movement",
        "The cursor glides from one place to the next.",
        TERMINAL,
        "smooth-cursor",
        smooth_cursor
    ),
    flag!(
        "terminal.cursor.shaders",
        "Cursor Effects",
        "The cursor leaves a trail when it jumps.",
        TERMINAL,
        "cursor-effects",
        cursor_effects
    ),
    choice!(
        "terminal.cursor.shader",
        "Cursor Effect",
        "The trail that the cursor leaves.",
        TERMINAL,
        "cursor-effect",
        cursor_effect,
        crate::terminal::cursor::Trail::CHOICES
    ),
    flag!(
        "terminal.resizing.smooth",
        "Smooth Resizing",
        "Text wraps anew in the frame in which a pane changes size, without waiting for the server.",
        TERMINAL,
        "smooth-resizing",
        smooth_resizing
    ),
    flag!(
        "terminal.selection.play_animation_on_copy",
        "Play Animation on Copy",
        "Copied text lights up for a moment.",
        TERMINAL,
        "copy-animation",
        copy_flash
    ),
    flag!(
        "terminal.scrolling.smooth",
        "Smooth Scrolling",
        "Scroll by pixels, not by whole lines.",
        TERMINAL,
        "smooth-scrolling",
        smooth_scrolling
    ),
    flag!(
        "terminal.path_browser.recent_paths",
        "Show Recently Used Paths",
        "Insert Path lists the paths you chose before first.",
        TERMINAL,
        "recent-paths",
        recent_paths
    ),
    flag!(
        "terminal.titles.prefer_generated",
        "Prefer Generated Titles",
        "Name tabs and panes for the running program and its directory, not the title a program sets.",
        TERMINAL,
        "prefer-generated-titles",
        prefer_generated_titles
    ),
    text!(
        "terminal.new_sessions.default_folder",
        "New Session Default Folder",
        "The directory new sessions start in. Empty for the server’s choice.",
        TERMINAL,
        "default-folder",
        default_folder
    ),
    text!(
        "terminal.shell.command",
        "Startup Command",
        "The command a new terminal runs. Empty for the login shell.",
        TERMINAL,
        "startup-command",
        startup_command
    ),
    // Remote hosts.
    choice!(
        "remote_hosts.ssh.agent",
        "SSH Agent",
        "The agent ssh asks for keys when it reaches ssh:// hosts.",
        HOSTS,
        "ssh-agent",
        ssh_agent,
        &[("system", "The Desktop’s"), ("custom", "Custom Socket")]
    ),
    text!(
        "remote_hosts.ssh.custom_path",
        "SSH Agent Socket",
        "The path of a custom agent’s socket.",
        HOSTS,
        "ssh-agent-socket",
        ssh_agent_socket
    ),
    // Settings that Rex for Mac has no action for.
    flag!(
        "",
        "Let Other Clients Run Actions",
        "Scripts and agents can drive this window, as with “rex -C CLIENT do ACTION”.",
        GENERAL,
        "remote-control",
        remote_control
    ),
    text!(
        "",
        "Label",
        "The name of this app in client lists and for rex commands. Empty for the computer’s name.",
        GENERAL,
        "client-label",
        client_label
    ),
    flag!(
        "",
        "Let Programs Copy",
        "Programs in a terminal, also on other machines, can put text on the clipboard with OSC 52.",
        GENERAL,
        "clipboard-write",
        clipboard_write
    ),
    flag!(
        "",
        "Open Links with Ctrl+Click",
        "Links that programs mark, and web addresses in the text.",
        TERMINAL,
        "open-links",
        open_links
    ),
    flag!("", "Show Sidebar", "", GENERAL, "show-sidebar", show_sidebar),
    number!(
        "",
        "Sidebar Width",
        "",
        GENERAL,
        "sidebar-width",
        sidebar_width,
        SIDEBAR_WIDTHS,
        1.0,
        0
    ),
    flag!(
        "",
        "Group Activity by Session",
        "",
        GENERAL,
        "activity-by-session",
        activity_by_session
    ),
    text!(
        "",
        "Quick Terminal Host",
        "The host of the quick terminal’s session, by its label. Empty for this computer.",
        QUICK,
        "host",
        quick_host
    ),
    flag!(
        "",
        "Close When Focus Is Lost",
        "Hide the quick terminal when another window takes the keyboard.",
        QUICK,
        "hide-on-blur",
        quick_hide_on_blur
    ),
    number!(
        "",
        "Width",
        "How much of the screen’s width the quick terminal takes, in percent.",
        QUICK,
        "width",
        quick_width,
        (20.0, 100.0),
        5.0,
        0
    ),
    number!(
        "",
        "Height",
        "How much of the screen’s height the quick terminal takes, in percent.",
        QUICK,
        "height",
        quick_height,
        (20.0, 100.0),
        5.0,
        0
    ),
];

/// The setting whose action is `client.setting.` and `name`.
pub fn find(name: &str) -> Option<&'static SettingDef> {
    DEFS.iter().find(|def| !def.name.is_empty() && def.name == name)
}

/// The setting kept under a key of the file.
pub fn find_key(group: &str, key: &str) -> Option<&'static SettingDef> {
    DEFS.iter().find(|def| def.group == group && def.key == key)
}

/// The words of a font's face, such as `Bold Italic`. Empty for the
/// regular face.
fn font_face(font: &pango::FontDescription) -> String {
    let mut face = font.clone();
    face.unset_fields(pango::FontMask::FAMILY | pango::FontMask::SIZE);
    let face = face.to_string();
    if face == "Normal" { String::new() } else { face }
}

/// The desktop's monospace font.
pub fn system_monospace_font() -> pango::FontDescription {
    let name = gio::SettingsSchemaSource::default()
        .and_then(|source| source.lookup("org.gnome.desktop.interface", true))
        .map(|_| gio::Settings::new("org.gnome.desktop.interface").string("monospace-font-name"))
        .filter(|name| !name.is_empty())
        .map_or_else(|| DEFAULT_FONT.to_owned(), |name| name.to_string());
    pango::FontDescription::from_string(&name)
}

fn boolean_of(value: &Value) -> Option<bool> {
    match value {
        Value::Bool(value) => Some(*value),
        Value::String(text) => match text.as_str() {
            "true" | "on" | "yes" | "1" => Some(true),
            "false" | "off" | "no" | "0" => Some(false),
            _ => None,
        },
        Value::Number(number) => number.as_f64().map(|number| number != 0.0),
        _ => None,
    }
}

fn number_of(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

impl SettingDef {
    /// The name of the setting's action. `None` for a setting without one.
    pub fn action(&self) -> Option<String> {
        (!self.name.is_empty()).then(|| format!("client.setting.{}", self.name))
    }

    /// The arguments the setting's action takes. A name that ends in `?`
    /// is optional.
    pub fn action_args(&self) -> &'static [&'static str] {
        match self.kind {
            Kind::Bool { .. } | Kind::Choice { .. } => &["value?"],
            Kind::Number { .. } => &["value?", "increase?", "decrease?", "reset?"],
            Kind::Text { .. } => &["value"],
            Kind::Status(_) => &["value?", "tabs?", "notifications?", "sound?"],
        }
    }

    /// Changes the setting as its action says, from the action's arguments.
    /// The error is a sentence for the person who ran the action.
    pub fn apply(&self, settings: &mut Settings, args: &Value) -> Result<(), String> {
        let value = args.get("value").filter(|value| !value.is_null());
        match &self.kind {
            Kind::Bool { get, set } => {
                let next = match value {
                    Some(value) => boolean_of(value).ok_or("value must be true or false.")?,
                    None => !get(settings),
                };
                set(settings, next);
            }
            Kind::Choice { choices, get, set } => {
                let next = match value {
                    Some(value) => {
                        let wanted = value.as_str().unwrap_or_default();
                        choices
                            .iter()
                            .map(|(choice, _)| *choice)
                            .find(|choice| *choice == wanted)
                            .ok_or_else(|| {
                                let known: Vec<&str> = choices.iter().map(|(choice, _)| *choice).collect();
                                format!("value must be one of {}.", known.join(", "))
                            })?
                    }
                    // With no value, the choice after the current one.
                    None => {
                        let current = get(settings);
                        let position = choices.iter().position(|(choice, _)| *choice == current);
                        choices[position.map_or(0, |position| (position + 1) % choices.len())].0
                    }
                };
                set(settings, next);
            }
            Kind::Number {
                range, step, get, set, ..
            } => {
                let steps = |name: &str| args.get(name).and_then(number_of);
                let reset = args.get("reset").and_then(boolean_of).unwrap_or(false);
                let (increase, decrease) = (steps("increase"), steps("decrease"));
                let mut next = match value {
                    Some(value) => number_of(value).ok_or("value must be a number.")?,
                    None if reset => get(&Settings::default()),
                    None if increase.is_some() || decrease.is_some() => get(settings),
                    None => return Err("Give value, increase, decrease, or reset.".to_owned()),
                };
                next += (increase.unwrap_or(0.0) - decrease.unwrap_or(0.0)) * step;
                set(settings, next.clamp(range.0, range.1));
            }
            Kind::Text { set, .. } => {
                let text = value.and_then(Value::as_str).ok_or("value must be text.")?;
                set(settings, text);
            }
            Kind::Status(index) => {
                let status = &mut settings.status[*index];
                let flag = |name: &str| args.get(name).and_then(boolean_of);
                let parts = (flag("tabs"), flag("notifications"), flag("sound"));
                match (value, parts) {
                    (None, (None, None, None)) => *status = StatusActivity::all(!status.any()),
                    (value, (tabs, notifications, sound)) => {
                        if let Some(value) = value {
                            *status = StatusActivity::all(boolean_of(value).ok_or("value must be true or false.")?);
                        }
                        status.tabs = tabs.unwrap_or(status.tabs);
                        status.notifications = notifications.unwrap_or(status.notifications);
                        status.sound = sound.unwrap_or(status.sound);
                    }
                }
            }
        }
        Ok(())
    }

    /// The setting's value, written for a person.
    pub fn describe(&self, settings: &Settings) -> String {
        match &self.kind {
            Kind::Bool { get, .. } => if get(settings) { "On" } else { "Off" }.to_owned(),
            Kind::Choice { choices, get, .. } => {
                let current = get(settings);
                choices
                    .iter()
                    .find(|(choice, _)| *choice == current)
                    .map_or(current.clone(), |(_, label)| (*label).to_owned())
            }
            Kind::Number { get, digits, .. } => format!("{:.*}", *digits as usize, get(settings)),
            Kind::Text { get, .. } => get(settings),
            Kind::Status(index) => {
                let status = settings.status[*index];
                let parts: Vec<&str> = [
                    (status.tabs, "Tabs"),
                    (status.notifications, "Notifications"),
                    (status.sound, "Sound"),
                ]
                .iter()
                .filter(|(on, _)| *on)
                .map(|(_, name)| *name)
                .collect();
                if parts.is_empty() {
                    "Off".to_owned()
                } else {
                    parts.join(", ")
                }
            }
        }
    }

    fn read(&self, file: &glib::KeyFile, settings: &mut Settings) {
        if self.key.is_empty() {
            return;
        }
        match &self.kind {
            Kind::Bool { set, .. } => {
                if let Ok(value) = file.boolean(self.group, self.key) {
                    set(settings, value);
                }
            }
            Kind::Choice { choices, set, .. } => {
                if let Ok(value) = file.string(self.group, self.key) {
                    // An older file calls the desktop's appearance `system`.
                    let value = if value == "system" { "auto" } else { value.as_str() };
                    if choices.iter().any(|(choice, _)| *choice == value) {
                        set(settings, value);
                    }
                }
            }
            Kind::Number { range, set, .. } => {
                if let Ok(value) = file.double(self.group, self.key)
                    && value.is_finite()
                {
                    set(settings, value.clamp(range.0, range.1));
                }
            }
            Kind::Text { .. } => {
                if let Ok(value) = file.string(self.group, self.key) {
                    self.set_text(settings, &value);
                }
            }
            Kind::Status(index) => {
                let status = &mut settings.status[*index];
                let part = |name: &str, default: bool| {
                    file.boolean(self.group, &format!("{}-{name}", self.key))
                        .unwrap_or(default)
                };
                *status = StatusActivity {
                    tabs: part("tabs", status.tabs),
                    notifications: part("notifications", status.notifications),
                    sound: part("sound", status.sound),
                };
            }
        }
    }

    /// Sets a text setting to exactly what the file holds.
    fn set_text(&self, settings: &mut Settings, value: &str) {
        if self.name == "terminal.typography.font" {
            value.clone_into(&mut settings.font);
        } else if let Kind::Text { set, .. } = &self.kind {
            set(settings, value);
        }
    }

    fn write(&self, file: &glib::KeyFile, settings: &Settings) {
        if self.key.is_empty() {
            return;
        }
        match &self.kind {
            Kind::Bool { get, .. } => file.set_boolean(self.group, self.key, get(settings)),
            Kind::Choice { get, .. } | Kind::Text { get, .. } => file.set_string(self.group, self.key, &get(settings)),
            Kind::Number { get, .. } => file.set_double(self.group, self.key, get(settings)),
            Kind::Status(index) => {
                let status = settings.status[*index];
                for (name, value) in [
                    ("tabs", status.tabs),
                    ("notifications", status.notifications),
                    ("sound", status.sound),
                ] {
                    file.set_boolean(self.group, &format!("{}-{name}", self.key), value);
                }
            }
        }
    }
}

impl Settings {
    /// Where the settings are kept: `rex-gnome/settings.ini` in the user's
    /// configuration directory.
    pub fn path() -> PathBuf {
        glib::user_config_dir().join("rex-gnome/settings.ini")
    }

    /// Reads the settings. A missing file or key gives the default.
    pub fn load() -> Self {
        let file = glib::KeyFile::new();
        // A file that is missing or damaged leaves the key file empty.
        let _ = file.load_from_file(Self::path(), glib::KeyFileFlags::NONE);
        Self::from_key_file(&file)
    }

    fn from_key_file(file: &glib::KeyFile) -> Self {
        let mut settings = Self::default();
        // Keys that older versions wrote, before the settings they belong
        // to had more than two values. A newer key wins when both are there.
        if let Ok(shown) = file.boolean(PANES, "headers") {
            settings.pane_headers = if shown { "always_show" } else { "hidden" }.to_owned();
        }
        if let Ok(blink) = file.boolean(TERMINAL, "cursor-blink") {
            settings.cursor_blink = if blink { "normal" } else { "off" }.to_owned();
        }
        if let Ok(close) = file.boolean(GENERAL, "close-empty-sessions") {
            settings.close_empty_sessions = close;
        }
        if let Ok(done) = file.boolean(NOTIFICATIONS, "done") {
            settings.status[3].notifications = done;
        }
        for def in DEFS {
            def.read(file, &mut settings);
        }
        settings
    }

    fn to_key_file(&self) -> glib::KeyFile {
        let file = glib::KeyFile::new();
        for def in DEFS {
            def.write(&file, self);
        }
        file
    }

    /// Writes the settings to their file.
    pub fn save(&self) {
        let path = Self::path();
        if let Some(directory) = path.parent()
            && let Err(error) = std::fs::create_dir_all(directory)
        {
            tracing::warn!(%error, "could not create the settings directory");
            return;
        }
        if let Err(error) = self.to_key_file().save_to_file(&path) {
            tracing::warn!(%error, "could not save the settings");
        }
    }

    /// The terminal font with its size: the one chosen, or the desktop's.
    pub fn font_description(&self) -> pango::FontDescription {
        let mut font = if self.font.is_empty() {
            system_monospace_font()
        } else {
            pango::FontDescription::from_string(&self.font)
        };
        if font.size() <= 0 {
            font.set_size(11 * pango::SCALE);
        }
        font
    }

    /// What a status does. A status without settings of its own, such as
    /// `idle`, does nothing.
    pub fn status_activity(&self, state: &str) -> StatusActivity {
        STATUSES
            .iter()
            .position(|known| *known == state)
            .map_or(StatusActivity::all(false), |index| self.status[index])
    }

    /// The time between cursor blinks, or `None` when the cursor is steady.
    pub fn cursor_blink_interval(&self) -> Option<std::time::Duration> {
        let milliseconds = match self.cursor_blink.as_str() {
            "off" => return None,
            "slow" => 900.0,
            "fast" => 300.0,
            "custom" => self.cursor_interval,
            _ => 600.0,
        };
        Some(std::time::Duration::from_millis(milliseconds as u64))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn round_trips_through_a_key_file() {
        let mut settings = Settings {
            color_scheme: ColorScheme::Dark,
            system_colors: true,
            theme_light: "Solarized Light".to_owned(),
            theme_dark: "Nord".to_owned(),
            font: "JetBrains Mono 12".to_owned(),
            line_height: 1.35,
            pane_headers: "on_hover".to_owned(),
            inactive_pane_opacity: 0.5,
            animation_style: "natural".to_owned(),
            super_shortcuts: true,
            copy_on_select: true,
            clipboard_write: false,
            remote_control: true,
            show_sidebar: true,
            sidebar_width: 312.0,
            activity_by_session: true,
            notifications: false,
            cursor_style: "bar".to_owned(),
            cursor_blink: "fast".to_owned(),
            open_links: false,
            smooth_scrolling: false,
            smooth_resizing: false,
            smooth_cursor: true,
            cursor_effects: true,
            cursor_effect: "comet".to_owned(),
            copy_flash: true,
            close_empty_sessions: false,
            toolbar_layout: "right".to_owned(),
            toolbar_size: "compact".to_owned(),
            tab_icon_count: 5.0,
            default_folder: "~/code".to_owned(),
            ..Settings::default()
        };
        settings.status[3] = StatusActivity {
            tabs: false,
            notifications: true,
            sound: false,
        };
        assert_eq!(Settings::from_key_file(&settings.to_key_file()), settings);
    }

    #[test]
    fn missing_and_wild_values_get_defaults() {
        let file = glib::KeyFile::new();
        assert_eq!(Settings::from_key_file(&file), Settings::default());

        file.set_double(APPEARANCE, "line-height", 40.0);
        file.set_double(PANES, "inactive-opacity", -3.0);
        file.set_string(APPEARANCE, "color-scheme", "sepia");
        file.set_string(TERMINAL, "cursor-style", "wedge");
        let settings = Settings::from_key_file(&file);
        assert_eq!(settings.line_height, 2.0);
        assert_eq!(settings.inactive_pane_opacity, 0.3);
        assert_eq!(settings.color_scheme, ColorScheme::System);
        assert_eq!(settings.cursor_style, "block");
    }

    #[test]
    fn reads_the_keys_of_older_versions() {
        let file = glib::KeyFile::new();
        file.set_boolean(PANES, "headers", false);
        file.set_boolean(TERMINAL, "cursor-blink", false);
        file.set_boolean(GENERAL, "close-empty-sessions", false);
        file.set_boolean(NOTIFICATIONS, "done", false);
        file.set_string(APPEARANCE, "color-scheme", "system");
        let settings = Settings::from_key_file(&file);
        assert_eq!(settings.pane_headers, "hidden");
        assert_eq!(settings.cursor_blink, "off");
        assert!(!settings.close_empty_sessions);
        assert!(!settings.status[3].notifications);
        assert_eq!(settings.color_scheme, ColorScheme::System);
    }

    #[test]
    fn no_two_settings_share_a_name_or_a_key() {
        for (index, def) in DEFS.iter().enumerate() {
            for other in &DEFS[index + 1..] {
                assert!(
                    def.name.is_empty() || def.name != other.name,
                    "{} is listed twice",
                    def.name
                );
                assert!(
                    def.key.is_empty() || (def.group, def.key) != (other.group, other.key),
                    "{}/{} is used twice",
                    def.group,
                    def.key
                );
            }
        }
    }

    fn apply(name: &str, settings: &mut Settings, args: Value) -> Result<(), String> {
        find(name).expect("a setting").apply(settings, &args)
    }

    #[test]
    fn actions_change_settings_as_rex_for_mac_does() {
        let mut settings = Settings::default();
        // A switch: a value sets it, and no value toggles it.
        let copy = "terminal.selection.copy_on_select";
        apply(copy, &mut settings, json!({})).unwrap();
        assert!(settings.copy_on_select);
        apply(copy, &mut settings, json!({"value": false})).unwrap();
        assert!(!settings.copy_on_select);
        assert!(apply(copy, &mut settings, json!({"value": "maybe"})).is_err());

        // A choice: a value selects it, and no value moves to the next.
        let scheme = "interface.appearance.scheme";
        apply(scheme, &mut settings, Value::Null).unwrap();
        assert_eq!(settings.color_scheme, ColorScheme::Light);
        apply(scheme, &mut settings, json!({"value": "auto"})).unwrap();
        assert_eq!(settings.color_scheme, ColorScheme::System);
        assert!(apply(scheme, &mut settings, json!({"value": "sepia"})).is_err());
        apply(
            "interface.tab_closing.last_tab",
            &mut settings,
            json!({"value": "keep_session"}),
        )
        .unwrap();
        assert!(!settings.close_empty_sessions);

        // A number: a value, steps, or a reset, kept inside its range.
        let count = "interface.tabs.count";
        apply(count, &mut settings, json!({"value": 1})).unwrap();
        assert_eq!(settings.tab_icon_count, 1.0);
        apply(count, &mut settings, json!({"increase": 2})).unwrap();
        assert_eq!(settings.tab_icon_count, 3.0);
        apply(count, &mut settings, json!({"decrease": 9})).unwrap();
        assert_eq!(settings.tab_icon_count, 0.0);
        apply(count, &mut settings, json!({"value": 99})).unwrap();
        assert_eq!(settings.tab_icon_count, 5.0);
        apply(count, &mut settings, json!({"reset": true})).unwrap();
        assert_eq!(settings.tab_icon_count, 3.0);
        assert!(apply(count, &mut settings, json!({})).is_err());

        // Text needs a value.
        apply("themes.dark.palette", &mut settings, json!({"value": "Nord"})).unwrap();
        assert_eq!(settings.theme_dark, "Nord");
        assert!(apply("themes.dark.palette", &mut settings, json!({})).is_err());

        // A status: every part at once, one part, or a toggle.
        let done = "notifications.activity.status_done";
        apply(done, &mut settings, json!({"value": false})).unwrap();
        assert_eq!(settings.status[3], StatusActivity::all(false));
        apply(done, &mut settings, json!({"tabs": true})).unwrap();
        assert!(settings.status[3].tabs && !settings.status[3].sound);
        apply(done, &mut settings, json!({})).unwrap();
        assert_eq!(settings.status[3], StatusActivity::all(false));
    }

    #[test]
    fn the_font_actions_change_one_part_of_the_font() {
        let mut settings = Settings {
            font: "DejaVu Sans Mono 12".to_owned(),
            ..Settings::default()
        };
        apply("terminal.typography.size", &mut settings, json!({"increase": 2})).unwrap();
        assert_eq!(settings.font, "DejaVu Sans Mono 14");
        apply(
            "terminal.typography.font",
            &mut settings,
            json!({"value": "Liberation Mono"}),
        )
        .unwrap();
        assert_eq!(settings.font, "Liberation Mono 14");
        apply("terminal.typography.style", &mut settings, json!({"value": "Bold"})).unwrap();
        assert_eq!(settings.font, "Liberation Mono Bold 14");
        apply("terminal.typography.style", &mut settings, json!({"value": ""})).unwrap();
        assert_eq!(settings.font, "Liberation Mono 14");
        apply("terminal.typography.font", &mut settings, json!({"value": ""})).unwrap();
        assert_eq!(settings.font, "");
    }
}
