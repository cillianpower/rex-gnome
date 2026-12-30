//! The app's own styles, on top of libadwaita's.
//!
//! The sizes follow the opaque "Classic" look of Rex for Mac: a flat window,
//! tabs as pills in a tray, and panes as rounded cards. The colors come from
//! the terminal theme, so the window matches its terminals. With the system
//! colors on, they come from libadwaita, so the window matches other apps.

use std::cell::RefCell;

use ghostty_vt::Rgb;
use gtk::gdk;

use crate::theme::{self, TerminalTheme, hex, mix};

/// The colors the styles are written with.
struct Tokens {
    canvas: String,
    sidebar: String,
    text: String,
    text_secondary: String,
    tray: String,
    tab_text: String,
    tab_selected: String,
    tab_outline: String,
    hover: String,
    pane: String,
    pane_border: String,
    pane_border_focused: String,
    raised: String,
    stroke: String,
    control: String,
    highlight: String,
    highlight_text: String,
    /// Behind what lies over a terminal, which has to hide the text there.
    chip: String,
    header_over: String,
    accent: String,
    success: String,
    warning: String,
    danger: String,
    magenta: String,
    cyan: String,
}

fn rgba(color: Rgb, alpha: f64) -> String {
    format!("rgba({}, {}, {}, {alpha})", color.r, color.g, color.b)
}

/// The window colors of Rex for Mac's default theme in its opaque style, for
/// the two default themes. Every other theme gets colors worked out from
/// its own.
fn primer_tokens(dark: bool) -> Tokens {
    let token = |light: &str, dark_value: &str| if dark { dark_value } else { light }.to_owned();
    Tokens {
        canvas: token("#f6f7f9", "#090d13"),
        sidebar: token("#f6f7f9", "#090d13"),
        text: token("#1f2328", "#e6edf3"),
        text_secondary: token("#696d71", "#82878c"),
        tray: token("rgba(31, 35, 40, 0.06)", "#1e2023"),
        tab_text: token("#5f6165", "#aab0b6"),
        tab_selected: token("#fafbfc", "#2c3034"),
        tab_outline: token("rgba(31, 35, 40, 0.10)", "rgba(255, 255, 255, 0.08)"),
        hover: token("rgba(31, 35, 40, 0.05)", "rgba(255, 255, 255, 0.05)"),
        pane: token("#ffffff", "#0d1117"),
        pane_border: token("#e7e9eb", "rgba(255, 255, 255, 0.07)"),
        pane_border_focused: token("#d1d2d5", "#31353b"),
        raised: token("#fafbfc", "#1e2023"),
        stroke: token("#d1d2d5", "#424549"),
        control: token("rgba(31, 35, 40, 0.05)", "rgba(230, 237, 243, 0.06)"),
        highlight: token("#0062f6", "#1c63c7"),
        highlight_text: token("#ffffff", "#ffffff"),
        chip: token("#fafbfc", "#2c3034"),
        header_over: token("#ffffff", "#0d1117"),
        accent: token("#0667d8", "#3485fa"),
        success: token("#116329", "#3fb950"),
        warning: token("#9d5c00", "#d29922"),
        danger: token("#cf222e", "#ff7b72"),
        magenta: token("#8250df", "#bc8cff"),
        cyan: token("#1b7c83", "#39c5cf"),
    }
}

