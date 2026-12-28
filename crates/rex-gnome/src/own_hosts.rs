//! Hosts the app keeps itself, in `rex-gnome/hosts.json` in the
//! configuration directory.
//!
//! The local server keeps the host list that every Rex client on this
//! machine shares. A machine with no Rex server has no such list, so a host
//! added there is kept here instead.

use std::path::PathBuf;

use gtk::glib;
use serde::{Deserialize, Serialize};

/// What comes before the address in the list ID of a host from this file,
/// to tell it from a host in the local server's list.
pub const ID_PREFIX: &str = "own:";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnHost {
    pub label: String,
    /// The address as it was typed.
    pub address: String,
    /// The name of the host's icon, as Rex for Mac names icons, or nothing.
    #[serde(default)]
    pub icon: String,
}

impl OwnHost {
    pub fn list_id(&self) -> String {
        format!("{ID_PREFIX}{}", self.address)
    }
}

fn path() -> PathBuf {
    glib::user_config_dir().join("rex-gnome/hosts.json")
}

pub fn load() -> Vec<OwnHost> {
    std::fs::read_to_string(path())
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

fn save(hosts: &[OwnHost]) {
    let path = path();
    if let Some(directory) = path.parent() {
        let _ = std::fs::create_dir_all(directory);
    }
    match serde_json::to_string_pretty(hosts) {
        Ok(text) => {
            if let Err(error) = std::fs::write(&path, text) {
                tracing::warn!(%error, "could not save the hosts");
            }
        }
        Err(error) => tracing::warn!(%error, "could not write the hosts"),
    }
}

/// Adds a host, in place of one with the same address.
pub fn add(label: &str, address: &str) -> OwnHost {
    let host = OwnHost {
        label: label.to_owned(),
        address: address.to_owned(),
        icon: String::new(),
    };
    let mut hosts = load();
    hosts.retain(|other| other.address != address);
    hosts.push(host.clone());
    save(&hosts);
    host
}

/// Puts a host in place of the one with a list ID, where that one was.
pub fn replace(list_id: &str, host: &OwnHost) {
    let mut hosts = load();
    match hosts.iter_mut().find(|other| other.list_id() == list_id) {
        Some(other) => *other = host.clone(),
        None => hosts.push(host.clone()),
    }
    save(&hosts);
}

/// Removes the host with a list ID that `OwnHost::list_id` made.
pub fn remove(list_id: &str) {
    let mut hosts = load();
    hosts.retain(|host| host.list_id() != list_id);
    save(&hosts);
}
