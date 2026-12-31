//! The actions the app performs, by the names bindings use for them.
//!
//! The names match Rex for Mac's wherever both apps do the same thing, so
//! that a configuration file written for one works with the other. The app
//! tells each server which actions it has, and the server checks the
//! configuration file's bindings against them.

use std::sync::LazyLock;

use serde_json::{Value, json};

use crate::settings::{self, Kind};

/// One action the app can perform.
pub struct ActionDef {
    pub name: &'static str,
    /// The name to show a person.
    pub title: &'static str,
    pub category: &'static str,
    /// The names of the arguments the action takes. A name that ends in `?`
    /// is optional.
    pub args: &'static [&'static str],
    /// Whether the command palette lists the action. Actions that need
    /// arguments, or that only make sense on a key, are left out.
    pub in_palette: bool,
}

const fn action(name: &'static str, title: &'static str, category: &'static str) -> ActionDef {
    ActionDef {
        name,
        title,
        category,
        args: &[],
        in_palette: true,
    }
}

const fn hidden(
    name: &'static str,
    title: &'static str,
    category: &'static str,
    args: &'static [&'static str],
) -> ActionDef {
    ActionDef {
        name,
        title,
        category,
        args,
        in_palette: false,
    }
}

pub const ACTIONS: &[ActionDef] = &[
    action("session.switch", "Change Session…", "Sessions"),
    action("session.new", "New Session", "Sessions"),
    hidden(
        "session.select",
        "Go to Session",
        "Sessions",
        &["session_id", "window_id?"],
    ),
    action("session.next", "Next Session", "Sessions"),
    action("session.previous", "Previous Session", "Sessions"),
    action("session.rename", "Rename Session…", "Sessions"),
    action("session.new.on_host", "New Session on Host…", "Sessions"),
    action("session.refresh", "Refresh", "Sessions"),
    hidden("session.collapse", "Collapse Session", "Sessions", &["session_id?"]),
    hidden("session.expand", "Expand Session", "Sessions", &["session_id?"]),
    action("session.collapse_others", "Collapse Other Sessions", "Sessions"),
    action("session.close", "Close Session", "Sessions"),
    action("session.undo_close", "Undo Close", "Sessions"),
    action("client.host.add", "Add Remote Host…", "Hosts"),
    action("client.host.remove", "Remove Host…", "Hosts"),
    action("client.host.switch", "Switch Host…", "Hosts"),
    hidden("client.host.connect", "Connect Host…", "Hosts", &["host?"]),
    hidden("client.host.disconnect", "Disconnect Host…", "Hosts", &["host?"]),
    action("client.host.forward_port", "Forward Port…", "Hosts"),
    action("client.host.close_port_forward", "Close Port Forward…", "Hosts"),
    action("client.pair_device", "Pair a Device…", "Hosts"),
    action("client.tab.new", "New Tab", "Tabs"),
    action("client.tab.close", "Close Tab", "Tabs"),
    action("client.tab.rename", "Rename Tab…", "Tabs"),
    action("client.tab.next", "Show Next Tab", "Tabs"),
    action("client.tab.previous", "Show Previous Tab", "Tabs"),
    hidden("client.tab.goto", "Go to Tab", "Tabs", &["index"]),
    action("client.tab.close_others", "Close Other Tabs", "Tabs"),
    hidden("client.tab.move", "Move Tab", "Tabs", &["direction"]),
    action("client.tab.move.backward", "Move Tab Left", "Tabs"),
    action("client.tab.move.forward", "Move Tab Right", "Tabs"),
    action(
        "client.tab.move_to_previous_session",
        "Move Tab to Previous Session",
        "Tabs",
    ),
    action("client.tab.move_to_next_session", "Move Tab to Next Session", "Tabs"),
    action("client.tab.move_to_new_window", "Move Tab to New Window", "Tabs"),
    hidden("client.tab.mute", "Mute Tab", "Tabs", &["muted?", "window_id?"]),
    hidden(
        "client.tab.unread",
        "Mark Tab Unread",
        "Tabs",
        &["unread?", "window_id?"],
    ),
    hidden("pane.split", "Split Pane", "Panes", &["direction"]),
    action("pane.split.right", "Split Pane Right", "Panes"),
    action("pane.split.down", "Split Pane Down", "Panes"),
    action("pane.split.left", "Split Pane Left", "Panes"),
    action("pane.split.up", "Split Pane Up", "Panes"),
    hidden("pane.focus", "Focus Pane", "Panes", &["direction", "wrap?"]),
    action("pane.focus.left", "Focus Pane Left", "Panes"),
    action("pane.focus.right", "Focus Pane Right", "Panes"),
    action("pane.focus.up", "Focus Pane Up", "Panes"),
    action("pane.focus.down", "Focus Pane Down", "Panes"),
    action("pane.focus_next", "Focus Next Pane", "Panes"),
    action("pane.focus_previous", "Focus Previous Pane", "Panes"),
    action("pane.split.auto", "Split Pane Best Fit", "Panes"),
    action("client.navigate.back", "Navigate Back", "Panes"),
    action("client.navigate.forward", "Navigate Forward", "Panes"),
    hidden("pane.move", "Move Pane", "Panes", &["direction"]),
    action("pane.move.left", "Move Pane Left", "Panes"),
    action("pane.move.right", "Move Pane Right", "Panes"),
    action("pane.move.up", "Move Pane Up", "Panes"),
    action("pane.move.down", "Move Pane Down", "Panes"),
    action("pane.float", "Float Pane", "Panes"),
    action("pane.new_floating", "New Floating Pane", "Panes"),
    action("pane.minimize_floating", "Minimize Floating Pane", "Panes"),
    action("pane.minimize_all_floating", "Minimize All Floating Panes", "Panes"),
    action("pane.close_others", "Close Other Panes", "Panes"),
    action("pane.balance", "Balance Splits", "Panes"),
    hidden("pane.resize", "Resize Pane", "Panes", &["direction", "amount?"]),
    action("pane.move_to_new_tab", "Move Pane to New Tab", "Panes"),
    action("pane.move_to_tab", "Move Pane to Tab…", "Panes"),
    action("pane.go_to", "Go to Anything…", "Panes"),
    action("pane.go_to_directory", "Go to Directory…", "Panes"),
    action("pane.insert_path", "Insert Path…", "Panes"),
    action("pane.insert_file", "Insert File…", "Panes"),
    action("pane.insert_photo", "Insert Photo…", "Panes"),
    action("pane.rename", "Rename Pane…", "Panes"),
    action("pane.copy_id", "Copy Pane ID", "Panes"),
    action("pane.select_all", "Select All", "Panes"),
    action("pane.view_activity", "View Activity", "Panes"),
    action("pane.copy_mode.enter", "Enter Copy Mode", "Panes"),
    action("client.quick_look", "Open a Link on Screen…", "Panes"),
    hidden("pane.copy_mode.exit", "Exit Copy Mode", "Copy Mode", &[]),
    hidden(
        "pane.copy_mode.move",
        "Move Copy Mode Cursor",
        "Copy Mode",
        &["to", "count?", "select?"],
    ),
    hidden("pane.copy_mode.select", "Select in Copy Mode", "Copy Mode", &["mode"]),
    hidden("pane.copy_mode.swap_ends", "Swap Selection Ends", "Copy Mode", &[]),
    hidden("pane.copy_mode.yank", "Copy Selection", "Copy Mode", &[]),
    hidden("pane.copy_mode.copy_to_line_end", "Copy to Line End", "Copy Mode", &[]),
    hidden(
        "pane.copy_mode.search",
        "Search in Copy Mode",
        "Copy Mode",
        &["direction"],
    ),
    hidden(
        "pane.copy_mode.search_again",
        "Search Again",
        "Copy Mode",
        &["direction"],
    ),
    hidden(
        "pane.copy_mode.find",
        "Find Character",
        "Copy Mode",
        &["direction", "till?"],
    ),
    hidden(
        "pane.copy_mode.find_again",
        "Find Character Again",
        "Copy Mode",
        &["direction"],
    ),
    hidden("pane.copy_mode.count", "Repeat Count", "Copy Mode", &["digit"]),
    action("client.prompt.previous", "Previous Prompt", "Scrolling"),
    action("client.prompt.next", "Next Prompt", "Scrolling"),
    action("client.scroll.page_up", "Scroll Page Up", "Scrolling"),
    action("client.scroll.page_down", "Scroll Page Down", "Scrolling"),
    action("client.scroll.top", "Scroll to Top", "Scrolling"),
    action("client.scroll.bottom", "Scroll to Bottom", "Scrolling"),
    hidden("client.scroll.lines", "Scroll by Lines", "Scrolling", &["count"]),
    hidden("client.scroll.pages", "Scroll by Pages", "Scrolling", &["count"]),
    action("pane.zoom", "Zoom Pane", "Panes"),
    action("pane.close", "Close Pane", "Panes"),
    action("pane.copy", "Copy from Pane", "Panes"),
    action("pane.paste", "Paste into Pane", "Panes"),
    hidden("pane.send_key", "Send Key", "Panes", &["key"]),
    action("client.find.open", "Find…", "Find"),
    action("client.find.next", "Find Next", "Find"),
    action("client.find.previous", "Find Previous", "Find"),
    hidden("client.palette.toggle", "Command Palette…", "View", &[]),
    action("client.sidebar.toggle", "Toggle Sidebar", "View"),
    hidden(
        "client.sidebar.host_filter",
        "Filter Hosts",
        "View",
        &["host?", "shown?", "online_only?"],
    ),
    action("client.sidebar.filter.focus", "Filter Sidebar", "View"),
    action(
        "client.sidebar.activity.by_session",
        "Group Activity by Session",
        "View",
    ),
    action(
        "client.sidebar.activity.by_priority",
        "Group Activity by Priority",
        "View",
    ),
    action("client.tab_style.toggle", "Toggle Tab Layout", "View"),
    action("client.toolbar.reveal", "Reveal Toolbar", "View"),
    action("client.pane_header.reveal", "Reveal Pane Headers", "View"),
    hidden("client.appearance.switch_mode", "Switch Appearance", "View", &["mode"]),
    action("client.sidebar.activity.toggle", "Toggle Activity", "View"),
    action("client.font.increase", "Increase Font Size", "View"),
    action("client.font.decrease", "Decrease Font Size", "View"),
    action("client.font.reset", "Reset Font Size", "View"),
    hidden("client.theme.change", "Change Theme…", "View", &["name?"]),
    action("client.window.fullscreen.toggle", "Toggle Full Screen", "View"),
    action("client.window.new", "New Window", "View"),
    action("client.window.close", "Close Window", "View"),
    action("client.close", "Close", "View"),
    action("client.visibility.toggle", "Show or Hide Rex", "View"),
    action("client.quick_terminal.toggle", "Quick Terminal", "View"),
    action("client.settings", "Settings…", "App"),
    action("client.config.reload", "Reload Config", "App"),
    action("client.config.copy_path", "Copy Config Path", "App"),
    action("client.shortcuts.edit", "Change Shortcuts…", "App"),
    action("client.theme.import", "Import Theme…", "App"),
    action("client.diagnostics", "Diagnostics", "App"),
    action("client.version.copy", "Copy Version", "App"),
    action("client.debug.copy", "Copy Debug Info", "App"),
    action("client.notice.dismiss", "Dismiss Notice", "App"),
    action("client.onboarding", "Welcome to Rex", "App"),
    action("client.server.restart", "Restart Server", "App"),
    action("client.agents.setup", "Install Rex for Agents", "App"),
    hidden("client.url.open", "Open URL", "App", &["url"]),
    hidden("client.key.forward", "Send Key to Server", "Keys", &[]),
    action("client.key_hints.show", "Show Key Hints", "Keys"),
    hidden("client.list.next", "Highlight Next List Row", "Keys", &[]),
    hidden("client.list.previous", "Highlight Previous List Row", "Keys", &[]),
    hidden("client.mode.enter", "Enter Mode", "Keys", &["name", "once?"]),
    hidden("client.mode.exit", "Exit Mode", "Keys", &[]),
    hidden("client.mode.exit_all", "Exit All Modes", "Keys", &[]),
];

