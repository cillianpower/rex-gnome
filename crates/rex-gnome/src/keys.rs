//! Turns GDK key events into the key events `client.key` takes.
//!
//! The server encodes keys for the terminal itself, so the client only says
//! which physical key was pressed, which modifiers were held, and what text
//! the key typed.

use gtk::gdk;
use gtk::prelude::*;
use rex_protocol::types::KeyEvent;

/// The offset between an XKB keycode, which GDK reports, and the kernel's
/// evdev code.
const XKB_OFFSET: u32 = 8;

/// Names a physical key after its W3C `KeyboardEvent.code`, in snake_case.
fn physical_key(keycode: u32) -> &'static str {
    match keycode.saturating_sub(XKB_OFFSET) {
        1 => "escape",
        2 => "digit_1",
        3 => "digit_2",
        4 => "digit_3",
        5 => "digit_4",
        6 => "digit_5",
        7 => "digit_6",
        8 => "digit_7",
        9 => "digit_8",
        10 => "digit_9",
        11 => "digit_0",
        12 => "minus",
        13 => "equal",
        14 => "backspace",
        15 => "tab",
        16 => "key_q",
        17 => "key_w",
        18 => "key_e",
        19 => "key_r",
        20 => "key_t",
        21 => "key_y",
        22 => "key_u",
        23 => "key_i",
        24 => "key_o",
        25 => "key_p",
        26 => "bracket_left",
        27 => "bracket_right",
        28 => "enter",
        29 => "control_left",
        30 => "key_a",
        31 => "key_s",
        32 => "key_d",
        33 => "key_f",
        34 => "key_g",
        35 => "key_h",
        36 => "key_j",
        37 => "key_k",
        38 => "key_l",
        39 => "semicolon",
        40 => "quote",
        41 => "backquote",
        42 => "shift_left",
        43 => "backslash",
        44 => "key_z",
        45 => "key_x",
        46 => "key_c",
        47 => "key_v",
        48 => "key_b",
        49 => "key_n",
        50 => "key_m",
        51 => "comma",
        52 => "period",
        53 => "slash",
        54 => "shift_right",
        55 => "numpad_multiply",
        56 => "alt_left",
        57 => "space",
        58 => "caps_lock",
        59 => "f1",
        60 => "f2",
        61 => "f3",
        62 => "f4",
        63 => "f5",
        64 => "f6",
        65 => "f7",
        66 => "f8",
        67 => "f9",
        68 => "f10",
        69 => "num_lock",
        70 => "scroll_lock",
        71 => "numpad_7",
        72 => "numpad_8",
        73 => "numpad_9",
        74 => "numpad_subtract",
        75 => "numpad_4",
        76 => "numpad_5",
        77 => "numpad_6",
        78 => "numpad_add",
        79 => "numpad_1",
        80 => "numpad_2",
        81 => "numpad_3",
        82 => "numpad_0",
        83 => "numpad_decimal",
        86 => "intl_backslash",
        87 => "f11",
        88 => "f12",
        89 => "intl_ro",
        92 => "convert",
        93 => "kana_mode",
        94 => "non_convert",
        96 => "numpad_enter",
        97 => "control_right",
        98 => "numpad_divide",
        99 => "print_screen",
        100 => "alt_right",
        102 => "home",
        103 => "arrow_up",
        104 => "page_up",
        105 => "arrow_left",
        106 => "arrow_right",
        107 => "end",
        108 => "arrow_down",
        109 => "page_down",
        110 => "insert",
        111 => "delete",
        113 => "audio_volume_mute",
        114 => "audio_volume_down",
        115 => "audio_volume_up",
        117 => "numpad_equal",
        119 => "pause",
        121 => "numpad_comma",
        124 => "intl_yen",
        125 => "meta_left",
        126 => "meta_right",
        127 => "context_menu",
        183 => "f13",
        184 => "f14",
        185 => "f15",
        186 => "f16",
        187 => "f17",
        188 => "f18",
        189 => "f19",
        190 => "f20",
        191 => "f21",
        192 => "f22",
        193 => "f23",
        194 => "f24",
        _ => "unidentified",
    }
}

