//! The actions that `perform.rs` doesn't handle itself: floating panes,
//! tabs and panes beyond the basics, navigation, scrolling, and copy mode.
//! Pickers and app-wide actions are in `pickers.rs` and `app_actions.rs`.

use std::rc::Rc;

use ghostty_vt::Scroll;
use gtk::prelude::*;
use rex_protocol::control::CallError;
use rex_protocol::types::{LayoutNode, Rect, WindowView};
use serde_json::{Value, json};

use crate::app::App;
use crate::host::Host;
use crate::layout::Placement;
use crate::palette::Item;
use crate::perform::{ActionError, ActionResult};
use crate::terminal::copy_mode::{FindChar, SelectKind};

/// The mode the keymap is in while copy mode is on.
pub const COPY_MODE: &str = "copy_mode";

/// How far `pane.resize` moves a border by default, in percent of the split.
const RESIZE_STEP: f64 = 5.0;

fn direction_arg(args: &Value) -> Result<&str, ActionError> {
    let direction = args
        .get("direction")
        .and_then(Value::as_str)
        .ok_or_else(|| ActionError::missing("direction"))?;
    if ["left", "right", "up", "down"].contains(&direction) {
        Ok(direction)
    } else {
        Err(ActionError::new("bad_request", "direction is left, right, up, or down"))
    }
}

/// The tiled layout's blocks, with the rectangle of each.
fn tiled_blocks(window: &WindowView) -> Vec<(String, Rect)> {
    let mut blocks = Vec::new();
    if let Some(layout) = window.tiled_layer().and_then(|layer| layer.layout.as_ref()) {
        layout.for_each_block(&mut |block_id, rect| blocks.push((block_id.to_owned(), rect)));
    }
    blocks
}

/// The nearest block beside a rectangle, on one side, that overlaps it
/// across that side.
pub fn neighbor(blocks: &[(String, Rect)], from: Rect, direction: &str) -> Option<String> {
    const EPSILON: f64 = 1e-6;
    let [x, y, w, h] = from;
    blocks
        .iter()
        .filter_map(|(id, [bx, by, bw, bh])| {
            let overlaps_rows = by < &(y + h - EPSILON) && by + bh > y + EPSILON;
            let overlaps_columns = bx < &(x + w - EPSILON) && bx + bw > x + EPSILON;
            let distance = match direction {
                "left" if overlaps_rows && bx + bw <= x + EPSILON => x - (bx + bw),
                "right" if overlaps_rows && *bx >= x + w - EPSILON => bx - (x + w),
                "up" if overlaps_columns && by + bh <= y + EPSILON => y - (by + bh),
                "down" if overlaps_columns && *by >= y + h - EPSILON => by - (y + h),
                _ => return None,
            };
            Some((distance, id))
        })
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, id)| id.clone())
}

/// The splits to send for balancing a layout: for each split, its border's
/// two neighbors and the ratio that gives every pane in a row or column of
/// same-direction splits the same share.
pub fn balanced(node: &LayoutNode) -> Vec<(bool, String, String, f64)> {
    fn leaves(node: &LayoutNode, vertical: bool) -> f64 {
        match &node.split {
            // Panes split the other way count as one.
            Some(split) if split.is_vertical() == vertical => {
                leaves(&split.before, vertical) + leaves(&split.after, vertical)
            }
            _ => 1.0,
        }
    }
    let mut out = Vec::new();
    node.for_each_split(&mut |split, _| {
        let vertical = split.is_vertical();
        let before = leaves(&split.before, vertical);
        let after = leaves(&split.after, vertical);
        if let (Some(left), Some(right)) = (split.before.last_block(), split.after.first_block()) {
            out.push((vertical, left.to_owned(), right.to_owned(), before / (before + after)));
        }
    });
    out
}

/// The split whose border `pane.resize` moves for a block: the nearest
/// enclosing split of the right direction. Returns the border's neighbors,
/// whether it runs across, and its ratio.
fn resizable_split(node: &LayoutNode, block_id: &str, vertical: bool) -> Option<(String, String, f64)> {
    let split = node.split.as_ref()?;
    let in_before = contains_block(&split.before, block_id);
    let in_after = contains_block(&split.after, block_id);
    if !in_before && !in_after {
        return None;
    }
    let inner = if in_before {
        resizable_split(&split.before, block_id, vertical)
    } else {
        resizable_split(&split.after, block_id, vertical)
    };
    if inner.is_some() {
        return inner;
    }
    if split.is_vertical() != vertical {
        return None;
    }
    Some((
        split.before.last_block()?.to_owned(),
        split.after.first_block()?.to_owned(),
        split.ratio,
    ))
}

fn contains_block(node: &LayoutNode, block_id: &str) -> bool {
    let mut found = false;
    node.for_each_block(&mut |id, _| found |= id == block_id);
    found
}

