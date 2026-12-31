//! What each key does.
//!
//! The app has default bindings. A server's configuration file can add to
//! them and replace them, so the app sends its defaults to the server with
//! `client.keymap` and uses the resolved bindings that come back. Until a
//! server answers, the defaults apply.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::actions;
use crate::keys::{self, Spelling};

/// One resolved binding: the keys that trigger it and the action it runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Binding {
    /// One key, or the keys of a sequence in the order pressed.
    pub keys: Vec<String>,
    pub action: String,
    /// The action's arguments, or null.
    pub args: Value,
    /// The mode the binding belongs to. `None` outside every mode.
    pub mode: Option<String>,
}

/// An action that the server performs: one from the configuration file, or
/// one of a block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServerAction {
    pub name: String,
    /// The name to show a person. Empty for one that isn't meant for a menu.
    pub title: String,
}

/// What a key press means.
#[derive(Clone, Debug, PartialEq)]
pub enum Lookup {
    /// Nothing is bound. The key goes to the terminal.
    Unbound,
    /// The keys so far start a sequence. Wait for the next key.
    Pending,
    /// An exclusive mode is active and doesn't bind the key. Drop it.
    Ignored,
    Run(Binding),
}

/// One way to go on from the keys pressed so far.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hint {
    /// The keys still to press, written for people.
    pub keys: String,
    /// What they do.
    pub title: String,
}

/// What a key does already, when a person wants it for something else.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Clash {
    /// It runs an action, by its title.
    Runs(String),
    /// It is the first key of sequences. The title is of one that they run.
    Starts(String),
}

#[derive(Clone, Debug, Default, PartialEq)]
struct Mode {
    /// Whether keys the mode doesn't bind are dropped while it's active.
    exclusive: bool,
    /// Key sequences that must not reach the bindings outside the mode.
    blocked: Vec<Vec<String>>,
}

#[derive(Clone, Debug, Default)]
pub struct Keymap {
    /// The bindings, in the order to try them.
    bindings: Vec<Binding>,
    modes: HashMap<String, Mode>,
    server_actions: Vec<ServerAction>,
    server_action_names: HashSet<String>,
}

fn string(value: &Value, name: &str) -> String {
    value.get(name).and_then(Value::as_str).unwrap_or_default().to_owned()
}

impl Keymap {
    /// The app's own bindings, for when no server has answered.
    pub fn defaults() -> Self {
        // A later default sits above an earlier one, so it is tried first.
        let layer = |entries: &[(&str, &str, &str)], mode: Option<&str>| -> Vec<Binding> {
            entries
                .iter()
                .rev()
                .map(|(key, action, args)| Binding {
                    keys: vec![(*key).to_owned()],
                    action: (*action).to_owned(),
                    args: serde_json::from_str(args).unwrap_or(Value::Null),
                    mode: mode.map(str::to_owned),
                })
                .collect()
        };
        let mut bindings = layer(actions::COPY_MODE_BINDINGS, Some(crate::commands::COPY_MODE));
        bindings.extend(layer(actions::DEFAULT_BINDINGS, None));
        let mut modes = HashMap::new();
        modes.insert(
            crate::commands::COPY_MODE.to_owned(),
            Mode {
                exclusive: true,
                blocked: Vec::new(),
            },
        );
        Self {
            bindings,
            modes,
            ..Default::default()
        }
    }

