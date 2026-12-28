//! Terminal color themes.
//!
//! A theme sets a terminal's default colors, and the app's own colors follow
//! from them. Themes are files in Ghostty's theme format, so a theme made
//! for Ghostty works here: a few come with the app, and more are read from
//! the user's Ghostty and rex-gnome theme directories.
//!
//! The client that owns a block sets the terminal's colors on the server
//! with `set_theme`, and every client's stream then carries them.

use std::path::PathBuf;
use std::sync::LazyLock;

use ghostty_vt::Rgb;
use gtk::{gdk, glib};
use serde_json::{Value, json};

/// The default colors of a terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TerminalTheme {
    pub name: String,
    pub background: Rgb,
    pub foreground: Rgb,
    pub cursor: Rgb,
    pub selection_background: Rgb,
    pub selection_foreground: Rgb,
    /// The 16 ANSI colors.
    pub ansi: [Rgb; 16],
}

pub const DEFAULT_LIGHT: &str = "Primer Light";
pub const DEFAULT_DARK: &str = "Primer Dark";

/// The themes that come with the app. The default pair is built on GitHub's
/// Primer colors, like the default theme of Rex for Mac.
const BUILT_IN: &[(&str, &str)] = &[
    ("Primer Light", include_str!("../data/themes/Primer Light")),
    ("Primer Dark", include_str!("../data/themes/Primer Dark")),
    ("Adwaita", include_str!("../data/themes/Adwaita")),
    ("Adwaita Dark", include_str!("../data/themes/Adwaita Dark")),
    ("Atom One Dark", include_str!("../data/themes/Atom One Dark")),
    ("Atom One Light", include_str!("../data/themes/Atom One Light")),
    ("Ayu", include_str!("../data/themes/Ayu")),
    ("Ayu Light", include_str!("../data/themes/Ayu Light")),
    ("Catppuccin Frappe", include_str!("../data/themes/Catppuccin Frappe")),
    ("Catppuccin Latte", include_str!("../data/themes/Catppuccin Latte")),
    (
        "Catppuccin Macchiato",
        include_str!("../data/themes/Catppuccin Macchiato"),
    ),
    ("Catppuccin Mocha", include_str!("../data/themes/Catppuccin Mocha")),
    ("Dracula", include_str!("../data/themes/Dracula")),
    (
        "Everforest Dark Hard",
        include_str!("../data/themes/Everforest Dark Hard"),
    ),
    ("GitHub Dark", include_str!("../data/themes/GitHub Dark")),
    (
        "GitHub Light Default",
        include_str!("../data/themes/GitHub Light Default"),
    ),
    ("Gruvbox Dark", include_str!("../data/themes/Gruvbox Dark")),
    ("Gruvbox Light", include_str!("../data/themes/Gruvbox Light")),
    ("Kanagawa Wave", include_str!("../data/themes/Kanagawa Wave")),
    ("Material", include_str!("../data/themes/Material")),
    ("Monokai Pro", include_str!("../data/themes/Monokai Pro")),
    ("Night Owl", include_str!("../data/themes/Night Owl")),
    ("Nord", include_str!("../data/themes/Nord")),
    ("Nord Light", include_str!("../data/themes/Nord Light")),
    ("One Half Dark", include_str!("../data/themes/One Half Dark")),
    ("One Half Light", include_str!("../data/themes/One Half Light")),
    ("Rose Pine", include_str!("../data/themes/Rose Pine")),
    ("Rose Pine Dawn", include_str!("../data/themes/Rose Pine Dawn")),
    ("Selenized Dark", include_str!("../data/themes/Selenized Dark")),
    ("Selenized Light", include_str!("../data/themes/Selenized Light")),
    ("Solarized Dark", include_str!("../data/themes/Solarized Dark")),
    ("Solarized Light", include_str!("../data/themes/Solarized Light")),
    ("Tokyo Night", include_str!("../data/themes/Tokyo Night")),
    ("Zenburn", include_str!("../data/themes/Zenburn")),
];

static BUILT_IN_THEMES: LazyLock<Vec<TerminalTheme>> = LazyLock::new(|| {
    BUILT_IN
        .iter()
        .map(|(name, text)| TerminalTheme::parse(name, text).expect("the built-in themes are complete"))
        .collect()
});

fn parse_color(value: &str) -> Option<Rgb> {
    let hex = value.trim().trim_start_matches('#');
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let channel = |range: std::ops::Range<usize>| u8::from_str_radix(&hex[range], 16).ok();
    Some(Rgb::new(channel(0..2)?, channel(2..4)?, channel(4..6)?))
}

