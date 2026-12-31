//! Shortcuts the person recorded in Settings. They are kept in
//! `rex-gnome/keys.json` in the configuration directory, and sent to each
//! server as the `overrides` layer of `client.keymap`, above `init.lua`.

use std::path::PathBuf;

use gtk::glib;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// One recorded shortcut: the key that runs an action, in place of the
/// app's default keys for it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Recorded {
    pub action: String,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    pub args: Value,
    pub key: String,
}

pub fn path() -> PathBuf {
    glib::user_config_dir().join("rex-gnome/keys.json")
}

pub fn load() -> Vec<Recorded> {
    std::fs::read_to_string(path())
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

pub fn save(recorded: &[Recorded]) {
    let path = path();
    if let Some(directory) = path.parent() {
        let _ = std::fs::create_dir_all(directory);
    }
    match serde_json::to_string_pretty(recorded) {
        Ok(text) => {
            if let Err(error) = std::fs::write(&path, text) {
                tracing::warn!(%error, "could not save the shortcuts");
            }
        }
        Err(error) => tracing::warn!(%error, "could not write the shortcuts"),
    }
}

/// Records a key for an action, replacing what was recorded for it before.
/// An empty key forgets the recording, so the default keys work again.
pub fn set(action: &str, args: &Value, key: &str) {
    let mut recorded = load();
    replace(&mut recorded, action, args, key);
    save(&recorded);
}

fn replace(recorded: &mut Vec<Recorded>, action: &str, args: &Value, key: &str) {
    // One key runs one action. The action that loses it gets its default
    // keys back.
    recorded.retain(|entry| !(entry.action == action && entry.args == *args) && entry.key != key);
    if !key.is_empty() {
        recorded.push(Recorded {
            action: action.to_owned(),
            args: args.clone(),
            key: key.to_owned(),
        });
    }
}

/// The recorded shortcuts as `client.keymap`'s `overrides`: each binds its
/// key and takes the app's default keys off the action.
pub fn overrides_layer(recorded: &[Recorded], defaults: &[(&str, &str, &str)]) -> Value {
    let mut bindings = Vec::new();
    let mut removals = Vec::new();
    for entry in recorded {
        let mut binding = json!({"keys": [entry.key], "action": entry.action});
        if !entry.args.is_null() {
            binding["args"] = entry.args.clone();
        }
        bindings.push(binding);
        for (key, action, args) in defaults {
            let args: Value = serde_json::from_str(args).unwrap_or(Value::Null);
            if *action == entry.action && args == entry.args && *key != entry.key {
                removals.push(json!({"keys": [key], "action": action}));
            }
        }
    }
    json!([{"name": "recorded", "bindings": bindings, "removals": removals}])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::actions;

    #[test]
    fn a_key_runs_one_action() {
        let mut recorded = Vec::new();
        replace(&mut recorded, "client.tab.new", &Value::Null, "ctrl+alt+t");
        replace(&mut recorded, "session.new", &Value::Null, "ctrl+alt+n");
        replace(&mut recorded, "session.new", &Value::Null, "ctrl+alt+t");
        let keys: Vec<(&str, &str)> = recorded
            .iter()
            .map(|entry| (entry.action.as_str(), entry.key.as_str()))
            .collect();
        assert_eq!(keys, [("session.new", "ctrl+alt+t")]);
        replace(&mut recorded, "session.new", &Value::Null, "");
        assert!(recorded.is_empty());
    }

    #[test]
    fn replaces_the_default_keys() {
        let recorded = vec![Recorded {
            action: "client.tab.new".to_owned(),
            args: Value::Null,
            key: "ctrl+alt+t".to_owned(),
        }];
        let layer = overrides_layer(&recorded, actions::DEFAULT_BINDINGS);
        assert_eq!(
            layer[0]["bindings"][0],
            json!({"keys": ["ctrl+alt+t"], "action": "client.tab.new"})
        );
        assert_eq!(
            layer[0]["removals"][0],
            json!({"keys": ["ctrl+shift+t"], "action": "client.tab.new"})
        );
    }
}
