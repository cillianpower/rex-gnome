//! Actions about the app and its windows rather than a session: new
//! windows, the quick terminal, appearance, diagnostics, and the like.

use std::rc::Rc;
use std::time::Duration;

use adw::prelude::*;
use gtk::glib;
use serde_json::{Value, json};

use crate::app::{self, App};
use crate::cli;
use crate::host::{ConnectionState, Host};
use crate::perform::{ActionError, ActionResult};
use crate::settings::ColorScheme;

/// The label of the session the quick terminal shows.
const QUICK_SESSION: &str = "quick";

impl App {
    pub(crate) fn run_app_action(self: &Rc<Self>, name: &str, args: &Value) -> Option<ActionResult> {
        let text = |argument: &str| args.get(argument).and_then(Value::as_str);
        let done = Ok(Value::Null);
        Some(match name {
            "client.window.new" => {
                let application = self.window.application().and_downcast::<adw::Application>();
                match application {
                    Some(application) => {
                        app::open_window(&application).present();
                        done
                    }
                    None => Err(ActionError::new("conflict", "The window has no application.")),
                }
            }
            "client.close" => {
                // The focused pane, and with it the tab and the session as
                // they empty, or else the window.
                if self.focused_pane().is_some() {
                    self.close_pane(None);
                } else {
                    self.window.close();
                }
                done
            }
            "client.visibility.toggle" => {
                if self.window.is_visible() && self.window.is_active() {
                    self.window.minimize();
                } else {
                    self.window.present();
                }
                done
            }
            "client.quick_terminal.toggle" => {
                toggle_quick_terminal(self);
                done
            }
            "client.version.copy" => {
                self.copy_version();
                done
            }
            "client.debug.copy" => {
                let state = serde_json::to_string_pretty(&self.state()).unwrap_or_default();
                self.window.clipboard().set_text(&state);
                self.toast("Copied the window’s state");
                done
            }
            "client.diagnostics" => {
                self.show_diagnostics();
                done
            }
            "client.config.copy_path" => {
                let path = self.config_path();
                self.window.clipboard().set_text(&path);
                self.toast(&format!("Copied {path}"));
                Ok(Value::String(path))
            }
            "client.appearance.switch_mode" => {
                let scheme = match text("mode") {
                    Some("light") => Ok(ColorScheme::Light),
                    Some("dark") => Ok(ColorScheme::Dark),
                    Some("toggle") | None => Ok(if self.is_dark() {
                        ColorScheme::Light
                    } else {
                        ColorScheme::Dark
                    }),
                    Some(_) => Err(ActionError::new("bad_request", "mode is light, dark, or toggle")),
                };
                scheme.map(|scheme| {
                    self.settings.borrow_mut().color_scheme = scheme;
                    self.settings.borrow().save();
                    self.apply_settings_everywhere();
                    Value::Null
                })
            }
            // Tabs above the panes, or in the sidebar.
            "client.tab_style.toggle" => {
                let sidebar = ["left", "right"].contains(&self.settings.borrow().toolbar_layout.as_str());
                let layout = if sidebar { "above" } else { "left" };
                self.run_action("client.setting.interface.toolbar.layout", &json!({"value": layout}))
            }
            "client.toolbar.reveal" => {
                self.window.present();
                self.reveal_toolbar();
                done
            }
            "client.pane_header.reveal" => {
                self.reveal_pane_headers();
                done
            }
            "client.sidebar.host_filter" => {
                let flag = |name: &str| args.get(name).and_then(Value::as_bool);
                if let Some(online_only) = flag("online_only") {
                    self.set_online_hosts_only(online_only);
                }
                if let Some(host) = text("host") {
                    self.set_host_shown(host, flag("shown").unwrap_or(true));
                }
                done
            }
            "client.sidebar.filter.focus" => {
                self.split.set_show_sidebar(true);
                self.sidebar_filter.grab_focus();
                done
            }
            "client.sidebar.activity.by_session" | "client.sidebar.activity.by_priority" => {
                self.settings.borrow_mut().activity_by_session = name.ends_with("by_session");
                self.settings.borrow().save();
                if self.palette.is_open() {
                    self.open_activity();
                }
                done
            }
            "client.notice.dismiss" => {
                // Not while the list is borrowed: dismissing takes the
                // toast off the list.
                let shown = self.live_toasts.borrow().first().cloned();
                if let Some(toast) = shown {
                    toast.dismiss();
                }
                done
            }
            "client.theme.import" => match text("path") {
                Some(path) => self.import_theme(std::path::Path::new(path)),
                None => {
                    self.choose_theme_file();
                    done
                }
            },
            "client.shortcuts.edit" => {
                crate::preferences::show_page(self, "shortcuts");
                done
            }
            "client.onboarding" => {
                crate::onboarding::show(self);
                done
            }
            "client.pair_device" => crate::pairing::show(self),
            "client.server.restart" => self.restart_server(),
            "client.agents.setup" => {
                self.setup_agents();
                done
            }
            "client.permissions" => Err(ActionError::new(
                "not_supported",
                "Linux grants Rex what it needs without asking.",
            )),
            _ => return None,
        })
    }

