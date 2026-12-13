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
    }
}

fn tokens(theme: &TerminalTheme) -> Tokens {
    match theme.name.as_str() {
        theme::DEFAULT_LIGHT => primer_tokens(false),
        theme::DEFAULT_DARK => primer_tokens(true),
        _ => derived_tokens(theme),
    }
}

const TEMPLATE: &str = include_str!("../data/style.css");

fn css(theme: &TerminalTheme, inactive_opacity: f64) -> String {
    let tokens = tokens(theme);
    let opacity = format!("{inactive_opacity:.2}");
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
        ("@inactive_opacity@", &opacity),
    ];
    pairs
        .iter()
        .fold(TEMPLATE.to_owned(), |css, (name, value)| css.replace(name, value))
}

thread_local! {
    static PROVIDER: RefCell<Option<gtk::CssProvider>> = const { RefCell::new(None) };
}

/// Loads the styles for a theme, replacing the ones loaded before.
pub fn load(theme: &TerminalTheme, inactive_opacity: f64) {
    let Some(display) = gdk::Display::default() else {
        return;
    };
    let provider = gtk::CssProvider::new();
    provider.load_from_string(&css(theme, inactive_opacity));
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
            let css = css(&theme, 0.7);
            assert!(
                !css.contains('@'),
                "{} leaves an unknown token in the styles",
                theme.name
            );
        }
    }

    #[test]
    fn keeps_the_measured_colors_for_the_default_themes() {
        assert!(css(&theme::default_for(true), 0.7).contains("#090d13"));
        assert!(css(&theme::default_for(false), 0.7).contains("#f6f7f9"));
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
