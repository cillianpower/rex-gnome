//! Floating panes: panes in a layer over the tab's layout, which can be
//! moved, resized, minimized to a chip, and put back in the layout.

use std::rc::Rc;

use gtk::prelude::*;
use rex_protocol::types::{Layer, Rect, WindowView};
use serde_json::{Value, json};

use crate::app::App;
use crate::perform::{ActionError, ActionResult};
use crate::rows;

/// Where a new floating pane goes, in fractions of the tab's size.
pub const DEFAULT_BOUNDS: Rect = [0.15, 0.12, 0.7, 0.76];

/// The floating layer that holds a block, if it floats.
pub fn layer_of<'a>(window: &'a WindowView, block_id: &str) -> Option<&'a Layer> {
    window
        .layers
        .iter()
        .filter(|layer| layer.is_floating())
        .find(|layer| layer.blocks.iter().any(|block| block.block_id == block_id))
}

impl App {
    /// The active tab, and the block that has its focus or the one given.
    fn active_block(&self, block_id: Option<&str>) -> Result<(WindowView, String), ActionError> {
        let (host, session_id) = self
            .selected()
            .ok_or_else(|| ActionError::new("conflict", "No session is selected."))?;
        let session = host
            .session(&session_id)
            .ok_or_else(|| ActionError::new("conflict", "The session is not ready."))?;
        let window = session
            .active_window()
            .ok_or_else(|| ActionError::new("conflict", "The session has no tabs."))?
            .clone();
        let block_id = block_id
            .map(str::to_owned)
            .or_else(|| window.focused_block_id.clone())
            .ok_or_else(|| ActionError::new("conflict", "No pane has the focus."))?;
        Ok((window, block_id))
    }

    /// Floats a pane of the layout, or puts a floating one back in it.
    pub(crate) fn toggle_float(self: &Rc<Self>, block_id: Option<&str>) -> ActionResult {
        let (window, block_id) = self.active_block(block_id)?;
        let (client, session_id) = self.need_target()?;
        if layer_of(&window, &block_id).is_some() {
            // Back into the layout, beside its last pane.
            let anchor = window
                .tiled_layer()
                .and_then(|layer| layer.layout.as_ref())
                .and_then(|layout| layout.last_block())
                .ok_or_else(|| ActionError::new("conflict", "The tab's layout has no pane to dock beside."))?
                .to_owned();
            self.send(
                &client,
                "session.move_block",
                json!({"session_id": session_id, "block_id": block_id, "anchor_block_id": anchor}),
            );
        } else {
            let in_layout = window
                .tiled_layer()
                .is_some_and(|layer| layer.blocks.iter().any(|block| block.block_id == block_id));
            if !in_layout {
                return Err(ActionError::new("not_found", "That pane is not in the tab."));
            }
            self.send(
                &client,
                "session.float_block",
                json!({"session_id": session_id, "block_id": block_id, "bounds": DEFAULT_BOUNDS}),
            );
        }
        Ok(Value::Null)
    }

    /// Opens a terminal in a new floating pane.
    pub(crate) fn new_floating(self: &Rc<Self>) -> ActionResult {
        let (client, session_id) = self.need_target()?;
        // Each new one sits a little further down and right of the last.
        let offset = self
            .active_block(None)
            .map(|(window, _)| window.layers.iter().filter(|layer| layer.is_floating()).count())
            .unwrap_or(0)
            .min(5) as f64
            * 0.02;
        let [x, y, w, h] = DEFAULT_BOUNDS;
        self.send(
            &client,
            "session.new_layer",
            json!({
                "session_id": session_id,
                "bounds": [x + offset, y + offset, w, h],
                "layout": self.new_block_layout(),
                "focus": true,
            }),
        );
        Ok(Value::Null)
    }

    /// Minimizes the floating pane that has the focus, or the one given.
    pub(crate) fn minimize_floating(self: &Rc<Self>, block_id: Option<&str>) -> ActionResult {
        let (window, block_id) = self.active_block(block_id)?;
        let layer = layer_of(&window, &block_id)
            .ok_or_else(|| ActionError::new("conflict", "Only a floating pane can be minimized."))?;
        let (client, session_id) = self.need_target()?;
        self.send(
            &client,
            "session.set_layer_state",
            json!({"session_id": session_id, "layer_id": layer.layer_id, "state": "minimized"}),
        );
        Ok(Value::Null)
    }