/// Works out window colors from a theme's terminal colors: the window a
/// shade away from the panes, and lines and fills as tints of the text.
fn derived_tokens(theme: &TerminalTheme) -> Tokens {
    let (background, foreground) = (theme.background, theme.foreground);
    let dark = theme.is_dark();
    let black = Rgb::new(0, 0, 0);
    let white = Rgb::new(255, 255, 255);
    let canvas = hex(if dark {
        mix(background, black, 0.3)
    } else {
        mix(background, foreground, 0.06)
    });
    let tab_selected = hex(if dark {
        mix(background, foreground, 0.16)
    } else {
        mix(background, white, 0.6)
    });
    Tokens {
        sidebar: canvas.clone(),
        canvas,
        text: hex(foreground),
        text_secondary: hex(mix(foreground, background, 0.42)),
        tray: rgba(foreground, 0.08),
        tab_text: hex(mix(foreground, background, 0.3)),
        chip: tab_selected.clone(),
        tab_selected,
        tab_outline: rgba(foreground, 0.1),
        hover: rgba(foreground, 0.06),
        pane: hex(background),
        pane_border: rgba(foreground, 0.1),
        pane_border_focused: rgba(foreground, 0.24),
        raised: hex(if dark {
            mix(background, foreground, 0.08)
        } else {
            mix(background, white, 0.5)
        }),
        stroke: rgba(foreground, 0.22),
        control: rgba(foreground, 0.06),
        highlight: hex(theme.ansi[4]),
        highlight_text: "#ffffff".to_owned(),
        header_over: hex(background),
        accent: hex(theme.ansi[4]),
        success: hex(theme.ansi[2]),
        warning: hex(theme.ansi[3]),
        danger: hex(theme.ansi[1]),
        magenta: hex(theme.ansi[5]),
        cyan: hex(theme.ansi[6]),
    }
}

/// A color of the system without its transparency, for what lies over a
/// terminal. A user's `gtk.css` can make the windows translucent. The
/// desktop can blur what is behind a window, but not what is inside it.
fn solid(color: &str) -> String {
    format!("rgb(from {color} r g b / 1)")
}

/// The colors of libadwaita, by the names that it documents for apps. GTK
/// looks them up when it draws, so they follow the desktop's accent color,
/// high contrast, and the user's own `gtk.css`.
fn system_tokens() -> Tokens {
    let text = |percent: &str| format!("color-mix(in srgb, currentColor {percent}, transparent)");
    let color = |name: &str| format!("var(--{name})");
    let cover = |name: &str| solid(&color(name));
    Tokens {
        canvas: color("window-bg-color"),
        sidebar: color("sidebar-bg-color"),
        text: color("window-fg-color"),
        text_secondary: text("var(--dim-opacity)"),
        tray: text("7%"),
        tab_text: text("80%"),
        tab_selected: color("active-toggle-bg-color"),
        tab_outline: "transparent".to_owned(),
        hover: text("7%"),
        pane: color("view-bg-color"),
        pane_border: color("border-color"),
        pane_border_focused: text("30%"),
        raised: cover("popover-bg-color"),
        stroke: color("border-color"),
        control: text("7%"),
        highlight: color("accent-bg-color"),
        highlight_text: color("accent-fg-color"),
        chip: cover("popover-bg-color"),
        header_over: cover("popover-bg-color"),
        accent: color("accent-color"),
        success: color("success-color"),
        warning: color("warning-color"),
        danger: color("error-color"),
        magenta: color("accent-purple"),
        cyan: color("accent-teal"),
    }
}

fn tokens(theme: &TerminalTheme, look: &Look) -> Tokens {
    if look.system_colors {
        return system_tokens();
    }
    match theme.name.as_str() {
        theme::DEFAULT_LIGHT => primer_tokens(false),
        theme::DEFAULT_DARK => primer_tokens(true),
        _ if look.tint => derived_tokens(theme),
        // Without the tint, the window keeps the default colors, and only
        // the panes take the theme's.
        _ => Tokens {
            pane: hex(theme.background),
            header_over: hex(theme.background),
            ..primer_tokens(theme.is_dark())
        },
    }
}

/// What the settings say about how the window looks.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
    /// Whether the window has libadwaita's colors in place of the theme's.
    pub system_colors: bool,
    /// Whether the theme colors the window as well as the panes.
    pub tint: bool,
    /// How opaque the content of a pane without the focus is.
    pub inactive_opacity: f64,
    /// How strongly the surface of a pane without the focus is drawn.
    pub inactive_surface: f64,
    /// The color and strength of the border of the pane with the focus,
    /// when it has one: `accent`, `text`, or a terminal color's name.
    pub active_border: Option<(String, f64)>,
    /// Whether that border fades from pane to pane.
    pub animate_border: bool,
    /// The size of the sidebar's text, in points.
    pub sidebar_text_size: f64,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            system_colors: false,
            tint: true,
            inactive_opacity: 0.7,
            inactive_surface: 1.0,
            active_border: None,
            animate_border: true,
            sidebar_text_size: 11.0,
        }
    }
}