pub fn hex(color: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", color.r, color.g, color.b)
}

/// A color of GTK's, without its transparency.
pub fn from_rgba(color: &gdk::RGBA) -> Rgb {
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    Rgb::new(channel(color.red()), channel(color.green()), channel(color.blue()))
}

/// How bright a color looks, from 0 for black to 1 for white.
fn luminance(color: Rgb) -> f64 {
    (0.2126 * f64::from(color.r) + 0.7152 * f64::from(color.g) + 0.0722 * f64::from(color.b)) / 255.0
}

/// Blends `amount` of `other` into `color`.
pub fn mix(color: Rgb, other: Rgb, amount: f64) -> Rgb {
    let channel = |a: u8, b: u8| (f64::from(a) + (f64::from(b) - f64::from(a)) * amount).round() as u8;
    Rgb::new(
        channel(color.r, other.r),
        channel(color.g, other.g),
        channel(color.b, other.b),
    )
}

impl TerminalTheme {
    /// Reads a theme in Ghostty's format: `key = value` lines, with the 16
    /// ANSI colors as `palette = N=#rrggbb`. Returns `None` unless the theme
    /// has a background and a foreground.
    pub fn parse(name: &str, text: &str) -> Option<Self> {
        let mut background = None;
        let mut foreground = None;
        let mut cursor = None;
        let mut selection_background = None;
        let mut selection_foreground = None;
        let mut ansi = ghostty_vt::default_palette();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                "background" => background = parse_color(value),
                "foreground" => foreground = parse_color(value),
                "cursor-color" => cursor = parse_color(value),
                "selection-background" => selection_background = parse_color(value),
                "selection-foreground" => selection_foreground = parse_color(value),
                "palette" => {
                    if let Some((index, color)) = value.split_once('=')
                        && let (Ok(index), Some(color)) = (index.trim().parse::<usize>(), parse_color(color))
                        && index < 256
                    {
                        ansi[index] = color;
                    }
                }
                _ => {}
            }
        }
        let background = background?;
        let foreground = foreground?;
        let mut colors = [Rgb::default(); 16];
        colors.copy_from_slice(&ansi[..16]);
        Some(Self {
            name: name.to_owned(),
            background,
            foreground,
            cursor: cursor.unwrap_or(foreground),
            selection_background: selection_background.unwrap_or(foreground),
            selection_foreground: selection_foreground.unwrap_or(background),
            ansi: colors,
        })
    }

    /// Whether the theme is light text on a dark background.
    pub fn is_dark(&self) -> bool {
        luminance(self.background) < 0.5
    }

    /// The arguments of `com.superlogical.terminal.set_theme` for this theme.
    pub fn set_theme_args(&self) -> Value {
        let palette: Vec<String> = self
            .ansi
            .iter()
            .enumerate()
            .map(|(index, color)| format!("{index}={}", hex(*color)))
            .collect();
        json!({
            "foreground": hex(self.foreground),
            "background": hex(self.background),
            "cursor": hex(self.cursor),
            "palette": palette,
            "scheme": if self.is_dark() { "dark" } else { "light" },
        })
    }
}

/// The directories that hold the user's theme files, in the order searched.
fn theme_directories() -> Vec<PathBuf> {
    let config = glib::user_config_dir();
    vec![
        config.join("rex-gnome/themes"),
        config.join("ghostty/themes"),
        PathBuf::from("/usr/share/ghostty/themes"),
    ]
}