    /// Asks every host, in every window, for its key bindings again.
    pub(crate) fn reload_keymaps(&self) {
        for app in app::all() {
            // Without a connection, no answer comes to refresh them.
            crate::preferences::refresh_shortcuts(&app);
            for host in app.hosts.borrow().iter() {
                host.reload_keymap();
            }
        }
    }

    /// Puts the settings into effect in every window, as after a change
    /// that all of them share.
    pub(crate) fn apply_settings_everywhere(self: &Rc<Self>) {
        let settings = self.settings.borrow().clone();
        for other in app::all() {
            if !Rc::ptr_eq(&other, self) {
                other.settings.replace(settings.clone());
            }
            other.apply_settings();
            other.queue_refresh();
        }
    }

    fn copy_version(self: &Rc<Self>) {
        let local = format!("Rex for GNOME {}", env!("CARGO_PKG_VERSION"));
        let Some(client) = self.selected().and_then(|(host, _)| host.client()) else {
            self.window.clipboard().set_text(&local);
            self.toast(&format!("Copied {local}"));
            return;
        };
        let call = client.request("server.version", json!({}));
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let server = call.await.ok().and_then(|response| {
                response
                    .payload
                    .get("version")
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            });
            let Some(app) = weak.upgrade() else {
                return;
            };
            let text = match server {
                Some(server) => format!("{local}, Rex server {server}"),
                None => local,
            };
            app.window.clipboard().set_text(&text);
            app.toast(&format!("Copied {text}"));
        });
    }

    /// Where the server's configuration file is: on this machine, the one
    /// the server reads, and on another, where it usually is.
    fn config_path(&self) -> String {
        let local = self.selected().is_none_or(|(host, _)| host.is_local());
        if !local {
            return "~/.config/rex/init.lua".to_owned();
        }
        std::env::var("REX_CONFIG").unwrap_or_else(|_| {
            glib::user_config_dir()
                .join("rex/init.lua")
                .to_string_lossy()
                .into_owned()
        })
    }

    /// Shows how each host is connected, and what its server runs.
    fn show_diagnostics(self: &Rc<Self>) {
        let hosts: Vec<Rc<Host>> = self.hosts.borrow().clone();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let mut text = format!(
                "Rex for GNOME {}\nGTK {}.{}.{}, libadwaita {}.{}.{}\n",
                env!("CARGO_PKG_VERSION"),
                gtk::major_version(),
                gtk::minor_version(),
                gtk::micro_version(),
                adw::major_version(),
                adw::minor_version(),
                adw::micro_version(),
            );
            for host in hosts {
                text.push_str(&format!("\n{}\n", host.label()));
                let state = match host.state() {
                    ConnectionState::Connected => "connected".to_owned(),
                    ConnectionState::Connecting => "connecting".to_owned(),
                    ConnectionState::Disconnected(reason) => format!("offline: {reason}"),
                };
                text.push_str(&format!("  State: {state}\n"));
                if let Some(endpoint) = host.endpoint() {
                    text.push_str(&format!("  Address: {endpoint}\n"));
                }
                text.push_str(&format!("  Sessions: {}\n", host.sessions().len()));
                for problem in host.keymap_problems() {
                    text.push_str(&format!("  Key bindings: {problem}\n"));
                }
                let Some(client) = host.client() else {
                    continue;
                };
                if let Ok(version) = client.request("server.version", json!({})).await
                    && let Some(version) = version.payload.get("version").and_then(Value::as_str)
                {
                    text.push_str(&format!("  Server: Rex {version}\n"));
                }
                text.push_str(&format!("  Message limit: {} bytes\n", client.max_message_bytes()));
                if let Ok(status) = client.request("server.status", json!({})).await {
                    let status = status.payload;
                    if let Some(started) = status.get("started_at").and_then(Value::as_str) {
                        text.push_str(&format!("  Started: {started}\n"));
                    }
                    if let Some(state) = status.pointer("/tailscale/state").and_then(Value::as_str) {
                        text.push_str(&format!("  Tailscale: {state}\n"));
                    }
                    if let Some(state) = status.pointer("/pairing/state").and_then(Value::as_str) {
                        text.push_str(&format!("  Pairing: {state}\n"));
                    }
                }
            }
            let Some(app) = weak.upgrade() else {
                return;
            };
            let view = gtk::TextView::new();
            view.set_editable(false);
            view.set_monospace(true);
            view.set_top_margin(12);
            view.set_bottom_margin(12);
            view.set_left_margin(12);
            view.set_right_margin(12);
            view.buffer().set_text(&text);
            let scroller = gtk::ScrolledWindow::new();
            scroller.set_child(Some(&view));
            scroller.set_min_content_height(320);
            let copy = gtk::Button::with_label("Copy");
            {
                let text = text.clone();
                let window = app.window.clone();
                copy.connect_clicked(move |_| window.clipboard().set_text(&text));
            }
            let header = adw::HeaderBar::new();
            header.pack_start(&copy);
            let toolbar = adw::ToolbarView::new();
            toolbar.add_top_bar(&header);
            toolbar.set_content(Some(&scroller));
            let dialog = adw::Dialog::builder()
                .title("Diagnostics")
                .content_width(520)
                .content_height(420)
                .child(&toolbar)
                .build();
            dialog.present(Some(&app.window));
        });
    }

    /// Shows pane headers for a few seconds when the settings hide them.
    fn reveal_pane_headers(self: &Rc<Self>) {
        for pane in self.panes.borrow().values() {
            pane.reveal_header(true);
        }
        let weak = Rc::downgrade(self);
        glib::timeout_add_local_once(Duration::from_secs(3), move || {
            if let Some(app) = weak.upgrade() {
                for pane in app.panes.borrow().values() {
                    pane.reveal_header(false);
                }
            }
        });
    }

    fn choose_theme_file(self: &Rc<Self>) {
        let dialog = gtk::FileDialog::new();
        dialog.set_title("Import Theme");
        let weak = Rc::downgrade(self);
        dialog.open(Some(&self.window), gtk::gio::Cancellable::NONE, move |result| {
            let (Some(app), Ok(file)) = (weak.upgrade(), result) else {
                return;
            };
            if let Some(path) = file.path()
                && let Err(error) = app.import_theme(&path)
            {
                app.toast(&error.message);
            }
        });
    }

    /// Copies a Ghostty theme or iTerm color file into the app's themes,
    /// and uses it.
    pub(crate) fn import_theme(self: &Rc<Self>, path: &std::path::Path) -> ActionResult {
        let name = crate::theme::import(path).map_err(|error| ActionError::new("bad_request", error))?;
        self.set_theme(&name)?;
        self.apply_settings_everywhere();
        self.toast(&format!("Imported {name}"));
        Ok(Value::String(name))
    }

    /// Turns a host's connection on or off.
    pub(crate) fn set_host_connected(self: &Rc<Self>, host: &Rc<Host>, connect: bool) {
        if !connect {
            host.stop();
            self.queue_refresh();
            return;
        }
        if !host.is_paused() {
            return;
        }
        // A stopped host doesn't start again, so a new one takes its place.
        let place = self.hosts.borrow().iter().position(|other| Rc::ptr_eq(other, host));
        self.hosts.borrow_mut().retain(|other| !Rc::ptr_eq(other, host));
        self.add_host(&host.label(), host.address.clone(), host.list_id.clone())
            .set_look(&host.label(), &host.icon());
        let mut hosts = self.hosts.borrow_mut();
        if let Some(place) = place
            && let Some(added) = hosts.pop()
        {
            hosts.insert(place, added);
        }
    }

    /// Stops the server on this machine and starts it again.
    fn restart_server(self: &Rc<Self>) -> ActionResult {
        let host = self
            .local_host()
            .ok_or_else(|| ActionError::new("conflict", "There is no server on this computer."))?;
        let binary = cli::rex_binary()
            .ok_or_else(|| ActionError::new("not_supported", "Restarting the server needs the rex command."))?;
        let endpoint = host
            .endpoint()
            .ok_or_else(|| ActionError::new("conflict", "The server's address is not known."))?
            .to_string();
        self.toast("Restarting the Rex server…");
        let weak = Rc::downgrade(self);
        let task = crate::runtime::spawn(async move {
            let run = |args: &'static [&'static str]| {
                let mut command = tokio::process::Command::new(&binary);
                command.arg("--server").arg(&endpoint).args(args);
                command
            };
            let stopped = run(&["server", "stop"]).output().await?;
            if !stopped.status.success() {
                return Ok::<_, std::io::Error>(String::from_utf8_lossy(&stopped.stderr).trim().to_owned());
            }
            let started = run(&["server", "start"]).output().await?;
            Ok(if started.status.success() {
                String::new()
            } else {
                String::from_utf8_lossy(&started.stderr).trim().to_owned()
            })
        });
        glib::spawn_future_local(async move {
            let result = task.await;
            let Some(app) = weak.upgrade() else {
                return;
            };
            match result {
                Ok(Ok(error)) if error.is_empty() => app.toast("Restarted the Rex server"),
                Ok(Ok(error)) => app.toast(&format!("Couldn’t restart the server: {error}")),
                Ok(Err(error)) => app.toast(&format!("Couldn’t restart the server: {error}")),
                Err(error) => app.toast(&format!("Couldn’t restart the server: {error}")),
            }
        });
        Ok(Value::Null)
    }

    /// Installs Rex's skill and hooks for coding agents, after asking.
    fn setup_agents(self: &Rc<Self>) {
        let Some(binary) = cli::rex_binary() else {
            self.toast("Setting up agents needs the rex command on this computer.");
            return;
        };
        let dialog = adw::AlertDialog::new(
            Some("Install Rex for Agents?"),
            Some(
                "This runs “rex skill setup”, which adds Rex’s skill and hooks to the coding agents on this computer, such as Claude Code and Codex.",
            ),
        );
        dialog.add_responses(&[("cancel", "Cancel"), ("install", "Install")]);
        dialog.set_response_appearance("install", adw::ResponseAppearance::Suggested);
        dialog.set_default_response(Some("install"));
        let weak = Rc::downgrade(self);
        dialog.connect_response(None, move |_, response| {
            if response != "install" {
                return;
            }
            let binary = binary.clone();
            let task = crate::runtime::spawn(async move {
                tokio::process::Command::new(binary)
                    .args(["skill", "setup"])
                    .output()
                    .await
            });
            let weak = weak.clone();
            glib::spawn_future_local(async move {
                let output = task.await;
                let Some(app) = weak.upgrade() else {
                    return;
                };
                match output {
                    Ok(Ok(output)) if output.status.success() => app.toast("Installed Rex for agents"),
                    Ok(Ok(output)) => app.toast(&format!(
                        "Couldn’t install: {}",
                        String::from_utf8_lossy(&output.stderr).trim()
                    )),
                    Ok(Err(error)) => app.toast(&format!("Couldn’t install: {error}")),
                    Err(error) => app.toast(&format!("Couldn’t install: {error}")),
                }
            });
        });
        dialog.present(Some(&self.window));
    }
}

