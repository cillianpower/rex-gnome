//! What the app does when asked: by a key, the command palette, a button,
//! another program through an application action, or another Rex client.
//!
//! Every action has a name from `actions.rs` and takes its arguments as a
//! JSON object, so all of those callers go through [`App::run_action`].

use std::rc::Rc;

use adw::prelude::*;
use gtk::{gio, glib, pango};
use rex_protocol::events::{PerformRequest, PromptRequest};
use rex_protocol::types::Created;
use rex_protocol::{CallError, ControlClient, TERMINAL_SHELL_FLAVOR};
use serde_json::{Value, json};

use crate::actions;
use crate::app::App;
use crate::host::{Address, ConnectionState, Host};
use crate::keys;
use crate::palette::Item;
use crate::preferences;
use crate::theme;

/// Why an action could not be performed, in the form `client.reply` takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ActionError {
    /// An error code such as `bad_request` or `not_supported`.
    pub code: &'static str,
    pub message: String,
}

impl ActionError {
    pub(crate) fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub(crate) fn missing(argument: &str) -> Self {
        Self::new("bad_request", format!("the action needs a {argument} argument"))
    }
}

pub(crate) type ActionResult = Result<Value, ActionError>;

impl App {
    /// Registers the actions with the application, so that other programs
    /// can run them, as with `gapplication action`.
    pub(crate) fn install_actions(self: &Rc<Self>, application: &adw::Application) {
        // Each action that needs no arguments, under its own name.
        for action in actions::ACTIONS {
            // GIO names allow no `_`. Those actions are still reachable
            // through `do`.
            if action.args.iter().any(|argument| !argument.ends_with('?')) || !gio::Action::name_is_valid(action.name) {
                continue;
            }
            let entry = gio::SimpleAction::new(action.name, None);
            let name = action.name;
            entry.connect_activate(move |_, _| {
                if let Some(app) = crate::app::current() {
                    app.run(name, &Value::Null);
                }
            });
            application.add_action(&entry);
        }

        let string_action = |name: &str, run: fn(&Rc<App>, String)| {
            let entry = gio::SimpleAction::new(name, Some(glib::VariantTy::STRING));
            entry.connect_activate(move |_, parameter| {
                if let (Some(app), Some(text)) =
                    (crate::app::current(), parameter.and_then(glib::Variant::get::<String>))
                {
                    run(&app, text);
                }
            });
            application.add_action(&entry);
        };
        // Any action, with arguments: the name, then a JSON object.
        string_action("do", |app, text| {
            let (name, args) = text.trim().split_once(' ').unwrap_or((text.trim(), ""));
            match serde_json::from_str::<Value>(if args.trim().is_empty() { "null" } else { args }) {
                Ok(args) => app.run(name, &args),
                Err(error) => app.toast(&format!("{name}: the arguments are not JSON: {error}")),
            }
        });
        // Shows the session with this label, on whichever host has it.
        string_action("select-session", |app, label| {
            let found = app.hosts.borrow().iter().find_map(|host| {
                let sessions = host.sessions();
                let session = sessions.iter().find(|session| session.label == label)?;
                Some((host.clone(), session.id.clone()))
            });
            if let Some((host, session_id)) = found {
                app.select(&host, &session_id);
            }
        });
        // Saves a picture of the window, for checking how it draws. A window
        // that is waiting to be laid out again, as after a theme change,
        // has nothing to draw yet, so this tries again on the next frames.
        string_action("screenshot", |app, path| {
            let attempts = std::cell::Cell::new(0);
            let weak = Rc::downgrade(app);
            app.window.add_tick_callback(move |_, _| {
                let Some(app) = weak.upgrade() else {
                    return glib::ControlFlow::Break;
                };
                attempts.set(attempts.get() + 1);
                match app.screenshot(&path) {
                    Ok(()) => glib::ControlFlow::Break,
                    Err(error) if attempts.get() >= 60 => {
                        tracing::error!(%error, path, "could not save a screenshot");
                        glib::ControlFlow::Break
                    }
                    Err(_) => {
                        app.window.queue_draw();
                        glib::ControlFlow::Continue
                    }
                }
            });
            app.window.queue_draw();
        });
        // Writes what the window shows as JSON, for tests.
        string_action("dump-state", |app, path| {
            let state = serde_json::to_string_pretty(&app.state()).unwrap_or_default();
            if let Err(error) = std::fs::write(&path, state) {
                tracing::error!(%error, path, "could not write the state");
            }
        });

        let quit = gio::SimpleAction::new("quit", None);
        quit.connect_activate(glib::clone!(
            #[weak]
            application,
            move |_, _| application.quit()
        ));
        application.add_action(&quit);
    }

    fn screenshot(&self, path: &str) -> Result<(), glib::BoolError> {
        let paintable = gtk::WidgetPaintable::new(Some(&self.window));
        let snapshot = gtk::Snapshot::new();
        paintable.snapshot(
            &snapshot,
            f64::from(self.window.width()),
            f64::from(self.window.height()),
        );
        let node = snapshot
            .to_node()
            .ok_or_else(|| glib::bool_error!("the window has nothing to draw"))?;
        let renderer = self
            .window
            .renderer()
            .ok_or_else(|| glib::bool_error!("the window is not on screen"))?;
        renderer.render_texture(&node, None).save_to_png(path)
    }