/// Reads an iTerm color file, a property list of colors with their
/// components as fractions, as a theme in Ghostty's format.
pub fn itermcolors_to_ghostty(text: &str) -> Option<String> {
    // The value of a key: the dict that follows it.
    let dict_for = |key: &str| -> Option<&str> {
        let start = text.find(&format!("<key>{key}</key>"))?;
        let rest = &text[start..];
        let open = rest.find("<dict>")?;
        let close = rest[open..].find("</dict>")?;
        Some(&rest[open..open + close])
    };
    let component = |dict: &str, name: &str| -> Option<f64> {
        let key = format!("<key>{name} Component</key>");
        let start = dict.find(&key)? + key.len();
        // The value is the element right after the key, before the next key.
        let rest = &dict[start..];
        let rest = &rest[..rest.find("<key>").unwrap_or(rest.len())];
        let open = rest
            .find("<real>")
            .map(|at| at + 6)
            .or_else(|| rest.find("<integer>").map(|at| at + 9))?;
        let close = rest[open..].find('<')?;
        rest[open..open + close].trim().parse().ok()
    };
    let color = |key: &str| -> Option<String> {
        let dict = dict_for(key)?;
        let channel = |name| Some((component(dict, name)?.clamp(0.0, 1.0) * 255.0).round() as u8);
        Some(hex(Rgb {
            r: channel("Red")?,
            g: channel("Green")?,
            b: channel("Blue")?,
        }))
    };
    let mut out = String::new();
    for index in 0..16 {
        out.push_str(&format!(
            "palette = {index}={}\n",
            color(&format!("Ansi {index} Color"))?
        ));
    }
    out.push_str(&format!("background = {}\n", color("Background Color")?));
    out.push_str(&format!("foreground = {}\n", color("Foreground Color")?));
    for (key, ghostty) in [
        ("Cursor Color", "cursor-color"),
        ("Selection Color", "selection-background"),
        ("Selected Text Color", "selection-foreground"),
    ] {
        if let Some(value) = color(key) {
            out.push_str(&format!("{ghostty} = {value}\n"));
        }
    }
    Some(out)
}

/// Copies a Ghostty theme or an iTerm color file into the app's themes, as
/// a Ghostty theme named after the file. Returns the theme's name.
pub fn import(path: &std::path::Path) -> Result<String, String> {
    let text = std::fs::read_to_string(path).map_err(|error| format!("Couldn’t read {}: {error}", path.display()))?;
    let name = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|name| !name.is_empty())
        .ok_or_else(|| "The theme file has no name.".to_owned())?
        .to_owned();
    let ghostty = if text.contains("<plist") {
        itermcolors_to_ghostty(&text).ok_or_else(|| format!("{name} is not an iTerm color file Rex can read."))?
    } else {
        text
    };
    if TerminalTheme::parse(&name, &ghostty).is_none() {
        return Err(format!("{name} has no background and foreground colors."));
    }
    let directory = glib::user_config_dir().join("rex-gnome/themes");
    std::fs::create_dir_all(&directory).map_err(|error| format!("Couldn’t save the theme: {error}"))?;
    std::fs::write(directory.join(&name), ghostty).map_err(|error| format!("Couldn’t save the theme: {error}"))?;
    Ok(name)
}

/// Every theme the app can use: the built-in ones first, then the user's,
/// sorted by name. A user's theme replaces a built-in one of the same name.
pub fn all() -> Vec<TerminalTheme> {
    let mut themes: Vec<TerminalTheme> = BUILT_IN_THEMES.clone();
    let mut found: Vec<TerminalTheme> = Vec::new();
    for directory in theme_directories() {
        let Ok(entries) = std::fs::read_dir(directory) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            if found.iter().any(|theme| theme.name == name) {
                continue;
            }
            if let Some(theme) = std::fs::read_to_string(&path)
                .ok()
                .and_then(|text| TerminalTheme::parse(name, &text))
            {
                found.push(theme);
            }
        }
    }
    found.sort_by_key(|theme| theme.name.to_lowercase());
    for theme in found {
        match themes.iter_mut().find(|existing| existing.name == theme.name) {
            Some(existing) => *existing = theme,
            None => themes.push(theme),
        }
    }
    themes
}

/// The theme with this name, or the default for the appearance.
pub fn find(name: &str, dark: bool) -> TerminalTheme {
    all()
        .into_iter()
        .find(|theme| theme.name == name)
        .unwrap_or_else(|| default_for(dark))
}

