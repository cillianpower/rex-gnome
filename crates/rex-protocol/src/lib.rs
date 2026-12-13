//! Client for the Rex server API.
//!
//! A Rex server documents its own protocol at `GET /llms.txt`. This crate
//! implements the two WebSocket protocols described there:
//!
//! - [`control`]: one JSON connection (`rex.control.v1`) that carries every
//!   method call and event.
//! - [`data`]: one binary connection per block (`rex.data.terminal.v1`) that
//!   streams a terminal's snapshot and output.
//!
//! The crate has no UI dependencies. It runs on Tokio and can be driven from
//! any executor through the channels and futures it returns.

pub mod control;
pub mod data;
pub mod endpoint;
pub mod events;
pub mod stream;
pub mod types;

mod ws;

pub use control::{CallError, CallFuture, ClientInfo, ControlClient, ControlConnection, ControlEvent, Welcome};
pub use data::{DataEvent, DataStream};
pub use endpoint::Endpoint;
pub use events::{BlockEvent, Event, SessionEvent};

/// The newest control API revision this crate was written against.
pub const API_REVISION: u32 = 31;

/// The oldest control API revision whose message shapes this crate accepts.
pub const API_MIN_REVISION: u32 = 31;

/// The creator name of terminal blocks.
pub const TERMINAL_CREATOR: &str = "com.superlogical.terminal";

/// The flavor that makes a terminal block running the login shell.
pub const TERMINAL_SHELL_FLAVOR: &str = "com.superlogical.terminal.shell";

/// The subprotocol of a terminal's data connection.
pub const TERMINAL_SUBPROTOCOL: &str = "rex.data.terminal.v1";