/// Names a key that types no text by what it does, from its keysym.
///
/// A keyboard layout can move such keys around: Caps Lock made into Escape
/// is common. What the key does then matters more than where it is.
fn function_key(keyval: gdk::Key) -> Option<&'static str> {
    Some(match keyval {
        gdk::Key::Escape => "escape",
        gdk::Key::Return | gdk::Key::ISO_Enter => "enter",
        gdk::Key::KP_Enter => "numpad_enter",
        gdk::Key::Tab | gdk::Key::ISO_Left_Tab | gdk::Key::KP_Tab => "tab",
        gdk::Key::BackSpace => "backspace",
        gdk::Key::Delete => "delete",
        gdk::Key::Insert => "insert",
        gdk::Key::Home => "home",
        gdk::Key::End => "end",
        gdk::Key::Page_Up => "page_up",
        gdk::Key::Page_Down => "page_down",
        gdk::Key::Left => "arrow_left",
        gdk::Key::Right => "arrow_right",
        gdk::Key::Up => "arrow_up",
        gdk::Key::Down => "arrow_down",
        gdk::Key::Shift_L => "shift_left",
        gdk::Key::Shift_R => "shift_right",
        gdk::Key::Control_L => "control_left",
        gdk::Key::Control_R => "control_right",
        gdk::Key::Alt_L => "alt_left",
        gdk::Key::Alt_R | gdk::Key::ISO_Level3_Shift => "alt_right",
        gdk::Key::Super_L | gdk::Key::Meta_L => "meta_left",
        gdk::Key::Super_R | gdk::Key::Meta_R => "meta_right",
        gdk::Key::Caps_Lock => "caps_lock",
        gdk::Key::Num_Lock => "num_lock",
        gdk::Key::Scroll_Lock => "scroll_lock",
        gdk::Key::Menu => "context_menu",
        gdk::Key::Print => "print_screen",
        gdk::Key::Pause => "pause",
        gdk::Key::F1 => "f1",
        gdk::Key::F2 => "f2",
        gdk::Key::F3 => "f3",
        gdk::Key::F4 => "f4",
        gdk::Key::F5 => "f5",
        gdk::Key::F6 => "f6",
        gdk::Key::F7 => "f7",
        gdk::Key::F8 => "f8",
        gdk::Key::F9 => "f9",
        gdk::Key::F10 => "f10",
        gdk::Key::F11 => "f11",
        gdk::Key::F12 => "f12",
        _ => return None,
    })
}

/// Whether a physical key is one that types text on a standard keyboard.
fn types_text(physical: &str) -> bool {
    const PUNCTUATION: [&str; 15] = [
        "minus",
        "equal",
        "bracket_left",
        "bracket_right",
        "backslash",
        "semicolon",
        "quote",
        "backquote",
        "comma",
        "period",
        "slash",
        "space",
        "intl_backslash",
        "intl_ro",
        "intl_yen",
    ];
    physical.starts_with("key_")
        || physical.starts_with("digit_")
        || physical.starts_with("numpad_")
        || PUNCTUATION.contains(&physical)
}

/// Names the key that types a character on a US keyboard, without shift.
fn key_for_character(character: char) -> Option<&'static str> {
    const LETTERS: [&str; 26] = [
        "key_a", "key_b", "key_c", "key_d", "key_e", "key_f", "key_g", "key_h", "key_i", "key_j", "key_k", "key_l",
        "key_m", "key_n", "key_o", "key_p", "key_q", "key_r", "key_s", "key_t", "key_u", "key_v", "key_w", "key_x",
        "key_y", "key_z",
    ];
    const DIGITS: [&str; 10] = [
        "digit_0", "digit_1", "digit_2", "digit_3", "digit_4", "digit_5", "digit_6", "digit_7", "digit_8", "digit_9",
    ];
    Some(match character.to_ascii_lowercase() {
        letter @ 'a'..='z' => LETTERS[letter as usize - 'a' as usize],
        digit @ '0'..='9' => DIGITS[digit as usize - '0' as usize],
        ' ' => "space",
        '-' => "minus",
        '=' => "equal",
        '[' => "bracket_left",
        ']' => "bracket_right",
        '\\' => "backslash",
        ';' => "semicolon",
        '\'' => "quote",
        '`' => "backquote",
        ',' => "comma",
        '.' => "period",
        '/' => "slash",
        _ => return None,
    })
}

