//! Shapes of method arguments and results.

use serde::{Deserialize, Deserializer, Serialize};

fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// A session, as `session.list` reports it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct SessionEntry {
    pub session_id: String,
    #[serde(default)]
    pub label: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct SessionList {
    #[serde(default, deserialize_with = "null_as_default")]
    pub sessions: Vec<SessionEntry>,
}

/// A session's windows, their layouts, and their blocks, from `session.view`.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct SessionView {
    pub revision: u64,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub active_window_id: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub windows: Vec<WindowView>,
}

/// A window, which the apps show as a tab.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct WindowView {
    #[serde(default, deserialize_with = "null_as_default")]
    pub window_id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub focused_block_id: Option<String>,
    #[serde(default)]
    pub zoomed_block_id: Option<String>,
    #[serde(default)]
    pub tiled_zoomed_block_id: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub layers: Vec<Layer>,
}

impl WindowView {
    /// Every block in the window, across its layers, in layout order.
    pub fn blocks(&self) -> impl Iterator<Item = &BlockInfo> {
        self.layers.iter().flat_map(|layer| layer.blocks.iter())
    }

    /// The layer that fills the window and holds its split layout.
    pub fn tiled_layer(&self) -> Option<&Layer> {
        self.layers.iter().find(|layer| layer.kind == "tiled")
    }
}

/// A rectangle as `[x, y, w, h]` fractions of the window's width and height.
pub type Rect = [f64; 4];

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Layer {
    #[serde(default, deserialize_with = "null_as_default")]
    pub layer_id: String,
    #[serde(default)]
    pub kind: String,
    pub bounds: Rect,
    #[serde(default)]
    pub state: Option<String>,
    #[serde(default)]
    pub layout: Option<LayoutNode>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub blocks: Vec<BlockInfo>,
}

impl Layer {
    pub fn is_floating(&self) -> bool {
        self.kind != "tiled"
    }

    pub fn is_minimized(&self) -> bool {
        self.state.as_deref() == Some("minimized")
    }
}

/// A node of a layer's layout: either one block or a split in two.
#[derive(Clone, Debug, Deserialize)]
pub struct LayoutNode {
    pub rect: Rect,
    #[serde(default)]
    pub block_id: Option<String>,
    #[serde(default)]
    pub split: Option<Box<Split>>,
}

impl LayoutNode {
    /// Calls `visit` for every block in the node with its rectangle.
    pub fn for_each_block<'a>(&'a self, visit: &mut impl FnMut(&'a str, Rect)) {
        if let Some(split) = &self.split {
            split.before.for_each_block(visit);
            split.after.for_each_block(visit);
        } else if let Some(block_id) = &self.block_id {
            visit(block_id, self.rect);
        }
    }

    /// The block nearest the node's left or top edge.
    pub fn first_block(&self) -> Option<&str> {
        match &self.split {
            Some(split) => split.before.first_block(),
            None => self.block_id.as_deref(),
        }
    }

    /// The block nearest the node's right or bottom edge.
    pub fn last_block(&self) -> Option<&str> {
        match &self.split {
            Some(split) => split.after.last_block(),
            None => self.block_id.as_deref(),
        }
    }