    /// Performs an action for the person at the keyboard, and shows what
    /// went wrong if it fails.
    pub(crate) fn run(self: &Rc<Self>, name: &str, args: &Value) {
        if let Err(error) = self.run_action(name, args) {
            tracing::warn!(action = name, code = error.code, message = %error.message, "action failed");
            self.toast(&error.message);
        }
    }

    /// Performs one of the server's actions: one from its configuration
    /// file, or one of a block.
    pub(crate) fn run_server_action(self: &Rc<Self>, name: &str, args: &Value, origin: &str) {
        let Some((client, session_id)) = self.target() else {
            return;
        };
        let mut payload = json!({"action": name, "origin": origin, "session_id": session_id});
        if !args.is_null() {
            payload["args"] = args.clone();
        }
        let call = client.request("client.action", payload);
        let weak = Rc::downgrade(self);
        let name = name.to_owned();
        glib::spawn_future_local(async move {
            let result = call.await;
            let Some(app) = weak.upgrade() else {
                return;
            };
            match result {
                // The action may ask this client to perform its own actions
                // with rex.client.queue, as a key binding would.
                Ok(response) => app.run_queued(&response.payload),
                Err(error) => {
                    tracing::warn!(%error, action = %name, "server action failed");
                    app.toast(&format!("{name}: {error}"));
                }
            }
        });
    }

    /// Performs the client actions a server action queued, in order.
    fn run_queued(self: &Rc<Self>, result: &Value) {
        let queued = result.get("client_actions").and_then(Value::as_array);
        for entry in queued.into_iter().flatten() {
            let Some(name) = entry.get("action").and_then(Value::as_str) else {
                continue;
            };
            // Ignore a name this client doesn't know.
            if actions::find(name).is_none() {
                tracing::debug!(action = name, "ignoring an unknown queued action");
                continue;
            }
            self.run(name, entry.get("args").unwrap_or(&Value::Null));
        }
    }

    /// Performs an action another client asked for, and answers it.
    pub(crate) fn perform_for_client(self: &Rc<Self>, host: &Rc<Host>, request: PerformRequest) {
        let result = if self.settings.borrow().remote_control {
            self.scope_to_host(host, &request)
                .and_then(|()| self.run_action(&request.action, &request.args))
        } else {
            Err(ActionError::new(
                "refused",
                "Remote Control is off in Rex for GNOME. Turn it on in Settings > General.",
            ))
        };
        let Some(client) = host.client() else {
            return;
        };
        let reply = match result {
            Ok(result) => json!({"call_id": request.call_id, "result": result}),
            Err(error) => json!({
                "call_id": request.call_id,
                "error": {"code": error.code, "message": error.message},
            }),
        };
        drop(client.request("client.reply", reply));
    }

    /// Puts a question from a configuration file's action to the person,
    /// in the palette, and sends back the answer.
    pub(crate) fn show_prompt(self: &Rc<Self>, host: &Rc<Host>, request: PromptRequest) {
        let Some(client) = host.client() else {
            return;
        };
        let prompt = &request.prompt;
        let text = |name: &str| prompt.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
        let flag = |name: &str| prompt.get(name).and_then(Value::as_bool).unwrap_or(false);
        let call_id = request.call_id.clone();
        let reply = {
            let client = client.clone();
            let call_id = call_id.clone();
            let weak = Rc::downgrade(self);
            Rc::new(move |answer: Value| {
                if let Some(app) = weak.upgrade() {
                    app.prompt.replace(None);
                }
                drop(client.request("client.reply", json!({"call_id": call_id, "result": answer})));
            })
        };
        let refuse = |message: &str| {
            drop(client.request(
                "client.reply",
                json!({"call_id": call_id, "error": {"code": "not_supported", "message": message}}),
            ));
        };

        let kind = text("kind");
        let title = match (text("title"), text("placeholder")) {
            (title, placeholder) if placeholder.is_empty() => title,
            (_, placeholder) => placeholder,
        };
        match kind.as_str() {
            "input" => {
                let reply = reply.clone();
                self.palette
                    .prompt(&title, &text("value"), move |answer| reply(json!({"text": answer})));
            }
            "pick" if !flag("multiple") => {
                let items: Vec<Item> = prompt
                    .get("items")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|item| {
                        let field = |name: &str| item.get(name).and_then(Value::as_str).unwrap_or_default().to_owned();
                        let id = field("id");
                        let reply = reply.clone();
                        Item::new(field("title"), move || reply(json!({"ids": [id]})))
                            .detail(field("subtitle"))
                            .shortcut(field("detail"))
                    })
                    .collect();
                if flag("allow_other") {
                    let reply = reply.clone();
                    let label = match text("confirm") {
                        confirm if confirm.is_empty() => "Use".to_owned(),
                        confirm => confirm,
                    };
                    self.palette
                        .open_with_create(&title, items, &label, move |answer| reply(json!({"text": answer})));
                } else {
                    self.palette.open(&title, items);
                }
            }
            "pick" => return refuse("Rex for GNOME can't ask for more than one choice yet."),
            _ => return refuse("Rex for GNOME doesn't know this kind of question."),
        }
        self.palette.set_heading(&text("title"));
        // Closing the palette without answering cancels the question.
        self.palette.set_on_dismiss({
            let reply = reply.clone();
            move || reply(json!({"cancelled": true}))
        });
        self.prompt.replace(Some(call_id.clone()));