/// Names the key of a key event, from its keycode and its keysym.
///
/// The keycode says where the key is on a standard keyboard. That is the
/// right name for a key that types text, whatever the layout. For a key
/// that types none, what the keysym says the key does wins. And when the
/// two disagree about whether the key types text, as with keys that a tool
/// such as xdotool or an on-screen keyboard makes up, the key is named for
/// the character it types, so that chords such as Control+C still work.
fn key_name(keycode: u32, keyval: gdk::Key) -> &'static str {
    if let Some(name) = function_key(keyval) {
        return name;
    }
    let physical = physical_key(keycode);
    match keyval.to_unicode().filter(|character| !character.is_control()) {
        Some(character) if !types_text(physical) => key_for_character(character).unwrap_or("unidentified"),
        _ => physical,
    }
}

/// Writes modifiers the way the server reads them: joined with `+`, in the
/// order shift, ctrl, alt, super, caps_lock.
pub fn mods_string(state: gdk::ModifierType) -> String {
    let names = [
        (gdk::ModifierType::SHIFT_MASK, "shift"),
        (gdk::ModifierType::CONTROL_MASK, "ctrl"),
        (gdk::ModifierType::ALT_MASK, "alt"),
        (gdk::ModifierType::SUPER_MASK, "super"),
        (gdk::ModifierType::LOCK_MASK, "caps_lock"),
    ];
    names
        .iter()
        .filter(|(mask, _)| state.contains(*mask))
        .map(|(_, name)| *name)
        .collect::<Vec<_>>()
        .join("+")
}

/// The code point the key types without shift, which key bindings match on
/// so that they follow the keyboard layout.
fn unshifted_codepoint(display: &gdk::Display, keycode: u32, layout: u32) -> u32 {
    let Some(entries) = display.map_keycode(keycode) else {
        return 0;
    };
    entries
        .iter()
        .find(|(key, _)| key.group() as u32 == layout && key.level() == 0)
        .or_else(|| entries.iter().find(|(key, _)| key.level() == 0))
        .and_then(|(_, keyval)| keyval.to_unicode())
        .map_or(0, u32::from)
}

/// The text a key types by itself, when no input method produced any.
fn fallback_text(keyval: gdk::Key, state: gdk::ModifierType) -> String {
    let chorded = gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK | gdk::ModifierType::SUPER_MASK;
    if state.intersects(chorded) {
        return String::new();
    }
    match keyval.to_unicode() {
        Some(character) if !character.is_control() => character.to_string(),
        _ => String::new(),
    }
}

/// What a key event did, for [`key_event`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Press,
    /// A press that the keyboard repeats while the key is held down.
    Repeat,
    Release,
}

/// Builds the `client.key` event for a GDK key event.
///
/// `committed` is the text the input method committed for this key, if any.
/// Without it the text is what the key types by itself.
pub fn key_event(event: &gdk::KeyEvent, action: Action, committed: Option<&str>) -> KeyEvent {
    let keycode = event.keycode();
    let state = event.modifier_state();
    let text = match (action, committed) {
        (Action::Release, _) => String::new(),
        (Action::Press | Action::Repeat, Some(text)) => text.to_owned(),
        (Action::Press | Action::Repeat, None) => fallback_text(event.keyval(), state),
    };
    // Only the modifiers that produced the text count as consumed. A key that
    // types nothing consumed none.
    let consumed = if text.is_empty() {
        gdk::ModifierType::empty()
    } else {
        event.consumed_modifiers() & state & gdk::ModifierType::SHIFT_MASK
    };
    let display = event.display();
    KeyEvent {
        key: key_name(keycode, event.keyval()).to_owned(),
        mods: mods_string(state),
        consumed_mods: mods_string(consumed),
        text,
        unshifted_codepoint: display
            .as_ref()
            .map_or(0, |display| unshifted_codepoint(display, keycode, event.layout())),
        composing: false,
        action: match action {
            Action::Release => "release",
            Action::Repeat => "repeat",
            Action::Press => "press",
        },
    }
}

/// A press of a key that types nothing, such as `arrow_up`, with no
/// modifiers held. The wheel sends these to a full-screen program.
pub fn plain_key_event(key: &str) -> KeyEvent {
    KeyEvent {
        key: key.to_owned(),
        mods: String::new(),
        consumed_mods: String::new(),
        text: String::new(),
        unshifted_codepoint: 0,
        composing: false,
        action: "press",
    }
}

