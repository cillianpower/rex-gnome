//! Desktop notifications: what programs ask to show, and programs that
//! become blocked, fail, or finish while the window is in the background.

use std::rc::Rc;

use gtk::gio;
use gtk::prelude::*;
use serde_json::json;

use crate::app::App;
use crate::host::Host;

impl App {
    /// The tab that holds a block, if the session has it.
    fn window_of(host: &Host, session_id: &str, block_id: &str) -> Option<(String, String, String)> {
        let session = host.session(session_id)?;
        let window = session
            .view
            .windows
            .iter()
            .find(|window| window.blocks().any(|block| block.block_id == block_id))?;
        Some((
            window.window_id.clone(),
            session.label.clone(),
            session.window_title(window),
        ))
    }

    /// Whether a notification about a block should reach the desktop.
    fn should_notify(&self, window_id: Option<&str>) -> bool {
        self.settings.borrow().notifications
            && !self.window.is_active()
            && window_id.is_none_or(|window_id| !self.muted.borrow().contains(window_id))
    }

    /// Shows a desktop notification that brings the tab back when clicked.
    fn send_notification(&self, title: &str, body: &str, session_id: &str, window_id: Option<&str>) {
        let Some(application) = self.window.application() else {
            return;
        };
        let notification = gio::Notification::new(title);
        if !body.is_empty() {
            notification.set_body(Some(body));
        }
        let mut args = json!({"session_id": session_id});
        if let Some(window_id) = window_id {
            args["window_id"] = json!(window_id);
        }
        notification
            .set_default_action_and_target_value("app.do", Some(&format!("session.select {args}").to_variant()));
        // One notification per tab: a newer one replaces the last.
        let id = format!("rex-{}", window_id.unwrap_or(session_id));
        application.send_notification(Some(&id), &notification);
    }

    /// A program asked for a notification, with OSC 9 or OSC 777.
    pub(crate) fn program_notified(&self, host: &Rc<Host>, title: &str, body: &str, session_id: &str, block_id: &str) {
        if !self.settings.borrow().terminal_notifications {
            return;
        }
        let place = Self::window_of(host, session_id, block_id);
        let window_id = place.as_ref().map(|(window_id, _, _)| window_id.as_str());
        if window_id.is_some_and(|window_id| self.muted.borrow().contains(window_id)) {
            return;
        }
        // OSC 9 gives only a body, so the tab names the notification.
        let fallback = place
            .as_ref()
            .map_or_else(|| "Rex".to_owned(), |(_, session, tab)| format!("{tab} · {session}"));
        let title = if title.is_empty() { fallback.as_str() } else { title };
        if self.should_notify(window_id) {
            self.send_notification(title, body, session_id, window_id);
        } else {
            let text = if body.is_empty() {
                title.to_owned()
            } else {
                format!("{title}: {body}")
            };
            self.toast(&text);
        }
    }

    /// Notifies about programs whose status became blocked, error, or done
    /// since the last look.
    pub(crate) fn notify_status_changes(&self) {
        let mut changed = Vec::new();
        let mut seen = std::collections::HashMap::new();
        for host in self.hosts.borrow().iter() {
            for session in host.sessions().iter() {
                for (block_id, meta) in &session.blocks {
                    let state = meta.status().map(|status| status.state.clone()).unwrap_or_default();
                    let previous = self.last_status.borrow().get(block_id).cloned();
                    if previous.is_some_and(|previous| previous != state) && !state.is_empty() {
                        let program = meta
                            .status()
                            .map(|status| status.app.clone())
                            .filter(|app| !app.is_empty())
                            .or_else(|| (!meta.process.is_empty()).then(|| meta.process.clone()))
                            .unwrap_or_else(|| "A program".to_owned());
                        let detail = meta.status().map(|status| status.title.clone()).unwrap_or_default();
                        changed.push((
                            host.clone(),
                            session.id.clone(),
                            block_id.clone(),
                            state.clone(),
                            program,
                            detail,
                        ));
                    }
                    seen.insert(block_id.clone(), state);
                }
            }
        }
        self.last_status.replace(seen);
        let settings = self.settings.borrow().clone();
        for (host, session_id, block_id, state, program, detail) in changed {
            let activity = settings.status_activity(&state);
            if activity.sound && settings.sounds {
                crate::sound::play(&state, settings.sound_volume);
            }
            if !activity.notifications {
                continue;
            }
            let title = match state.as_str() {
                "blocked" => format!("{program} needs you"),
                "error" => format!("{program} failed"),
                "done" => format!("{program} finished"),
                "working" => format!("{program} is working"),
                _ => continue,
            };
            let place = Self::window_of(&host, &session_id, &block_id);
            let window_id = place.as_ref().map(|(window_id, _, _)| window_id.clone());
            if !self.should_notify(window_id.as_deref()) {
                continue;
            }
            let body = match (&place, detail.is_empty()) {
                (Some((_, session, tab)), true) => format!("{session} · {tab}"),
                (Some((_, session, tab)), false) => format!("{detail}\n{session} · {tab}"),
                (None, _) => detail,
            };
            self.send_notification(&title, &body, &session_id, window_id.as_deref());
        }
    }
}
