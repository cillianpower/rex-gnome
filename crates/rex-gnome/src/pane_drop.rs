//! Dropping a dragged pane on the tabs, in the toolbar or in the sidebar. On a
//! tab it goes into that tab, and between two it gets a tab of its own.

use std::rc::Rc;
use std::time::Duration;

use gtk::prelude::*;
use gtk::{glib, graphene};
use rex_protocol::TERMINAL_SHELL_FLAVOR;
use rex_protocol::types::{Created, WindowView};
use serde_json::{Value, json};

use crate::app::App;
use crate::layout::Outside;
use crate::rows::SidebarItem;

/// How long a pane stays over a tab before the tab shows.
const HOLD: Duration = Duration::from_millis(600);

/// The share of a tab at each end where a pane goes beside the tab, not into
/// it.
const END_SHARE: f64 = 0.25;

/// How close to its end a row of tabs scrolls, in pixels, and how far it goes
/// with each step.
const SCROLL_REACH: f64 = 24.0;
const SCROLL_STEP: f64 = 6.0;

/// What a drop on the tabs does.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum TabDrop {
    /// The pane goes into this tab.
    Into(String),
    /// The pane gets a tab of its own, before this one or after the last.
    Own { before: Option<String> },
}

/// The place on the tabs that a dragged pane is over.
pub(crate) struct TabTarget {
    pub(crate) drop: TabDrop,
    marked: gtk::Widget,
    class: &'static str,
}

/// What a drop does on the tab at `index`, `share` of the way along it. `from`
/// is the tab that the pane is in, and `alone` is whether it has no other.
fn drop_at(ids: &[&str], index: usize, share: f64, from: &str, alone: bool) -> Option<TabDrop> {
    let own = |index: usize| {
        let last = index.checked_sub(1).and_then(|last| ids.get(last));
        // A tab that goes before itself, or after itself, stays.
        let stays = alone && [ids.get(index), last].contains(&Some(&from));
        (!stays).then(|| TabDrop::Own {
            before: ids.get(index).map(|id| (*id).to_owned()),
        })
    };
    if share < END_SHARE {
        own(index)
    } else if share > 1.0 - END_SHARE {
        own(index + 1)
    } else {
        (ids[index] != from).then(|| TabDrop::Into(ids[index].to_owned()))
    }
}

/// The step that scrolls a view when the pointer is close to one of its ends.
fn scroll_step(at: f64, length: f64) -> f64 {
    if at < SCROLL_REACH {
        -SCROLL_STEP
    } else if at > length - SCROLL_REACH {
        SCROLL_STEP
    } else {
        0.0
    }
}

impl App {
    /// Follows a dragged pane outside the panes, and drops it on the tabs.
    pub(crate) fn pane_outside(self: &Rc<Self>, block_id: &str, what: Outside) {
        match what {
            Outside::At(x, y) => {
                self.aim_at_tabs(block_id, x, y);
                self.scroll_tabs(block_id, x, y);
            }
            Outside::Back => {
                self.pane_outside_at.set(None);
                self.mark_drop(None);
            }
            Outside::Drop => {
                self.pane_outside_at.set(None);
                let drop = self.pane_over.borrow().as_ref().map(|target| target.drop.clone());
                self.mark_drop(None);
                if let Some(drop) = drop {
                    self.drop_on_tabs(block_id, drop);
                }
            }
        }
    }

    fn aim_at_tabs(self: &Rc<Self>, block_id: &str, x: f64, y: f64) {
        let target = self.tab_target(block_id, x, y);
        self.mark_drop(target);
    }

    /// A point of the panes, in pixels, as a point of a widget that shows, if
    /// it is inside.
    fn point_in(&self, widget: &impl IsA<gtk::Widget>, x: f64, y: f64) -> Option<(f64, f64)> {
        let point = self
            .layout
            .compute_point(widget, &graphene::Point::new(x as f32, y as f32))?;
        let (x, y) = (f64::from(point.x()), f64::from(point.y()));
        let inside = x >= 0.0 && y >= 0.0 && x <= f64::from(widget.width()) && y <= f64::from(widget.height());
        (inside && widget.is_mapped()).then_some((x, y))
    }

