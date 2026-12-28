//! Edit Host: the address, the name, and the icon of a host in the list.
//!
//! The local server keeps the list, and `hosts.put` with a host's ID stores
//! the host again in place of the old one. A host the app keeps itself
//! changes in the app's own file.

use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use serde_json::{Value, json};

use crate::app::{App, HOST_ICONS};
use crate::host::{Address, Host};
use crate::own_hosts::{self, OwnHost};

/// What the dialog shows for a host, and gives back changed.
#[derive(Clone, Debug, PartialEq)]
struct Details {
    address: String,
    label: String,
    icon: String,
}

/// Asks for a host's new address, name, and icon.
pub fn show(app: &Rc<App>, host: &Rc<Host>) {
    let Some(list_id) = host.list_id.clone() else {
        return;
    };
    if list_id.starts_with(own_hosts::ID_PREFIX) {
        let Some(own) = own_hosts::load().into_iter().find(|own| own.list_id() == list_id) else {
            return;
        };
        let details = Details {
            address: own.address,
            label: own.label,
            icon: own.icon,
        };
        let (weak, host) = (Rc::downgrade(app), host.clone());
        ask(app, &details, "The app keeps the change.", move |details| {
            if let Some(app) = weak.upgrade() {
                save_own(&app, &host, &list_id, details);
            }
        });
        return;
    }
    let Some(client) = app.local_host().and_then(|local| local.client()) else {
        app.toast("The server on this computer is not connected, so the host can’t change.");
        return;
    };
    // The list has more about the host than the app holds, such as other
    // addresses. The change keeps all of it.
    let list = client.call::<Value>("hosts.list", json!({}));
    let weak = Rc::downgrade(app);
    glib::spawn_future_local(async move {
        let (Ok(list), Some(app)) = (list.await, weak.upgrade()) else {
            return;
        };
        let record = list
            .get("hosts")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .find(|entry| entry.get("id").and_then(Value::as_str) == Some(list_id.as_str()))
            .cloned();
        let Some(record) = record else {
            app.toast("The host is no longer in the list.");
            return;
        };
        let text = |name: &str| record.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
        let details = Details {
            address: record
                .get("endpoints")
                .and_then(Value::as_array)
                .and_then(|endpoints| endpoints.first())
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
            label: text("label"),
            icon: text("icon"),
        };
        let weak = Rc::downgrade(&app);
        let body = "The local server keeps the change, and every Rex client on this computer shares it.";
        ask(&app, &details, body, move |details| {
            if let Some(app) = weak.upgrade() {
                save_listed(&app, &record, details);
            }
        });
    });
}

/// The choices of icon: the ones Rex for Mac has, and before them the
/// host's own if it is none of those. A host with no icon has none to keep.
fn icon_choices(current: &str) -> Vec<(String, String)> {
    let mut choices: Vec<(String, String)> = HOST_ICONS
        .iter()
        .map(|(name, title)| ((*name).to_owned(), (*title).to_owned()))
        .collect();
    if !choices.iter().any(|(name, _)| name == current) {
        let title = if current.is_empty() { "Default" } else { current };
        choices.insert(0, (current.to_owned(), title.to_owned()));
    }
    choices
}

/// Shows the dialog, and calls `save` with what it holds when the person
/// saves a change.
fn ask(app: &Rc<App>, details: &Details, body: &str, save: impl Fn(Details) + 'static) {
    let address = adw::EntryRow::builder().title("URL").text(&details.address).build();
    address.set_activates_default(true);
    let label = adw::EntryRow::builder().title("Name").text(&details.label).build();
    label.set_activates_default(true);
    let choices = icon_choices(&details.icon);
    let titles: Vec<&str> = choices.iter().map(|(_, title)| title.as_str()).collect();
    let icon = adw::ComboRow::builder()
        .title("Icon")
        .model(&gtk::StringList::new(&titles))
        .build();
    let chosen = choices.iter().position(|(name, _)| *name == details.icon).unwrap_or(0);
    icon.set_selected(chosen as u32);
    let list = gtk::ListBox::new();
    list.add_css_class("boxed-list");
    list.set_selection_mode(gtk::SelectionMode::None);
    list.append(&address);
    list.append(&label);
    list.append(&icon);

    let dialog = adw::AlertDialog::new(Some("Edit Host"), Some(body));
    dialog.set_extra_child(Some(&list));
    dialog.add_responses(&[("cancel", "Cancel"), ("save", "Save")]);
    dialog.set_response_appearance("save", adw::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("save"));
    dialog.set_close_response("cancel");
    dialog.set_focus(Some(&address));

    // Save is for an address the app can use, and a name.
    let check = glib::clone!(
        #[weak]
        dialog,
        #[weak]
        address,
        #[weak]
        label,
        move || {
            let valid = Address::parse(address.text().trim()).is_some() && !label.text().trim().is_empty();
            dialog.set_response_enabled("save", valid);
        }
    );
    address.connect_changed({
        let check = check.clone();
        move |_| check()
    });
    label.connect_changed(move |_| check());

    let before = details.clone();
    dialog.connect_response(Some("save"), move |_, _| {
        let after = Details {
            address: address.text().trim().to_owned(),
            label: label.text().trim().to_owned(),
            icon: choices
                .get(icon.selected() as usize)
                .map(|(name, _)| name.clone())
                .unwrap_or_default(),
        };
        if after != before {
            save(after);
        }
    });
    dialog.present(Some(&app.window));
}