        // The server stops waiting after its timeout, so stop asking then.
        let weak = Rc::downgrade(self);
        let timeout = std::time::Duration::from_millis(request.timeout_ms.clamp(1_000, 3_600_000));
        glib::timeout_add_local_once(timeout, move || {
            if let Some(app) = weak.upgrade() {
                app.end_prompt(&call_id);
            }
        });
    }

    /// Closes a question that was answered elsewhere, or that timed out.
    pub(crate) fn end_prompt(&self, call_id: &str) {
        if self.prompt.borrow().as_deref() != Some(call_id) {
            return;
        }
        self.prompt.replace(None);
        // Nobody is waiting on an answer any more.
        self.palette.set_on_dismiss(|| {});
        self.palette.close();
    }

    /// Makes sure an action that a host's client asked for acts on that
    /// host's sessions, and never on a session of another host that happens
    /// to be on screen.
    fn scope_to_host(self: &Rc<Self>, host: &Rc<Host>, request: &PerformRequest) -> Result<(), ActionError> {
        // The request can name the session it is about.
        if let Some(session_id) = &request.session_id
            && host.session(session_id).is_some()
        {
            self.select(host, session_id);
            return Ok(());
        }
        let acts_on_session = ["pane.", "client.tab.", "client.find."]
            .iter()
            .any(|prefix| request.action.starts_with(prefix))
            || [
                "session.rename",
                "session.close",
                "session.undo_close",
                "client.config.reload",
            ]
            .contains(&request.action.as_str());
        let on_this_host = self.selected().is_some_and(|(selected, _)| Rc::ptr_eq(&selected, host));
        if !acts_on_session || on_this_host {
            return Ok(());
        }
        let first = host.sessions().first().map(|session| session.id.clone());
        match first {
            Some(session_id) => {
                self.select(host, &session_id);
                Ok(())
            }
            None => Err(ActionError::new(
                "conflict",
                "The host that asked has no session to act on.",
            )),
        }
    }

    pub(crate) fn need_target(&self) -> Result<(ControlClient, String), ActionError> {
        self.target()
            .ok_or_else(|| ActionError::new("conflict", "No session is selected."))
    }

    /// Performs an action by name. Actions that open a list or a prompt
    /// return once it is open.
    pub(crate) fn run_action(self: &Rc<Self>, name: &str, args: &Value) -> ActionResult {
        let text = |argument: &str| args.get(argument).and_then(Value::as_str);
        let done = Ok(Value::Null);
        match name {
            "session.switch" => self.open_session_picker(),
            "session.new" => {
                let host = self
                    .selected()
                    .map(|(host, _)| host)
                    .or_else(|| self.connected_host())
                    .ok_or_else(|| ActionError::new("conflict", "No Rex server is connected."))?;
                self.new_session(&host, None);
            }
            "session.select" => {
                let session_id = text("session_id").ok_or_else(|| ActionError::missing("session_id"))?;
                let host = self
                    .hosts
                    .borrow()
                    .iter()
                    .find(|host| host.session(session_id).is_some())
                    .cloned()
                    .ok_or_else(|| ActionError::new("not_found", "No host has that session."))?;
                self.select(&host, session_id);
                if let Some(window_id) = text("window_id") {
                    self.focus_tab(window_id);
                }
            }
            "session.next" => self.step_session(1),
            "session.previous" => self.step_session(-1),
            "session.rename" => self.rename_session(),
            "session.close" => {
                let (client, session_id) = self.need_target()?;
                self.send(&client, "session.destroy", json!({"session_id": session_id}));
            }
            "session.undo_close" => {
                let (client, _) = self.need_target()?;
                self.send(&client, "client.undo_close", json!({}));
            }
            "client.host.add" => self.add_remote_host(),
            "client.host.remove" => self.remove_remote_host(),
            "client.tab.new" => {
                // With no session to add a tab to, a new tab starts a session.
                if self.selected().is_none() {
                    return self.run_action("session.new", &Value::Null);
                }
                let (client, session_id) = self.need_target()?;
                self.send(
                    &client,
                    "session.new_window",
                    json!({"session_id": session_id, "layout": self.new_block_layout()}),
                );
            }
            "client.tab.close" => self.close_tab(None),
            "client.tab.rename" => self.rename_tab(),
            "client.tab.next" => {
                let (client, session_id) = self.need_target()?;
                self.send(&client, "session.focus_next_window", json!({"session_id": session_id}));
            }
            "client.tab.previous" => {
                let (client, session_id) = self.need_target()?;
                self.send(
                    &client,
                    "session.focus_previous_window",
                    json!({"session_id": session_id}),
                );
            }
            "client.tab.goto" => {
                let index = args
                    .get("index")
                    .and_then(Value::as_i64)
                    .ok_or_else(|| ActionError::missing("index"))?;
                let window_id = self.selected().and_then(|(host, session_id)| {
                    let session = host.session(&session_id)?;
                    let windows = &session.view.windows;
                    // Tabs count from 1. A negative index counts from the
                    // last tab, so -1 is the last.
                    let position = if index < 0 {
                        windows.len().checked_sub(usize::try_from(-index).ok()?)?
                    } else {
                        usize::try_from(index).ok()?.checked_sub(1)?
                    };
                    windows.get(position).map(|window| window.window_id.clone())
                });
                if let Some(window_id) = window_id {
                    self.focus_tab(&window_id);
                }
            }
            "pane.split" => {
                let direction = text("direction").ok_or_else(|| ActionError::missing("direction"))?;
                if !["left", "right", "up", "down"].contains(&direction) {
                    return Err(ActionError::new("bad_request", "direction is left, right, up, or down"));
                }
                self.split_pane(None, direction);
            }
            "pane.split.right" => self.split_pane(None, "right"),
            "pane.split.down" => self.split_pane(None, "down"),
            "pane.split.left" => self.split_pane(None, "left"),
            "pane.split.up" => self.split_pane(None, "up"),
            "pane.focus" => {
                let direction = text("direction").ok_or_else(|| ActionError::missing("direction"))?;
                let wrap = args.get("wrap").and_then(Value::as_bool).unwrap_or(false);
                self.focus_direction(direction, wrap)?;
            }
            "pane.focus.left" => self.focus_direction("left", false)?,
            "pane.focus.right" => self.focus_direction("right", false)?,
            "pane.focus.up" => self.focus_direction("up", false)?,
            "pane.focus.down" => self.focus_direction("down", false)?,
            "pane.focus_next" => {
                let (client, session_id) = self.need_target()?;
                self.send(&client, "session.focus_next_pane", json!({"session_id": session_id}));
            }
            "pane.focus_previous" => {
                let (client, session_id) = self.need_target()?;
                self.send(
                    &client,
                    "session.focus_previous_pane",
                    json!({"session_id": session_id}),
                );
            }
            "pane.zoom" => {
                let (client, session_id) = self.need_target()?;
                self.send(&client, "session.zoom_block", json!({"session_id": session_id}));
            }
            "pane.close" => self.close_pane(None),
            "pane.copy" => self.copy(),
            "pane.paste" => self.paste(),
            "pane.send_key" => {
                let spec = text("key").ok_or_else(|| ActionError::missing("key"))?;
                let key = keys::parse_key(spec)
                    .ok_or_else(|| ActionError::new("bad_request", format!("{spec} is not a key this app can type")))?;
                let (client, session_id) = self.need_target()?;
                self.send(&client, "client.key", json!({"session_id": session_id, "key": key}));
            }
            "client.find.open" => {
                if let Some(pane) = self.focused_pane() {
                    pane.open_find();
                }
            }
            "client.find.next" | "client.find.previous" => {
                if let Some(pane) = self.focused_pane() {
                    pane.find_step(name == "client.find.previous");
                }
            }
            "client.palette.toggle" => {
                if self.palette.is_open() {
                    self.palette.close();
                } else {
                    self.open_command_palette();
                }
            }
            "client.sidebar.toggle" => self.split.set_show_sidebar(!self.split.shows_sidebar()),
            "client.sidebar.activity.toggle" => {
                if self.palette.is_open() {
                    self.palette.close();
                } else {
                    self.open_activity();
                }
            }
            "client.font.increase" => self.zoom_font(pango::SCALE),
            "client.font.decrease" => self.zoom_font(-pango::SCALE),
            "client.font.reset" => {
                self.font_zoom.set(0);
                self.apply_settings();
            }
            "client.theme.change" => match text("name") {
                Some(name) => self.set_theme(name)?,
                None => self.open_theme_picker(),
            },
            "client.window.fullscreen.toggle" => {
                if self.window.is_fullscreen() {
                    self.window.unfullscreen();
                } else {
                    self.window.fullscreen();
                }
            }
            "client.window.close" => self.window.close(),
            "client.settings" => preferences::show(self),
            "client.config.reload" => {
                let (client, _) = self.need_target()?;
                self.send(&client, "server.config_reload", json!({}));
            }
            "client.mode.enter" => {
                let mode = text("name").ok_or_else(|| ActionError::missing("name"))?;
                if !self.keymap().has_mode(mode) {
                    return Err(ActionError::new(
                        "not_found",
                        format!("The key bindings have no mode named {mode}."),
                    ));
                }
                let once = args.get("once").and_then(Value::as_bool).unwrap_or(false);
                self.modes.borrow_mut().push((mode.to_owned(), once));
            }
            "client.mode.exit" => {
                self.modes.borrow_mut().pop();
            }
            "client.mode.exit_all" => self.modes.borrow_mut().clear(),
            "client.key.forward" => {
                return Err(ActionError::new(
                    "not_supported",
                    "Only a key press can run this action.",
                ));
            }
            _ => {
                return self.run_more(name, args).unwrap_or_else(|| {
                    Err(ActionError::new(
                        "not_supported",
                        format!("Rex for GNOME has no action named {name}."),
                    ))
                });
            }
        }
        done
    }

    /// A host with a connection, for making a session when none is selected.
    pub(crate) fn connected_host(&self) -> Option<Rc<Host>> {
        self.hosts
            .borrow()
            .iter()
            .find(|host| host.state() == ConnectionState::Connected)
            .cloned()
    }

    /// Shows the session after the selected one, or before it, across all
    /// hosts.
    pub(crate) fn step_session(self: &Rc<Self>, step: isize) {
        let all: Vec<(Rc<Host>, String)> = self
            .hosts
            .borrow()
            .iter()
            .flat_map(|host| {
                host.sessions()
                    .iter()
                    .map(|session| (host.clone(), session.id.clone()))
                    .collect::<Vec<_>>()
            })
            .collect();
        if all.is_empty() {
            return;
        }
        let current = self.selected().and_then(|(host, session_id)| {
            all.iter()
                .position(|(other, id)| Rc::ptr_eq(other, &host) && *id == session_id)
        });
        let next = match current {
            Some(position) => (position as isize + step).rem_euclid(all.len() as isize) as usize,
            None => 0,
        };
        let (host, session_id) = &all[next];
        self.select(host, session_id);
    }

    fn zoom_font(self: &Rc<Self>, change: i32) {
        self.font_zoom.set(self.font_zoom.get() + change);
        self.apply_settings();
    }

    /// Uses a theme for the current appearance, and remembers the choice.
    pub(crate) fn set_theme(self: &Rc<Self>, name: &str) -> Result<(), ActionError> {
        if !theme::all().iter().any(|theme| theme.name == name) {
            return Err(ActionError::new(
                "not_found",
                format!("There is no theme named {name}."),
            ));
        }
        {
            let mut settings = self.settings.borrow_mut();
            if self.is_dark() {
                settings.theme_dark = name.to_owned();
            } else {
                settings.theme_light = name.to_owned();
            }
        }
        self.settings.borrow().save();
        self.apply_settings();
        Ok(())
    }

    /// The options for a new terminal: the directory of the focused pane,
    /// and this window's colors.
    pub(crate) fn new_block_layout(&self) -> Value {
        let cwd = self.selected().and_then(|(host, session_id)| {
            let session = host.session(&session_id)?;
            let block_id = session.active_window()?.focused_block_id.clone()?;
            let pwd = &session.blocks.get(&block_id)?.pwd;
            let path = match pwd.strip_prefix("file://") {
                Some(rest) => rest.find('/').map(|slash| rest[slash..].to_owned())?,
                None => pwd.clone(),
            };
            (!path.is_empty()).then_some(path)
        });
        let mut options = json!({"theme": self.theme().set_theme_args()});
        if let Some(cwd) = cwd {
            options["cwd"] = Value::String(cwd);
        }
        json!({"block": {"flavor": TERMINAL_SHELL_FLAVOR, "options": options}})
    }

    /// Splits a pane, or the focused one, and puts a new terminal on the
    /// given side of it: `left`, `right`, `up`, or `down`.
    pub(crate) fn split_pane(self: &Rc<Self>, block_id: Option<&str>, side: &str) {
        let Some((client, session_id)) = self.target() else {
            return;
        };
        let mut payload = json!({
            "session_id": session_id,
            "direction": if side == "left" || side == "right" { "horizontal" } else { "vertical" },
            "side": if side == "left" || side == "up" { "before" } else { "after" },
            "layout": self.new_block_layout(),
            "focus": true,
        });
        if let Some(block_id) = block_id {
            payload["anchor_id"] = Value::String(block_id.to_owned());
        }
        self.send(&client, "session.new_split", payload);
    }

    fn focus_direction(self: &Rc<Self>, direction: &str, wrap: bool) -> Result<(), ActionError> {
        if !["left", "right", "up", "down"].contains(&direction) {
            return Err(ActionError::new("bad_request", "direction is left, right, up, or down"));
        }
        let (client, session_id) = self.need_target()?;
        self.send(
            &client,
            "session.focus_direction",
            json!({"session_id": session_id, "direction": direction, "wrap": wrap}),
        );
        Ok(())
    }

    pub(crate) fn focus_tab(self: &Rc<Self>, window_id: &str) {
        if let Some((client, session_id)) = self.target() {
            self.send(
                &client,
                "session.focus_window",
                json!({"session_id": session_id, "window_id": window_id}),
            );
        }
    }

    /// Closes a pane, or the focused one. Closing a tab's last pane closes
    /// the tab, and closing a session's last tab ends the session, as in Rex
    /// for Mac.
    pub(crate) fn close_pane(self: &Rc<Self>, block_id: Option<&str>) {
        let Some((host, session_id)) = self.selected() else {
            return;
        };
        let Some(client) = host.client() else {
            return;
        };
        let (block_id, is_last_block) = {
            let Some(session) = host.session(&session_id) else {
                return;
            };
            let Some(window) = session.active_window() else {
                return;
            };
            let Some(block_id) = block_id.map(str::to_owned).or_else(|| window.focused_block_id.clone()) else {
                return;
            };
            (
                block_id,
                window.blocks().count() <= 1 && session.view.windows.len() <= 1,
            )
        };
        if is_last_block {
            self.send(&client, "session.destroy", json!({"session_id": session_id}));
        } else {
            self.send(
                &client,
                "block.close",
                json!({"session_id": session_id, "block_id": block_id, "undoable": true}),
            );
        }
    }

    pub(crate) fn close_tab(self: &Rc<Self>, window_id: Option<&str>) {
        let Some((host, session_id)) = self.selected() else {
            return;
        };
        let Some(client) = host.client() else {
            return;
        };
        let (window_id, is_last) = {
            let Some(session) = host.session(&session_id) else {
                return;
            };
            let Some(window_id) = window_id
                .map(str::to_owned)
                .or_else(|| session.view.active_window_id.clone())
            else {
                return;
            };
            (window_id, session.view.windows.len() <= 1)
        };
        if is_last {
            self.send(&client, "session.destroy", json!({"session_id": session_id}));
        } else {
            self.send(
                &client,
                "session.close_window",
                json!({"session_id": session_id, "window_id": window_id, "undoable": true}),
            );
        }
    }

    pub(crate) fn new_session(self: &Rc<Self>, host: &Rc<Host>, label: Option<String>) {
        let Some(client) = host.client() else {
            return;
        };
        let mut payload = json!({"initial_windows": [{"layout": self.new_block_layout()}]});
        if let Some(label) = label.filter(|label| !label.is_empty()) {
            payload["label"] = Value::String(label);
        }
        let create = client.call::<Created>("session.create", payload);
        let weak = Rc::downgrade(self);
        let host = host.clone();
        glib::spawn_future_local(async move {
            let Some(app) = weak.upgrade() else {
                return;
            };
            match create.await {
                // The session shows up through its created event. Switch to
                // it when it does.
                Ok(created) => {
                    if let Some(session_id) = created.session_id {
                        app.select_when_ready(&host, session_id);
                    }
                }
                Err(error) => app.toast(&format!("Could not create a session: {error}")),
            }
        });
    }

    /// Selects a session once the host knows about it.
    fn select_when_ready(self: &Rc<Self>, host: &Rc<Host>, session_id: String) {
        let app = self.clone();
        let host = host.clone();
        let mut attempts = 0;
        glib::timeout_add_local(std::time::Duration::from_millis(30), move || {
            attempts += 1;
            if host.session(&session_id).is_some() {
                app.select(&host, &session_id);
                return glib::ControlFlow::Break;
            }
            if attempts > 100 {
                glib::ControlFlow::Break
            } else {
                glib::ControlFlow::Continue
            }
        });
    }

    /// Copies the focused pane's selected text to the clipboard.
    fn copy(&self) {
        if let Some(text) = self.focused_pane().and_then(|pane| pane.terminal.selection_text()) {
            self.window.clipboard().set_text(&text);
        }
    }

    fn paste(self: &Rc<Self>) {
        let Some((client, session_id)) = self.target() else {
            return;
        };
        // The pane with the keyboard focus, which is the session's focused
        // block unless a click has not reached the server yet.
        let Some(block_id) = self.keyboard_pane().map(|pane| pane.block_id.clone()) else {
            return;
        };
        let weak = Rc::downgrade(self);
        self.window
            .clipboard()
            .read_text_async(gio::Cancellable::NONE, move |text| {
                let Some(app) = weak.upgrade() else {
                    return;
                };
                let text = match text {
                    Ok(Some(text)) => text,
                    Ok(None) => return,
                    Err(error) => {
                        tracing::warn!(%error, "can't read the clipboard");
                        app.toast(&format!("Couldn’t paste: {error}"));
                        return;
                    }
                };
                if text.is_empty() {
                    return;
                }
                app.send_paste(&client, &session_id, &block_id, &text);
            });
    }

    /// Pastes text into a block, and says why if the server didn't take it.
    pub(crate) fn send_paste(self: &Rc<Self>, client: &ControlClient, session_id: &str, block_id: &str, text: &str) {
        let call = client.request(
            "block.event",
            json!({
                "session_id": session_id,
                "block_id": block_id,
                "event": {"type": "paste", "payload": {"text": text}},
            }),
        );
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Err(error) = call.await else {
                return;
            };
            let Some(app) = weak.upgrade() else {
                return;
            };
            tracing::warn!(%error, "paste failed");
            match error {
                CallError::TooLarge { size, limit } => app.toast(&format!(
                    "The text is too large to paste ({}; the server takes up to {})",
                    glib::format_size(size as u64),
                    glib::format_size(limit as u64),
                )),
                error => app.toast(&format!("Couldn’t paste: {error}")),
            }
        });
    }

    fn rename_tab(self: &Rc<Self>) {
        let Some((host, session_id)) = self.selected() else {
            return;
        };
        let Some((window_id, current)) = host.session(&session_id).and_then(|session| {
            let window = session.active_window()?;
            Some((window.window_id.clone(), session.window_title(window)))
        }) else {
            return;
        };
        let weak = Rc::downgrade(self);
        self.palette.prompt("Tab name", &current, move |label| {
            let Some(app) = weak.upgrade() else {
                return;
            };
            if let Some(client) = host.client() {
                app.send(
                    &client,
                    "session.set_window_label",
                    json!({"session_id": session_id, "window_id": window_id, "label": label}),
                );
            }
        });
    }

    pub(crate) fn rename_session(self: &Rc<Self>) {
        let Some((host, session_id)) = self.selected() else {
            return;
        };
        let current = host
            .session(&session_id)
            .map(|session| session.label.clone())
            .unwrap_or_default();
        let weak = Rc::downgrade(self);
        self.palette.prompt("Session name", &current, move |label| {
            let Some(app) = weak.upgrade() else {
                return;
            };
            if let Some(client) = host.client() {
                app.send(
                    &client,
                    "session.set_label",
                    json!({"session_id": session_id, "label": label}),
                );
            }
        });
    }

    /// Asks for a host's address and adds it to the local server's host
    /// list, which every Rex client on this machine shares.
    fn add_remote_host(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.palette.prompt(
            "Host address, such as ssh://user@host or https://host.example.ts.net",
            "",
            move |address| {
                let Some(app) = weak.upgrade() else {
                    return;
                };
                let address = address.trim().to_owned();
                if Address::parse(&address).is_none() {
                    app.toast(&format!("{address} is not an ssh:// or https:// address."));
                    return;
                }
                let Some(client) = app.local_host().and_then(|host| host.client()) else {
                    app.toast("The local Rex server keeps the host list, and it isn't connected.");
                    return;
                };
                app.send(
                    &client,
                    "hosts.put",
                    json!({"host": {
                        "label": host_label(&address),
                        "endpoints": [address],
                        "added_from": glib::host_name().as_str(),
                    }}),
                );
            },
        );
    }

    fn remove_remote_host(self: &Rc<Self>) {
        let items: Vec<Item> = self
            .hosts
            .borrow()
            .iter()
            .filter_map(|host| {
                let id = host.list_id.clone()?;
                let weak = Rc::downgrade(self);
                Some(Item::new(host.label.clone(), move || {
                    let Some(app) = weak.upgrade() else {
                        return;
                    };
                    if let Some(client) = app.local_host().and_then(|host| host.client()) {
                        app.send(&client, "hosts.remove", json!({"id": id}));
                    }
                }))
            })
            .collect();
        if items.is_empty() {
            self.toast("There are no remote hosts to remove.");
            return;
        }
        self.palette.open("Remove host", items);
    }

    fn open_session_picker(self: &Rc<Self>) {
        let mut items = Vec::new();
        for host in self.hosts.borrow().iter() {
            for session in host.sessions().iter() {
                let weak = Rc::downgrade(self);
                let host_for_item = host.clone();
                let session_id = session.id.clone();
                let tabs = session.view.windows.len();
                items.push(
                    Item::new(session.label.clone(), move || {
                        if let Some(app) = weak.upgrade() {
                            app.select(&host_for_item, &session_id);
                        }
                    })
                    .detail(if tabs == 1 {
                        "1 tab".to_owned()
                    } else {
                        format!("{tabs} tabs")
                    })
                    .group(host.label.clone()),
                );
            }
        }
        let host = self.selected().map(|(host, _)| host).or_else(|| self.connected_host());
        let weak = Rc::downgrade(self);
        self.palette
            .open_with_create("Filter or create…", items, "New Session", move |label| {
                if let (Some(app), Some(host)) = (weak.upgrade(), &host) {
                    app.new_session(host, Some(label));
                }
            });
    }

    fn open_command_palette(self: &Rc<Self>) {
        let keymap = self.keymap();
        let mut items: Vec<Item> = actions::ACTIONS
            .iter()
            .filter(|action| action.in_palette)
            .map(|action| {
                let weak = Rc::downgrade(self);
                let name = action.name;
                let alternate = weak.clone();
                let title = action.title;
                Item::new(action.title, move || {
                    if let Some(app) = weak.upgrade() {
                        app.run(name, &Value::Null);
                    }
                })
                .shortcut(keymap.shortcut_for(name, &Value::Null))
                .alternate(move || {
                    if let Some(app) = alternate.upgrade() {
                        let window = app.window.clone();
                        preferences::record_shortcut(&app, window.upcast_ref(), name, title, || {});
                    }
                })
            })
            .collect();
        // The server's own actions: the configuration file's, and blocks'.
        for action in keymap.server_actions() {
            let weak = Rc::downgrade(self);
            let name = action.name.clone();
            items.push(
                Item::new(action.title.clone(), {
                    let name = name.clone();
                    move || {
                        if let Some(app) = weak.upgrade() {
                            app.run_server_action(&name, &Value::Null, "palette");
                        }
                    }
                })
                .shortcut(keymap.shortcut_for(&name, &Value::Null)),
            );
        }
        self.palette.open("Search commands", items);
    }

    fn open_theme_picker(self: &Rc<Self>) {
        let items = theme::all()
            .into_iter()
            .map(|theme| {
                let weak = Rc::downgrade(self);
                let name = theme.name.clone();
                Item::new(theme.name.clone(), move || {
                    if let Some(app) = weak.upgrade()
                        && let Err(error) = app.set_theme(&name)
                    {
                        app.toast(&error.message);
                    }
                })
                .detail(if theme.is_dark() { "Dark" } else { "Light" })
            })
            .collect();
        let appearance = if self.is_dark() { "dark" } else { "light" };
        self.palette
            .open(&format!("Theme for the {appearance} appearance"), items);
    }

    /// Lists the programs that report a status, the ones that need the user
    /// first. Choosing one goes to its pane.
    pub(crate) fn open_activity(self: &Rc<Self>) {
        let by_session = self.settings.borrow().activity_by_session;
        struct Entry {
            urgency: u8,
            item: Item,
        }
        let mut entries = Vec::new();
        for host in self.hosts.borrow().iter() {
            for session in host.sessions().iter() {
                for window in &session.view.windows {
                    for block in window.blocks() {
                        let Some(meta) = session.blocks.get(&block.block_id) else {
                            continue;
                        };
                        let Some(status) = meta.status() else {
                            continue;
                        };
                        let program = [&status.app, &meta.process, &meta.title]
                            .into_iter()
                            .find(|name| !name.is_empty())
                            .cloned()
                            .unwrap_or_else(|| "Program".to_owned());
                        let title = match (status.title.is_empty(), status.message.is_empty()) {
                            (false, _) => format!("{program}: {}", status.title),
                            (true, false) => format!("{program}: {}", status.message),
                            (true, true) => program,
                        };
                        let group = match status.state.as_str() {
                            "blocked" => "Blocked",
                            "error" => "Failed",
                            "done" => "Done",
                            _ => "Working",
                        };
                        let weak = Rc::downgrade(self);
                        let target_host = host.clone();
                        let session_id = session.id.clone();
                        let block_id = block.block_id.clone();
                        let item = Item::new(title, move || {
                            let Some(app) = weak.upgrade() else {
                                return;
                            };
                            app.select(&target_host, &session_id);
                            if let Some(client) = target_host.client() {
                                app.send(
                                    &client,
                                    "session.focus_block",
                                    json!({"session_id": session_id, "block_id": block_id}),
                                );
                            }
                        })
                        .detail(format!("{} · {}", session.label, session.window_title(window)))
                        .group(if by_session { session.label.as_str() } else { group });
                        entries.push(Entry {
                            urgency: status.urgency(),
                            item,
                        });
                    }
                }
            }
        }
        // Grouped by session, the sessions keep their order. Otherwise the
        // programs that most need the person come first.
        if !by_session {
            entries.sort_by_key(|entry| std::cmp::Reverse(entry.urgency));
        }
        let mut items: Vec<Item> = entries.into_iter().map(|entry| entry.item).collect();
        if items.is_empty() {
            items.push(Item::new("No processes are reporting activity", || {}));
        }
        self.palette.open("Activity", items);
    }
}

