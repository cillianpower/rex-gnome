//! The app's settings, kept in a file in the user's configuration directory.

use std::path::PathBuf;

use gtk::glib;

use crate::theme;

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
            Self::System => "system",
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

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub color_scheme: ColorScheme,
    /// The theme for the light appearance, by name.
    pub theme_light: String,
    /// The theme for the dark appearance.
    pub theme_dark: String,
    /// The terminal font, such as `JetBrains Mono 12`. Empty for the
    /// desktop's monospace font.
    pub font: String,
    /// How tall a row is, as a multiple of the font's line.
    pub line_height: f64,
    /// Whether each pane has a header with its title and buttons.
    pub pane_headers: bool,
    /// How opaque a pane without the focus is, from 0.3 to 1.
    pub inactive_pane_opacity: f64,
    /// Whether selecting text also copies it to the clipboard.
    pub copy_on_select: bool,
    /// Whether programs may copy text to the clipboard with OSC 52.
    pub clipboard_write: bool,
    /// Whether other clients may run this app's actions, as with
    /// `rex -C CLIENT do ACTION`.
    pub remote_control: bool,
    /// Whether the sidebar is open.
    pub show_sidebar: bool,
    /// Whether Activity groups programs by session, not by how much they
    /// need the person.
    pub activity_by_session: bool,
    /// Whether programs' notifications and status changes show on the
    /// desktop while the window is in the background.
    pub notifications: bool,
    /// Whether a program finishing its work notifies, as well as one that
    /// is blocked or failed.
    pub notify_done: bool,
    /// The cursor's shape when a program doesn't choose one: block, bar,
    /// or underline.
    pub cursor_style: String,
    /// Whether the cursor blinks when a program doesn't choose.
    pub cursor_blink: bool,
    /// Whether Ctrl+click opens links.
    pub open_links: bool,
    /// Whether a session ends when its last tab closes, as in Rex for Mac.
    /// Otherwise it stays, with no tabs.
    pub close_empty_sessions: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            color_scheme: ColorScheme::System,
            theme_light: theme::DEFAULT_LIGHT.to_owned(),
            theme_dark: theme::DEFAULT_DARK.to_owned(),
            font: String::new(),
            line_height: 1.2,
            pane_headers: true,
            inactive_pane_opacity: 0.7,
            copy_on_select: false,
            clipboard_write: true,
            remote_control: false,
            show_sidebar: false,
            activity_by_session: false,
            notifications: true,
            notify_done: true,
            cursor_style: "block".to_owned(),
            cursor_blink: true,
            open_links: true,
            close_empty_sessions: true,
        }
    }
}

const APPEARANCE: &str = "appearance";
const PANES: &str = "panes";
const GENERAL: &str = "general";
const NOTIFICATIONS: &str = "notifications";
const TERMINAL: &str = "terminal";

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
        let defaults = Self::default();
        let string = |group: &str, key: &str, default: &str| {
            file.string(group, key)
                .map_or_else(|_| default.to_owned(), |value| value.to_string())
        };
        let boolean = |group: &str, key: &str, default: bool| file.boolean(group, key).unwrap_or(default);
        let number = |group: &str, key: &str, default: f64, range: std::ops::RangeInclusive<f64>| {
            file.double(group, key)
                .ok()
                .filter(|value| value.is_finite())
                .map_or(default, |value| value.clamp(*range.start(), *range.end()))
        };
        Self {
            color_scheme: ColorScheme::from_name(&string(APPEARANCE, "color-scheme", "system")),
            theme_light: string(APPEARANCE, "theme-light", &defaults.theme_light),
            theme_dark: string(APPEARANCE, "theme-dark", &defaults.theme_dark),
            font: string(APPEARANCE, "font", ""),
            line_height: number(APPEARANCE, "line-height", defaults.line_height, 1.0..=2.0),
            pane_headers: boolean(PANES, "headers", defaults.pane_headers),
            inactive_pane_opacity: number(PANES, "inactive-opacity", defaults.inactive_pane_opacity, 0.3..=1.0),
            copy_on_select: boolean(GENERAL, "copy-on-select", defaults.copy_on_select),
            clipboard_write: boolean(GENERAL, "clipboard-write", defaults.clipboard_write),
            remote_control: boolean(GENERAL, "remote-control", defaults.remote_control),
            show_sidebar: boolean(GENERAL, "show-sidebar", defaults.show_sidebar),
            activity_by_session: boolean(GENERAL, "activity-by-session", defaults.activity_by_session),
            notifications: boolean(NOTIFICATIONS, "enabled", defaults.notifications),
            notify_done: boolean(NOTIFICATIONS, "done", defaults.notify_done),
            cursor_style: match string(TERMINAL, "cursor-style", &defaults.cursor_style).as_str() {
                style @ ("block" | "bar" | "underline") => style.to_owned(),
                _ => defaults.cursor_style.clone(),
            },
            cursor_blink: boolean(TERMINAL, "cursor-blink", defaults.cursor_blink),
            open_links: boolean(TERMINAL, "open-links", defaults.open_links),
            close_empty_sessions: boolean(GENERAL, "close-empty-sessions", defaults.close_empty_sessions),
        }
    }

    fn to_key_file(&self) -> glib::KeyFile {
        let file = glib::KeyFile::new();
        file.set_string(APPEARANCE, "color-scheme", self.color_scheme.name());
        file.set_string(APPEARANCE, "theme-light", &self.theme_light);
        file.set_string(APPEARANCE, "theme-dark", &self.theme_dark);
        file.set_string(APPEARANCE, "font", &self.font);
        file.set_double(APPEARANCE, "line-height", self.line_height);
        file.set_boolean(PANES, "headers", self.pane_headers);
        file.set_double(PANES, "inactive-opacity", self.inactive_pane_opacity);
        file.set_boolean(GENERAL, "copy-on-select", self.copy_on_select);
        file.set_boolean(GENERAL, "clipboard-write", self.clipboard_write);
        file.set_boolean(GENERAL, "remote-control", self.remote_control);
        file.set_boolean(GENERAL, "show-sidebar", self.show_sidebar);
        file.set_boolean(GENERAL, "activity-by-session", self.activity_by_session);
        file.set_boolean(NOTIFICATIONS, "enabled", self.notifications);
        file.set_boolean(NOTIFICATIONS, "done", self.notify_done);
        file.set_string(TERMINAL, "cursor-style", &self.cursor_style);
        file.set_boolean(TERMINAL, "cursor-blink", self.cursor_blink);
        file.set_boolean(TERMINAL, "open-links", self.open_links);
        file.set_boolean(GENERAL, "close-empty-sessions", self.close_empty_sessions);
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_through_a_key_file() {
        let settings = Settings {
            color_scheme: ColorScheme::Dark,
            theme_light: "Solarized Light".to_owned(),
            theme_dark: "Nord".to_owned(),
            font: "JetBrains Mono 12".to_owned(),
            line_height: 1.35,
            pane_headers: false,
            inactive_pane_opacity: 0.5,
            copy_on_select: true,
            clipboard_write: false,
            remote_control: true,
            show_sidebar: true,
            activity_by_session: true,
            notifications: false,
            notify_done: false,
            cursor_style: "bar".to_owned(),
            cursor_blink: false,
            open_links: false,
            close_empty_sessions: false,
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
        let settings = Settings::from_key_file(&file);
        assert_eq!(settings.line_height, 2.0);
        assert_eq!(settings.inactive_pane_opacity, 0.3);
        assert_eq!(settings.color_scheme, ColorScheme::System);
    }
}