    /// Reads the result of `client.keymap`.
    pub fn from_result(result: &Value) -> Self {
        let list = |name: &str| result.get(name).and_then(Value::as_array).cloned().unwrap_or_default();
        let bindings = list("bindings")
            .iter()
            .filter_map(|binding| {
                let keys: Vec<String> = binding
                    .get("keys")?
                    .as_array()?
                    .iter()
                    .filter_map(Value::as_str)
                    .map(str::to_owned)
                    .collect();
                if keys.is_empty() {
                    return None;
                }
                Some(Binding {
                    keys,
                    action: string(binding, "action"),
                    args: binding.get("args").cloned().unwrap_or(Value::Null),
                    mode: binding.get("mode").and_then(Value::as_str).map(str::to_owned),
                })
            })
            .collect();
        let modes = list("modes")
            .iter()
            .map(|mode| {
                let blocked = mode
                    .get("blocked")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_array)
                    .map(|keys| keys.iter().filter_map(Value::as_str).map(str::to_owned).collect())
                    .filter(|keys: &Vec<String>| !keys.is_empty())
                    .collect();
                // Copy mode takes every key, as on the Mac, though a layer
                // can't say so.
                let exclusive = mode.get("exclusive").and_then(Value::as_bool).unwrap_or(false)
                    || string(mode, "name") == crate::commands::COPY_MODE;
                (string(mode, "name"), Mode { exclusive, blocked })
            })
            .collect();
        let server_actions: Vec<ServerAction> = list("actions")
            .iter()
            .map(|action| ServerAction {
                name: string(action, "name"),
                title: string(action, "title"),
            })
            .filter(|action| !action.name.is_empty())
            .collect();
        Self {
            bindings,
            modes,
            server_action_names: server_actions.iter().map(|action| action.name.clone()).collect(),
            server_actions,
        }
    }

    /// Whether something can perform an action: the app, or the server.
    fn is_available(&self, action: &str) -> bool {
        actions::find(action).is_some()
            || self.server_action_names.contains(action)
            // An action from the configuration file never has a dot. The
            // server lists them, but a default keymap has no list.
            || !action.contains('.')
    }

    /// Whether an action is one the server performs.
    pub fn is_server_action(&self, action: &str) -> bool {
        actions::find(action).is_none() && self.is_available(action)
    }

    /// The server's actions that are meant for a menu.
    pub fn server_actions(&self) -> impl Iterator<Item = &ServerAction> {
        self.server_actions.iter().filter(|action| !action.title.is_empty())
    }

    pub fn has_mode(&self, mode: &str) -> bool {
        self.modes.contains_key(mode)
    }

    /// Decides what the keys pressed so far mean: the keys of an unfinished
    /// sequence, then the key just pressed. `mode` is the active mode.
    pub fn lookup(&self, mode: Option<&str>, pressed: &[Spelling]) -> Lookup {
        let matches = |binding: &Binding| {
            binding.keys.len() >= pressed.len()
                && pressed.iter().zip(&binding.keys).all(|(key, bound)| key.matches(bound))
                && self.is_available(&binding.action)
        };
        let result = |binding: &Binding| {
            if binding.keys.len() == pressed.len() {
                Lookup::Run(binding.clone())
            } else {
                Lookup::Pending
            }
        };

        let mut blocked: &[Vec<String>] = &[];
        if let Some(mode) = mode {
            // The mode's own bindings come first.
            if let Some(binding) = self
                .bindings
                .iter()
                .find(|binding| binding.mode.as_deref() == Some(mode) && matches(binding))
            {
                return result(binding);
            }
            if let Some(mode) = self.modes.get(mode) {
                if mode.exclusive {
                    return Lookup::Ignored;
                }
                blocked = &mode.blocked;
            }
        }
        // The mode hides the bindings outside it that start with a key
        // sequence it blocks.
        let hidden = |binding: &Binding| blocked.iter().any(|keys| binding.keys.starts_with(keys));
        self.bindings
            .iter()
            .find(|binding| binding.mode.is_none() && !hidden(binding) && matches(binding))
            .map_or(Lookup::Unbound, result)
    }

    /// What an action is called, with its arguments when it has some.
    fn title_of(&self, action: &str, args: &Value) -> String {
        let title = actions::find(action)
            .map(|found| found.title.to_owned())
            .or_else(|| {
                self.server_actions
                    .iter()
                    .find(|found| found.name == action && !found.title.is_empty())
                    .map(|found| found.title.clone())
            })
            .unwrap_or_else(|| action.to_owned());
        let title = title.trim_end_matches('…').to_owned();
        let values: Vec<String> = args
            .as_object()
            .into_iter()
            .flat_map(|object| object.values())
            .filter_map(|value| match value {
                Value::String(text) => Some(text.clone()),
                Value::Number(number) => Some(number.to_string()),
                _ => None,
            })
            .collect();
        if values.is_empty() {
            title
        } else {
            format!("{title}: {}", values.join(", "))
        }
    }

    /// The keys that can come next after the keys of an unfinished
    /// sequence, each with what it does. With no keys pressed, it lists the
    /// active mode's bindings, or every sequence when no mode is active.
    pub fn hints(&self, mode: Option<&str>, pressed: &[Spelling]) -> Vec<Hint> {
        let (exclusive, blocked) = mode
            .and_then(|mode| self.modes.get(mode))
            .map_or((false, &[][..]), |mode| (mode.exclusive, &mode.blocked[..]));
        let mut hints: Vec<Hint> = Vec::new();
        for binding in &self.bindings {
            let in_mode = match (&binding.mode, mode) {
                (Some(bound), Some(active)) => bound == active,
                (Some(_), None) => continue,
                (None, Some(_)) if exclusive || blocked.iter().any(|keys| binding.keys.starts_with(keys)) => continue,
                (None, _) => false,
            };
            let longer = binding.keys.len() > pressed.len();
            // With nothing pressed, a single key outside a mode is an
            // ordinary shortcut, not something to go on with.
            let wanted = if pressed.is_empty() {
                in_mode || binding.keys.len() > 1
            } else {
                longer
            };
            if !wanted
                || !longer
                || !pressed.iter().zip(&binding.keys).all(|(key, bound)| key.matches(bound))
                || !self.is_available(&binding.action)
                || binding.action == "client.key_hints.show"
            {
                continue;
            }
            let keys = binding.keys[pressed.len()..]
                .iter()
                .map(|key| keys::display_key(key))
                .collect::<Vec<_>>()
                .join(" ");
            // The binding tried first is the one the keys run.
            if !hints.iter().any(|hint| hint.keys == keys) {
                hints.push(Hint {
                    keys,
                    title: self.title_of(&binding.action, &binding.args),
                });
            }
        }
        hints
    }

    /// What a key does already, other than run the action.
    pub fn clash(&self, key: &Spelling, action: &str, args: &Value) -> Option<Clash> {
        let pressed = std::slice::from_ref(key);
        match self.lookup(None, pressed) {
            Lookup::Run(binding) if binding.action != action || binding.args != *args => {
                Some(Clash::Runs(self.title_of(&binding.action, &binding.args)))
            }
            Lookup::Pending => Some(Clash::Starts(
                self.hints(None, pressed)
                    .into_iter()
                    .next()
                    .map(|hint| hint.title)
                    .unwrap_or_default(),
            )),
            _ => None,
        }
    }

    /// Whether another binding is tried before this one, and takes its keys.
    /// The server lists both.
    fn is_shadowed(&self, index: usize) -> bool {
        let keys = &self.bindings[index].keys;
        self.bindings[..index].iter().any(|earlier| {
            earlier.mode.is_none()
                && (keys.starts_with(&earlier.keys) || earlier.keys.starts_with(keys))
                && self.is_available(&earlier.action)
        })
    }

    /// The keys that run an action, as bindings spell them. `None` when no
    /// key outside a mode runs it.
    pub fn keys_for(&self, action: &str, args: &Value) -> Option<&[String]> {
        self.bindings
            .iter()
            .enumerate()
            .find(|(index, binding)| {
                binding.mode.is_none() && binding.action == action && binding.args == *args && !self.is_shadowed(*index)
            })
            .map(|(_, binding)| binding.keys.as_slice())
    }

    /// The keys that run an action, written for people, such as
    /// `Ctrl+Shift+T`. Empty when no key outside a mode runs it.
    pub fn shortcut_for(&self, action: &str, args: &Value) -> String {
        self.keys_for(action, args)
            .map(|keys| {
                keys.iter()
                    .map(|key| keys::display_key(key))
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn key(spelling: &str) -> Spelling {
        Spelling {
            layout: Some(spelling.to_owned()),
            physical: None,
        }
    }

    fn keymap() -> Keymap {
        Keymap::from_result(&json!({
            "bindings": [
                {"keys": ["ctrl+shift+t"], "action": "pane.unheard_of"},
                {"keys": ["ctrl+shift+t"], "action": "client.tab.new"},
                {"keys": ["ctrl+b", "c"], "action": "client.tab.new"},
                {"keys": ["ctrl+b", "x"], "action": "dev_layout", "args": {"size": 2}},
                {"keys": ["ctrl+shift+g"], "action": "client.key.forward"},
                {"keys": ["alt+[KeyJ]"], "action": "pane.focus.down"},
                {"keys": ["left"], "action": "pane.focus.left", "mode": "move"},
                {"keys": ["h"], "action": "pane.focus.left", "mode": "strict"},
                {"keys": ["ctrl+shift+r"], "action": "com.superlogical.terminal.reset"}
            ],
            "modes": [
                {"name": "move", "exclusive": false, "blocked": [["ctrl+b"], ["ctrl+shift+r"]]},
                {"name": "strict", "exclusive": true}
            ],
            "actions": [
                {"name": "dev_layout", "kind": "lua", "title": "Open Dev Layout"},
                {"name": "com.superlogical.terminal.reset", "kind": "block", "title": "Reset Terminal"},
                {"name": "com.superlogical.terminal.write", "kind": "block"}
            ]
        }))
    }

    fn action_of(lookup: Lookup) -> String {
        match lookup {
            Lookup::Run(binding) => binding.action,
            other => format!("{other:?}"),
        }
    }

    #[test]
    fn skips_bindings_nothing_can_perform() {
        // The top binding names an action this app doesn't have.
        assert_eq!(
            action_of(keymap().lookup(None, &[key("ctrl+shift+t")])),
            "client.tab.new"
        );
        assert_eq!(keymap().lookup(None, &[key("ctrl+shift+q")]), Lookup::Unbound);
    }

    #[test]
    fn waits_for_the_rest_of_a_sequence() {
        let keymap = keymap();
        assert_eq!(keymap.lookup(None, &[key("ctrl+b")]), Lookup::Pending);
        assert_eq!(
            action_of(keymap.lookup(None, &[key("ctrl+b"), key("c")])),
            "client.tab.new"
        );
        let Lookup::Run(binding) = keymap.lookup(None, &[key("ctrl+b"), key("x")]) else {
            panic!("expected a binding");
        };
        assert_eq!(binding.action, "dev_layout");
        assert_eq!(binding.args, json!({"size": 2}));
        assert_eq!(keymap.lookup(None, &[key("ctrl+b"), key("z")]), Lookup::Unbound);
    }

    #[test]
    fn matches_keys_by_position() {
        let pressed = Spelling {
            layout: Some("alt+ê".to_owned()),
            physical: Some("alt+[KeyJ]".to_owned()),
        };
        assert_eq!(action_of(keymap().lookup(None, &[pressed])), "pane.focus.down");
    }

    #[test]
    fn applies_modes() {
        let keymap = keymap();
        assert_eq!(keymap.lookup(None, &[key("left")]), Lookup::Unbound);
        assert_eq!(
            action_of(keymap.lookup(Some("move"), &[key("left")])),
            "pane.focus.left"
        );
        // A mode that isn't exclusive lets other keys through.
        assert_eq!(
            action_of(keymap.lookup(Some("move"), &[key("ctrl+shift+t")])),
            "client.tab.new"
        );
        assert_eq!(keymap.lookup(Some("move"), &[key("q")]), Lookup::Unbound);
        // It hides the keys it blocks from the bindings outside it.
        assert_eq!(keymap.lookup(Some("move"), &[key("ctrl+b")]), Lookup::Unbound);
        assert_eq!(keymap.lookup(Some("move"), &[key("ctrl+shift+r")]), Lookup::Unbound);
        assert_eq!(keymap.lookup(None, &[key("ctrl+b")]), Lookup::Pending);
        // An exclusive one drops them.
        assert_eq!(keymap.lookup(Some("strict"), &[key("ctrl+shift+t")]), Lookup::Ignored);
        assert_eq!(action_of(keymap.lookup(Some("strict"), &[key("h")])), "pane.focus.left");
        assert!(keymap.has_mode("move"));
        assert!(!keymap.has_mode("resize"));
    }

    #[test]
    fn lists_what_can_follow_a_key() {
        let keymap = keymap();
        let hint = |keys: &str, title: &str| Hint {
            keys: keys.to_owned(),
            title: title.to_owned(),
        };
        assert_eq!(
            keymap.hints(None, &[key("ctrl+b")]),
            [hint("C", "New Tab"), hint("X", "Open Dev Layout: 2")]
        );
        // With nothing pressed, every sequence.
        assert_eq!(
            keymap.hints(None, &[]),
            [hint("Ctrl+B C", "New Tab"), hint("Ctrl+B X", "Open Dev Layout: 2")]
        );
        // In a mode, the mode's keys come first. An exclusive mode has no
        // others, and a blocked key hides its sequences.
        assert_eq!(keymap.hints(Some("strict"), &[]), [hint("H", "Focus Pane Left")]);
        assert_eq!(keymap.hints(Some("move"), &[]), [hint("←", "Focus Pane Left")]);
        assert_eq!(keymap.hints(Some("move"), &[key("ctrl+b")]), []);
        assert_eq!(keymap.hints(None, &[key("ctrl+shift+q")]), []);
    }

    #[test]
    fn tells_server_actions_apart() {
        let keymap = keymap();
        assert!(keymap.is_server_action("dev_layout"));
        assert!(keymap.is_server_action("com.superlogical.terminal.reset"));
        assert!(!keymap.is_server_action("client.tab.new"));
        assert!(!keymap.is_server_action("pane.unheard_of"));
        let titles: Vec<&str> = keymap.server_actions().map(|action| action.title.as_str()).collect();
        assert_eq!(titles, ["Open Dev Layout", "Reset Terminal"]);
    }

    #[test]
    fn says_what_a_key_does_already() {
        let keymap = Keymap::from_result(&json!({"bindings": [
            {"keys": ["ctrl+shift+n"], "action": "client.tab.new"},
            {"keys": ["alt+2"], "action": "client.tab.goto", "args": {"index": 2}},
            {"keys": ["ctrl+b", "c"], "action": "pane.zoom"},
            {"keys": ["ctrl+shift+n"], "action": "session.new"},
            {"keys": ["ctrl+shift+m"], "action": "session.new"},
            {"keys": ["ctrl+b"], "action": "pane.close"},
        ]}));
        let clash = |spelling: &str, action: &str| keymap.clash(&key(spelling), action, &Value::Null);
        assert_eq!(
            clash("ctrl+shift+n", "session.new"),
            Some(Clash::Runs("New Tab".to_owned()))
        );
        assert_eq!(clash("ctrl+shift+n", "client.tab.new"), None);
        assert_eq!(clash("ctrl+shift+x", "client.tab.new"), None);
        assert!(matches!(clash("alt+2", "client.tab.goto"), Some(Clash::Runs(_))));
        assert!(matches!(clash("ctrl+b", "client.tab.new"), Some(Clash::Starts(title)) if !title.is_empty()));
        // An action does not show a key that another one took.
        assert_eq!(keymap.shortcut_for("session.new", &Value::Null), "Ctrl+Shift+M");
        assert_eq!(keymap.shortcut_for("pane.close", &Value::Null), "");
        assert_eq!(keymap.shortcut_for("pane.zoom", &Value::Null), "Ctrl+B C");
    }

    #[test]
    fn defaults_bind_the_documented_keys() {
        let keymap = Keymap::defaults();
        assert_eq!(action_of(keymap.lookup(None, &[key("ctrl+shift+t")])), "client.tab.new");
        assert_eq!(keymap.shortcut_for("client.tab.new", &Value::Null), "Ctrl+Shift+T");
        assert_eq!(keymap.shortcut_for("client.tab.goto", &json!({"index": 2})), "Alt+2");
        assert_eq!(keymap.shortcut_for("pane.balance", &Value::Null), "");
        // The later of two bindings for one action is the one shown.
        assert_eq!(
            keymap.shortcut_for("client.font.increase", &Value::Null),
            "Ctrl+Shift+="
        );
    }
}
