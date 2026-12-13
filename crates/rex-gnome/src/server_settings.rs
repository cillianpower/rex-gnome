//! The Server section of the Settings dialog: the server on this computer,
//! its Tailscale device, and the devices paired with it.
//!
//! The server keeps all of this. The section reads it with `server.status`
//! each time it is shown, and again after each change.

use std::rc::Rc;

use adw::prelude::*;
use gtk::glib;
use rex_protocol::ControlClient;
use serde_json::{Value, json};

use crate::app::App;
use crate::preferences::glib_escape;

fn text<'a>(value: &'a Value, pointer: &str) -> &'a str {
    value.pointer(pointer).and_then(Value::as_str).unwrap_or_default()
}

fn info_row(title: &str, value: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(glib_escape(title))
        .subtitle(glib_escape(value))
        .build();
    row.add_css_class("property");
    row.set_subtitle_selectable(true);
    row
}

/// Adds the section's groups to its page. They fill in when the server
/// answers.
pub fn add(app: &Rc<App>, dialog: &adw::Dialog, page: &adw::PreferencesPage) {
    let holder = gtk::Box::new(gtk::Orientation::Vertical, 24);
    let group = adw::PreferencesGroup::new();
    group.add(&holder);
    page.add(&group);
    refresh(app, dialog, &holder);
}

/// Reads the server's status and shows it in place of what was shown.
fn refresh(app: &Rc<App>, dialog: &adw::Dialog, holder: &gtk::Box) {
    let Some(client) = app.local_host().and_then(|host| host.client()) else {
        fill(
            holder,
            &[note(
                "No Server on This Computer",
                "Rex for GNOME is not connected to a Rex server on this computer. Start one with “rex server start”.",
            )],
        );
        return;
    };
    let status = client.request("server.status", json!({}));
    let version = client.request("server.version", json!({}));
    let weak = Rc::downgrade(app);
    let dialog = dialog.downgrade();
    let holder = holder.clone();
    glib::spawn_future_local(async move {
        let status = status.await.map(|response| response.payload).unwrap_or(Value::Null);
        let version = version.await.map(|response| response.payload).unwrap_or(Value::Null);
        let (Some(app), Some(dialog)) = (weak.upgrade(), dialog.upgrade()) else {
            return;
        };
        let groups = [
            server_group(&app, &dialog, &status, &version),
            tailscale_group(&app, &dialog, &holder, &client, &status),
            pairing_group(&app, &dialog, &holder, &client, &status),
        ];
        fill(&holder, &groups);
    });
}

fn fill(holder: &gtk::Box, groups: &[adw::PreferencesGroup]) {
    while let Some(child) = holder.first_child() {
        holder.remove(&child);
    }
    for group in groups {
        holder.append(group);
    }
}

fn note(title: &str, description: &str) -> adw::PreferencesGroup {
    adw::PreferencesGroup::builder()
        .title(title)
        .description(description)
        .build()
}

fn server_group(app: &Rc<App>, dialog: &adw::Dialog, status: &Value, version: &Value) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder().title("Rex Server").build();
    let api = status.get("api_revision").and_then(Value::as_u64).unwrap_or(0);
    group.add(&info_row(
        "Version",
        &format!(
            "Rex {} for {}",
            text(version, "/rex_version"),
            text(version, "/platform")
        ),
    ));
    group.add(&info_row(
        "API Revision",
        &format!("{api}. This app speaks revision {}.", rex_protocol::API_REVISION),
    ));
    group.add(&info_row("Running Since", text(status, "/started_at")));
    let listeners: Vec<&str> = status
        .get("listeners")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|listener| listener.get("endpoint").and_then(Value::as_str))
        .collect();
    group.add(&info_row("Listens On", &listeners.join("\n")));

    let restart = adw::ButtonRow::builder().title("Restart Server…").build();
    let weak = Rc::downgrade(app);
    restart.connect_activated(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            dialog.close();
            if let Some(app) = weak.upgrade() {
                app.run("client.server.restart", &Value::Null);
            }
        }
    ));
    group.add(&restart);
    group
}