    /// Calls `visit` for every split in the node, with the rectangle it divides.
    pub fn for_each_split<'a>(&'a self, visit: &mut impl FnMut(&'a Split, Rect)) {
        if let Some(split) = &self.split {
            visit(split, self.rect);
            split.before.for_each_split(visit);
            split.after.for_each_split(visit);
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct Split {
    #[serde(default, deserialize_with = "null_as_default")]
    pub split_id: String,
    /// `horizontal` puts `before` on the left, `vertical` puts it above.
    pub direction: String,
    pub ratio: f64,
    pub before: LayoutNode,
    pub after: LayoutNode,
}

impl Split {
    pub fn is_vertical(&self) -> bool {
        self.direction == "vertical"
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct BlockInfo {
    #[serde(default, deserialize_with = "null_as_default")]
    pub block_id: String,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub creator_name: String,
    #[serde(default)]
    pub flavor: String,
    #[serde(default)]
    pub host_id: String,
    #[serde(default)]
    pub owner: Option<String>,
}

/// The result of `session.attach`.
#[derive(Clone, Debug, Deserialize)]
pub struct Attached {
    #[serde(default)]
    pub client_id: String,
    pub view: SessionView,
}

/// What `session.bootstrap` should issue data tickets for.
#[derive(Clone, Debug, Serialize)]
pub struct DataTicketRequest {
    pub creator_name: String,
    pub data_ref_id: String,
    pub subprotocol: String,
}

/// The result of `session.bootstrap`, without the fields this crate ignores.
#[derive(Clone, Debug, Deserialize)]
pub struct Bootstrap {
    pub attach_all: SessionList,
    #[serde(default, deserialize_with = "null_as_default")]
    pub attached_sessions: Vec<AttachedSession>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct AttachedSession {
    pub session: SessionEntry,
    pub view: SessionView,
}

/// The result of `data.connect`.
#[derive(Clone, Deserialize)]
pub struct DataTicket {
    pub ticket: String,
    #[serde(default)]
    pub expires_in_ms: u64,
}

/// The result of `session.create`, `session.new_window`, and `session.new_split`.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Created {
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub window_id: Option<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub block_ids: Vec<String>,
    #[serde(default, deserialize_with = "null_as_default")]
    pub initial_windows: Vec<CreatedWindow>,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct CreatedWindow {
    #[serde(default)]
    pub window_id: String,
    #[serde(default, deserialize_with = "null_as_default")]
    pub block_ids: Vec<String>,
}

/// A key event for `client.key`, as the keyboard reported it.
#[derive(Clone, Debug, Serialize)]
pub struct KeyEvent {
    /// The physical key, named after its W3C code in snake_case.
    pub key: String,
    /// The modifiers held down, joined with `+`.
    pub mods: String,
    /// The modifiers the layout used to produce `text`.
    pub consumed_mods: String,
    /// The text the key typed, or empty.
    pub text: String,
    /// The code point the key types without shift, or 0.
    pub unshifted_codepoint: u32,
    pub composing: bool,
    /// `press`, `release`, or `repeat`.
    pub action: &'static str,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_view_with_a_split() {
        let view: SessionView = serde_json::from_str(
            r#"{
              "revision": 7, "session_id": "session:1", "label": "work",
              "active_window_id": "window:1",
              "windows": [{
                "window_id": "window:1", "label": "editor", "focused_block_id": "block:a",
                "layers": [{
                  "layer_id": "layer:1", "kind": "tiled", "bounds": [0, 0, 1, 1],
                  "layout": {"rect": [0, 0, 1, 1], "split": {
                    "split_id": "split:1", "direction": "horizontal", "ratio": 0.5,
                    "before": {"rect": [0, 0, 0.5, 1], "block_id": "block:a"},
                    "after": {"rect": [0.5, 0, 0.5, 1], "block_id": "block:b"}}},
                  "blocks": [
                    {"block_id": "block:a", "label": "shell", "creator_name": "com.superlogical.terminal"},
                    {"block_id": "block:b", "label": "logs", "owner": "client:1"}]
                }]
              }]
            }"#,
        )
        .unwrap();

        let window = &view.windows[0];
        let mut placed = Vec::new();
        window
            .tiled_layer()
            .unwrap()
            .layout
            .as_ref()
            .unwrap()
            .for_each_block(&mut |block_id, rect| placed.push((block_id.to_owned(), rect)));
        assert_eq!(
            placed,
            vec![
                ("block:a".to_owned(), [0.0, 0.0, 0.5, 1.0]),
                ("block:b".to_owned(), [0.5, 0.0, 0.5, 1.0]),
            ]
        );
        assert_eq!(window.blocks().count(), 2);

        let layout = window.tiled_layer().unwrap().layout.as_ref().unwrap();
        assert_eq!(layout.first_block(), Some("block:a"));
        assert_eq!(layout.last_block(), Some("block:b"));
        let mut splits = Vec::new();
        layout.for_each_split(&mut |split, rect| splits.push((split.split_id.clone(), split.ratio, rect)));
        assert_eq!(splits, vec![("split:1".to_owned(), 0.5, [0.0, 0.0, 1.0, 1.0])]);
    }

    #[test]
    fn treats_null_lists_as_empty() {
        let view: SessionView = serde_json::from_str(r#"{"revision": 0, "session_id": "s", "windows": null}"#).unwrap();
        assert!(view.windows.is_empty());
        let list: SessionList = serde_json::from_str(r#"{"sessions": null}"#).unwrap();
        assert!(list.sessions.is_empty());
    }
}