const TEMPLATE: &str = include_str!("../data/style.css");

fn css(theme: &TerminalTheme, look: &Look) -> String {
    let tokens = tokens(theme, look);
    let opacity = format!("{:.2}", look.inactive_opacity);
    let canvas = gdk::RGBA::parse(tokens.canvas.as_str()).ok();
    // The surface of a pane without the focus, part of the way to the
    // window's color.
    let inactive_surface = match canvas {
        Some(canvas) => hex(mix(
            theme::from_rgba(&canvas),
            theme.background,
            look.inactive_surface.clamp(0.0, 1.0),
        )),
        // Only GTK knows the system's colors, so it mixes them.
        None => format!(
            "color-mix(in srgb, {} {:.0}%, {})",
            tokens.pane,
            look.inactive_surface.clamp(0.0, 1.0) * 100.0,
            tokens.canvas
        ),
    };
    // A floating pane lies over the terminals of other panes.
    let (floating, floating_inactive) = if look.system_colors {
        (solid(&tokens.pane), solid(&inactive_surface))
    } else {
        (tokens.pane.clone(), inactive_surface.clone())
    };
    let active_border = match &look.active_border {
        Some((color, opacity)) => {
            let theme_color = |color: Rgb| rgba(color, *opacity);
            match color.as_str() {
                "red" => theme_color(theme.ansi[1]),
                "green" => theme_color(theme.ansi[2]),
                "yellow" => theme_color(theme.ansi[3]),
                "blue" => theme_color(theme.ansi[4]),
                "magenta" => theme_color(theme.ansi[5]),
                "cyan" => theme_color(theme.ansi[6]),
                "text" if !look.system_colors => theme_color(theme.foreground),
                "text" => format!("alpha({}, {opacity:.2})", tokens.text),
                // The default themes, and the system, have their own accent.
                _ => format!("alpha({}, {opacity:.2})", tokens.accent),
            }
        }
        None => tokens.pane_border_focused.clone(),
    };
    let border_width = if look.active_border.is_some() { "2px" } else { "1px" }.to_owned();
    let border_transition = if look.animate_border { "180ms" } else { "0ms" }.to_owned();
    let sidebar_text_size = format!("{:.0}pt", look.sidebar_text_size);
    // Longer names come before the names they start with.
    let pairs = [
        ("@canvas@", &tokens.canvas),
        ("@sidebar@", &tokens.sidebar),
        ("@text_secondary@", &tokens.text_secondary),
        ("@text@", &tokens.text),
        ("@tray@", &tokens.tray),
        ("@tab_text@", &tokens.tab_text),
        ("@tab_selected@", &tokens.tab_selected),
        ("@tab_outline@", &tokens.tab_outline),
        ("@hover@", &tokens.hover),
        ("@pane_border_focused@", &tokens.pane_border_focused),
        ("@pane_border@", &tokens.pane_border),
        ("@pane@", &tokens.pane),
        ("@raised@", &tokens.raised),
        ("@stroke@", &tokens.stroke),
        ("@control@", &tokens.control),
        ("@highlight@", &tokens.highlight),
        ("@highlight_text@", &tokens.highlight_text),
        ("@chip@", &tokens.chip),
        ("@header_over@", &tokens.header_over),
        ("@accent@", &tokens.accent),
        ("@success@", &tokens.success),
        ("@warning@", &tokens.warning),
        ("@danger@", &tokens.danger),
        ("@magenta@", &tokens.magenta),
        ("@cyan@", &tokens.cyan),
        ("@inactive_opacity@", &opacity),
        ("@inactive_surface@", &inactive_surface),
        ("@floating@", &floating),
        ("@floating_inactive@", &floating_inactive),
        ("@active_border@", &active_border),
        ("@active_border_width@", &border_width),
        ("@border_transition@", &border_transition),
        ("@sidebar_text_size@", &sidebar_text_size),
    ];
    pairs
        .iter()
        .fold(TEMPLATE.to_owned(), |css, (name, value)| css.replace(name, value))
}

