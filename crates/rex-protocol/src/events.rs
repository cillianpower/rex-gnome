//! Events the server sends on the control connection.

use serde::Deserialize;
use serde_json::Value;

use crate::types::SessionEntry;

/// An event about the whole server, or one from a session.
#[derive(Clone, Debug)]
pub enum Event {
    SessionCreated {
        session: SessionEntry,
    },
    SessionDestroyed {
        session_id: String,
    },
    /// A session moved in the order `session.list` returns. List them again.
    SessionMoved {
        session_id: String,
    },
    /// An event from one session.
    Session {
        session_id: String,
        event: SessionEvent,
    },
    /// The configuration file was reloaded. Fetch the keymap again.
    KeymapChanged,
    /// The host list changed. Fetch it again.
    HostsChanged,
    /// Another client asked this client to perform one of its actions.
    PerformRequested(PerformRequest),
    /// An action from the configuration file has a question for the person.
    PromptRequested(PromptRequest),
    /// A prompt this client is showing ended elsewhere. Close it.
    PromptEnded {
        call_id: String,
    },
    /// An event this crate does not model, by name, with its fields.
    Other {
        name: String,
        payload: Value,
    },
}

/// A request from another client, such as `rex -C <client> do <action>`.
/// Answer it with `client.reply`.
#[derive(Clone, Debug, Deserialize)]
pub struct PerformRequest {
    pub call_id: String,
    pub action: String,
    #[serde(default)]
    pub args: Value,
    #[serde(default)]
    pub session_id: Option<String>,
    #[serde(default)]
    pub block_id: Option<String>,
}

/// A question to put to the person, from `rex.ui` in a configuration file's
/// action. Answer it with `client.reply`.
#[derive(Clone, Debug, Deserialize)]
pub struct PromptRequest {
    pub call_id: String,
    /// The name of the action that asks, if known.
    #[serde(default)]
    pub action: String,
    /// The question: its `kind`, `title`, and for a choice its `items`.
    pub prompt: Value,
    /// How long the server waits for the answer, in milliseconds.
    #[serde(default)]
    pub timeout_ms: u64,
}

/// An event that happened in a session.
#[derive(Clone, Debug)]
pub enum SessionEvent {
    ActiveWindowChanged {
        window_id: Option<String>,
    },
    BlockCreated {
        block_id: String,
    },
    BlockClosed {
        block_id: String,
    },
    /// An event from a block, such as a terminal's `title_changed`.
    Block(BlockEvent),
    BlockOwnerChanged {
        block_id: String,
        owner: Option<String>,
    },
    SessionLabelChanged {
        label: String,
    },
    /// The session's view changed. Call `session.view` if `revision` is
    /// higher than the one in the view you hold.
    SessionViewChanged {
        revision: u64,
    },
    WindowCreated {
        window_id: String,
        label: String,
    },
    WindowClosed {
        window_id: String,
    },
    WindowLabelChanged {
        window_id: String,
        label: String,
    },
    Other {
        name: String,
        payload: Value,
    },
}

/// An event a block sent, in the shape its creator lists for it.
#[derive(Clone, Debug, Deserialize)]
pub struct BlockEvent {
    pub block_id: String,
    #[serde(default)]
    pub creator_name: String,
    pub name: String,
    #[serde(default)]
    pub payload: Value,
}

#[derive(Deserialize)]
struct Envelope {
    r#type: String,
    #[serde(default)]
    payload: Value,
}

fn field<T: serde::de::DeserializeOwned>(payload: &Value, name: &str) -> Option<T> {
    payload.get(name).and_then(|value| T::deserialize(value).ok())
}