    fn tab_target(&self, block_id: &str, x: f64, y: f64) -> Option<TabTarget> {
        let (host, session_id) = self.selected()?;
        let session = host.session(&session_id)?;
        let from = window_of(&session.view.windows, block_id)?;
        let alone = from.blocks().count() == 1;
        let ids: Vec<&str> = session
            .view
            .windows
            .iter()
            .map(|window| window.window_id.as_str())
            .collect();

        // The tabs that take the pane, and whether they are side by side.
        let (tabs, across): (Vec<(String, gtk::Widget)>, bool) = if self.point_in(&self.tab_scroller, x, y).is_some() {
            let tabs = self.tab_buttons.borrow();
            let tabs = tabs
                .iter()
                .map(|tab| (tab.key.window_id.clone(), tab.item.clone().upcast()));
            (tabs.collect(), true)
        } else {
            let view = self.sidebar.ancestor(gtk::ScrolledWindow::static_type())?;
            self.point_in(&view, x, y)?;
            let items = self.sidebar_items();
            let (host, session_id) = (&host, &session_id);
            let tabs = items.iter().enumerate().filter_map(|(index, item)| match item {
                SidebarItem::Tab {
                    host: other,
                    session_id: session,
                    window_id,
                } if Rc::ptr_eq(other, host) && *session == *session_id => {
                    let row = self.sidebar.row_at_index(i32::try_from(index).ok()?)?;
                    Some((window_id.clone(), row.upcast()))
                }
                _ => None,
            });
            (tabs.collect(), false)
        };
        let widget_of = |id: &str| tabs.iter().find(|(tab, _)| tab == id).map(|(_, widget)| widget.clone());

        let over = tabs.iter().find_map(|(id, tab)| {
            let (x, y) = self.point_in(tab, x, y)?;
            let share = if across {
                x / f64::from(tab.width())
            } else {
                y / f64::from(tab.height())
            };
            Some((ids.iter().position(|other| other == id)?, share))
        });
        let drop = match over {
            Some((index, share)) => drop_at(&ids, index, share, &from.window_id, alone)?,
            // The empty part of the toolbar is after the last tab.
            None if across => drop_at(&ids, ids.len().checked_sub(1)?, 1.0, &from.window_id, alone)?,
            None => return None,
        };
        let (marked, class) = match &drop {
            TabDrop::Into(id) => (widget_of(id)?, "drop-into"),
            TabDrop::Own { before: Some(id) } => (widget_of(id)?, "drop-before"),
            TabDrop::Own { before: None } => (tabs.last()?.1.clone(), "drop-after"),
        };
        Some(TabTarget { drop, marked, class })
    }