/// A key event for text that arrived without a key press, such as a
/// candidate chosen in an input method's window.
pub fn text_event(text: &str) -> KeyEvent {
    KeyEvent {
        key: "unidentified".to_owned(),
        mods: String::new(),
        consumed_mods: String::new(),
        text: text.to_owned(),
        unshifted_codepoint: 0,
        composing: false,
        action: "press",
    }
}

/// How a pressed key is written in key bindings. A binding names a key
/// either by what it types, which follows the keyboard layout, or by its
/// place on the keyboard, so a press has both spellings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spelling {
    /// Such as `ctrl+shift+t`.
    pub layout: Option<String>,
    /// Such as `ctrl+shift+[KeyT]`.
    pub physical: Option<String>,
}

impl Spelling {
    /// Whether a binding's key, as the server spells it, is this key.
    pub fn matches(&self, key: &str) -> bool {
        self.layout.as_deref() == Some(key) || self.physical.as_deref() == Some(key)
    }

    /// The spelling to send to the server, as in the `prefix` of `client.key`.
    pub fn preferred(&self) -> Option<&str> {
        self.layout.as_deref().or(self.physical.as_deref())
    }
}

/// Writes modifiers the way the server spells them in bindings: in the order
/// ctrl, alt, shift, cmd, each followed by `+`.
fn binding_mods(state: gdk::ModifierType) -> String {
    let names = [
        (gdk::ModifierType::CONTROL_MASK, "ctrl+"),
        (gdk::ModifierType::ALT_MASK, "alt+"),
        (gdk::ModifierType::SHIFT_MASK, "shift+"),
        (gdk::ModifierType::SUPER_MASK, "cmd+"),
    ];
    names
        .iter()
        .filter(|(mask, _)| state.contains(*mask))
        .map(|(_, name)| *name)
        .collect()
}

/// How bindings spell a key with modifiers, such as `cmd+shift+t`, from what
/// the key types without shift.
pub fn binding_spelling(unshifted: gdk::Key, state: gdk::ModifierType) -> Option<String> {
    Some(format!("{}{}", binding_mods(state), binding_key_name(unshifted)?))
}

/// The name bindings use for a key, from what the key types without shift.
fn binding_key_name(unshifted: gdk::Key) -> Option<String> {
    let name = match unshifted {
        gdk::Key::Return | gdk::Key::KP_Enter | gdk::Key::ISO_Enter => "enter",
        // The server writes Escape as `esc`, whichever way a binding spelled it.
        gdk::Key::Escape => "esc",
        gdk::Key::Tab | gdk::Key::ISO_Left_Tab => "tab",
        gdk::Key::space => "space",
        gdk::Key::BackSpace => "backspace",
        gdk::Key::Delete => "delete",
        gdk::Key::Insert => "insert",
        gdk::Key::Left => "left",
        gdk::Key::Right => "right",
        gdk::Key::Up => "up",
        gdk::Key::Down => "down",
        gdk::Key::Home => "home",
        gdk::Key::End => "end",
        gdk::Key::Page_Up => "pageup",
        gdk::Key::Page_Down => "pagedown",
        other => {
            if let Some(character) = other.to_unicode().filter(|character| !character.is_control()) {
                return Some(character.to_lowercase().collect());
            }
            // Function keys are named F1, F2, and so on.
            let name = other.name()?.to_lowercase();
            let is_function_key =
                name.len() >= 2 && name.starts_with('f') && name[1..].bytes().all(|byte| byte.is_ascii_digit());
            return is_function_key.then_some(name);
        }
    };
    Some(name.to_owned())
}

/// Turns a W3C code in snake_case, such as `key_a`, into the form bindings
/// use, such as `[KeyA]`.
fn physical_spelling(code: &str) -> String {
    let name: String = code
        .split('_')
        .flat_map(|part| {
            let mut characters = part.chars();
            characters
                .next()
                .map(|first| first.to_uppercase().chain(characters).collect::<String>())
        })
        .collect();
    format!("[{name}]")
}