thread_local! {
    static PROVIDER: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) };
}

/// Loads the styles for a theme, replacing the ones loaded before.
pub fn load(theme: &TerminalTheme, look: &Look) {
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let provider = gtk::CssProvider::new();
    provider.load_from_string(&css(theme, look));
    PROVIDER.with_borrow_mut(|current| {
        if let Some(previous) = current.take() {
            gtk::style_context_remove_provider_for_display(&display, &previous);
        }
        gtk::style_context_add_provider_for_display(&display, &provider, gtk::STYLE_PROVIDER_PRIORITY_APPLICATION);
        *current = Some(provider);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fills_in_every_token() {
        for theme in theme::all() {
            let css = css(&theme, &Look::default());
            assert!(
                !css.contains('@'),
                "{} leaves an unknown token in the styles",
                theme.name
            );
        }
    }

    #[test]
    fn keeps_the_measured_colors_for_the_default_themes() {
        assert!(css(&theme::default_for(true), &Look::default()).contains("#090d13"));
        assert!(css(&theme::default_for(false), &Look::default()).contains("#f6f7f9"));
    }

    #[test]
    fn the_settings_change_the_styles() {
        let nord = theme::find("Nord", true);
        let plain = css(&nord, &Look::default());
        // Without the tint, the window keeps the default dark colors.
        let untinted = css(
            &nord,
            &Look {
                tint: false,
                ..Look::default()
            },
        );
        assert!(!plain.contains("#090d13"));
        assert!(untinted.contains("#090d13") && untinted.contains("#2e3440"));
        // The pane with the focus gets a wider border in the chosen color.
        let bordered = css(
            &nord,
            &Look {
                active_border: Some(("red".to_owned(), 0.5)),
                ..Look::default()
            },
        );
        let red = nord.ansi[1];
        assert!(bordered.contains(&format!("rgba({}, {}, {}, 0.5)", red.r, red.g, red.b)));
        assert!(bordered.contains("border-width: 2px") && plain.contains("border-width: 1px"));
        assert!(!bordered.contains('@'));
    }

    #[test]
    fn system_colors_leave_none_of_the_themes() {
        let look = Look {
            system_colors: true,
            inactive_surface: 0.5,
            ..Look::default()
        };
        let system = css(&theme::find("Nord", true), &look);
        assert!(!system.contains('@') && !system.contains('#'));
        assert!(system.contains("background-color: var(--window-bg-color)"));
        assert!(system.contains("color-mix(in srgb, var(--view-bg-color) 50%, var(--window-bg-color))"));
        // What lies over a terminal hides the text there.
        assert!(system.contains("background-color: rgb(from var(--popover-bg-color) r g b / 1)"));
        assert!(system.contains("background-color: rgb(from var(--view-bg-color) r g b / 1)"));
        assert!(!system.contains("background-color: var(--popover-bg-color)"));
        // The theme and its tint make no difference.
        let untinted = Look { tint: false, ..look };
        assert_eq!(system, css(&theme::default_for(true), &untinted));
        for name in ["accent", "text"] {
            let bordered = Look {
                active_border: Some((name.to_owned(), 0.5)),
                ..untinted.clone()
            };
            let bordered = css(&theme::default_for(true), &bordered);
            assert!(bordered.contains("border-color: alpha(var(--") && !bordered.contains("rgba(230, 237, 243"));
        }
    }

    #[test]
    fn derives_a_window_darker_than_its_panes() {
        let nord = theme::find("Nord", true);
        let tokens = derived_tokens(&nord);
        assert_eq!(tokens.pane, "#2e3440");
        assert_ne!(tokens.canvas, tokens.pane);
        assert_eq!(tokens.accent, hex(nord.ansi[4]));
    }
}