/// Calls a method that changes the server, then shows the server's status
/// again, or the error.
fn call_then_refresh(
    app: &Rc<App>,
    dialog: &adw::Dialog,
    holder: &gtk::Box,
    client: &ControlClient,
    method: &'static str,
    payload: Value,
) {
    let call = client.request(method, payload);
    let weak = Rc::downgrade(app);
    let dialog = dialog.downgrade();
    let holder = holder.clone();
    glib::spawn_future_local(async move {
        let result = call.await;
        let (Some(app), Some(dialog)) = (weak.upgrade(), dialog.upgrade()) else {
            return;
        };
        match result {
            Ok(response) => {
                // Signing in happens in a browser.
                let link = text(&response.payload, "/tailscale/auth_url");
                if method == "server.tailscale.login" && !link.is_empty() {
                    app.open_url(link);
                }
            }
            Err(error) => app.toast(&format!("{method}: {error}")),
        }
        refresh(&app, &dialog, &holder);
    });
}

fn tailscale_group(
    app: &Rc<App>,
    dialog: &adw::Dialog,
    holder: &gtk::Box,
    client: &ControlClient,
    status: &Value,
) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title("Tailscale")
        .description("The server can join your tailnet as a device of its own, so that your other devices reach it.")
        .build();
    let tailscale = status.get("tailscale").cloned().unwrap_or(Value::Null);
    let state = text(&tailscale, "/state").to_owned();
    if state.is_empty() || state == "unsupported" {
        group.set_description(Some("This server can’t run built-in Tailscale."));
        return group;
    }
    let on = state != "disabled";
    let allow_members = tailscale
        .get("allow_tailnet_members")
        .and_then(Value::as_bool)
        .unwrap_or(false);

    let state_text = match state.as_str() {
        "disabled" => "Off",
        "needs_login" => "Waiting for you to sign in",
        "needs_machine_approval" => "Waiting for a tailnet administrator to approve this device",
        "running" => "On the tailnet",
        _ => "Starting…",
    };
    let serve = adw::SwitchRow::builder()
        .title("Serve over Tailscale")
        .subtitle(glib_escape(&match text(&tailscale, "/error") {
            "" => state_text.to_owned(),
            error => format!("{state_text}. {error}"),
        }))
        .active(on)
        .build();
    serve.connect_active_notify({
        let (weak, dialog, holder, client) = (Rc::downgrade(app), dialog.downgrade(), holder.clone(), client.clone());
        move |row| {
            let (Some(app), Some(dialog)) = (weak.upgrade(), dialog.upgrade()) else {
                return;
            };
            if row.is_active() {
                let payload = json!({"allow_tailnet_members": allow_members});
                call_then_refresh(&app, &dialog, &holder, &client, "server.tailscale.enable", payload);
            } else {
                call_then_refresh(&app, &dialog, &holder, &client, "server.tailscale.disable", json!({}));
            }
        }
    });
    group.add(&serve);
    if !on {
        return group;
    }

    let address = text(&tailscale, "/https/url");
    if !address.is_empty() {
        group.add(&info_row("Remote Address", address));
    }
    let name = text(&tailscale, "/dns_name")
        .split('.')
        .next()
        .unwrap_or_default()
        .to_owned();
    let hostname = adw::EntryRow::builder()
        .title("Preferred Hostname")
        .text(&name)
        .show_apply_button(true)
        .build();
    hostname.connect_apply({
        let (weak, dialog, holder, client) = (Rc::downgrade(app), dialog.downgrade(), holder.clone(), client.clone());
        move |row| {
            if let (Some(app), Some(dialog)) = (weak.upgrade(), dialog.upgrade()) {
                let payload = json!({"hostname": row.text().trim()});
                call_then_refresh(&app, &dialog, &holder, &client, "server.tailscale.rename", payload);
            }
        }
    });
    group.add(&hostname);

    let limit = adw::SwitchRow::builder()
        .title("Limit Access to Your Tailscale Account")
        .subtitle("Otherwise anyone your tailnet’s access rules allow may connect.")
        .active(!allow_members)
        .build();
    limit.connect_active_notify({
        let (weak, dialog, holder, client) = (Rc::downgrade(app), dialog.downgrade(), holder.clone(), client.clone());
        move |row| {
            if let (Some(app), Some(dialog)) = (weak.upgrade(), dialog.upgrade()) {
                let payload = json!({"allow_tailnet_members": !row.is_active()});
                call_then_refresh(&app, &dialog, &holder, &client, "server.tailscale.enable", payload);
            }
        }
    });
    group.add(&limit);

    let tags: Vec<&str> = tailscale
        .get("tags")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect();
    if !tags.is_empty() {
        group.add(&info_row("Tags", &tags.join(", ")));
    }
    let account = text(&tailscale, "/account/login_name");
    if !account.is_empty() {
        group.add(&info_row("Signed In As", account));
    }
    let (title, method) = if state == "needs_login" {
        ("Sign In to Tailscale…", "server.tailscale.login")
    } else {
        ("Sign Out of Tailscale", "server.tailscale.logout")
    };
    let sign = adw::ButtonRow::builder().title(title).build();
    // The sign-in link, once Tailscale has made it.
    let link = text(&tailscale, "/auth_url").to_owned();
    sign.connect_activated({
        let (weak, dialog, holder, client) = (Rc::downgrade(app), dialog.downgrade(), holder.clone(), client.clone());
        move |_| {
            let (Some(app), Some(dialog)) = (weak.upgrade(), dialog.upgrade()) else {
                return;
            };
            if method == "server.tailscale.login" && !link.is_empty() {
                app.open_url(&link);
            } else {
                call_then_refresh(&app, &dialog, &holder, &client, method, json!({}));
            }
        }
    });
    group.add(&sign);
    group
}

