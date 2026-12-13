//! The app's own styles, on top of libadwaita's.
//!
//! The sizes follow the opaque "Classic" look of Rex for Mac: a flat window,
//! tabs as pills in a tray, and panes as rounded cards. The colors come from
//! the terminal theme, so the window matches its terminals.

use std::cell::RefCell;

use ghostty_vt::Rgb;
use gtk::gdk;

use crate::theme::{self, TerminalTheme, hex, mix};

/// The colors the styles are written with.
struct Tokens {
    canvas: String,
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
    Tokens {
        canvas: hex(if dark {
            mix(background, black, 0.3)
        } else {
            mix(background, foreground, 0.06)
        }),
        text: hex(foreground),
        text_secondary: hex(mix(foreground, background, 0.42)),
        tray: rgba(foreground, 0.08),
        tab_text: hex(mix(foreground, background, 0.3)),
        tab_selected: hex(if dark {
            mix(background, foreground, 0.16)
        } else {
            mix(background, white, 0.6)
        }),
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
        accent: hex(theme.ansi[4]),
        success: hex(theme.ansi[2]),
        warning: hex(theme.ansi[3]),
        danger: hex(theme.ansi[1]),
        magenta: hex(theme.ansi[5]),
        cyan: hex(theme.ansi[6]),
    }
}

fn tokens(theme: &TerminalTheme, tint: bool) -> Tokens {
    match theme.name.as_str() {
        theme::DEFAULT_LIGHT => primer_tokens(false),
        theme::DEFAULT_DARK => primer_tokens(true),
        _ if tint => derived_tokens(theme),
        // Without the tint, the window keeps the default colors, and only
        // the panes take the theme's.
        _ => Tokens {
            pane: hex(theme.background),
            ..primer_tokens(theme.is_dark())
        },
    }
}

/// What the settings say about how the window looks.
#[derive(Clone, Debug, PartialEq)]
pub struct Look {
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
    let tokens = tokens(theme, look.tint);
    let opacity = format!("{:.2}", look.inactive_opacity);
    let canvas = gdk::RGBA::parse(tokens.canvas.as_str()).ok();
    // The surface of a pane without the focus, part of the way to the
    // window's color.
    let inactive_surface = match canvas {
        Some(canvas) => {
            let canvas = Rgb::new(
                (canvas.red() * 255.0) as u8,
                (canvas.green() * 255.0) as u8,
                (canvas.blue() * 255.0) as u8,
            );
            hex(mix(canvas, theme.background, look.inactive_surface.clamp(0.0, 1.0)))
        }
        None => tokens.pane.clone(),
    };
    let active_border = match &look.active_border {
        Some((color, opacity)) => {
            let color = match color.as_str() {
                "red" => theme.ansi[1],
                "green" => theme.ansi[2],
                "yellow" => theme.ansi[3],
                "blue" => theme.ansi[4],
                "magenta" => theme.ansi[5],
                "cyan" => theme.ansi[6],
                "text" => theme.foreground,
                _ => theme.ansi[4],
            };
            // The default themes have their own accent.
            if color == theme.ansi[4] && look.active_border.as_ref().is_some_and(|(name, _)| name == "accent") {
                format!("alpha({}, {opacity:.2})", tokens.accent)
            } else {
                rgba(color, *opacity)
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
        ("@accent@", &tokens.accent),
        ("@success@", &tokens.success),
        ("@warning@", &tokens.warning),
        ("@danger@", &tokens.danger),
        ("@magenta@", &tokens.magenta),
        ("@cyan@", &tokens.cyan),
        ("@inactive_opacity@", &opacity),
        ("@inactive_surface@", &inactive_surface),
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
    fn derives_a_window_darker_than_its_panes() {
        let nord = theme::find("Nord", true);
        let tokens = derived_tokens(&nord);
        assert_eq!(tokens.pane, "#2e3440");
        assert_ne!(tokens.canvas, tokens.pane);
        assert_eq!(tokens.accent, hex(nord.ansi[4]));
    }
}
