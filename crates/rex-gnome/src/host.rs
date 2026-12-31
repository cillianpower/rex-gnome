//! One Rex server the app is connected to, and what is on it.
//!
//! A host keeps a control connection open, attaches to every session, and
//! mirrors their views and what their terminals report. It tells the app
//! what changed, and the app redraws from the host's state.

use std::cell::{Ref, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::rc::{Rc, Weak};
use std::time::Duration;

use gtk::glib;
use rex_protocol::events::{PerformRequest, PromptRequest};
use rex_protocol::types::{Attached, Bootstrap, SessionEntry, SessionList, SessionView, WindowView};
use rex_protocol::{
    BlockEvent, CallError, ClientInfo, ControlClient, ControlConnection, ControlEvent, Endpoint, Event, SessionEvent,
    TERMINAL_CREATOR,
};
use serde_json::{Value, json};

use crate::actions;
use crate::keymap::Keymap;
use crate::runtime;
use crate::ssh::{self, SshTarget, Tunnel};

const RECONNECT_MIN: Duration = Duration::from_secs(1);
const RECONNECT_MAX: Duration = Duration::from_secs(15);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// What a program in a terminal says it is doing, from OSC 7501.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProgramStatus {
    /// `idle`, `working`, `done`, `blocked`, or `error`.
    pub state: String,
    pub message: String,
    /// The program's name, as it reported it, or empty.
    pub app: String,
    /// A short label for what the status is about, or empty.
    pub title: String,
    /// What a blocked program waits for: `permission`, `question`, or
    /// `auth`. Empty if it didn't say.
    pub kind: String,
    /// How far along the work is, from 0 to 100, if the program said.
    pub progress: Option<u8>,
}

impl ProgramStatus {
    /// How much a status wants the user's attention. Zero for none.
    pub fn urgency(&self) -> u8 {
        match self.state.as_str() {
            "blocked" => 4,
            "error" => 3,
            "done" => 2,
            "working" => 1,
            _ => 0,
        }
    }
}

/// What a terminal block has reported about itself.
#[derive(Clone, Debug, Default)]
pub struct BlockMeta {
    /// The title a program set, or empty.
    pub title: String,
    /// The working directory a program reported, or empty.
    pub pwd: String,
    /// The name of the foreground process, or empty.
    pub process: String,
    /// The program status records, by record ID.
    pub statuses: BTreeMap<String, ProgramStatus>,
}

impl BlockMeta {
    /// The most urgent status among the block's records.
    pub fn status(&self) -> Option<&ProgramStatus> {
        self.statuses
            .values()
            .filter(|status| status.urgency() > 0)
            .max_by_key(|status| status.urgency())
    }

    /// The most urgent status, or one that says the program is idle.
    pub fn status_or_idle(&self) -> Option<&ProgramStatus> {
        self.status()
            .or_else(|| self.statuses.values().find(|status| status.state == "idle"))
    }
}

/// A session and the client's copy of its view.
#[derive(Clone, Debug, Default)]
pub struct Session {
    pub id: String,
    pub label: String,
    pub view: SessionView,
    pub blocks: HashMap<String, BlockMeta>,
}

impl Session {
    pub fn window(&self, window_id: &str) -> Option<&WindowView> {
        self.view.windows.iter().find(|window| window.window_id == window_id)
    }

    pub fn active_window(&self) -> Option<&WindowView> {
        let active = self.view.active_window_id.as_deref()?;
        self.window(active)
    }

    /// Makes a window the active one, as the server said. Returns whether
    /// that is a change. A window that the view doesn't have yet waits for
    /// the view.
    fn show_window(&mut self, window_id: Option<String>) -> bool {
        let known = window_id.as_deref().is_some_and(|id| self.window(id).is_some());
        if !known || self.view.active_window_id == window_id {
            return false;
        }
        self.view.active_window_id = window_id;
        true
    }

    /// The name to show for a window: its label if a person chose one, else
    /// what its focused terminal is running and where.
    pub fn window_title(&self, window: &WindowView) -> String {
        self.window_title_with(window, true)
    }