/// The host of the server's list with new details. The rest of what the
/// list has about the host stays, but for what the server sets itself.
fn changed_record(record: &Value, details: &Details) -> Value {
    let mut host = record.clone();
    if let Some(fields) = host.as_object_mut() {
        fields.remove("updated_at");
        fields.remove("source");
        fields.insert("label".to_owned(), json!(details.label));
        if details.icon.is_empty() {
            fields.remove("icon");
        } else {
            fields.insert("icon".to_owned(), json!(details.icon));
        }
        // The dialog shows the first address. The others stay behind it.
        let mut endpoints: Vec<Value> = fields
            .get("endpoints")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        match endpoints.first_mut() {
            Some(first) => *first = json!(details.address),
            None => endpoints.push(json!(details.address)),
        }
        fields.insert("endpoints".to_owned(), Value::Array(endpoints));
    }
    host
}

/// Stores a changed host in the local server's list.
fn save_listed(app: &Rc<App>, record: &Value, details: Details) {
    let Some(local) = app.local_host() else {
        return;
    };
    let Some(client) = local.client() else {
        return;
    };
    let put = client.call::<Value>("hosts.put", json!({"host": changed_record(record, &details)}));
    let weak = Rc::downgrade(app);
    glib::spawn_future_local(async move {
        let (result, Some(app)) = (put.await, weak.upgrade()) else {
            return;
        };
        match result {
            // The app follows the list, which now has the change.
            Ok(_) => app.sync_hosts(&local),
            Err(error) => app.toast(&format!("The host did not change: {error}")),
        }
    });
}

/// Stores a changed host that the app keeps itself.
fn save_own(app: &Rc<App>, host: &Rc<Host>, list_id: &str, details: Details) {
    let Some(parsed) = Address::parse(&details.address) else {
        return;
    };
    let own = OwnHost {
        label: details.label,
        address: details.address,
        icon: details.icon,
    };
    own_hosts::replace(list_id, &own);
    if parsed == host.address {
        host.set_look(&own.label, &own.icon);
        app.queue_refresh();
        return;
    }
    // A host with a new address is a new connection, in the old one's place.
    let place = app.hosts.borrow().iter().position(|other| Rc::ptr_eq(other, host));
    host.stop();
    app.hosts.borrow_mut().retain(|other| !Rc::ptr_eq(other, host));
    app.add_host(&own.label, parsed, Some(own.list_id()))
        .set_look(&own.label, &own.icon);
    let mut hosts = app.hosts.borrow_mut();
    if let Some(place) = place
        && place < hosts.len()
        && let Some(added) = hosts.pop()
    {
        hosts.insert(place, added);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_rest_of_a_host() {
        let record = json!({
            "id": "host:1",
            "label": "studio",
            "icon": "macbook",
            "endpoints": ["ssh://studio", "https://studio.example"],
            "added_from": "laptop",
            "updated_at": "2026-01-01T00:00:00Z",
        });
        let details = Details {
            address: "ssh://me@studio".to_owned(),
            label: "Studio".to_owned(),
            icon: String::new(),
        };
        assert_eq!(
            changed_record(&record, &details),
            json!({
                "id": "host:1",
                "label": "Studio",
                "endpoints": ["ssh://me@studio", "https://studio.example"],
                "added_from": "laptop",
            })
        );
    }

    #[test]
    fn offers_the_icon_a_host_has() {
        let titles =
            |current: &str| -> Vec<String> { icon_choices(current).into_iter().map(|(_, title)| title).collect() };
        assert_eq!(titles("server.rack").len(), HOST_ICONS.len());
        assert_eq!(titles("")[0], "Default");
        assert_eq!(titles("pc.tower")[0], "pc.tower");
        assert_eq!(icon_choices("pc.tower")[0].0, "pc.tower");
    }
}