/// The default theme for the light or dark appearance.
pub fn default_for(dark: bool) -> TerminalTheme {
    let name = if dark { DEFAULT_DARK } else { DEFAULT_LIGHT };
    BUILT_IN_THEMES
        .iter()
        .find(|theme| theme.name == name)
        .cloned()
        .expect("the default themes are built in")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_iterm_color_files() {
        let mut plist = String::from("<?xml version=\"1.0\"?><plist version=\"1.0\"><dict>");
        let entry = |key: &str, r: f64, g: f64, b: f64| {
            format!(
                "<key>{key}</key><dict><key>Blue Component</key><real>{b}</real>\
                 <key>Green Component</key><real>{g}</real><key>Red Component</key><real>{r}</real></dict>"
            )
        };
        for index in 0..16 {
            plist.push_str(&entry(
                &format!("Ansi {index} Color"),
                0.0,
                0.0,
                f64::from(index) / 15.0,
            ));
        }
        plist.push_str(&entry("Background Color", 0.0, 0.0, 0.0));
        plist.push_str(&entry("Foreground Color", 1.0, 1.0, 1.0));
        plist.push_str(&entry("Cursor Color", 1.0, 0.5, 0.0));
        plist.push_str("</dict></plist>");
        let ghostty = itermcolors_to_ghostty(&plist).unwrap();
        assert!(ghostty.contains("palette = 15=#0000ff"), "{ghostty}");
        assert!(ghostty.contains("background = #000000"));
        assert!(ghostty.contains("cursor-color = #ff8000"));
        let theme = TerminalTheme::parse("Imported", &ghostty).unwrap();
        assert_eq!(theme.foreground, Rgb { r: 255, g: 255, b: 255 });
        assert!(itermcolors_to_ghostty("<plist><dict></dict></plist>").is_none());
        // A whole number is read from its own key, not the next one's.
        let mixed = plist.replace(
            "<key>Foreground Color</key><dict><key>Blue Component</key><real>1</real>",
            "<key>Foreground Color</key><dict><key>Blue Component</key><integer>0</integer>",
        );
        let theme = TerminalTheme::parse("Mixed", &itermcolors_to_ghostty(&mixed).unwrap()).unwrap();
        assert_eq!(theme.foreground, Rgb { r: 255, g: 255, b: 0 });
    }

    #[test]
    fn built_in_themes_are_complete() {
        assert_eq!(BUILT_IN_THEMES.len(), BUILT_IN.len());
        let light = default_for(false);
        assert_eq!(light.name, "Primer Light");
        assert!(!light.is_dark());
        assert_eq!(light.background, Rgb::new(0xff, 0xff, 0xff));
        assert_eq!(light.ansi[1], Rgb::new(0xcf, 0x22, 0x2e));
        assert_eq!(light.ansi[15], Rgb::new(0x8c, 0x95, 0x9f));
        assert!(default_for(true).is_dark());
        let light = [
            "Primer Light",
            "Adwaita",
            "Solarized Light",
            "Gruvbox Light",
            "Catppuccin Latte",
            "Atom One Light",
            "Ayu Light",
            "GitHub Light Default",
            "Nord Light",
            "One Half Light",
            "Rose Pine Dawn",
            "Selenized Light",
            "Material",
        ];
        for theme in BUILT_IN_THEMES.iter() {
            assert_eq!(theme.is_dark(), !light.contains(&theme.name.as_str()), "{}", theme.name);
        }
    }

    #[test]
    fn reads_ghostty_theme_files() {
        let theme = TerminalTheme::parse(
            "Mine",
            "# a comment\nbackground = 101010\nforeground=#f0f0f0\npalette = 1=#ff0000\npalette = 300=#00ff00\nunknown = 1\n",
        )
        .unwrap();
        assert_eq!(theme.background, Rgb::new(0x10, 0x10, 0x10));
        assert_eq!(theme.ansi[1], Rgb::new(0xff, 0, 0));
        // What a theme leaves out comes from its other colors.
        assert_eq!(theme.cursor, theme.foreground);
        assert_eq!(theme.selection_background, theme.foreground);
        assert_eq!(theme.selection_foreground, theme.background);
        assert!(theme.is_dark());

        assert!(TerminalTheme::parse("Empty", "palette = 0=#000000").is_none());
    }

    #[test]
    fn writes_set_theme_arguments() {
        let args = default_for(false).set_theme_args();
        assert_eq!(args["background"], "#ffffff");
        assert_eq!(args["scheme"], "light");
        assert_eq!(args["palette"][1], "1=#cf222e");
        assert_eq!(args["palette"].as_array().unwrap().len(), 16);
        assert_eq!(default_for(true).set_theme_args()["scheme"], "dark");
    }

    #[test]
    fn falls_back_on_the_default_theme() {
        assert_eq!(find("No Such Theme", true).name, DEFAULT_DARK);
        assert_eq!(find("Nord", false).name, "Nord");
    }

    #[test]
    fn blends_colors() {
        let black = Rgb::new(0, 0, 0);
        let white = Rgb::new(255, 255, 255);
        assert_eq!(mix(black, white, 0.5), Rgb::new(128, 128, 128));
        assert_eq!(mix(black, white, 0.0), black);
        assert_eq!(hex(mix(black, white, 1.0)), "#ffffff");
    }
}