    /// The name to show for a window. Unless `prefer_generated` is set, a
    /// title that a program in the terminal set comes before the program's
    /// name and directory.
    pub fn window_title_with(&self, window: &WindowView, prefer_generated: bool) -> String {
        if !is_default_window_label(&window.label) {
            return window.label.clone();
        }
        let block_id = window
            .focused_block_id
            .as_deref()
            .or_else(|| window.blocks().next().map(|block| block.block_id.as_str()));
        let Some(meta) = block_id.and_then(|block_id| self.blocks.get(block_id)) else {
            return window.label.clone();
        };
        if !prefer_generated && !meta.title.is_empty() {
            return meta.title.clone();
        }
        match (meta.process.is_empty(), meta.pwd.is_empty()) {
            (false, false) => format!("{} {}", meta.process, display_path(&meta.pwd)),
            (false, true) => meta.process.clone(),
            (true, false) => display_path(&meta.pwd),
            (true, true) if !meta.title.is_empty() => meta.title.clone(),
            (true, true) => window.label.clone(),
        }
    }
}

/// Whether a window's label is the one the server made from its ID, such as
/// `Window 89abcdef`.
fn is_default_window_label(label: &str) -> bool {
    label
        .strip_prefix("Window ")
        .is_some_and(|id| id.len() == 8 && id.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

/// Shortens a working directory for display: without the `file://host`
/// prefix a shell reports, and with the home directory as `~`.
pub fn display_path(pwd: &str) -> String {
    let path = match pwd.strip_prefix("file://") {
        Some(rest) => rest.find('/').map_or("", |slash| &rest[slash..]),
        None => pwd,
    };
    if let Some(home) = glib::home_dir().to_str() {
        if path == home {
            return "~".to_owned();
        }
        if let Some(rest) = path.strip_prefix(home).filter(|rest| rest.starts_with('/')) {
            return format!("~{rest}");
        }
    }
    path.to_owned()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConnectionState {
    Connecting,
    Connected,
    Disconnected(String),
}

/// What changed on a host.
#[derive(Clone, Debug)]
pub enum Change {
    /// The connection state.
    State,
    /// The server found something wrong with the key bindings.
    KeymapProblems,
    /// The list of sessions, their order, or a label.
    Sessions,
    /// A session's view: its windows, layouts, or focus.
    View,
    /// What a block reports about itself.
    Block,
    /// A program rang the bell.
    Bell,
    /// A program copied text with OSC 52. A large copy comes without its
    /// text, which `com.superlogical.terminal.clipboard_read` reads.
    Clipboard {
        session_id: String,
        block_id: String,
        id: u64,
        text: Option<String>,
    },
    /// The user clicked a link in a terminal.
    OpenUrl(String),
    /// A program asked for a desktop notification.
    Notify {
        title: String,
        body: String,
        session_id: String,
        block_id: String,
    },
    /// Another client asked this app to perform an action.
    Perform(PerformRequest),
    /// An action on the server has a question for the person.
    Prompt(PromptRequest),
    /// A prompt this app is showing ended elsewhere.
    PromptEnded(String),
    /// The server's list of other hosts changed.
    Hosts,
    /// The server's key bindings changed.
    Keymap,
}

/// How to reach a host's server.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Address {
    /// A socket on this machine, or an HTTP or HTTPS address.
    Direct(Endpoint),
    /// A host name with no scheme, which stands for several addresses. They
    /// are tried in order until one answers.
    Bare(Vec<Endpoint>),
    /// Another machine, through `ssh`.
    Ssh(SshTarget),
}

impl Address {
    /// Reads an address from a host list: anything `Endpoint` accepts, or
    /// `ssh://[user@]host[:port]`.
    pub fn parse(address: &str) -> Option<Self> {
        if address.trim().starts_with("ssh://") {
            return SshTarget::parse(address).map(Self::Ssh);
        }
        let mut candidates = Endpoint::candidates(address).ok()?;
        if candidates.len() == 1 {
            return candidates.pop().map(Self::Direct);
        }
        Some(Self::Bare(candidates))
    }
}

type Listener = Box<dyn Fn(&Rc<Host>, Change)>;

impl Drop for Host {
    fn drop(&mut self) {
        self.drop_tunnel();
    }
}

pub struct Host {
    /// The name and the icon of the host in its list. Edit Host changes
    /// them, and the connection stays.
    look: RefCell<(String, String)>,
    pub address: Address,
    /// The host's ID in the local server's host list. `None` for the local
    /// server itself.
    pub list_id: Option<String>,
    /// Where the server is reached right now. For an SSH host this is the
    /// local end of the tunnel, which changes with each connection.
    endpoint: RefCell<Option<Endpoint>>,
    /// Which of a bare host name's addresses is in use.
    candidate: std::cell::Cell<usize>,
    tunnel: RefCell<Option<Tunnel>>,
    keymap: RefCell<Rc<Keymap>>,
    /// What the server found wrong with the key bindings, each a sentence
    /// to show.
    keymap_problems: RefCell<Vec<String>>,
    /// Set when the host is removed, to end its connection for good.
    stopped: std::cell::Cell<bool>,
    /// Wakes the connection's loop when the host is removed, so that it
    /// ends at once instead of at the server's next event.
    stop_signal: tokio::sync::Notify,
    info: ClientInfo,
    state: RefCell<ConnectionState>,
    client: RefCell<Option<ControlClient>>,
    client_id: RefCell<Option<String>>,
    sessions: RefCell<Vec<Session>>,
    listener: RefCell<Option<Listener>>,
    this: Weak<Host>,
}

impl Host {
    pub fn new(label: &str, address: Address, list_id: Option<String>, info: ClientInfo) -> Rc<Self> {
        let endpoint = match &address {
            Address::Direct(endpoint) => Some(endpoint.clone()),
            Address::Bare(candidates) => candidates.first().cloned(),
            Address::Ssh(_) => None,
        };
        Rc::new_cyclic(|this| Self {
            look: RefCell::new((label.to_owned(), String::new())),
            address,
            list_id,
            endpoint: RefCell::new(endpoint),
            candidate: std::cell::Cell::new(0),
            tunnel: RefCell::new(None),
            keymap: RefCell::new(Rc::new(Keymap::defaults())),
            keymap_problems: RefCell::default(),
            stopped: std::cell::Cell::new(false),
            stop_signal: tokio::sync::Notify::new(),
            info,
            state: RefCell::new(ConnectionState::Connecting),
            client: RefCell::new(None),
            client_id: RefCell::new(None),
            sessions: RefCell::new(Vec::new()),
            listener: RefCell::new(None),
            this: this.clone(),
        })
    }

    /// The name of the host in its list.
    pub fn label(&self) -> String {
        self.look.borrow().0.clone()
    }

    /// The name of the host's icon in its list, or nothing. Rex for Mac
    /// writes the names of its own symbols there, such as `server.rack`.
    pub fn icon(&self) -> String {
        self.look.borrow().1.clone()
    }

    /// Takes a new name and icon from the list. Says whether either changed.
    pub fn set_look(&self, label: &str, icon: &str) -> bool {
        let mut look = self.look.borrow_mut();
        let changed = look.0 != label || look.1 != icon;
        *look = (label.to_owned(), icon.to_owned());
        changed
    }

    /// What keeps the tunnel of an SSH host open, for tests.
    pub fn tunnel_kind(&self) -> Option<&'static str> {
        self.tunnel.borrow().as_ref().map(Tunnel::kind)
    }

    /// Sets who hears about changes, and starts connecting.
    pub fn start(self: &Rc<Self>, listener: impl Fn(&Rc<Host>, Change) + 'static) {
        self.listener.replace(Some(Box::new(listener)));
        let host = self.clone();
        glib::spawn_future_local(async move { host.run().await });
    }

    /// Whether this is the server on this machine. A listed host is not,
    /// even at a socket path: that can be the near end of an SSH forward.
    pub fn is_local(&self) -> bool {
        self.list_id.is_none() && matches!(&self.address, Address::Direct(endpoint) if endpoint.is_local())
    }

    /// Where the server is reached right now, for data connections.
    pub fn endpoint(&self) -> Option<Endpoint> {
        self.endpoint.borrow().clone()
    }

    /// What each key does on this host: the app's defaults with the
    /// server's configuration file on top.
    pub fn keymap(&self) -> Rc<Keymap> {
        self.keymap.borrow().clone()
    }

    /// What the server found wrong with the key bindings.
    pub fn keymap_problems(&self) -> Vec<String> {
        self.keymap_problems.borrow().clone()
    }

    /// Ends the SSH tunnel, if there is one. The `ssh` process is a Tokio
    /// child, so it is dropped with the network runtime entered.
    fn drop_tunnel(&self) {
        let tunnel = self.tunnel.take();
        runtime::enter(move || drop(tunnel));
    }

    /// Whether the host was stopped, and doesn't connect.
    pub fn is_paused(&self) -> bool {
        self.stopped.get()
    }

    /// Ends the host's connection and stops reconnecting.
    pub fn stop(&self) {
        self.stopped.set(true);
        self.state
            .replace(ConnectionState::Disconnected("Disconnected".to_owned()));
        self.stop_signal.notify_one();
        self.client.replace(None);
        self.drop_tunnel();
        self.sessions.borrow_mut().clear();
    }

    pub fn state(&self) -> ConnectionState {
        self.state.borrow().clone()
    }

    /// The connection for calls, while there is one.
    pub fn client(&self) -> Option<ControlClient> {
        self.client.borrow().clone()
    }

    /// This app's client ID on the host, which names it as a block's owner.
    pub fn client_id(&self) -> Option<String> {
        self.client_id.borrow().clone()
    }

    pub fn sessions(&self) -> Ref<'_, Vec<Session>> {
        self.sessions.borrow()
    }

    pub fn session(&self, session_id: &str) -> Option<Ref<'_, Session>> {
        Ref::filter_map(self.sessions.borrow(), |sessions| {
            sessions.iter().find(|session| session.id == session_id)
        })
        .ok()
    }

    fn emit(&self, change: Change) {
        let Some(host) = self.this.upgrade() else {
            return;
        };
        if let Some(listener) = self.listener.borrow().as_ref() {
            listener(&host, change);
        }
    }

    fn set_state(&self, state: ConnectionState) {
        if self.state.replace(state.clone()) != state {
            self.emit(Change::State);
        }
    }

    /// Makes sure there is an address to connect to. For an SSH host this
    /// opens the tunnel, or reopens it if `ssh` has exited.
    async fn resolve_endpoint(&self) -> Result<Endpoint, String> {
        let target = match &self.address {
            Address::Direct(endpoint) => return Ok(endpoint.clone()),
            Address::Bare(_) => return self.endpoint().ok_or_else(|| "no address".to_owned()),
            Address::Ssh(target) => target.clone(),
        };
        let alive = self.tunnel.borrow_mut().as_mut().is_some_and(Tunnel::is_alive);
        if !alive {
            self.drop_tunnel();
            let tunnel = runtime::spawn(ssh::open(target))
                .await
                .map_err(|error| error.to_string())??;
            self.endpoint.replace(Some(Endpoint::Unix(tunnel.socket.clone())));
            self.tunnel.replace(Some(tunnel));
        }
        self.endpoint().ok_or_else(|| "no address".to_owned())
    }

    /// Moves a bare host name to its next address after one didn't answer.
    /// Returns false when every address was tried, and starts over.
    fn next_candidate(&self) -> bool {
        let Address::Bare(candidates) = &self.address else {
            return false;
        };
        let next = self.candidate.get() + 1;
        let more = next < candidates.len();
        self.candidate.set(if more { next } else { 0 });
        self.endpoint.replace(candidates.get(self.candidate.get()).cloned());
        more
    }

    async fn run(self: Rc<Self>) {
        let mut reconnect_token: Option<String> = None;
        let mut delay = RECONNECT_MIN;
        while !self.stopped.get() {
            self.set_state(ConnectionState::Connecting);
            let reason = match self.resolve_endpoint().await {
                Err(error) => error,
                Ok(endpoint) => {
                    let info = self.info.clone();
                    let token = reconnect_token.clone();
                    let connected = runtime::spawn(async move {
                        // An address that drops packets would otherwise hold
                        // up the addresses after it for minutes.
                        let connect = ControlClient::connect(&endpoint, &info, token.as_deref());
                        tokio::time::timeout(CONNECT_TIMEOUT, connect).await
                    })
                    .await;
                    let reason = match connected {
                        Ok(Ok(Ok(connection))) => {
                            delay = RECONNECT_MIN;
                            if let Some(client) = &connection.welcome.client {
                                reconnect_token = Some(client.reconnect_token.clone());
                            }
                            Ok(self.serve(connection).await)
                        }
                        Ok(Ok(Err(error))) => Err(error.to_string()),
                        Ok(Err(_)) => Err("the server did not answer in time".to_owned()),
                        Err(error) => Err(error.to_string()),
                    };
                    match reason {
                        // A connection that worked and then closed.
                        Ok(reason) => reason,
                        // This address didn't answer. The host name may
                        // have another to try, without a wait.
                        Err(_) if !self.stopped.get() && self.next_candidate() => continue,
                        Err(reason) => reason,
                    }
                }
            };
            if self.stopped.get() {
                break;
            }
            tracing::info!(host = %self.label(), %reason, "disconnected");
            self.client.replace(None);
            self.set_state(ConnectionState::Disconnected(reason));
            glib::timeout_future(delay).await;
            delay = (delay * 2).min(RECONNECT_MAX);
        }
    }

    /// Runs one connection until it closes. Returns why it closed.
    async fn serve(self: &Rc<Self>, mut connection: ControlConnection) -> String {
        let client = connection.client.clone();
        self.client_id
            .replace(connection.welcome.client.as_ref().map(|client| client.id.clone()));

        if let Err(error) = self.bootstrap(&client).await {
            return format!("could not read the server's sessions: {error}");
        }
        self.client.replace(Some(client.clone()));
        self.set_state(ConnectionState::Connected);
        self.emit(Change::Sessions);
        self.emit(Change::Hosts);
        self.load_keymap(&client);

        loop {
            if self.stopped.get() {
                return "removed".to_owned();
            }
            let next = std::pin::pin!(connection.events.recv());
            let stop = std::pin::pin!(self.stop_signal.notified());
            match futures_util::future::select(next, stop).await {
                futures_util::future::Either::Left((event, _)) => match event {
                    Some(ControlEvent::Event { event, .. }) => self.handle_event(&client, event),
                    Some(ControlEvent::Closed { reason, .. }) => return reason,
                    None => return "connection closed".to_owned(),
                },
                futures_util::future::Either::Right(_) => return "removed".to_owned(),
            }
        }
    }

    /// Starts events for the whole server and attaches to every session.
    async fn bootstrap(self: &Rc<Self>, client: &ControlClient) -> Result<(), CallError> {
        let list: SessionList = client.call("session.list", json!({})).await?;
        let ids: Vec<&str> = list
            .sessions
            .iter()
            .map(|session| session.session_id.as_str())
            .collect();
        let bootstrap: Bootstrap = client
            .call(
                "session.bootstrap",
                json!({"event_scope": "all", "attach_session_ids": ids}),
            )
            .await?;

        let mut views: HashMap<String, SessionView> = bootstrap
            .attached_sessions
            .into_iter()
            .map(|attached| (attached.session.session_id, attached.view))
            .collect();
        let mut sessions = Vec::new();
        for entry in bootstrap.attach_all.sessions {
            // A session created between the two calls isn't attached yet.
            let view = match views.remove(&entry.session_id) {
                Some(view) => view,
                None => match client
                    .call::<Attached>("session.attach", json!({"session_id": entry.session_id}))
                    .await
                {
                    Ok(attached) => attached.view,
                    Err(error) => {
                        tracing::warn!(%error, session = %entry.session_id, "could not attach");
                        continue;
                    }
                },
            };
            sessions.push(Session {
                id: entry.session_id,
                label: entry.label,
                view,
                blocks: HashMap::new(),
            });
        }

        let terminals: Vec<(String, String)> = sessions
            .iter()
            .flat_map(|session| {
                session
                    .view
                    .windows
                    .iter()
                    .flat_map(WindowView::blocks)
                    .filter(|block| block.creator_name == TERMINAL_CREATOR)
                    .map(|block| (session.id.clone(), block.block_id.clone()))
            })
            .collect();
        self.sessions.replace(sessions);
        for (session_id, block_id) in terminals {
            self.load_block_meta(client, session_id, block_id);
        }
        Ok(())
    }

    /// Sends the app's actions and default keys, and keeps the bindings the
    /// server resolves them to with its configuration file.
    /// Asks the server for the key bindings again, as after the person
    /// records a shortcut.
    pub fn reload_keymap(self: &Rc<Self>) {
        if let Some(client) = self.client() {
            self.load_keymap(&client);
        }
    }

    fn load_keymap(self: &Rc<Self>, client: &ControlClient) {
        let defaults = actions::default_bindings(crate::settings::Settings::load().super_shortcuts);
        let keymap = client.call::<Value>(
            "client.keymap",
            json!({
                "actions": actions::declarations(),
                "defaults": actions::default_layer(&defaults),
                "overrides": crate::shortcuts::overrides_layer(&crate::shortcuts::load(), &defaults),
                "server_actions": "all",
            }),
        );
        let host = self.clone();
        glib::spawn_future_local(async move {
            match keymap.await {
                Ok(result) => {
                    // The server writes these for the person to read.
                    let problems: Vec<String> = result
                        .get("diagnostics")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                        .filter_map(|diagnostic| {
                            let message = diagnostic.get("message").and_then(Value::as_str)?;
                            Some(match diagnostic.get("source").and_then(Value::as_str) {
                                Some(source) if !source.is_empty() => format!("{source}: {message}"),
                                _ => message.to_owned(),
                            })
                        })
                        .collect();
                    for problem in &problems {
                        tracing::info!(host = %host.label(), %problem, "key binding problem");
                    }
                    host.keymap.replace(Rc::new(Keymap::from_result(&result)));
                    // Say so once, not again each time the keymap loads.
                    let changed = *host.keymap_problems.borrow() != problems;
                    host.keymap_problems.replace(problems);
                    host.emit(Change::Keymap);
                    if changed && !host.keymap_problems.borrow().is_empty() {
                        host.emit(Change::KeymapProblems);
                    }
                }
                Err(error) => tracing::warn!(%error, host = %host.label(), "could not read the key bindings"),
            }
        });
    }

    /// Asks a terminal for what it would otherwise only report on change.
    fn load_block_meta(self: &Rc<Self>, client: &ControlClient, session_id: String, block_id: String) {
        let process =
            client.call_block::<Value>("com.superlogical.terminal.process", &session_id, &block_id, json!({}));
        let pwd = client.call_block::<Value>("com.superlogical.terminal.pwd", &session_id, &block_id, json!({}));
        let title = client.call_block::<Value>("com.superlogical.terminal.title", &session_id, &block_id, json!({}));
        let host = self.clone();
        glib::spawn_future_local(async move {
            let (process, pwd, title) = (process.await, pwd.await, title.await);
            host.update_block(&session_id, &block_id, |meta| {
                if let Ok(process) = &process {
                    meta.process = foreground_name(process);
                }
                if let Ok(pwd) = &pwd {
                    meta.pwd = string_field(pwd, "pwd");
                }
                if let Ok(title) = &title {
                    meta.title = string_field(title, "title");
                }
            });
        });
    }

    fn update_block(&self, session_id: &str, block_id: &str, update: impl FnOnce(&mut BlockMeta)) {
        {
            let mut sessions = self.sessions.borrow_mut();
            let Some(session) = sessions.iter_mut().find(|session| session.id == session_id) else {
                return;
            };
            update(session.blocks.entry(block_id.to_owned()).or_default());
        }
        self.emit(Change::Block);
    }

    fn handle_event(self: &Rc<Self>, client: &ControlClient, event: Event) {
        match event {
            Event::SessionCreated { session } => self.session_created(client, session),
            Event::SessionDestroyed { session_id } => {
                self.sessions.borrow_mut().retain(|session| session.id != session_id);
                self.emit(Change::Sessions);
            }
            Event::SessionMoved { .. } => self.reorder_sessions(client),
            Event::Session { session_id, event } => self.handle_session_event(client, session_id, event),
            Event::PerformRequested(request) => self.emit(Change::Perform(request)),
            Event::PromptRequested(request) => self.emit(Change::Prompt(request)),
            Event::PromptEnded { call_id } => self.emit(Change::PromptEnded(call_id)),
            Event::HostsChanged => self.emit(Change::Hosts),
            Event::KeymapChanged => self.load_keymap(client),
            Event::Other { .. } => {}
        }
    }

    fn session_created(self: &Rc<Self>, client: &ControlClient, entry: SessionEntry) {
        {
            let mut sessions = self.sessions.borrow_mut();
            if sessions.iter().any(|session| session.id == entry.session_id) {
                return;
            }
            sessions.push(Session {
                id: entry.session_id.clone(),
                label: entry.label,
                ..Default::default()
            });
        }
        self.emit(Change::Sessions);

        let attach = client.call::<Attached>("session.attach", json!({"session_id": entry.session_id}));
        let host = self.clone();
        let client = client.clone();
        glib::spawn_future_local(async move {
            match attach.await {
                Ok(attached) => host.apply_view(&client, &entry.session_id, attached.view),
                Err(error) => tracing::warn!(%error, session = %entry.session_id, "could not attach"),
            }
        });
    }

    fn reorder_sessions(self: &Rc<Self>, client: &ControlClient) {
        let list = client.call::<SessionList>("session.list", json!({}));
        let host = self.clone();
        glib::spawn_future_local(async move {
            let Ok(list) = list.await else {
                return;
            };
            let position = |id: &str| {
                list.sessions
                    .iter()
                    .position(|session| session.session_id == id)
                    .unwrap_or(usize::MAX)
            };
            host.sessions.borrow_mut().sort_by_key(|session| position(&session.id));
            host.emit(Change::Sessions);
        });
    }

    /// Replaces a session's view if `view` is newer than the one held.
    fn apply_view(self: &Rc<Self>, client: &ControlClient, session_id: &str, view: SessionView) {
        let new_blocks: Vec<String> = {
            let mut sessions = self.sessions.borrow_mut();
            let Some(session) = sessions.iter_mut().find(|session| session.id == session_id) else {
                return;
            };
            if view.revision < session.view.revision {
                return;
            }
            if !view.label.is_empty() {
                session.label = view.label.clone();
            }
            let present: Vec<&str> = view
                .windows
                .iter()
                .flat_map(WindowView::blocks)
                .map(|block| block.block_id.as_str())
                .collect();
            session
                .blocks
                .retain(|block_id, _| present.contains(&block_id.as_str()));
            let new_blocks = view
                .windows
                .iter()
                .flat_map(WindowView::blocks)
                .filter(|block| block.creator_name == TERMINAL_CREATOR && !session.blocks.contains_key(&block.block_id))
                .map(|block| block.block_id.clone())
                .collect();
            session.view = view;
            new_blocks
        };
        for block_id in new_blocks {
            self.load_block_meta(client, session_id.to_owned(), block_id);
        }
        self.emit(Change::View);
    }

    fn handle_session_event(self: &Rc<Self>, client: &ControlClient, session_id: String, event: SessionEvent) {
        match event {
            SessionEvent::SessionViewChanged { revision } => {
                let current = self.session(&session_id).map(|session| session.view.revision);
                if current.is_none_or(|current| revision <= current) {
                    return;
                }
                let view = client.call::<SessionView>("session.view", json!({"session_id": session_id}));
                let host = self.clone();
                let client = client.clone();
                glib::spawn_future_local(async move {
                    match view.await {
                        Ok(view) => host.apply_view(&client, &session_id, view),
                        // A session can end between its last change and
                        // the request for its view.
                        Err(error) if error.code() == Some("session_not_found") => {}
                        Err(error) => tracing::warn!(%error, session = %session_id, "could not read the view"),
                    }
                });
            }
            SessionEvent::SessionLabelChanged { label } => {
                if let Some(session) = self
                    .sessions
                    .borrow_mut()
                    .iter_mut()
                    .find(|session| session.id == session_id)
                {
                    session.label = label;
                }
                self.emit(Change::Sessions);
            }
            SessionEvent::Block(event) => self.handle_block_event(session_id, event),
            // The view that follows says this too, but it takes another round
            // trip. The server has already named the tab, so show it now.
            SessionEvent::ActiveWindowChanged { window_id } => {
                let changed = self
                    .sessions
                    .borrow_mut()
                    .iter_mut()
                    .find(|session| session.id == session_id)
                    .is_some_and(|session| session.show_window(window_id));
                if changed {
                    self.emit(Change::View);
                }
            }
            // The view change that follows each of these carries the result.
            SessionEvent::BlockCreated { .. }
            | SessionEvent::BlockClosed { .. }
            | SessionEvent::BlockOwnerChanged { .. }
            | SessionEvent::WindowCreated { .. }
            | SessionEvent::WindowClosed { .. }
            | SessionEvent::WindowLabelChanged { .. }
            | SessionEvent::Other { .. } => {}
        }
    }

    fn handle_block_event(&self, session_id: String, event: BlockEvent) {
        let payload = &event.payload;
        match event.name.as_str() {
            "title_changed" => {
                let title = string_field(payload, "title");
                self.update_block(&session_id, &event.block_id, |meta| meta.title = title);
            }
            "pwd_changed" => {
                let pwd = string_field(payload, "pwd");
                self.update_block(&session_id, &event.block_id, |meta| meta.pwd = pwd);
            }
            "process_changed" => {
                let process = foreground_name(payload);
                self.update_block(&session_id, &event.block_id, |meta| meta.process = process);
            }
            "program_status_changed" => {
                let id = string_field(payload, "id");
                let record = payload.get("record").cloned().unwrap_or(Value::Null);
                let status = ProgramStatus {
                    state: string_field(&record, "state"),
                    message: string_field(&record, "msg"),
                    app: string_field(&record, "effective_app"),
                    title: string_field(&record, "title"),
                    kind: string_field(&record, "kind"),
                    progress: record
                        .get("progress")
                        .and_then(Value::as_u64)
                        .map(|progress| progress.min(100) as u8),
                };
                self.update_block(&session_id, &event.block_id, |meta| {
                    meta.statuses.insert(id, status);
                });
            }
            "program_status_removed" => {
                let ids: Vec<String> = payload
                    .get("ids")
                    .and_then(Value::as_array)
                    .map(|ids| ids.iter().filter_map(Value::as_str).map(str::to_owned).collect())
                    .unwrap_or_default();
                self.update_block(&session_id, &event.block_id, |meta| {
                    for id in &ids {
                        meta.statuses.remove(id);
                    }
                });
            }
            "bell" => self.emit(Change::Bell),
            "clipboard_written" => self.emit(Change::Clipboard {
                id: payload.get("id").and_then(Value::as_u64).unwrap_or(0),
                text: payload.get("text").and_then(Value::as_str).map(str::to_owned),
                session_id: session_id.clone(),
                block_id: event.block_id.clone(),
            }),
            "url_clicked" => self.emit(Change::OpenUrl(string_field(payload, "url"))),
            "desktop_notification" => self.emit(Change::Notify {
                title: string_field(payload, "title"),
                body: string_field(payload, "body"),
                session_id: session_id.clone(),
                block_id: event.block_id.clone(),
            }),
            _ => {}
        }
    }
}