/// Spells a key press for matching against bindings, from its keycode, what
/// the key types without shift, and the modifiers held.
pub fn spelling_of(keycode: u32, unshifted: Option<gdk::Key>, state: gdk::ModifierType) -> Spelling {
    let mods = binding_mods(state);
    // The same name the server gets for the key, so that a key the layout
    // moved is spelled by what it does.
    let physical = key_name(keycode, unshifted.unwrap_or(gdk::Key::VoidSymbol));
    Spelling {
        layout: unshifted.and_then(binding_key_name).map(|name| format!("{mods}{name}")),
        physical: (physical != "unidentified").then(|| format!("{mods}{}", physical_spelling(physical))),
    }
}

/// What a pressed key types without shift.
pub fn unshifted(event: &gdk::KeyEvent) -> gdk::Key {
    event
        .display()
        .and_then(|display| {
            let entries = display.map_keycode(event.keycode())?;
            entries
                .iter()
                .find(|(key, _)| key.group() as u32 == event.layout() && key.level() == 0)
                .or_else(|| entries.iter().find(|(key, _)| key.level() == 0))
                .map(|(_, keyval)| *keyval)
        })
        // Without a keymap entry, fall back on the key as pressed.
        .unwrap_or_else(|| event.keyval().to_lower())
}

/// Spells a key press for matching against bindings. `None` for a press of
/// a modifier key by itself.
pub fn spelling(event: &gdk::KeyEvent) -> Option<Spelling> {
    if event.is_modifier() {
        return None;
    }
    Some(spelling_of(
        event.keycode(),
        Some(unshifted(event)),
        event.modifier_state(),
    ))
}

/// Writes a binding's key for people, such as `Ctrl+Shift+T` for
/// `ctrl+shift+t`.
pub fn display_key(key: &str) -> String {
    let (mods, name) = match key.rfind('+') {
        // A key that is `+` itself ends the spelling, as in `ctrl++`.
        Some(position) if position + 1 == key.len() && position > 0 => key.split_at(position),
        Some(position) => (&key[..=position], &key[position + 1..]),
        None => ("", key),
    };
    let name = name.trim_start_matches('+');
    let mut label: String = mods
        .split('+')
        .filter(|part| !part.is_empty())
        .map(|part| match part {
            "ctrl" => "Ctrl+",
            "alt" => "Alt+",
            "shift" => "Shift+",
            "cmd" => "Super+",
            _ => "",
        })
        .collect();
    let name = if name.is_empty() { "+" } else { name };
    label.push_str(&match name {
        "enter" => "Enter".to_owned(),
        "esc" | "escape" => "Esc".to_owned(),
        "tab" => "Tab".to_owned(),
        "space" => "Space".to_owned(),
        "backspace" => "Backspace".to_owned(),
        "delete" => "Delete".to_owned(),
        "left" => "←".to_owned(),
        "right" => "→".to_owned(),
        "up" => "↑".to_owned(),
        "down" => "↓".to_owned(),
        "pageup" => "Page Up".to_owned(),
        "pagedown" => "Page Down".to_owned(),
        "home" => "Home".to_owned(),
        "end" => "End".to_owned(),
        other => other.to_uppercase(),
    });
    label
}