/// Shows the quick terminal, a window of its own on the session named
/// `quick` on this machine, or hides it when it has the focus.
fn toggle_quick_terminal(from: &Rc<App>) {
    if let Some(quick) = app::all().into_iter().find(|app| app.quick_terminal.get()) {
        if quick.window.is_visible() && quick.window.is_active() {
            quick.window.set_visible(false);
        } else {
            quick.window.present();
        }
        return;
    }
    let Some(application) = from.window.application().and_downcast::<adw::Application>() else {
        return;
    };
    let quick = app::open_window(&application);
    quick.quick_terminal.set(true);
    quick.window.set_title(Some("Quick Terminal"));
    // A part of the screen, as the settings say.
    let (width, height) = {
        let settings = quick.settings.borrow();
        let screen = gtk::gdk::Display::default()
            .and_then(|display| display.monitors().item(0))
            .and_downcast::<gtk::gdk::Monitor>()
            .map(|monitor| monitor.geometry());
        match screen {
            Some(screen) => (
                (f64::from(screen.width()) * settings.quick_width / 100.0) as i32,
                (f64::from(screen.height()) * settings.quick_height / 100.0) as i32,
            ),
            None => (900, 420),
        }
    };
    quick.window.set_default_size(width.max(400), height.max(200));
    quick.split.set_show_sidebar(false);
    quick.window.present();
    // It hides when another window takes the keyboard, if the settings
    // say so.
    quick.window.connect_is_active_notify({
        let weak = Rc::downgrade(&quick);
        move |window| {
            let Some(quick) = weak.upgrade() else {
                return;
            };
            if !window.is_active() && window.is_visible() && quick.settings.borrow().quick_hide_on_blur {
                window.set_visible(false);
            }
        }
    });
    // Show the quick session once the server has listed its sessions.
    let weak = Rc::downgrade(&quick);
    let tries = std::cell::Cell::new(0);
    glib::timeout_add_local(Duration::from_millis(100), move || {
        let Some(quick) = weak.upgrade() else {
            return glib::ControlFlow::Break;
        };
        tries.set(tries.get() + 1);
        // The host the settings name, by its label, or else this computer.
        let wanted = quick.settings.borrow().quick_host.trim().to_owned();
        let named = quick
            .hosts
            .borrow()
            .iter()
            .find(|host| !wanted.is_empty() && host.label() == wanted)
            .cloned();
        if named.is_none() && !wanted.is_empty() && tries.get() < 30 {
            // The local server's host list may not have arrived yet.
            return glib::ControlFlow::Continue;
        }
        let Some(host) = named.or_else(|| quick.local_host()) else {
            return glib::ControlFlow::Break;
        };
        if host.state() != ConnectionState::Connected {
            return if tries.get() < 100 {
                glib::ControlFlow::Continue
            } else {
                glib::ControlFlow::Break
            };
        }
        let existing = host
            .sessions()
            .iter()
            .find(|session| session.label == QUICK_SESSION)
            .map(|session| session.id.clone());
        match existing {
            Some(session_id) => quick.select(&host, &session_id),
            None => quick.new_session(&host, Some(QUICK_SESSION.to_owned())),
        }
        glib::ControlFlow::Break
    });
}