fn string_field(value: &Value, name: &str) -> String {
    value.get(name).and_then(Value::as_str).unwrap_or_default().to_owned()
}

/// The name of the foreground process in a `process` result or a
/// `process_changed` event.
fn foreground_name(value: &Value) -> String {
    value
        .get("foreground")
        .map(|foreground| string_field(foreground, "name"))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_default_window_labels() {
        assert!(is_default_window_label("Window 89abcdef"));
        assert!(!is_default_window_label("Window 89abcde"));
        assert!(!is_default_window_label("Window editors!"));
        assert!(!is_default_window_label("editor"));
    }

    #[test]
    fn shortens_paths() {
        assert_eq!(display_path("file://host/usr/share"), "/usr/share");
        assert_eq!(display_path("/usr/share"), "/usr/share");
        let home = glib::home_dir();
        let home = home.to_str().unwrap();
        assert_eq!(display_path(home), "~");
        assert_eq!(display_path(&format!("file://host{home}/code")), "~/code");
        assert_eq!(display_path(&format!("{home}-other")), format!("{home}-other"));
    }

    #[test]
    fn picks_the_most_urgent_status() {
        let mut meta = BlockMeta::default();
        assert!(meta.status().is_none());
        for (id, state) in [("a", "working"), ("b", "blocked"), ("c", "idle")] {
            meta.statuses.insert(
                id.to_owned(),
                ProgramStatus {
                    state: state.to_owned(),
                    ..Default::default()
                },
            );
        }
        assert_eq!(meta.status().unwrap().state, "blocked");
    }

    #[test]
    fn titles_windows() {
        let mut session = Session::default();
        let window: WindowView = serde_json::from_value(json!({
            "window_id": "window:1", "label": "Window 0123abcd", "focused_block_id": "block:1",
            "layers": [{"layer_id": "l", "kind": "tiled", "bounds": [0, 0, 1, 1],
                "layout": {"rect": [0, 0, 1, 1], "block_id": "block:1"},
                "blocks": [{"block_id": "block:1"}]}]
        }))
        .unwrap();
        assert_eq!(session.window_title(&window), "Window 0123abcd");

        session.blocks.insert(
            "block:1".to_owned(),
            BlockMeta {
                process: "fish".to_owned(),
                pwd: "/usr/share".to_owned(),
                ..Default::default()
            },
        );
        assert_eq!(session.window_title(&window), "fish /usr/share");

        let named = WindowView {
            label: "editor".to_owned(),
            ..window
        };
        assert_eq!(session.window_title(&named), "editor");
    }
}