impl Event {
    /// Reads an event from the `payload` of an `event` control message.
    /// An event with an unknown name or shape becomes [`Event::Other`].
    pub fn from_value(value: Value) -> Self {
        let Ok(Envelope { r#type, payload }) = serde_json::from_value::<Envelope>(value) else {
            return Self::Other {
                name: String::new(),
                payload: Value::Null,
            };
        };
        let parsed = match r#type.as_str() {
            "session_created" => field(&payload, "session").map(|session| Self::SessionCreated { session }),
            "session_destroyed" => {
                field(&payload, "session_id").map(|session_id| Self::SessionDestroyed { session_id })
            }
            "session_moved" => field(&payload, "session_id").map(|session_id| Self::SessionMoved { session_id }),
            "session_event" => field::<String>(&payload, "session_id").and_then(|session_id| {
                let event = payload.get("event")?.clone();
                Some(Self::Session {
                    session_id,
                    event: SessionEvent::from_value(event),
                })
            }),
            "keymap_changed" => Some(Self::KeymapChanged),
            "hosts_changed" => Some(Self::HostsChanged),
            "client_perform_requested" => PerformRequest::deserialize(&payload).ok().map(Self::PerformRequested),
            "client_prompt_requested" => PromptRequest::deserialize(&payload).ok().map(Self::PromptRequested),
            "client_prompt_ended" => field(&payload, "call_id").map(|call_id| Self::PromptEnded { call_id }),
            _ => None,
        };
        parsed.unwrap_or(Self::Other { name: r#type, payload })
    }
}

impl SessionEvent {
    fn from_value(value: Value) -> Self {
        let Ok(Envelope { r#type, payload }) = serde_json::from_value::<Envelope>(value) else {
            return Self::Other {
                name: String::new(),
                payload: Value::Null,
            };
        };
        let parsed = match r#type.as_str() {
            "active_window_changed" => Some(Self::ActiveWindowChanged {
                window_id: field(&payload, "window_id"),
            }),
            "block_created" => field(&payload, "block_id").map(|block_id| Self::BlockCreated { block_id }),
            "block_closed" => field(&payload, "block_id").map(|block_id| Self::BlockClosed { block_id }),
            "block_event" => BlockEvent::deserialize(&payload).ok().map(Self::Block),
            "block_owner_changed" => field(&payload, "block_id").map(|block_id| Self::BlockOwnerChanged {
                block_id,
                owner: field(&payload, "owner"),
            }),
            "session_label_changed" => field(&payload, "label").map(|label| Self::SessionLabelChanged { label }),
            "session_view_changed" => field(&payload, "revision").map(|revision| Self::SessionViewChanged { revision }),
            "window_created" => field(&payload, "window_id").map(|window_id| Self::WindowCreated {
                window_id,
                label: field(&payload, "label").unwrap_or_default(),
            }),
            "window_closed" => field(&payload, "window_id").map(|window_id| Self::WindowClosed { window_id }),
            "window_label_changed" => field(&payload, "window_id").map(|window_id| Self::WindowLabelChanged {
                window_id,
                label: field(&payload, "label").unwrap_or_default(),
            }),
            _ => None,
        };
        parsed.unwrap_or(Self::Other { name: r#type, payload })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_server_events() {
        let event = Event::from_value(json!({
            "type": "session_created",
            "payload": {"session": {"session_id": "session:1", "label": "work"}}
        }));
        assert!(matches!(event, Event::SessionCreated { session } if session.label == "work"));

        let event = Event::from_value(json!({
            "type": "client_prompt_requested",
            "payload": {
                "call_id": "call:1", "action": "new_branch", "timeout_ms": 300000,
                "prompt": {"kind": "input", "title": "New branch", "value": "feature/"}
            }
        }));
        let Event::PromptRequested(prompt) = event else {
            panic!("expected a prompt");
        };
        assert_eq!(
            (prompt.call_id.as_str(), prompt.action.as_str()),
            ("call:1", "new_branch")
        );
        assert_eq!(prompt.prompt["kind"], "input");

        let event = Event::from_value(json!({"type": "client_prompt_ended", "payload": {"call_id": "call:1"}}));
        assert!(matches!(event, Event::PromptEnded { call_id } if call_id == "call:1"));

        let event = Event::from_value(json!({"type": "from_the_future", "payload": {"x": 1}}));
        assert!(matches!(event, Event::Other { name, .. } if name == "from_the_future"));
    }

    #[test]
    fn reads_session_events() {
        let event = Event::from_value(json!({
            "type": "session_event",
            "payload": {
                "session_id": "session:1",
                "event": {
                    "type": "block_event",
                    "payload": {
                        "block_id": "block:1",
                        "creator_name": "com.superlogical.terminal",
                        "name": "title_changed",
                        "payload": {"title": "vim"}
                    }
                }
            }
        }));
        let Event::Session {
            session_id,
            event: SessionEvent::Block(block),
        } = event
        else {
            panic!("expected a block event");
        };
        assert_eq!(session_id, "session:1");
        assert_eq!(block.name, "title_changed");
        assert_eq!(block.payload["title"], "vim");

        let event = Event::from_value(json!({
            "type": "session_event",
            "payload": {"session_id": "session:1", "event": {"type": "active_window_changed", "payload": {}}}
        }));
        assert!(matches!(
            event,
            Event::Session {
                event: SessionEvent::ActiveWindowChanged { window_id: None },
                ..
            }
        ));
    }
}