/// A label for a host from its address: the host name without the user,
/// port, or domain. An IP address is kept whole.
fn host_label(address: &str) -> String {
    let rest = address.split_once("://").map_or(address, |(_, rest)| rest);
    let host = rest.rsplit_once('@').map_or(rest, |(_, host)| host);
    let host = host.split('/').next().unwrap_or(host);
    // A bracketed IPv6 address, with or without a port.
    if let Some(bracketed) = host.strip_prefix('[') {
        return bracketed.split(']').next().unwrap_or(bracketed).to_owned();
    }
    let host = host.rsplit_once(':').map_or(host, |(host, _)| host);
    if host.parse::<std::net::IpAddr>().is_ok() {
        return host.to_owned();
    }
    let name = host.split('.').next().unwrap_or(host);
    if name.is_empty() {
        "host".to_owned()
    } else {
        name.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_hosts_by_name() {
        assert_eq!(host_label("ssh://alice@devbox:2222"), "devbox");
        assert_eq!(host_label("https://studio.example.ts.net"), "studio");
        assert_eq!(host_label("studio.example.ts.net"), "studio");
        assert_eq!(host_label("ssh://devbox"), "devbox");
        assert_eq!(host_label("ssh://"), "host");
        assert_eq!(host_label("ssh://alice@127.0.0.1:2222"), "127.0.0.1");
        assert_eq!(host_label("ssh://[::1]:22"), "::1");
        assert_eq!(host_label("https://studio.example.ts.net:8443/"), "studio");
    }
}