impl App {
    /// Performs one of these actions, or returns `None` for a name that
    /// isn't one of them.
    pub(crate) fn run_more(self: &Rc<Self>, name: &str, args: &Value) -> Option<ActionResult> {
        let text = |argument: &str| args.get(argument).and_then(Value::as_str);
        let flag = |argument: &str| args.get(argument).and_then(Value::as_bool);
        let done = Ok(Value::Null);
        Some(match name {
            "pane.float" => self.toggle_float(text("block_id")),
            "pane.new_floating" => self.new_floating(),
            "pane.minimize_floating" => self.minimize_floating(text("block_id")),
            "pane.minimize_all_floating" => self.minimize_all_floating(),

            "client.tab.close_others" => self.close_other_tabs(),
            "client.tab.move" => match text("direction") {
                Some("backward") => self.move_tab(-1),
                Some("forward") => self.move_tab(1),
                _ => Err(ActionError::new("bad_request", "direction is backward or forward")),
            },
            "client.tab.move.backward" => self.move_tab(-1),
            "client.tab.move.forward" => self.move_tab(1),
            "client.tab.move_to_previous_session" => self.move_tab_to_session(-1),
            "client.tab.move_to_next_session" => self.move_tab_to_session(1),
            "client.tab.move_to_new_window" => self.move_tab_to_new_window(text("window_id")),
            "client.list.next" | "client.list.previous" => {
                self.palette.step(if name == "client.list.next" { 1 } else { -1 });
                Ok(Value::Null)
            }
            "client.tab.mute" => self.mark_tab(text("window_id"), flag("muted"), true),
            "client.tab.unread" => self.mark_tab(text("window_id"), flag("unread"), false),

            "session.refresh" => self.refresh_session(),
            "session.collapse" | "session.expand" => {
                let session_id = text("session_id")
                    .map(str::to_owned)
                    .or_else(|| self.selected().map(|(_, id)| id))
                    .ok_or_else(|| ActionError::new("conflict", "No session is selected."));
                session_id.map(|session_id| {
                    if name == "session.collapse" {
                        self.collapsed.borrow_mut().insert(session_id);
                    } else {
                        self.collapsed.borrow_mut().remove(&session_id);
                    }
                    self.queue_refresh();
                    Value::Null
                })
            }
            "session.collapse_others" => {
                let selected = text("session_id")
                    .map(ToString::to_string)
                    .or_else(|| self.selected().map(|(_, id)| id));
                let others: Vec<String> = self
                    .hosts
                    .borrow()
                    .iter()
                    .flat_map(|host| {
                        host.sessions()
                            .iter()
                            .map(|session| session.id.clone())
                            .collect::<Vec<_>>()
                    })
                    .filter(|id| Some(id) != selected.as_ref())
                    .collect();
                self.collapsed.borrow_mut().extend(others);
                if let Some(selected) = selected {
                    self.collapsed.borrow_mut().remove(&selected);
                }
                self.queue_refresh();
                done
            }

            "pane.split.auto" => {
                let direction = match self.focused_pane() {
                    // Split the long side, counting a cell as about twice as
                    // tall as it is wide.
                    Some(pane) if pane.root.width() < pane.root.height() => "down",
                    _ => "right",
                };
                self.split_pane(None, direction);
                done
            }
            "client.navigate.back" => self.navigate_back(),
            "client.navigate.forward" => self.navigate_forward(),
            "pane.move" => direction_arg(args).and_then(|direction| self.move_pane(direction)),
            "pane.move.left" => self.move_pane("left"),
            "pane.move.right" => self.move_pane("right"),
            "pane.move.up" => self.move_pane("up"),
            "pane.move.down" => self.move_pane("down"),
            "pane.close_others" => self.close_other_panes(),
            "pane.balance" => self.balance_panes(),
            "pane.resize" => {
                let amount = args.get("amount").and_then(Value::as_f64).unwrap_or(RESIZE_STEP);
                direction_arg(args).and_then(|direction| self.resize_pane(direction, amount))
            }
            "pane.rename" => self.rename_pane(),
            "pane.copy_id" => {
                let block = self.focused_pane().map(|pane| pane.block_id.clone());
                block
                    .map(|block_id| {
                        self.window.clipboard().set_text(&block_id);
                        self.toast("Copied the pane’s ID");
                        Value::String(block_id)
                    })
                    .ok_or_else(|| ActionError::new("conflict", "No pane has the focus."))
            }
            "pane.select_all" => {
                if let Some(pane) = self.focused_pane() {
                    pane.terminal.select_all();
                }
                done
            }
            "pane.view_activity" => {
                self.open_activity();
                done
            }

            "client.prompt.previous" => self.scroll_focused(Scroll::Prompt(-1)),
            "client.prompt.next" => self.scroll_focused(Scroll::Prompt(1)),
            "client.scroll.page_up" => self.scroll_pages(-1.0),
            "client.scroll.page_down" => self.scroll_pages(1.0),
            "client.scroll.top" => self.scroll_focused(Scroll::Top),
            "client.scroll.bottom" => self.scroll_focused(Scroll::Bottom),
            "client.scroll.lines" => match args.get("count").and_then(Value::as_i64) {
                Some(count) => self.scroll_focused(Scroll::Delta(count as isize)),
                None => Err(ActionError::missing("count")),
            },
            "client.scroll.pages" => match args.get("count").and_then(Value::as_f64) {
                Some(count) => self.scroll_pages(count),
                None => Err(ActionError::missing("count")),
            },

            "pane.copy_mode.enter" => self.enter_copy_mode(),
            "pane.copy_mode.exit" => {
                self.exit_copy_mode();
                done
            }
            "pane.copy_mode.move" => {
                let to = text("to").ok_or_else(|| ActionError::missing("to"));
                to.and_then(|to| {
                    let count = args.get("count").and_then(Value::as_u64).map(|count| count as u32);
                    let select = flag("select").unwrap_or(false);
                    self.with_copy_mode(|terminal| {
                        if terminal.copy_mode_move(to, count, select) {
                            Ok(())
                        } else {
                            Err(ActionError::new(
                                "bad_request",
                                format!("copy mode has no motion named {to}"),
                            ))
                        }
                    })
                })
            }
            "pane.copy_mode.select" => match text("mode").and_then(SelectKind::from_name) {
                Some(kind) => self.with_copy_mode(|terminal| {
                    terminal.copy_mode_select(kind);
                    Ok(())
                }),
                None => Err(ActionError::new("bad_request", "mode is char, line, or block")),
            },
            "pane.copy_mode.swap_ends" => self.with_copy_mode(|terminal| {
                terminal.copy_mode_swap_ends();
                Ok(())
            }),
            "pane.copy_mode.yank" | "pane.copy_mode.copy_to_line_end" => {
                let copied = self.with_copy_mode(|terminal| {
                    Ok(if name == "pane.copy_mode.yank" {
                        terminal.copy_mode_yank()
                    } else {
                        terminal.copy_mode_copy_to_line_end()
                    })
                });
                copied.inspect(|text| {
                    if let Some(text) = text.as_str() {
                        self.window.clipboard().set_text(text);
                    }
                    self.exit_copy_mode();
                })
            }
            "pane.copy_mode.count" => match args.get("digit").and_then(Value::as_u64) {
                Some(digit) if digit <= 9 => self.with_copy_mode(|terminal| {
                    terminal.copy_mode_count(digit as u32);
                    Ok(())
                }),
                _ => Err(ActionError::new("bad_request", "digit is 0 to 9")),
            },
            "pane.copy_mode.find" => {
                let forward = match text("direction") {
                    Some("forward") => Ok(true),
                    Some("backward") => Ok(false),
                    _ => Err(ActionError::new("bad_request", "direction is forward or backward")),
                };
                forward.and_then(|forward| {
                    let till = flag("till").unwrap_or(false);
                    self.with_copy_mode(|terminal| {
                        terminal.copy_mode_begin_find(FindChar { forward, till });
                        Ok(())
                    })
                })
            }
            "pane.copy_mode.find_again" => {
                let opposite = text("direction") == Some("opposite");
                self.with_copy_mode(|terminal| {
                    terminal.copy_mode_find_again(opposite);
                    Ok(())
                })
            }
            "pane.copy_mode.search" => {
                let backward = text("direction") == Some("backward");
                match self.focused_pane() {
                    Some(pane) if pane.terminal.copy_mode_active() => {
                        pane.open_find_from_copy_mode(backward);
                        done
                    }
                    _ => Err(ActionError::new("conflict", "Copy mode is off.")),
                }
            }
            "pane.copy_mode.search_again" => {
                let opposite = text("direction") == Some("opposite");
                match self.focused_pane() {
                    Some(pane) if pane.terminal.copy_mode_active() => {
                        pane.copy_search_again(opposite);
                        done
                    }
                    _ => Err(ActionError::new("conflict", "Copy mode is off.")),
                }
            }
            _ => return self.run_pickers(name, args).or_else(|| self.run_app_action(name, args)),
        })
    }