/// An action for each setting that Rex for Mac has an action for, by the
/// same name. The settings table is the source, so these are made once at
/// run time.
static SETTING_ACTIONS: LazyLock<Vec<ActionDef>> = LazyLock::new(|| {
    settings::DEFS
        .iter()
        .filter_map(|def| {
            let name: &'static str = Box::leak(def.action()?.into_boxed_str());
            Some(ActionDef {
                name,
                title: def.title,
                category: "Settings",
                args: def.action_args(),
                // A switch and a choice change without an argument.
                in_palette: !matches!(def.kind, Kind::Number { .. } | Kind::Text { .. }),
            })
        })
        .collect()
});

/// Every action: the ones listed above, then the settings' actions.
pub fn all() -> impl Iterator<Item = &'static ActionDef> {
    ACTIONS.iter().chain(SETTING_ACTIONS.iter())
}

pub fn find(name: &str) -> Option<&'static ActionDef> {
    all().find(|action| action.name == name)
}

/// The actions, as `client.keymap` takes them.
pub fn declarations() -> Value {
    all()
        .map(|action| {
            let mut declared = json!({
                "name": action.name,
                "kind": "client",
                "title": action.title,
                "category": action.category,
            });
            if !action.args.is_empty() {
                let properties: serde_json::Map<String, Value> = action
                    .args
                    .iter()
                    .map(|name| (name.trim_end_matches('?').to_owned(), json!({})))
                    .collect();
                let required: Vec<&str> = action
                    .args
                    .iter()
                    .filter(|name| !name.ends_with('?'))
                    .copied()
                    .collect();
                declared["args"] = json!({"type": "object", "properties": properties, "required": required});
            }
            declared
        })
        .collect()
}