/// Builds the key event for a key written like a binding's, such as
/// `ctrl+l` or `shift+enter`, for actions that type a key.
pub fn parse_key(spec: &str) -> Option<KeyEvent> {
    let spec = spec.trim().to_lowercase();
    let (mods_part, name) = match spec.rfind('+') {
        Some(position) if position + 1 == spec.len() => (spec[..position].trim_end_matches('+'), "+"),
        Some(position) => (&spec[..position], &spec[position + 1..]),
        None => ("", spec.as_str()),
    };
    let mut state = gdk::ModifierType::empty();
    for part in mods_part.split('+').filter(|part| !part.is_empty()) {
        state |= match part {
            "ctrl" | "control" => gdk::ModifierType::CONTROL_MASK,
            "alt" | "opt" | "option" => gdk::ModifierType::ALT_MASK,
            "shift" => gdk::ModifierType::SHIFT_MASK,
            "cmd" | "command" | "super" | "meta" | "win" => gdk::ModifierType::SUPER_MASK,
            _ => return None,
        };
    }
    let named = match name {
        "enter" | "return" => Some("enter"),
        "escape" | "esc" => Some("escape"),
        "tab" => Some("tab"),
        "space" => Some("space"),
        "backspace" => Some("backspace"),
        "delete" => Some("delete"),
        "insert" => Some("insert"),
        "left" => Some("arrow_left"),
        "right" => Some("arrow_right"),
        "up" => Some("arrow_up"),
        "down" => Some("arrow_down"),
        "home" => Some("home"),
        "end" => Some("end"),
        "pageup" => Some("page_up"),
        "pagedown" => Some("page_down"),
        _ => None,
    };
    let mut characters = name.chars();
    let (key, codepoint) = match (named, characters.next(), characters.next()) {
        (Some(key), _, _) => (key.to_owned(), if key == "space" { 32 } else { 0 }),
        (None, Some(character @ 'a'..='z'), None) => (format!("key_{character}"), u32::from(character)),
        (None, Some(character @ '0'..='9'), None) => (format!("digit_{character}"), u32::from(character)),
        (None, Some(character), None) => {
            let key = match character {
                '-' => "minus",
                '=' => "equal",
                ',' => "comma",
                '.' => "period",
                '/' => "slash",
                ';' => "semicolon",
                '\'' => "quote",
                '`' => "backquote",
                '[' => "bracket_left",
                ']' => "bracket_right",
                '\\' => "backslash",
                _ => return None,
            };
            (key.to_owned(), u32::from(character))
        }
        _ if name.starts_with('f') && name[1..].parse::<u8>().is_ok_and(|n| (1..=24).contains(&n)) => {
            (name.to_owned(), 0)
        }
        _ => return None,
    };
    // A key held with a chord modifier types no text. Shift alone does.
    let chorded = gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::ALT_MASK | gdk::ModifierType::SUPER_MASK;
    let shifted = state.contains(gdk::ModifierType::SHIFT_MASK);
    let text = match char::from_u32(codepoint).filter(|_| !state.intersects(chorded) && codepoint != 0) {
        Some(character) if shifted && character.is_ascii_lowercase() => character.to_ascii_uppercase().to_string(),
        Some(character) if !shifted => character.to_string(),
        _ => String::new(),
    };
    Some(KeyEvent {
        key,
        mods: mods_string(state),
        consumed_mods: if text.is_empty() || !shifted {
            String::new()
        } else {
            "shift".to_owned()
        },
        text,
        unshifted_codepoint: codepoint,
        composing: false,
        action: "press",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_physical_keys() {
        assert_eq!(physical_key(38), "key_a");
        assert_eq!(physical_key(36), "enter");
        assert_eq!(physical_key(111), "arrow_up");
        assert_eq!(physical_key(9), "escape");
        assert_eq!(physical_key(65), "space");
        assert_eq!(physical_key(3), "unidentified");
        assert_eq!(physical_key(900), "unidentified");
    }

    #[test]
    fn spells_keys_for_bindings() {
        let ctrl_shift = gdk::ModifierType::CONTROL_MASK | gdk::ModifierType::SHIFT_MASK;
        // Keycode 28 is the T key.
        let spelling = spelling_of(28, Some(gdk::Key::t), ctrl_shift);
        assert_eq!(spelling.layout.as_deref(), Some("ctrl+shift+t"));
        assert_eq!(spelling.physical.as_deref(), Some("ctrl+shift+[KeyT]"));
        assert!(spelling.matches("ctrl+shift+t"));
        assert!(spelling.matches("ctrl+shift+[KeyT]"));
        assert!(!spelling.matches("ctrl+t"));

        let all = ctrl_shift | gdk::ModifierType::ALT_MASK | gdk::ModifierType::SUPER_MASK;
        assert_eq!(
            spelling_of(36, Some(gdk::Key::Return), all).layout.as_deref(),
            Some("ctrl+alt+shift+cmd+enter")
        );
        assert_eq!(
            spelling_of(117, Some(gdk::Key::Page_Down), gdk::ModifierType::CONTROL_MASK)
                .layout
                .as_deref(),
            Some("ctrl+pagedown")
        );
        // Shift+Tab reports another keyval, but the key is still Tab.
        assert_eq!(
            spelling_of(23, Some(gdk::Key::Tab), ctrl_shift).layout.as_deref(),
            Some("ctrl+shift+tab")
        );
        assert_eq!(
            spelling_of(95, Some(gdk::Key::F11), gdk::ModifierType::empty())
                .layout
                .as_deref(),
            Some("f11")
        );
        assert_eq!(
            spelling_of(113, Some(gdk::Key::Left), gdk::ModifierType::empty())
                .physical
                .as_deref(),
            Some("[ArrowLeft]")
        );
        assert_eq!(
            spelling_of(21, Some(gdk::Key::equal), ctrl_shift).layout.as_deref(),
            Some("ctrl+shift+=")
        );
    }

    #[test]
    fn spells_escape_as_the_server_does() {
        let spelling = spelling_of(9, Some(gdk::Key::Escape), gdk::ModifierType::empty());
        assert_eq!(spelling.layout.as_deref(), Some("esc"));
        assert_eq!(spelling.physical.as_deref(), Some("[Escape]"));
        assert_eq!(display_key("esc"), "Esc");
    }

    #[test]
    fn writes_keys_for_people() {
        assert_eq!(display_key("ctrl+shift+t"), "Ctrl+Shift+T");
        assert_eq!(display_key("ctrl+alt+left"), "Ctrl+Alt+←");
        assert_eq!(display_key("ctrl+pagedown"), "Ctrl+Page Down");
        assert_eq!(display_key("cmd+k"), "Super+K");
        assert_eq!(display_key("ctrl+shift+="), "Ctrl+Shift+=");
        assert_eq!(display_key("ctrl++"), "Ctrl++");
        assert_eq!(display_key("f11"), "F11");
    }

    #[test]
    fn parses_keys_to_type() {
        let key = parse_key("ctrl+l").unwrap();
        assert_eq!(
            (key.key.as_str(), key.mods.as_str(), key.text.as_str()),
            ("key_l", "ctrl", "")
        );
        assert_eq!(key.unshifted_codepoint, 108);

        let key = parse_key("Shift+A").unwrap();
        assert_eq!(
            (key.key.as_str(), key.mods.as_str(), key.text.as_str()),
            ("key_a", "shift", "A")
        );
        assert_eq!(key.consumed_mods, "shift");

        let key = parse_key("enter").unwrap();
        assert_eq!((key.key.as_str(), key.text.as_str()), ("enter", ""));
        assert_eq!(parse_key("alt+left").unwrap().key, "arrow_left");
        assert_eq!(parse_key("f5").unwrap().key, "f5");
        assert_eq!(parse_key("x").unwrap().text, "x");
        assert!(parse_key("hyper+x").is_none());
        assert!(parse_key("ctrl+nosuchkey").is_none());
    }

    #[test]
    fn names_keys_by_what_they_do() {
        // Caps Lock, keycode 66, made into Escape by the layout.
        assert_eq!(key_name(66, gdk::Key::Escape), "escape");
        // A letter on its own key.
        assert_eq!(key_name(38, gdk::Key::a), "key_a");
        // Another layout's letter on that key is still that key.
        assert_eq!(key_name(38, gdk::Key::Cyrillic_ef), "key_a");
        // A made-up key that types a letter where Escape is.
        assert_eq!(key_name(9, gdk::Key::e), "key_e");
        assert_eq!(key_name(9, gdk::Key::C), "key_c");
        assert_eq!(key_name(22, gdk::Key::dollar), "unidentified");
        assert_eq!(key_name(300, gdk::Key::minus), "minus");
        // Keys that type nothing keep their place when the keysym is unknown.
        assert_eq!(key_name(9, gdk::Key::VoidSymbol), "escape");
        assert_eq!(key_name(104, gdk::Key::KP_Enter), "numpad_enter");
        assert_eq!(key_name(37, gdk::Key::Control_L), "control_left");
        // Swapped Control and Caps Lock.
        assert_eq!(key_name(66, gdk::Key::Control_L), "control_left");
    }

    #[test]
    fn orders_modifiers() {
        let state = gdk::ModifierType::SUPER_MASK | gdk::ModifierType::SHIFT_MASK | gdk::ModifierType::CONTROL_MASK;
        assert_eq!(mods_string(state), "shift+ctrl+super");
        assert_eq!(mods_string(gdk::ModifierType::empty()), "");
    }
}