    /// Minimizes every floating pane of the tab, or, when all of them are
    /// minimized already, brings them back.
    pub(crate) fn minimize_all_floating(self: &Rc<Self>) -> ActionResult {
        let (window, _) = self.active_block(None).or_else(|_| {
            let (host, session_id) = self
                .selected()
                .ok_or_else(|| ActionError::new("conflict", "No session is selected."))?;
            let window = host
                .session(&session_id)
                .and_then(|session| session.active_window().cloned())
                .ok_or_else(|| ActionError::new("conflict", "The session has no tabs."))?;
            Ok::<_, ActionError>((window, String::new()))
        })?;
        let floating: Vec<&Layer> = window.layers.iter().filter(|layer| layer.is_floating()).collect();
        if floating.is_empty() {
            return Err(ActionError::new("conflict", "The tab has no floating panes."));
        }
        let state = if floating.iter().all(|layer| layer.is_minimized()) {
            "normal"
        } else {
            "minimized"
        };
        let (client, session_id) = self.need_target()?;
        for layer in floating {
            if (state == "minimized") != layer.is_minimized() {
                self.send(
                    &client,
                    "session.set_layer_state",
                    json!({"session_id": session_id, "layer_id": layer.layer_id, "state": state}),
                );
            }
        }
        Ok(Value::Null)
    }

    /// Brings back a minimized floating layer, with the focus.
    pub(crate) fn restore_layer(self: &Rc<Self>, layer_id: &str) {
        if let Some((client, session_id)) = self.target() {
            self.send(
                &client,
                "session.set_layer_state",
                json!({"session_id": session_id, "layer_id": layer_id, "state": "normal", "focus": true}),
            );
        }
    }

    /// Brings a floating layer to the front, unless it is there already.
    pub(crate) fn raise_layer(self: &Rc<Self>, layer_id: &str) {
        let Ok((window, _)) = self.active_block(None) else {
            return;
        };
        let front = window
            .layers
            .iter()
            .rev()
            .find(|layer| layer.is_floating() && !layer.is_minimized());
        if front.is_some_and(|layer| layer.layer_id == layer_id) {
            return;
        }
        if let Some((client, session_id)) = self.target() {
            self.send(
                &client,
                "session.raise_layer",
                json!({"session_id": session_id, "layer_id": layer_id}),
            );
        }
    }

    /// Moves or resizes a floating layer, as the pointer drags it.
    pub(crate) fn move_layer(self: &Rc<Self>, layer_id: &str, bounds: Rect) {
        if let Some((client, session_id)) = self.target() {
            // The server orders these by arrival, so the last one wins.
            drop(client.request(
                "session.resize_layer",
                json!({"session_id": session_id, "layer_id": layer_id, "bounds": bounds}),
            ));
        }
    }

    /// Shows a chip for each minimized floating layer of the tab.
    pub(crate) fn refresh_chips(self: &Rc<Self>, chips: &[(String, String)]) {
        // A chip stays while its layer does, or a click on it could be lost.
        // A chip's name is its layer.
        let kept: Vec<gtk::Widget> = std::iter::successors(self.chips.first_child(), WidgetExt::next_sibling).collect();
        let kept = rows::sync(
            kept,
            chips,
            |chip, (layer_id, _)| chip.widget_name() == *layer_id,
            |(layer_id, _)| self.make_chip(layer_id).upcast(),
            |chip, index| {
                let before = index.checked_sub(1).and_then(|index| {
                    std::iter::successors(self.chips.first_child(), WidgetExt::next_sibling).nth(index)
                });
                self.chips.insert_child_after(chip, before.as_ref());
            },
            |chip| self.chips.remove(chip),
        );
        for (chip, (_, title)) in kept.iter().zip(chips) {
            chip.set_tooltip_text(Some(&format!("Restore {title}")));
            let label = chip.first_child().and_then(|content| content.last_child());
            if let Some(label) = label.and_downcast::<gtk::Label>() {
                label.set_text(title);
            }
        }
        self.chips.set_visible(!chips.is_empty());
    }

    fn make_chip(self: &Rc<Self>, layer_id: &str) -> gtk::Button {
        let content = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        content.append(&gtk::Image::from_icon_name("utilities-terminal-symbolic"));
        let label = gtk::Label::new(None);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        label.set_max_width_chars(20);
        content.append(&label);
        let chip = gtk::Button::new();
        chip.add_css_class("floating-chip");
        chip.set_widget_name(layer_id);
        chip.set_child(Some(&content));
        chip.set_focus_on_click(false);
        let weak = Rc::downgrade(self);
        let layer_id = layer_id.to_owned();
        chip.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                app.restore_layer(&layer_id);
            }
        });
        chip
    }
}