    /// The selected host and session, and a copy of the active tab.
    fn active_window(&self) -> Result<(Rc<Host>, String, WindowView), ActionError> {
        let (host, session_id) = self
            .selected()
            .ok_or_else(|| ActionError::new("conflict", "No session is selected."))?;
        let window = host
            .session(&session_id)
            .and_then(|session| session.active_window().cloned())
            .ok_or_else(|| ActionError::new("conflict", "The session has no tabs."))?;
        Ok((host, session_id, window))
    }

    fn close_other_tabs(self: &Rc<Self>) -> ActionResult {
        let (host, session_id, window) = self.active_window()?;
        let others: Vec<String> = host
            .session(&session_id)
            .map(|session| {
                session
                    .view
                    .windows
                    .iter()
                    .map(|other| other.window_id.clone())
                    .filter(|id| *id != window.window_id)
                    .collect()
            })
            .unwrap_or_default();
        self.need_target()?;
        let block_ids: Vec<String> = host
            .session(&session_id)
            .map(|session| {
                session
                    .view
                    .windows
                    .iter()
                    .filter(|other| other.window_id != window.window_id)
                    .flat_map(|other| other.blocks().map(|block| block.block_id.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let id = session_id.clone();
        self.confirm_close(
            "Close the Other Tabs?",
            &host,
            &session_id,
            &block_ids,
            move |app, client| {
                for window_id in &others {
                    app.send(
                        client,
                        "session.close_window",
                        json!({"session_id": id, "window_id": window_id}),
                    );
                }
            },
        );
        Ok(Value::Null)
    }

    /// Moves the active tab one place back or forward.
    fn move_tab(self: &Rc<Self>, step: isize) -> ActionResult {
        let (host, session_id, window) = self.active_window()?;
        let ids: Vec<String> = host
            .session(&session_id)
            .map(|session| session.view.windows.iter().map(|w| w.window_id.clone()).collect())
            .unwrap_or_default();
        let Some(position) = ids.iter().position(|id| *id == window.window_id) else {
            return Ok(Value::Null);
        };
        let target = position as isize + step;
        if target < 0 || target as usize >= ids.len() {
            return Ok(Value::Null);
        }
        // Moving forward puts it before the tab after its new place.
        let before = if step < 0 {
            ids.get(target as usize).cloned()
        } else {
            ids.get(target as usize + 1).cloned()
        };
        let (client, _) = self.need_target()?;
        let mut payload = json!({"session_id": session_id, "window_id": window.window_id});
        if let Some(before) = before {
            payload["before_window_id"] = Value::String(before);
        }
        self.send(&client, "session.move_window", payload);
        Ok(Value::Null)
    }

    /// Moves a tab to a place in its session's order, before another tab or
    /// at the end, as dragging a tab does.
    pub(crate) fn place_tab(self: &Rc<Self>, window_id: &str, before: Option<&str>) {
        let Some((client, session_id)) = self.target() else {
            return;
        };
        if before == Some(window_id) {
            return;
        }
        let mut payload = json!({"session_id": session_id, "window_id": window_id});
        if let Some(before) = before {
            payload["before_window_id"] = Value::String(before.to_owned());
        }
        self.send(&client, "session.move_window", payload);
    }

    /// Moves the active tab to the session before or after this one on
    /// the same host, and follows it there.
    fn move_tab_to_session(self: &Rc<Self>, step: isize) -> ActionResult {
        let (host, session_id, window) = self.active_window()?;
        let ids: Vec<String> = host.sessions().iter().map(|session| session.id.clone()).collect();
        let position = ids
            .iter()
            .position(|id| *id == session_id)
            .ok_or_else(|| ActionError::new("conflict", "The session is not ready."))?;
        if ids.len() < 2 {
            return Err(ActionError::new("conflict", "There is no other session on this host."));
        }
        let target = ids[(position as isize + step).rem_euclid(ids.len() as isize) as usize].clone();
        let (client, _) = self.need_target()?;
        let call = client.request(
            "session.transfer_window",
            json!({
                "session_id": session_id,
                "window_id": window.window_id,
                "to_session_id": target,
                "focus": true,
            }),
        );
        let weak = Rc::downgrade(self);
        gtk::glib::spawn_future_local(async move {
            let result = call.await;
            let Some(app) = weak.upgrade() else {
                return;
            };
            match result {
                Ok(_) => app.select(&host, &target),
                Err(error) => app.toast(&format!("Couldn’t move the tab: {error}")),
            }
        });
        Ok(Value::Null)
    }

    /// Whether a tab can join the tab on screen: it is another tab, on the
    /// same host.
    pub(crate) fn can_move_into_current(&self, host: &Rc<Host>, window_id: &str) -> bool {
        self.active_window()
            .is_ok_and(|(current_host, _, window)| Rc::ptr_eq(&current_host, host) && window.window_id != window_id)
    }

    /// Moves a tab's panes into the tab on screen, as Rex for Mac does. The
    /// tab's focused pane takes the right half of the focused pane there.
    /// Each other pane takes the right half of the one that moved before it.
    pub(crate) fn move_tab_into_current(self: &Rc<Self>, host: &Rc<Host>, session_id: &str, window_id: &str) {
        let Ok((current_host, target, current)) = self.active_window() else {
            return;
        };
        if !Rc::ptr_eq(&current_host, host) || current.window_id == window_id {
            return;
        }
        let first_block = |window: &WindowView| window.blocks().next().map(|block| block.block_id.clone());
        let Some(mut anchor) = current.focused_block_id.clone().or_else(|| first_block(&current)) else {
            return;
        };
        let Some(client) = host.client() else {
            return;
        };
        let mut blocks: Vec<String> = Vec::new();
        if let Some(session) = host.session(session_id)
            && let Some(window) = session.view.windows.iter().find(|window| window.window_id == window_id)
        {
            blocks.extend(window.blocks().map(|block| block.block_id.clone()));
            // False sorts first, and the sort keeps the order of the rest.
            blocks.sort_by_key(|block| Some(block) != window.focused_block_id.as_ref());
        }
        let transfer = (session_id != target).then(|| {
            json!({
                "session_id": session_id,
                "window_id": window_id,
                "to_session_id": target,
                "focus": false,
            })
        });
        let weak = Rc::downgrade(self);
        gtk::glib::spawn_future_local(async move {
            // Each step needs the one before it, so the first that fails is
            // the last. The panes that did not move stay in their tab.
            let moves = async {
                if let Some(transfer) = transfer {
                    client.request("session.transfer_window", transfer).await?;
                }
                for block_id in blocks {
                    let payload = json!({
                        "session_id": target,
                        "block_id": block_id,
                        "anchor_block_id": anchor,
                        "direction": "horizontal",
                        "side": "after",
                    });
                    client.request("session.move_block", payload).await?;
                    anchor = block_id;
                }
                Ok(())
            };
            let result: Result<(), CallError> = moves.await;
            if let (Err(error), Some(app)) = (result, weak.upgrade()) {
                app.toast(&format!("Couldn’t move the tab: {error}"));
            }
        });
    }

    /// Moves a tab to another session of its host. If the tab is on screen,
    /// the window goes with it.
    pub(crate) fn move_tab_to(self: &Rc<Self>, host: &Rc<Host>, session_id: &str, window_id: &str, target: &str) {
        let Some(client) = host.client() else {
            return;
        };
        let on_screen = self
            .active_window()
            .is_ok_and(|(_, _, window)| window.window_id == window_id);
        let call = client.request(
            "session.transfer_window",
            json!({
                "session_id": session_id,
                "window_id": window_id,
                "to_session_id": target,
                "focus": on_screen,
            }),
        );
        let (weak, host, target) = (Rc::downgrade(self), host.clone(), target.to_owned());
        gtk::glib::spawn_future_local(async move {
            let result = call.await;
            let Some(app) = weak.upgrade() else {
                return;
            };
            match result {
                Ok(_) if on_screen => app.select(&host, &target),
                Ok(_) => {}
                Err(error) => app.toast(&format!("Couldn’t move the tab: {error}")),
            }
        });
    }

    /// Moves a tab, or the active one, to a session of its own, and shows
    /// that session in a new window.
    fn move_tab_to_new_window(self: &Rc<Self>, window_id: Option<&str>) -> ActionResult {
        let (host, session_id, window) = self.active_window()?;
        let window_id = window_id.map_or(window.window_id, str::to_owned);
        let (client, _) = self.need_target()?;
        let application = self
            .window
            .application()
            .and_downcast::<adw::Application>()
            .ok_or_else(|| ActionError::new("conflict", "The window has no application."))?;
        let create = client.call::<rex_protocol::types::Created>("session.create", json!({}));
        let weak = Rc::downgrade(self);
        gtk::glib::spawn_future_local(async move {
            let created = create.await.ok().and_then(|created| created.session_id);
            let Some(app) = weak.upgrade() else {
                return;
            };
            let Some(target) = created else {
                app.toast("Couldn’t make a session for the tab.");
                return;
            };
            let moved = client
                .request(
                    "session.transfer_window",
                    json!({
                        "session_id": session_id,
                        "window_id": window_id,
                        "to_session_id": target,
                        "focus": true,
                    }),
                )
                .await;
            if let Err(error) = moved {
                app.toast(&format!("Couldn’t move the tab: {error}"));
                // Don't leave the empty session behind.
                drop(client.request("session.destroy", json!({"session_id": target})));
                return;
            }
            let other = crate::app::open_window(&application);
            other.present();
            other.select_on_address_when_ready(host.address.clone(), target);
        });
        Ok(Value::Null)
    }

    /// Selects a session once this window has the host at an address, and
    /// the host knows the session.
    pub(crate) fn select_on_address_when_ready(self: &Rc<Self>, address: crate::host::Address, session_id: String) {
        let app = self.clone();
        let mut attempts = 0;
        gtk::glib::timeout_add_local(std::time::Duration::from_millis(50), move || {
            attempts += 1;
            let host = app
                .hosts
                .borrow()
                .iter()
                .find(|host| host.address == address && host.session(&session_id).is_some())
                .cloned();
            match host {
                Some(host) => {
                    app.select(&host, &session_id);
                    gtk::glib::ControlFlow::Break
                }
                None if attempts > 200 => gtk::glib::ControlFlow::Break,
                None => gtk::glib::ControlFlow::Continue,
            }
        });
    }

    /// Mutes or marks a tab, setting the mark or turning it over.
    fn mark_tab(self: &Rc<Self>, window_id: Option<&str>, value: Option<bool>, mute: bool) -> ActionResult {
        let window_id = match window_id {
            Some(window_id) => window_id.to_owned(),
            None => self.active_window()?.2.window_id,
        };
        let marks = if mute { &self.muted } else { &self.unread };
        let on = value.unwrap_or_else(|| !marks.borrow().contains(&window_id));
        if on {
            marks.borrow_mut().insert(window_id);
        } else {
            marks.borrow_mut().remove(&window_id);
        }
        self.queue_refresh();
        Ok(json!({ if mute { "muted" } else { "unread" }: on }))
    }

    /// Draws the session again from fresh streams, at this window's size.
    fn refresh_session(self: &Rc<Self>) -> ActionResult {
        let (host, _, _) = self.active_window()?;
        self.claim_visible_blocks(true);
        let panes: Vec<_> = self.panes.borrow().values().cloned().collect();
        for pane in panes {
            if pane.root.parent().is_some() {
                pane.start_stream(&host);
                pane.terminal.request_size();
            }
        }
        Ok(Value::Null)
    }

    /// Goes back to the pane that had the focus before, in any tab or
    /// session on this host.
    fn navigate_back(self: &Rc<Self>) -> ActionResult {
        let (host, session_id, window) = self.active_window()?;
        let here = window.focused_block_id.clone().unwrap_or_default();
        let (client, _) = self.need_target()?;
        let mut payload = json!({});
        if let Some(cursor) = self.nav_cursor.get() {
            payload["cursor"] = json!(cursor);
        }
        let call = client.request("focus_history.reverse", payload);
        let weak = Rc::downgrade(self);
        let from = (session_id, window.window_id, here);
        gtk::glib::spawn_future_local(async move {
            let result = call.await;
            let Some(app) = weak.upgrade() else {
                return;
            };
            let response = match result {
                Ok(response) => response.payload,
                Err(error) => {
                    app.toast(&format!("Couldn’t go back: {error}"));
                    return;
                }
            };
            if !response.get("reversed").and_then(Value::as_bool).unwrap_or(false) {
                app.toast("There is nowhere further back to go.");
                return;
            }
            app.nav_cursor.set(response.get("cursor").and_then(Value::as_i64));
            app.nav_forward.borrow_mut().push(from);
            if let Some(session_id) = response.get("session_id").and_then(Value::as_str)
                && app.selected().is_none_or(|(_, selected)| selected != session_id)
            {
                app.select(&host, session_id);
            }
        });
        Ok(Value::Null)
    }

    /// Returns to where Navigate Back left from.
    fn navigate_forward(self: &Rc<Self>) -> ActionResult {
        // The place stays in the history until going there can work.
        let (host, _) = self
            .selected()
            .ok_or_else(|| ActionError::new("conflict", "No session is selected."))?;
        let client = host
            .client()
            .ok_or_else(|| ActionError::new("conflict", "The host is not connected."))?;
        let Some((session_id, _window_id, block_id)) = self.nav_forward.borrow_mut().pop() else {
            return Err(ActionError::new("conflict", "There is nowhere to go forward to."));
        };
        self.nav_cursor.set(None);
        self.select(&host, &session_id);
        if !block_id.is_empty() {
            self.send(
                &client,
                "session.focus_block",
                json!({"session_id": session_id, "block_id": block_id}),
            );
        }
        Ok(Value::Null)
    }

    /// Swaps the focused pane with its neighbor on one side.
    fn move_pane(self: &Rc<Self>, direction: &str) -> ActionResult {
        let (_, session_id, window) = self.active_window()?;
        let block_id = window
            .focused_block_id
            .clone()
            .ok_or_else(|| ActionError::new("conflict", "No pane has the focus."))?;
        let blocks = tiled_blocks(&window);
        let rect = blocks
            .iter()
            .find(|(id, _)| *id == block_id)
            .map(|(_, rect)| *rect)
            .ok_or_else(|| ActionError::new("conflict", "Only a pane of the layout can move."))?;
        let Some(other) = neighbor(&blocks, rect, direction) else {
            return Ok(Value::Null);
        };
        let (client, _) = self.need_target()?;
        self.send(
            &client,
            "session.swap_blocks",
            json!({"session_id": session_id, "block_id": block_id, "other_block_id": other}),
        );
        Ok(Value::Null)
    }

    /// Moves a pane that was dragged onto another one.
    pub(crate) fn drop_pane(self: &Rc<Self>, block_id: &str, other: &str, placement: Placement) {
        let Some((client, session_id)) = self.target() else {
            return;
        };
        match placement {
            Placement::Swap => self.send(
                &client,
                "session.swap_blocks",
                json!({"session_id": session_id, "block_id": block_id, "other_block_id": other}),
            ),
            Placement::Beside { vertical, before } => self.send(
                &client,
                "session.move_block",
                json!({
                    "session_id": session_id,
                    "block_id": block_id,
                    "anchor_block_id": other,
                    "direction": if vertical { "vertical" } else { "horizontal" },
                    "side": if before { "before" } else { "after" },
                }),
            ),
        }
    }

    fn close_other_panes(self: &Rc<Self>) -> ActionResult {
        let (host, session_id, window) = self.active_window()?;
        let keep = window
            .focused_block_id
            .clone()
            .ok_or_else(|| ActionError::new("conflict", "No pane has the focus."))?;
        self.need_target()?;
        let others: Vec<String> = window
            .blocks()
            .map(|block| block.block_id.clone())
            .filter(|block_id| *block_id != keep)
            .collect();
        let (id, block_ids) = (session_id.clone(), others.clone());
        self.confirm_close(
            "Close the Other Panes?",
            &host,
            &session_id,
            &block_ids,
            move |app, client| {
                for block_id in &others {
                    app.send(client, "block.close", json!({"session_id": id, "block_id": block_id}));
                }
            },
        );
        Ok(Value::Null)
    }

    fn balance_panes(self: &Rc<Self>) -> ActionResult {
        let (_, session_id, window) = self.active_window()?;
        let Some(layout) = window.tiled_layer().and_then(|layer| layer.layout.as_ref()) else {
            return Ok(Value::Null);
        };
        let (client, _) = self.need_target()?;
        for (vertical, before, after, ratio) in balanced(layout) {
            drop(client.request(
                "session.resize_pane",
                json!({
                    "session_id": session_id,
                    "direction": if vertical { "vertical" } else { "horizontal" },
                    "before_block_id": before,
                    "after_block_id": after,
                    "ratio": ratio,
                }),
            ));
        }
        Ok(Value::Null)
    }

    /// Moves the border nearest the focused pane, of the kind that runs
    /// across `direction`, that way by `amount` percent.
    fn resize_pane(self: &Rc<Self>, direction: &str, amount: f64) -> ActionResult {
        let (_, session_id, window) = self.active_window()?;
        let block_id = window
            .focused_block_id
            .clone()
            .ok_or_else(|| ActionError::new("conflict", "No pane has the focus."))?;
        let vertical = matches!(direction, "up" | "down");
        let Some((before, after, ratio)) = window
            .tiled_layer()
            .and_then(|layer| layer.layout.as_ref())
            .and_then(|layout| resizable_split(layout, &block_id, vertical))
        else {
            return Ok(Value::Null);
        };
        let change = amount / 100.0 * if matches!(direction, "left" | "up") { -1.0 } else { 1.0 };
        let (client, _) = self.need_target()?;
        self.send(
            &client,
            "session.resize_pane",
            json!({
                "session_id": session_id,
                "direction": if vertical { "vertical" } else { "horizontal" },
                "before_block_id": before,
                "after_block_id": after,
                "ratio": (ratio + change).clamp(0.05, 0.95),
            }),
        );
        Ok(Value::Null)
    }

    fn rename_pane(self: &Rc<Self>) -> ActionResult {
        let (host, session_id, window) = self.active_window()?;
        let block_id = window
            .focused_block_id
            .clone()
            .ok_or_else(|| ActionError::new("conflict", "No pane has the focus."))?;
        let current = window
            .blocks()
            .find(|block| block.block_id == block_id)
            .map(|block| block.label.clone())
            .unwrap_or_default();
        let weak = Rc::downgrade(self);
        self.palette.prompt("Pane name", &current, move |label| {
            let (Some(app), Some(client)) = (weak.upgrade(), host.client()) else {
                return;
            };
            app.send(
                &client,
                "session.set_block_label",
                json!({"session_id": session_id, "block_id": block_id, "label": label}),
            );
        });
        Ok(Value::Null)
    }

    fn scroll_focused(&self, scroll: Scroll) -> ActionResult {
        let pane = self
            .focused_pane()
            .ok_or_else(|| ActionError::new("conflict", "No pane has the focus."))?;
        pane.terminal.scroll(scroll);
        Ok(Value::Null)
    }

    fn scroll_pages(&self, pages: f64) -> ActionResult {
        let rows = self.focused_pane().map_or(0, |pane| pane.terminal.visible_rows());
        self.scroll_focused(Scroll::Delta((f64::from(rows) * pages).round() as isize))
    }

    fn enter_copy_mode(self: &Rc<Self>) -> ActionResult {
        let pane = self
            .focused_pane()
            .ok_or_else(|| ActionError::new("conflict", "No pane has the focus."))?;
        pane.terminal.copy_mode_enter();
        let mut modes = self.modes.borrow_mut();
        if !modes.iter().any(|(mode, _)| mode == COPY_MODE) {
            modes.push((COPY_MODE.to_owned(), false));
        }
        Ok(Value::Null)
    }

    /// Leaves copy mode in every pane, as when the keyboard moves away.
    pub(crate) fn exit_copy_mode(self: &Rc<Self>) {
        self.modes.borrow_mut().retain(|(mode, _)| mode != COPY_MODE);
        for pane in self.panes.borrow().values() {
            pane.terminal.copy_mode_exit();
        }
    }

    fn with_copy_mode<T: Into<Value>>(
        &self,
        act: impl FnOnce(&crate::terminal::TerminalView) -> Result<T, ActionError>,
    ) -> ActionResult {
        match self.focused_pane() {
            Some(pane) if pane.terminal.copy_mode_active() => act(&pane.terminal).map(Into::into),
            _ => Err(ActionError::new("conflict", "Copy mode is off.")),
        }
    }

    /// The tabs of every session on every host, for pickers.
    pub(crate) fn all_tabs(&self) -> Vec<(Rc<Host>, String, String, String, String)> {
        let mut tabs = Vec::new();
        for host in self.hosts.borrow().iter() {
            for session in host.sessions().iter() {
                for window in &session.view.windows {
                    tabs.push((
                        host.clone(),
                        session.id.clone(),
                        session.label.clone(),
                        window.window_id.clone(),
                        session.window_title(window),
                    ));
                }
            }
        }
        tabs
    }

    /// A palette row that shows a tab.
    pub(crate) fn tab_item(self: &Rc<Self>, host: &Rc<Host>, session_id: &str, window_id: &str, title: &str) -> Item {
        let weak = Rc::downgrade(self);
        let host = host.clone();
        let session_id = session_id.to_owned();
        let window_id = window_id.to_owned();
        Item::new(title.to_owned(), move || {
            if let Some(app) = weak.upgrade() {
                app.select(&host, &session_id);
                app.focus_tab(&window_id);
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layout(json: Value) -> LayoutNode {
        serde_json::from_value(json).unwrap()
    }

    #[test]
    fn finds_the_neighbor_on_each_side() {
        // a | b over c
        let blocks = vec![
            ("a".to_owned(), [0.0, 0.0, 0.5, 1.0]),
            ("b".to_owned(), [0.5, 0.0, 0.5, 0.5]),
            ("c".to_owned(), [0.5, 0.5, 0.5, 0.5]),
        ];
        assert_eq!(neighbor(&blocks, blocks[0].1, "right").as_deref(), Some("b"));
        assert_eq!(neighbor(&blocks, blocks[2].1, "left").as_deref(), Some("a"));
        assert_eq!(neighbor(&blocks, blocks[2].1, "up").as_deref(), Some("b"));
        assert_eq!(neighbor(&blocks, blocks[0].1, "left"), None);
    }

    #[test]
    fn balances_rows_of_the_same_direction() {
        // a | (b | c): a third each, so the outer split gives a 1/3.
        let node = layout(json!({
            "rect": [0, 0, 1, 1],
            "split": {"direction": "horizontal", "ratio": 0.8,
                "before": {"rect": [0, 0, 0.8, 1], "block_id": "a"},
                "after": {"rect": [0.8, 0, 0.2, 1], "split": {"direction": "horizontal", "ratio": 0.5,
                    "before": {"rect": [0.8, 0, 0.1, 1], "block_id": "b"},
                    "after": {"rect": [0.9, 0, 0.1, 1], "block_id": "c"}}}}
        }));
        let splits = balanced(&node);
        assert_eq!(splits[0].1, "a");
        assert_eq!(splits[0].2, "b");
        assert!((splits[0].3 - 1.0 / 3.0).abs() < 1e-9);
        assert!((splits[1].3 - 0.5).abs() < 1e-9);
        let found = resizable_split(&node, "c", false).unwrap();
        assert_eq!((found.0.as_str(), found.1.as_str()), ("b", "c"));
        assert!(resizable_split(&node, "c", true).is_none());
    }
}