fn pairing_group(
    app: &Rc<App>,
    dialog: &adw::Dialog,
    holder: &gtk::Box,
    client: &ControlClient,
    status: &Value,
) -> adw::PreferencesGroup {
    let group = adw::PreferencesGroup::builder()
        .title("Paired Devices")
        .description(
            "A phone or tablet pairs by scanning a code. A paired device reaches this server until you unpair it.",
        )
        .build();
    let devices = status
        .pointer("/pairing/devices")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    for device in &devices {
        let id = text(device, "/id").to_owned();
        let name = match text(device, "/name") {
            "" => "A device",
            name => name,
        };
        let row = adw::ActionRow::builder()
            .title(glib_escape(name))
            .subtitle(glib_escape(text(device, "/paired_at")))
            .build();
        let unpair = gtk::Button::with_label("Unpair");
        unpair.add_css_class("flat");
        unpair.set_valign(gtk::Align::Center);
        unpair.connect_clicked({
            let (weak, dialog, holder, client) =
                (Rc::downgrade(app), dialog.downgrade(), holder.clone(), client.clone());
            move |_| {
                if let (Some(app), Some(dialog)) = (weak.upgrade(), dialog.upgrade()) {
                    let payload = json!({"device_id": id});
                    call_then_refresh(&app, &dialog, &holder, &client, "server.pairing.remove", payload);
                }
            }
        });
        row.add_suffix(&unpair);
        group.add(&row);
    }
    let pair = adw::ButtonRow::builder().title("Pair a Device…").build();
    let weak = Rc::downgrade(app);
    pair.connect_activated(glib::clone!(
        #[weak]
        dialog,
        move |_| {
            dialog.close();
            if let Some(app) = weak.upgrade() {
                app.run("client.pair_device", &Value::Null);
            }
        }
    ));
    group.add(&pair);
    group
}