/// The keys the app binds by itself, lowest first: key, action, and the
/// action's arguments as JSON.
///
/// They follow Ghostty's on Linux where it has one, and otherwise Rex for
/// Mac's with Control+Shift in place of Command. Keys are written as the
/// server spells them, with modifiers in the order ctrl, alt, shift, cmd.
pub const DEFAULT_BINDINGS: &[(&str, &str, &str)] = &[
    ("ctrl+shift+p", "client.palette.toggle", ""),
    ("ctrl+shift+k", "session.switch", ""),
    ("ctrl+shift+n", "session.new", ""),
    ("ctrl+shift+t", "client.tab.new", ""),
    ("ctrl+pagedown", "client.tab.next", ""),
    ("ctrl+pageup", "client.tab.previous", ""),
    ("ctrl+tab", "client.tab.next", ""),
    ("ctrl+shift+tab", "client.tab.previous", ""),
    ("alt+1", "client.tab.goto", r#"{"index": 1}"#),
    ("alt+2", "client.tab.goto", r#"{"index": 2}"#),
    ("alt+3", "client.tab.goto", r#"{"index": 3}"#),
    ("alt+4", "client.tab.goto", r#"{"index": 4}"#),
    ("alt+5", "client.tab.goto", r#"{"index": 5}"#),
    ("alt+6", "client.tab.goto", r#"{"index": 6}"#),
    ("alt+7", "client.tab.goto", r#"{"index": 7}"#),
    ("alt+8", "client.tab.goto", r#"{"index": 8}"#),
    ("alt+9", "client.tab.goto", r#"{"index": -1}"#),
    ("ctrl+shift+o", "pane.split.right", ""),
    ("ctrl+shift+e", "pane.split.down", ""),
    // The same letters split to the other side.
    ("ctrl+alt+o", "pane.split.left", ""),
    ("ctrl+alt+e", "pane.split.up", ""),
    ("ctrl+shift+d", "pane.split.auto", ""),
    ("ctrl+shift+]", "pane.focus_next", ""),
    ("ctrl+shift+[", "pane.focus_previous", ""),
    ("ctrl+alt+]", "client.navigate.forward", ""),
    ("ctrl+alt+[", "client.navigate.back", ""),
    ("ctrl+alt+left", "pane.focus.left", ""),
    ("ctrl+alt+right", "pane.focus.right", ""),
    ("ctrl+alt+up", "pane.focus.up", ""),
    ("ctrl+alt+down", "pane.focus.down", ""),
    ("ctrl+shift+enter", "pane.zoom", ""),
    ("ctrl+shift+w", "pane.close", ""),
    ("ctrl+shift+z", "session.undo_close", ""),
    ("ctrl+shift+c", "pane.copy", ""),
    ("ctrl+shift+v", "pane.paste", ""),
    ("ctrl+shift+f", "client.find.open", ""),
    // As in GNOME's terminals.
    ("ctrl+shift+g", "client.find.next", ""),
    ("ctrl+shift+h", "client.find.previous", ""),
    ("ctrl+shift+b", "client.sidebar.toggle", ""),
    ("ctrl+shift+a", "client.sidebar.activity.toggle", ""),
    ("ctrl+=", "client.font.increase", ""),
    ("ctrl+shift+=", "client.font.increase", ""),
    ("ctrl+-", "client.font.decrease", ""),
    ("ctrl+0", "client.font.reset", ""),
    ("ctrl+shift+s", "client.tab_style.toggle", ""),
    ("ctrl+alt+b", "client.toolbar.reveal", ""),
    ("ctrl+alt+shift+b", "client.pane_header.reveal", ""),
    ("ctrl+,", "client.settings", ""),
    ("ctrl+shift+,", "client.diagnostics", ""),
    ("ctrl+shift+.", "client.notice.dismiss", ""),
    ("f11", "client.window.fullscreen.toggle", ""),
    ("ctrl+alt+shift+n", "client.window.new", ""),
    ("ctrl+shift+q", "client.window.close", ""),
    ("ctrl+alt+shift+w", "client.tab.close", ""),
    ("ctrl+alt+u", "client.tab.unread", ""),
    ("ctrl+alt+n", "session.new.on_host", ""),
    ("ctrl+shift+pageup", "client.tab.move.backward", ""),
    ("ctrl+shift+pagedown", "client.tab.move.forward", ""),
    ("ctrl+shift+r", "session.refresh", ""),
    ("ctrl+alt+shift+left", "pane.move.left", ""),
    ("ctrl+alt+shift+right", "pane.move.right", ""),
    ("ctrl+alt+shift+up", "pane.move.up", ""),
    ("ctrl+alt+shift+down", "pane.move.down", ""),
    ("ctrl+alt+enter", "pane.float", ""),
    ("ctrl+alt+m", "pane.minimize_floating", ""),
    ("ctrl+alt+shift+enter", "pane.minimize_all_floating", ""),
    ("ctrl+alt+p", "pane.go_to", ""),
    ("ctrl+alt+g", "pane.go_to_directory", ""),
    ("ctrl+alt+i", "pane.insert_path", ""),
    ("ctrl+alt+f", "client.sidebar.filter.focus", ""),
    ("ctrl+shift+space", "pane.copy_mode.enter", ""),
    ("ctrl+shift+up", "client.prompt.previous", ""),
    ("ctrl+shift+down", "client.prompt.next", ""),
    ("shift+pageup", "client.scroll.page_up", ""),
    ("shift+pagedown", "client.scroll.page_down", ""),
    ("shift+home", "client.scroll.top", ""),
    ("shift+end", "client.scroll.bottom", ""),
];

/// The keys of Rex for Mac, with Super in place of Command. A setting adds
/// them above the others.
///
/// The Mac's keys without Command are left out, because some of them do
/// something else here. Copy and paste are in the Mac's own menu.
pub const SUPER_BINDINGS: &[(&str, &str, &str)] = &[
    ("shift+cmd+n", "client.window.new", ""),
    ("shift+cmd+w", "client.window.close", ""),
    ("ctrl+cmd+f", "client.window.fullscreen.toggle", ""),
    ("shift+cmd+p", "client.palette.toggle", ""),
    ("cmd+,", "client.settings", ""),
    ("shift+cmd+,", "client.diagnostics", ""),
    ("shift+cmd+.", "client.notice.dismiss", ""),
    ("cmd+n", "session.new", ""),
    ("alt+cmd+n", "session.new.on_host", ""),
    ("cmd+k", "session.switch", ""),
    ("shift+cmd+t", "session.undo_close", ""),
    ("cmd+r", "session.refresh", ""),
    ("cmd+t", "client.tab.new", ""),
    ("alt+cmd+w", "client.tab.close", ""),
    ("shift+cmd+]", "client.tab.next", ""),
    ("shift+cmd+[", "client.tab.previous", ""),
    ("cmd+1", "client.tab.goto", r#"{"index": 1}"#),
    ("cmd+2", "client.tab.goto", r#"{"index": 2}"#),
    ("cmd+3", "client.tab.goto", r#"{"index": 3}"#),
    ("cmd+4", "client.tab.goto", r#"{"index": 4}"#),
    ("cmd+5", "client.tab.goto", r#"{"index": 5}"#),
    ("cmd+6", "client.tab.goto", r#"{"index": 6}"#),
    ("cmd+7", "client.tab.goto", r#"{"index": 7}"#),
    ("cmd+8", "client.tab.goto", r#"{"index": 8}"#),
    ("cmd+9", "client.tab.goto", r#"{"index": -1}"#),
    ("alt+cmd+u", "client.tab.unread", ""),
    ("shift+cmd+left", "pane.split.left", ""),
    ("shift+cmd+right", "pane.split.right", ""),
    ("cmd+d", "pane.split.right", ""),
    ("shift+cmd+up", "pane.split.up", ""),
    ("shift+cmd+down", "pane.split.down", ""),
    ("shift+cmd+d", "pane.split.down", ""),
    ("cmd+enter", "pane.split.auto", ""),
    ("alt+cmd+left", "pane.focus.left", ""),
    ("alt+cmd+right", "pane.focus.right", ""),
    ("alt+cmd+up", "pane.focus.up", ""),
    ("alt+cmd+down", "pane.focus.down", ""),
    ("cmd+]", "pane.focus_next", ""),
    ("cmd+[", "pane.focus_previous", ""),
    ("alt+cmd+[", "client.navigate.back", ""),
    ("alt+cmd+]", "client.navigate.forward", ""),
    ("alt+shift+cmd+left", "pane.move.left", ""),
    ("alt+shift+cmd+right", "pane.move.right", ""),
    ("alt+shift+cmd+up", "pane.move.up", ""),
    ("alt+shift+cmd+down", "pane.move.down", ""),
    ("alt+cmd+enter", "pane.float", ""),
    ("alt+cmd+m", "pane.minimize_floating", ""),
    ("alt+shift+cmd+enter", "pane.minimize_all_floating", ""),
    ("shift+cmd+enter", "pane.zoom", ""),
    ("cmd+w", "pane.close", ""),
    ("shift+cmd+g", "pane.go_to_directory", ""),
    ("cmd+p", "pane.go_to", ""),
    ("ctrl+cmd+i", "pane.insert_path", ""),
    ("shift+cmd+c", "pane.copy_mode.enter", ""),
    ("cmd+c", "pane.copy", ""),
    ("cmd+v", "pane.paste", ""),
    ("cmd+up", "client.prompt.previous", ""),
    ("cmd+down", "client.prompt.next", ""),
    ("cmd+pageup", "client.scroll.page_up", ""),
    ("cmd+pagedown", "client.scroll.page_down", ""),
    ("cmd+home", "client.scroll.top", ""),
    ("cmd+end", "client.scroll.bottom", ""),
    ("cmd+f", "client.find.open", ""),
    ("cmd+g", "client.find.next", ""),
    ("alt+shift+cmd+g", "client.find.previous", ""),
    ("shift+cmd+=", "client.font.increase", ""),
    ("cmd+=", "client.font.increase", ""),
    ("cmd+-", "client.font.decrease", ""),
    ("cmd+0", "client.font.reset", ""),
    ("cmd+/", "client.sidebar.toggle", ""),
    ("cmd+.", "client.sidebar.activity.toggle", ""),
    ("alt+cmd+f", "client.sidebar.filter.focus", ""),
    ("shift+cmd+s", "client.tab_style.toggle", ""),
    ("alt+cmd+t", "client.toolbar.reveal", ""),
    ("alt+shift+cmd+t", "client.pane_header.reveal", ""),
];

/// The default keys that apply, lowest first. With `mac`, these include the
/// keys of Rex for Mac, but not the ones that the desktop takes.
pub fn default_bindings(mac: bool) -> Vec<(&'static str, &'static str, &'static str)> {
    let mut bindings = DEFAULT_BINDINGS.to_vec();
    if mac {
        let desktop = crate::desktop_keys::DesktopKeys::load();
        let taken = |key: &str| desktop.as_ref().is_some_and(|desktop| desktop.takes(key));
        bindings.extend(SUPER_BINDINGS.iter().filter(|(key, ..)| !taken(key)));
    }
    bindings
}

/// The keys of copy mode, which apply only while it is on. They follow
/// Rex for Mac's, which follow Vim's.
pub const COPY_MODE_BINDINGS: &[(&str, &str, &str)] = &[
    ("esc", "pane.copy_mode.exit", ""),
    ("q", "pane.copy_mode.exit", ""),
    ("ctrl+c", "pane.copy_mode.exit", ""),
    ("h", "pane.copy_mode.move", r#"{"to": "left"}"#),
    ("left", "pane.copy_mode.move", r#"{"to": "left"}"#),
    ("l", "pane.copy_mode.move", r#"{"to": "right"}"#),
    ("right", "pane.copy_mode.move", r#"{"to": "right"}"#),
    ("k", "pane.copy_mode.move", r#"{"to": "up"}"#),
    ("up", "pane.copy_mode.move", r#"{"to": "up"}"#),
    ("j", "pane.copy_mode.move", r#"{"to": "down"}"#),
    ("down", "pane.copy_mode.move", r#"{"to": "down"}"#),
    ("w", "pane.copy_mode.move", r#"{"to": "word_forward"}"#),
    ("b", "pane.copy_mode.move", r#"{"to": "word_backward"}"#),
    ("e", "pane.copy_mode.move", r#"{"to": "word_end"}"#),
    ("shift+w", "pane.copy_mode.move", r#"{"to": "big_word_forward"}"#),
    ("shift+b", "pane.copy_mode.move", r#"{"to": "big_word_backward"}"#),
    ("shift+e", "pane.copy_mode.move", r#"{"to": "big_word_end"}"#),
    ("0", "pane.copy_mode.move", r#"{"to": "line_start"}"#),
    ("home", "pane.copy_mode.move", r#"{"to": "line_start"}"#),
    ("shift+6", "pane.copy_mode.move", r#"{"to": "line_first_non_blank"}"#),
    ("shift+4", "pane.copy_mode.move", r#"{"to": "line_end"}"#),
    ("end", "pane.copy_mode.move", r#"{"to": "line_end"}"#),
    ("shift+h", "pane.copy_mode.move", r#"{"to": "screen_top"}"#),
    ("shift+m", "pane.copy_mode.move", r#"{"to": "screen_middle"}"#),
    ("shift+l", "pane.copy_mode.move", r#"{"to": "screen_bottom"}"#),
    ("ctrl+u", "pane.copy_mode.move", r#"{"to": "half_page_up"}"#),
    ("ctrl+d", "pane.copy_mode.move", r#"{"to": "half_page_down"}"#),
    ("ctrl+b", "pane.copy_mode.move", r#"{"to": "page_up"}"#),
    ("pageup", "pane.copy_mode.move", r#"{"to": "page_up"}"#),
    ("ctrl+f", "pane.copy_mode.move", r#"{"to": "page_down"}"#),
    ("pagedown", "pane.copy_mode.move", r#"{"to": "page_down"}"#),
    ("ctrl+y", "pane.copy_mode.move", r#"{"to": "scroll_up"}"#),
    ("ctrl+e", "pane.copy_mode.move", r#"{"to": "scroll_down"}"#),
    ("g", "pane.copy_mode.move", r#"{"to": "history_top"}"#),
    ("shift+g", "pane.copy_mode.move", r#"{"to": "history_bottom"}"#),
    ("shift+[", "pane.copy_mode.move", r#"{"to": "paragraph_backward"}"#),
    ("shift+]", "pane.copy_mode.move", r#"{"to": "paragraph_forward"}"#),
    ("shift+left", "pane.copy_mode.move", r#"{"to": "left", "select": true}"#),
    (
        "shift+right",
        "pane.copy_mode.move",
        r#"{"to": "right", "select": true}"#,
    ),
    ("shift+up", "pane.copy_mode.move", r#"{"to": "up", "select": true}"#),
    ("shift+down", "pane.copy_mode.move", r#"{"to": "down", "select": true}"#),
    (
        "shift+home",
        "pane.copy_mode.move",
        r#"{"to": "line_start", "select": true}"#,
    ),
    (
        "shift+end",
        "pane.copy_mode.move",
        r#"{"to": "line_end", "select": true}"#,
    ),
    (
        "shift+pageup",
        "pane.copy_mode.move",
        r#"{"to": "page_up", "select": true}"#,
    ),
    (
        "shift+pagedown",
        "pane.copy_mode.move",
        r#"{"to": "page_down", "select": true}"#,
    ),
    ("v", "pane.copy_mode.select", r#"{"mode": "char"}"#),
    ("shift+v", "pane.copy_mode.select", r#"{"mode": "line"}"#),
    ("ctrl+v", "pane.copy_mode.select", r#"{"mode": "block"}"#),
    ("o", "pane.copy_mode.swap_ends", ""),
    ("y", "pane.copy_mode.yank", ""),
    ("enter", "pane.copy_mode.yank", ""),
    ("shift+d", "pane.copy_mode.copy_to_line_end", ""),
    ("/", "pane.copy_mode.search", r#"{"direction": "forward"}"#),
    ("shift+/", "pane.copy_mode.search", r#"{"direction": "backward"}"#),
    ("n", "pane.copy_mode.search_again", r#"{"direction": "same"}"#),
    ("shift+n", "pane.copy_mode.search_again", r#"{"direction": "opposite"}"#),
    ("f", "pane.copy_mode.find", r#"{"direction": "forward"}"#),
    ("shift+f", "pane.copy_mode.find", r#"{"direction": "backward"}"#),
    ("t", "pane.copy_mode.find", r#"{"direction": "forward", "till": true}"#),
    (
        "shift+t",
        "pane.copy_mode.find",
        r#"{"direction": "backward", "till": true}"#,
    ),
    (";", "pane.copy_mode.find_again", r#"{"direction": "same"}"#),
    (",", "pane.copy_mode.find_again", r#"{"direction": "opposite"}"#),
    ("1", "pane.copy_mode.count", r#"{"digit": 1}"#),
    ("2", "pane.copy_mode.count", r#"{"digit": 2}"#),
    ("3", "pane.copy_mode.count", r#"{"digit": 3}"#),
    ("4", "pane.copy_mode.count", r#"{"digit": 4}"#),
    ("5", "pane.copy_mode.count", r#"{"digit": 5}"#),
    ("6", "pane.copy_mode.count", r#"{"digit": 6}"#),
    ("7", "pane.copy_mode.count", r#"{"digit": 7}"#),
    ("8", "pane.copy_mode.count", r#"{"digit": 8}"#),
    ("9", "pane.copy_mode.count", r#"{"digit": 9}"#),
];

/// The default bindings as a layer for `client.keymap`.
pub fn default_layer(defaults: &[(&str, &str, &str)]) -> Value {
    let binding = |(key, action, args): &(&str, &str, &str), mode: Option<&str>| {
        let mut binding = json!({"keys": [key], "action": action});
        if let Ok(args) = serde_json::from_str::<Value>(args) {
            binding["args"] = args;
        }
        if let Some(mode) = mode {
            binding["mode"] = Value::String(mode.to_owned());
        }
        binding
    };
    let bindings: Vec<Value> = defaults
        .iter()
        .map(|entry| binding(entry, None))
        .chain(
            COPY_MODE_BINDINGS
                .iter()
                .map(|entry| binding(entry, Some(crate::commands::COPY_MODE))),
        )
        .collect();
    json!([{"name": "default", "bindings": bindings}])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_bindings_name_known_actions() {
        for (index, (key, action, args)) in DEFAULT_BINDINGS.iter().chain(SUPER_BINDINGS).enumerate() {
            assert!(find(action).is_some(), "{key} is bound to an unknown action {action}");
            assert!(
                !DEFAULT_BINDINGS
                    .iter()
                    .chain(SUPER_BINDINGS)
                    .skip(index + 1)
                    .any(|(other, ..)| other == key),
                "{key} is bound twice"
            );
            assert!(
                args.is_empty() || serde_json::from_str::<Value>(args).is_ok(),
                "{key} has arguments that are not JSON"
            );
        }
    }

    #[test]
    fn action_names_are_unique() {
        let actions: Vec<&ActionDef> = all().collect();
        for (index, action) in actions.iter().enumerate() {
            assert!(
                actions[index + 1..].iter().all(|other| other.name != action.name),
                "{} is listed twice",
                action.name
            );
        }
    }

    #[test]
    fn declares_arguments() {
        let declared = declarations();
        let goto = declared
            .as_array()
            .unwrap()
            .iter()
            .find(|action| action["name"] == "client.tab.goto")
            .unwrap();
        assert_eq!(goto["kind"], "client");
        assert_eq!(goto["args"]["required"], json!(["index"]));
        let focus = declared
            .as_array()
            .unwrap()
            .iter()
            .find(|action| action["name"] == "pane.focus")
            .unwrap();
        assert_eq!(focus["args"]["required"], json!(["direction"]));
        assert!(focus["args"]["properties"].get("wrap").is_some());
    }
}