    /// Marks where a dragged pane goes on the tabs. A tab that it stays over
    /// shows after a moment.
    fn mark_drop(self: &Rc<Self>, target: Option<TabTarget>) {
        let same = match (&*self.pane_over.borrow(), &target) {
            (Some(old), Some(new)) => old.drop == new.drop && old.marked == new.marked,
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        if let Some(timer) = self.pane_hold.take() {
            timer.remove();
        }
        if let Some(target) = &target {
            target.marked.add_css_class(target.class);
        }
        if let Some(TabDrop::Into(window_id)) = target.as_ref().map(|target| &target.drop) {
            let window_id = window_id.clone();
            let weak = Rc::downgrade(self);
            let timer = glib::timeout_add_local_once(HOLD, move || {
                if let Some(app) = weak.upgrade() {
                    app.pane_hold.take();
                    app.focus_tab(&window_id);
                }
            });
            self.pane_hold.replace(Some(timer));
        }
        let old = self.pane_over.replace(target);
        if let Some(old) = old {
            // The new mark can be on the same tab.
            let kept = self
                .pane_over
                .borrow()
                .as_ref()
                .is_some_and(|new| new.marked == old.marked && new.class == old.class);
            if !kept {
                old.marked.remove_css_class(old.class);
            }
        }
    }

    /// Scrolls the tabs while a dragged pane is close to one of their ends.
    fn scroll_tabs(self: &Rc<Self>, block_id: &str, x: f64, y: f64) {
        let running = self.pane_outside_at.replace(Some((x, y))).is_some();
        if running || self.tabs_to_scroll(x, y).is_none() {
            // Only a timer that runs needs the point.
            if !running {
                self.pane_outside_at.set(None);
            }
            return;
        }
        let weak = Rc::downgrade(self);
        let block_id = block_id.to_owned();
        glib::timeout_add_local(Duration::from_millis(16), move || {
            let Some(app) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            let Some((x, y)) = app.pane_outside_at.get() else {
                return glib::ControlFlow::Break;
            };
            let Some((view, step)) = app.tabs_to_scroll(x, y) else {
                app.pane_outside_at.set(None);
                return glib::ControlFlow::Break;
            };
            app.tray_follows.set(false);
            view.set_value(view.value() + step);
            app.aim_at_tabs(&block_id, x, y);
            glib::ControlFlow::Continue
        });
    }

    fn tabs_to_scroll(&self, x: f64, y: f64) -> Option<(gtk::Adjustment, f64)> {
        let (view, step) = if let Some((x, _)) = self.point_in(&self.tab_scroller, x, y) {
            let step = scroll_step(x, f64::from(self.tab_scroller.width()));
            (self.tab_scroller.hadjustment(), step)
        } else {
            let view = self
                .sidebar
                .ancestor(gtk::ScrolledWindow::static_type())
                .and_downcast::<gtk::ScrolledWindow>()?;
            let (_, y) = self.point_in(&view, x, y)?;
            (view.vadjustment(), scroll_step(y, f64::from(view.height())))
        };
        (step != 0.0).then_some((view, step))
    }

    fn drop_on_tabs(self: &Rc<Self>, block_id: &str, drop: TabDrop) {
        let Some((host, session_id)) = self.selected() else {
            return;
        };
        let Some(session) = host.session(&session_id) else {
            return;
        };
        let windows = &session.view.windows;
        match drop {
            TabDrop::Into(window_id) => {
                let window = windows.iter().find(|window| window.window_id == window_id);
                if let Some((anchor, vertical)) = window.and_then(|window| self.place_in(window)) {
                    self.move_into_tab(block_id, &anchor, vertical);
                } else {
                    self.toast("The tab has no pane to go beside.");
                }
            }
            TabDrop::Own { before } => {
                let alone = window_of(windows, block_id).filter(|window| window.blocks().count() == 1);
                match alone.map(|window| window.window_id.clone()) {
                    // The tab is its own already.
                    Some(window_id) => self.place_tab(&window_id, before.as_deref()),
                    None => self.move_to_own_tab(block_id, before),
                }
            }
        }
    }

    /// The pane of a tab that another goes beside, and whether it goes below:
    /// the one with the focus, split along its long side.
    fn place_in(&self, window: &WindowView) -> Option<(String, bool)> {
        let layout = window.tiled_layer()?.layout.as_ref()?;
        let mut panes = Vec::new();
        layout.for_each_block(&mut |block_id, rect| panes.push((block_id, rect)));
        let focused = window.focused_block_id.as_deref();
        let (anchor, [_, _, width, height]) = panes
            .iter()
            .find(|(block_id, _)| Some(*block_id) == focused)
            .or(panes.last())?;
        let size = (f64::from(self.layout.width()), f64::from(self.layout.height()));
        Some(((*anchor).to_owned(), width * size.0 < height * size.1))
    }

    fn move_into_tab(self: &Rc<Self>, block_id: &str, anchor: &str, vertical: bool) {
        let Some((client, session_id)) = self.target() else {
            return;
        };
        self.send(
            &client,
            "session.move_block",
            json!({
                "session_id": session_id,
                "block_id": block_id,
                "anchor_block_id": anchor,
                "direction": if vertical { "vertical" } else { "horizontal" },
            }),
        );
        self.send(
            &client,
            "session.focus_block",
            json!({"session_id": session_id, "block_id": block_id}),
        );
    }

    /// Gives a pane a tab of its own.
    ///
    /// The server makes tabs only with new blocks in them. So the tab starts
    /// with a program that only waits, which leaves when the pane is there. It
    /// is detached, not closed, so that Undo Close does not bring it back, and
    /// it ends by itself.
    fn move_to_own_tab(self: &Rc<Self>, block_id: &str, before: Option<String>) {
        let Some((client, session_id)) = self.target() else {
            return;
        };
        let options = json!({"command": ["sleep", "5"]});
        let made = client.call::<Created>(
            "session.new_window",
            json!({
                "session_id": session_id,
                "layout": {"block": {"flavor": TERMINAL_SHELL_FLAVOR, "options": options}},
                "focus": false,
            }),
        );
        let weak = Rc::downgrade(self);
        let block_id = block_id.to_owned();
        glib::spawn_future_local(async move {
            let made = made.await;
            let Some(app) = weak.upgrade() else {
                return;
            };
            let (window_id, holder) = match made {
                Ok(Created {
                    window_id: Some(window_id),
                    block_ids,
                    ..
                }) if !block_ids.is_empty() => (window_id, block_ids[0].clone()),
                Ok(_) => return app.toast("Couldn’t make a tab for the pane."),
                Err(error) => return app.toast(&format!("Couldn’t make a tab for the pane: {error}")),
            };
            let moved = client.request(
                "session.move_block",
                json!({"session_id": session_id, "block_id": block_id, "anchor_block_id": holder}),
            );
            if let Err(error) = moved.await {
                drop(client.request(
                    "session.close_window",
                    json!({"session_id": session_id, "window_id": window_id}),
                ));
                return app.toast(&format!("Couldn’t move the pane: {error}"));
            }
            app.send(
                &client,
                "session.detach_block",
                json!({"session_id": session_id, "block_id": holder}),
            );
            if let Some(before) = before {
                app.send(
                    &client,
                    "session.move_window",
                    json!({"session_id": session_id, "window_id": window_id, "before_window_id": before}),
                );
            }
            app.send(
                &client,
                "session.focus_block",
                json!({"session_id": session_id, "block_id": block_id}),
            );
        });
    }

    /// Where a dragged pane goes on the tabs if it is dropped now, for tests.
    pub(crate) fn pane_over_state(&self) -> Value {
        match self.pane_over.borrow().as_ref().map(|target| &target.drop) {
            Some(TabDrop::Into(window_id)) => json!({"into": window_id}),
            Some(TabDrop::Own { before }) => json!({"before": before}),
            None => Value::Null,
        }
    }
}

fn window_of<'a>(windows: &'a [WindowView], block_id: &str) -> Option<&'a WindowView> {
    windows
        .iter()
        .find(|window| window.blocks().any(|block| block.block_id == block_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pane_goes_into_a_tab_or_beside_it() {
        let ids = ["a", "b", "c"];
        let into = |id: &str| Some(TabDrop::Into(id.to_owned()));
        let own = |before: Option<&str>| {
            Some(TabDrop::Own {
                before: before.map(str::to_owned),
            })
        };
        assert_eq!(drop_at(&ids, 1, 0.5, "a", false), into("b"));
        assert_eq!(drop_at(&ids, 1, 0.1, "a", false), own(Some("b")));
        assert_eq!(drop_at(&ids, 1, 0.9, "a", false), own(Some("c")));
        assert_eq!(drop_at(&ids, 2, 0.9, "a", false), own(None));
        // The pane is in this tab already, but can leave it.
        assert_eq!(drop_at(&ids, 0, 0.5, "a", false), None);
        assert_eq!(drop_at(&ids, 0, 0.1, "a", false), own(Some("a")));
    }

    #[test]
    fn the_only_pane_of_a_tab_takes_its_tab_along() {
        let ids = ["a", "b", "c"];
        let before = |id: &str| {
            Some(TabDrop::Own {
                before: Some(id.to_owned()),
            })
        };
        // Beside its own tab, nothing would change.
        assert_eq!(drop_at(&ids, 1, 0.1, "b", true), None);
        assert_eq!(drop_at(&ids, 1, 0.9, "b", true), None);
        assert_eq!(drop_at(&ids, 0, 0.9, "b", true), None);
        assert_eq!(drop_at(&ids, 2, 0.1, "b", true), None);
        assert_eq!(drop_at(&ids, 0, 0.1, "b", true), before("a"));
        assert_eq!(drop_at(&ids, 2, 0.9, "b", true), Some(TabDrop::Own { before: None }));
        assert_eq!(drop_at(&ids, 2, 0.9, "c", true), None);
    }

    #[test]
    fn scrolls_at_both_ends() {
        assert!(scroll_step(3.0, 400.0) < 0.0);
        assert!(scroll_step(397.0, 400.0) > 0.0);
        assert_eq!(scroll_step(200.0, 400.0), 0.0);
    }
}
