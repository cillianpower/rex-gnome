//! Actions that ask the person to choose in the palette: Go to Anything,
//! directories and paths, where a pane goes, hosts, links, and ports.

use std::rc::Rc;
use std::time::{Duration, Instant};

use adw::prelude::*;
use gtk::{gio, glib};
use serde_json::{Value, json};

use crate::app::App;
use crate::cli;
use crate::host::{ConnectionState, Host, display_path};
use crate::links::RexLink;
use crate::palette::Item;
use crate::perform::{ActionError, ActionResult};

/// How long a link to a session waits for the list of hosts to come.
const SESSION_LINK_GRACE: Duration = Duration::from_secs(3);

/// How long a link to a session waits for hosts that are connecting.
const SESSION_LINK_WAIT: Duration = Duration::from_secs(15);

/// What the directory picker does with the path chosen.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PathUse {
    /// Types `cd PATH` and Return.
    ChangeDirectory,
    /// Types the path, quoted for the shell.
    Insert,
}

impl App {
    pub(crate) fn run_pickers(self: &Rc<Self>, name: &str, args: &Value) -> Option<ActionResult> {
        let text = |argument: &str| args.get(argument).and_then(Value::as_str);
        let done = Ok(Value::Null);
        Some(match name {
            "pane.go_to" => {
                self.open_go_to();
                done
            }
            "pane.go_to_directory" => self.open_directory_picker(PathUse::ChangeDirectory, None),
            "pane.insert_path" => self.open_directory_picker(PathUse::Insert, None),
            "pane.insert_file" => self.choose_files(false),
            "pane.insert_photo" => self.choose_files(true),
            "pane.move_to_tab" => self.open_move_to_tab(),
            "pane.move_to_new_tab" => self.move_pane_to_new_tab(),
            "session.new.on_host" => {
                let items: Vec<Item> = self
                    .hosts
                    .borrow()
                    .iter()
                    .filter(|host| host.state() == ConnectionState::Connected)
                    .map(|host| {
                        let weak = Rc::downgrade(self);
                        let host = host.clone();
                        Item::new(host.label.clone(), move || {
                            if let Some(app) = weak.upgrade() {
                                app.new_session(&host, None);
                            }
                        })
                    })
                    .collect();
                self.palette.open("New session on host", items);
                done
            }
            "client.host.switch" => {
                let items: Vec<Item> = self
                    .hosts
                    .borrow()
                    .iter()
                    .map(|host| {
                        let weak = Rc::downgrade(self);
                        let host_for_item = host.clone();
                        Item::new(host.label.clone(), move || {
                            if let Some(app) = weak.upgrade() {
                                app.show_host(&host_for_item);
                            }
                        })
                        .detail(host_state_text(host))
                    })
                    .collect();
                self.palette.open("Switch host", items);
                done
            }
            "client.host.connect" | "client.host.disconnect" => {
                let connect = name == "client.host.connect";
                match text("host") {
                    Some(wanted) => match self.find_host(wanted) {
                        Some(host) => {
                            self.set_host_connected(&host, connect);
                            done
                        }
                        None => Err(ActionError::new(
                            "not_found",
                            format!("There is no host named {wanted}."),
                        )),
                    },
                    None => {
                        let items: Vec<Item> = self
                            .hosts
                            .borrow()
                            .iter()
                            .filter(|host| {
                                (host.state() == ConnectionState::Connected) != connect || host.is_paused() == connect
                            })
                            .map(|host| {
                                let weak = Rc::downgrade(self);
                                let host_for_item = host.clone();
                                Item::new(host.label.clone(), move || {
                                    if let Some(app) = weak.upgrade() {
                                        app.set_host_connected(&host_for_item, connect);
                                    }
                                })
                                .detail(host_state_text(host))
                            })
                            .collect();
                        self.palette
                            .open(if connect { "Connect host" } else { "Disconnect host" }, items);
                        done
                    }
                }
            }
            "client.quick_look" => self.open_links(),
            "client.url.open" => match text("url") {
                Some(url) => {
                    self.open_link(url);
                    done
                }
                None => Err(ActionError::missing("url")),
            },
            "client.host.forward_port" => self.open_forward_port(),
            "client.host.close_port_forward" => {
                self.open_close_port_forward();
                done
            }
            _ => return None,
        })
    }

    fn find_host(&self, wanted: &str) -> Option<Rc<Host>> {
        self.hosts
            .borrow()
            .iter()
            .find(|host| host.label == wanted || host.list_id.as_deref() == Some(wanted))
            .cloned()
    }

    /// Shows a host's first session, or offers to start one.
    pub(crate) fn show_host(self: &Rc<Self>, host: &Rc<Host>) {
        let first = host.sessions().first().map(|session| session.id.clone());
        match first {
            Some(session_id) => self.select(host, &session_id),
            None if host.state() == ConnectionState::Connected => self.new_session(host, None),
            None => self.toast(&format!("{} is not connected.", host.label)),
        }
    }

    /// Opens a `rex://` link: a session, with a tab and a pane of it if the
    /// link names them, or a section of Settings.
    pub(crate) fn open_rex_link(self: &Rc<Self>, url: &str) {
        match RexLink::parse(url) {
            Some(link @ RexLink::Session { .. }) => {
                self.session_link.replace(Some((link, Instant::now())));
                // A host that is still connecting can have the session. So
                // can a host that the list of hosts has yet to name.
                for wait in [SESSION_LINK_GRACE, SESSION_LINK_WAIT] {
                    let weak = Rc::downgrade(self);
                    glib::timeout_add_local_once(wait + Duration::from_millis(50), move || {
                        if let Some(app) = weak.upgrade() {
                            app.follow_session_link();
                        }
                    });
                }
                self.follow_session_link();
            }
            Some(RexLink::Settings(section)) => match section {
                Some(section) => crate::preferences::show_page(self, &section),
                None => crate::preferences::show(self),
            },
            Some(RexLink::Pair) => {
                self.toast("This app can’t pair with a server from a link. Add the host by its address.")
            }
            Some(RexLink::Other) => {}
            None => tracing::warn!(url, "not a rex:// link"),
        }
    }

    /// Shows the session of a link once a host has it. Gives up when every
    /// host has answered and none has it.
    pub(crate) fn follow_session_link(self: &Rc<Self>) {
        let Some((
            RexLink::Session {
                session_id,
                window_id,
                block_id,
            },
            since,
        )) = self.session_link.borrow().clone()
        else {
            return;
        };
        let hosts = self.hosts.borrow().clone();
        let Some(host) = hosts.iter().find(|host| host.session(&session_id).is_some()) else {
            let connecting = hosts.iter().any(|host| host.state() == ConnectionState::Connecting);
            let waited = since.elapsed();
            if waited >= SESSION_LINK_WAIT || (waited >= SESSION_LINK_GRACE && !connecting) {
                self.session_link.replace(None);
                self.toast("No host has the session of that link.");
            }
            return;
        };
        self.session_link.replace(None);
        // A link can be older than the tab or the pane that it names.
        let (has_window, has_block) = host.session(&session_id).map_or((false, false), |session| {
            (
                window_id.as_ref().is_some_and(|id| session.window(id).is_some()),
                block_id.as_ref().is_some_and(|id| session.blocks.contains_key(id)),
            )
        });
        self.select(host, &session_id);
        if let Some(window_id) = window_id.filter(|_| has_window) {
            self.focus_tab(&window_id);
        }
        if let Some(block_id) = block_id.filter(|_| has_block) {
            self.focus_block(&block_id);
        }
    }

    /// Opens a link from a terminal. A web address opens at once, and so
    /// does a `rex://` link, which this app opens itself. A link that
    /// starts another app, such as an `ssh://` link, opens as the settings
    /// say: after asking, always, or never.
    pub(crate) fn open_link(self: &Rc<Self>, url: &str) {
        let scheme = url
            .split_once(':')
            .map_or("", |(scheme, _)| scheme)
            .to_ascii_lowercase();
        if scheme == "rex" {
            self.open_rex_link(url);
            return;
        }
        if matches!(scheme.as_str(), "http" | "https" | "") {
            self.open_url(url);
            return;
        }
        let policy = self.settings.borrow().custom_schemes.clone();
        match policy.as_str() {
            "always" => self.open_url(url),
            "never" => self.toast(&format!("Links that open apps are off, so {scheme}: links don’t open.")),
            _ => {
                let dialog = adw::AlertDialog::new(
                    Some("Open This Link in Another App?"),
                    Some(&format!("A program in the terminal gave this link:\n\n{url}")),
                );
                dialog.add_responses(&[("cancel", "Cancel"), ("always", "Always Open"), ("open", "Open")]);
                dialog.set_response_appearance("open", adw::ResponseAppearance::Suggested);
                dialog.set_default_response(Some("open"));
                dialog.set_close_response("cancel");
                let weak = Rc::downgrade(self);
                let url = url.to_owned();
                dialog.connect_response(None, move |_, response| {
                    let Some(app) = weak.upgrade() else {
                        return;
                    };
                    if response == "always" {
                        crate::preferences::change(&app, |settings| settings.custom_schemes = "always".to_owned());
                    }
                    if response != "cancel" {
                        app.open_url(&url);
                    }
                });
                dialog.present(Some(&self.window));
            }
        }
    }

    pub(crate) fn open_url(&self, url: &str) {
        self.opened_links.borrow_mut().push(url.to_owned());
        // Tests ask for no real app to be started.
        if std::env::var_os("REX_GNOME_NO_LAUNCH").is_some() {
            return;
        }
        gtk::UriLauncher::new(url).launch(Some(&self.window), gio::Cancellable::NONE, |result| {
            if let Err(error) = result {
                tracing::warn!(%error, "could not open a link");
            }
        });
    }

    /// Go to Anything: every session, tab, and pane on every host.
    fn open_go_to(self: &Rc<Self>) {
        let mut items = Vec::new();
        for host in self.hosts.borrow().iter() {
            for session in host.sessions().iter() {
                let weak = Rc::downgrade(self);
                let host_for_item = host.clone();
                let session_id = session.id.clone();
                items.push(
                    Item::new(session.label.clone(), move || {
                        if let Some(app) = weak.upgrade() {
                            app.select(&host_for_item, &session_id);
                        }
                    })
                    .detail(host.label.clone())
                    .group("Sessions"),
                );
            }
        }
        for (host, session_id, session_label, window_id, title) in self.all_tabs() {
            items.push(
                self.tab_item(&host, &session_id, &window_id, &title)
                    .detail(session_label)
                    .group("Tabs"),
            );
        }
        for host in self.hosts.borrow().iter() {
            for session in host.sessions().iter() {
                for window in &session.view.windows {
                    for block in window.blocks() {
                        let meta = session.blocks.get(&block.block_id);
                        let process = meta.map(|meta| meta.process.clone()).unwrap_or_default();
                        let title = [block.label.as_str(), process.as_str()]
                            .into_iter()
                            .find(|text| !text.is_empty())
                            .unwrap_or("shell")
                            .to_owned();
                        let path = meta.map(|meta| display_path(&meta.pwd)).unwrap_or_default();
                        let weak = Rc::downgrade(self);
                        let host_for_item = host.clone();
                        let session_id = session.id.clone();
                        let block_id = block.block_id.clone();
                        items.push(
                            Item::new(title, move || {
                                let Some(app) = weak.upgrade() else {
                                    return;
                                };
                                app.select(&host_for_item, &session_id);
                                if let Some(client) = host_for_item.client() {
                                    app.send(
                                        &client,
                                        "session.focus_block",
                                        json!({"session_id": session_id, "block_id": block_id}),
                                    );
                                }
                            })
                            .detail(format!("{} · {}", session.window_title(window), path))
                            .group("Panes"),
                        );
                    }
                }
            }
        }
        self.palette.open("Search sessions, tabs, and panes", items);
    }

    /// The focused terminal, for the pickers that work on it.
    fn focused_terminal(&self) -> Result<(Rc<Host>, String, String), ActionError> {
        let (host, session_id) = self
            .selected()
            .ok_or_else(|| ActionError::new("conflict", "No session is selected."))?;
        let pane = self
            .keyboard_pane()
            .ok_or_else(|| ActionError::new("conflict", "No pane has the focus."))?;
        Ok((host, session_id, pane.block_id.clone()))
    }

    /// Lists a directory of the focused terminal's machine in the palette.
    /// Choosing a directory goes into it. `path` is where to start: the
    /// terminal's working directory when `None`.
    fn open_directory_picker(self: &Rc<Self>, use_: PathUse, path: Option<String>) -> ActionResult {
        let (host, session_id, block_id) = self.focused_terminal()?;
        let client = host
            .client()
            .ok_or_else(|| ActionError::new("conflict", "The host is not connected."))?;
        // The listing the picker opens with, before any directory is
        // chosen in it.
        let first = path.is_none();
        let call = client.call_block::<Value>(
            "com.superlogical.terminal.list_dir",
            &session_id,
            &block_id,
            json!({"path": path.unwrap_or_default(), "files": use_ == PathUse::Insert, "limit": 2000}),
        );
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = call.await;
            let Some(app) = weak.upgrade() else {
                return;
            };
            let listing = match result {
                Ok(listing) => listing,
                Err(error) => {
                    app.toast(&format!("Couldn’t list the directory: {error}"));
                    return;
                }
            };
            app.show_directory(use_, &session_id, &block_id, &listing, first);
        });
        Ok(Value::Null)
    }

    /// The paths that Insert Path typed before on the selected host, the
    /// newest first.
    fn recent_paths(&self) -> Vec<String> {
        let Some((host, _)) = self.selected() else {
            return Vec::new();
        };
        recent_paths_file()
            .get(&host.label)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect()
    }

    /// Notes a path that Insert Path typed, for the host's recent paths.
    fn remember_path(&self, path: &str) {
        const MOST: usize = 8;
        let Some((host, _)) = self.selected() else {
            return;
        };
        let mut paths = self.recent_paths();
        paths.retain(|other| other != path);
        paths.insert(0, path.to_owned());
        paths.truncate(MOST);
        let mut all = recent_paths_file();
        all[host.label.as_str()] = json!(paths);
        let file = glib::user_config_dir().join("rex-gnome/recent-paths.json");
        if let Some(directory) = file.parent() {
            let _ = std::fs::create_dir_all(directory);
        }
        if let Err(error) = std::fs::write(&file, all.to_string()) {
            tracing::warn!(%error, "could not save the recent paths");
        }
    }

    fn show_directory(self: &Rc<Self>, use_: PathUse, session_id: &str, block_id: &str, listing: &Value, first: bool) {
        let directory = listing.get("path").and_then(Value::as_str).unwrap_or("/").to_owned();
        let home = listing
            .get("home")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let shown = |path: &str| -> String {
            match path.strip_prefix(&home) {
                Some(rest) if !home.is_empty() && (rest.is_empty() || rest.starts_with('/')) => format!("~{rest}"),
                _ => path.to_owned(),
            }
        };
        let mut entries: Vec<(String, bool)> = listing
            .get("entries")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                let name = entry.get("name")?.as_str()?.to_owned();
                let file = entry.get("file").and_then(Value::as_bool).unwrap_or(false);
                Some((name, file))
            })
            .collect();
        // Directories first, hidden ones last, each by name.
        entries.sort_by(|a, b| {
            (a.1, a.0.starts_with('.'), a.0.to_lowercase()).cmp(&(b.1, b.0.starts_with('.'), b.0.to_lowercase()))
        });

        let mut items = Vec::new();
        // The paths chosen before come first, at the first listing.
        if use_ == PathUse::Insert && first && self.settings.borrow().recent_paths {
            for path in self.recent_paths() {
                items.push(
                    self.path_item(use_, session_id, block_id, &shown(&path), &path, false)
                        .group("Recent"),
                );
            }
        }
        let has_recent = !items.is_empty();
        let here_title = match use_ {
            PathUse::ChangeDirectory => format!("Go to {}", shown(&directory)),
            PathUse::Insert => format!("Insert {}", shown(&directory)),
        };
        items.push(self.path_item(use_, session_id, block_id, &here_title, &directory, false));
        if directory != "/" {
            let parent = std::path::Path::new(&directory)
                .parent()
                .map_or_else(|| "/".to_owned(), |parent| parent.to_string_lossy().into_owned());
            items.push(self.path_item(use_, session_id, block_id, "..", &parent, true));
        }
        for (name, file) in entries {
            let path = if directory.ends_with('/') {
                format!("{directory}{name}")
            } else {
                format!("{directory}/{name}")
            };
            let title = if file { name.clone() } else { format!("{name}/") };
            items.push(self.path_item(use_, session_id, block_id, &title, &path, !file));
        }
        if has_recent {
            for item in items.iter_mut().filter(|item| item.group.is_empty()) {
                item.group = "Here".to_owned();
            }
        }
        let heading = match use_ {
            PathUse::ChangeDirectory => "Go to directory",
            PathUse::Insert => "Insert path",
        };
        self.palette.open(heading, items);
        self.palette.set_heading(&shown(&directory));
    }

    /// A row of the directory picker. A directory row goes into it, and any
    /// other row uses its path.
    fn path_item(
        self: &Rc<Self>,
        use_: PathUse,
        session_id: &str,
        block_id: &str,
        title: &str,
        path: &str,
        descend: bool,
    ) -> Item {
        let weak = Rc::downgrade(self);
        let path = path.to_owned();
        let session_id = session_id.to_owned();
        let block_id = block_id.to_owned();
        Item::new(title.to_owned(), move || {
            let Some(app) = weak.upgrade() else {
                return;
            };
            if descend {
                // Open the next listing once this palette has closed.
                let path = path.clone();
                glib::idle_add_local_once(move || {
                    if let Err(error) = app.open_directory_picker(use_, Some(path)) {
                        app.toast(&error.message);
                    }
                });
                return;
            }
            let text = match use_ {
                PathUse::ChangeDirectory => format!("cd {}\r", cli::shell_quote(&path)),
                PathUse::Insert => format!("{} ", cli::shell_quote(&path)),
            };
            if use_ == PathUse::Insert {
                app.remember_path(&path);
            }
            app.type_into(&session_id, &block_id, &text);
        })
    }

    /// Lists the ports this window forwards, to stop one.
    fn open_close_port_forward(self: &Rc<Self>) {
        let items: Vec<Item> = self
            .forwards
            .borrow()
            .iter()
            .map(|(label, _)| {
                let weak = Rc::downgrade(self);
                let label = label.clone();
                Item::new(label.clone(), move || {
                    if let Some(app) = weak.upgrade() {
                        let stopped: Vec<_> = {
                            let mut forwards = app.forwards.borrow_mut();
                            let (stopped, kept) = forwards.drain(..).partition(|(known, _)| *known == label);
                            *forwards = kept;
                            stopped
                        };
                        // The `rex` processes are Tokio children.
                        crate::runtime::enter(move || drop(stopped));
                        app.toast(&format!("Stopped {label}"));
                    }
                })
            })
            .collect();
        if items.is_empty() {
            self.toast("No port is forwarded.");
            return;
        }
        self.palette.open("Close port forward", items);
    }

    /// Types text into a terminal as if the person had typed it.
    pub(crate) fn type_into(self: &Rc<Self>, session_id: &str, block_id: &str, text: &str) {
        let Some((client, _)) = self.target() else {
            return;
        };
        let call = client.call_block::<Value>(
            "com.superlogical.terminal.write",
            session_id,
            block_id,
            json!({"data": text}),
        );
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            if let Err(error) = call.await
                && let Some(app) = weak.upgrade()
            {
                app.toast(&format!("Couldn’t type into the pane: {error}"));
            }
        });
    }

    /// Asks for files and types their paths into the focused terminal. On
    /// another machine, the files are copied to its temporary directory
    /// first, with `rex cp`.
    fn choose_files(self: &Rc<Self>, images: bool) -> ActionResult {
        let (host, session_id, block_id) = self.focused_terminal()?;
        let dialog = gtk::FileDialog::new();
        dialog.set_title(if images { "Insert Photo" } else { "Insert File" });
        if images {
            let filter = gtk::FileFilter::new();
            filter.set_name(Some("Images"));
            filter.add_mime_type("image/*");
            let filters = gio::ListStore::new::<gtk::FileFilter>();
            filters.append(&filter);
            dialog.set_filters(Some(&filters));
        }
        let weak = Rc::downgrade(self);
        dialog.open_multiple(Some(&self.window), gio::Cancellable::NONE, move |result| {
            let Some(app) = weak.upgrade() else {
                return;
            };
            let Ok(files) = result else {
                return;
            };
            let paths: Vec<std::path::PathBuf> = (0..files.n_items())
                .filter_map(|index| files.item(index).and_downcast::<gio::File>())
                .filter_map(|file| file.path())
                .collect();
            app.insert_files(&host, &session_id, &block_id, paths);
        });
        Ok(Value::Null)
    }

    /// Types the paths of files into a terminal. For a terminal on another
    /// machine, the files are copied there first.
    pub(crate) fn insert_files(
        self: &Rc<Self>,
        host: &Rc<Host>,
        session_id: &str,
        block_id: &str,
        paths: Vec<std::path::PathBuf>,
    ) {
        if paths.is_empty() {
            return;
        }
        if host.is_local() {
            let text: Vec<String> = paths
                .iter()
                .map(|path| cli::shell_quote(&path.to_string_lossy()))
                .collect();
            self.type_into(session_id, block_id, &format!("{} ", text.join(" ")));
        } else {
            self.copy_to_host(host, session_id, block_id, paths);
        }
    }

    /// Copies files to a host's temporary directory and types their paths
    /// there.
    fn copy_to_host(
        self: &Rc<Self>,
        host: &Rc<Host>,
        session_id: &str,
        block_id: &str,
        paths: Vec<std::path::PathBuf>,
    ) {
        // `rex cp` doesn't make a missing folder, so each file goes to a
        // new name of its own in /tmp.
        let batch = glib::uuid_string_random();
        let mut commands = Vec::new();
        let mut remote = Vec::new();
        for path in &paths {
            let Some(name) = path.file_name() else {
                continue;
            };
            let Some(mut command) = cli::command_for(host) else {
                self.toast("Copying files needs the rex command on this computer.");
                return;
            };
            let target = format!("/tmp/rex-gnome-{batch}-{}", name.to_string_lossy());
            command.arg("cp").arg(path).arg(format!(":{target}"));
            commands.push(command);
            remote.push(cli::shell_quote(&target));
        }
        self.toast("Copying…");
        let weak = Rc::downgrade(self);
        let session_id = session_id.to_owned();
        let block_id = block_id.to_owned();
        let task = crate::runtime::spawn(async move {
            let mut last = None;
            for mut command in commands {
                let output = command.output().await?;
                let failed = !output.status.success();
                last = Some(output);
                if failed {
                    break;
                }
            }
            last.ok_or_else(|| std::io::Error::other("no files to copy"))
        });
        glib::spawn_future_local(async move {
            let output = task.await;
            let Some(app) = weak.upgrade() else {
                return;
            };
            match output {
                Ok(Ok(output)) if output.status.success() => {
                    app.type_into(&session_id, &block_id, &format!("{} ", remote.join(" ")));
                }
                Ok(Ok(output)) => app.toast(&format!(
                    "Couldn’t copy the files: {}",
                    String::from_utf8_lossy(&output.stderr).trim()
                )),
                Ok(Err(error)) => app.toast(&format!("Couldn’t copy the files: {error}")),
                Err(error) => app.toast(&format!("Couldn’t copy the files: {error}")),
            }
        });
    }

    fn open_move_to_tab(self: &Rc<Self>) -> ActionResult {
        let (host, session_id) = self
            .selected()
            .ok_or_else(|| ActionError::new("conflict", "No session is selected."))?;
        let (block_id, current, others) = {
            let session = host
                .session(&session_id)
                .ok_or_else(|| ActionError::new("conflict", "The session is not ready."))?;
            let window = session
                .active_window()
                .ok_or_else(|| ActionError::new("conflict", "The session has no tabs."))?;
            let block_id = window
                .focused_block_id
                .clone()
                .ok_or_else(|| ActionError::new("conflict", "No pane has the focus."))?;
            let others: Vec<(String, String, Option<String>)> = session
                .view
                .windows
                .iter()
                .filter(|other| other.window_id != window.window_id)
                .map(|other| {
                    let anchor = other
                        .tiled_layer()
                        .and_then(|layer| layer.layout.as_ref())
                        .and_then(|layout| layout.last_block())
                        .map(str::to_owned);
                    (other.window_id.clone(), session.window_title(other), anchor)
                })
                .collect();
            (block_id, window.window_id.clone(), others)
        };
        let _ = current;
        let mut items = vec![{
            let weak = Rc::downgrade(self);
            Item::new("New Tab", move || {
                if let Some(app) = weak.upgrade()
                    && let Err(error) = app.move_pane_to_new_tab()
                {
                    app.toast(&error.message);
                }
            })
        }];
        for (window_id, title, anchor) in others {
            let Some(anchor) = anchor else { continue };
            let weak = Rc::downgrade(self);
            let session_id = session_id.clone();
            let block_id = block_id.clone();
            let host = host.clone();
            items.push(Item::new(title, move || {
                let (Some(app), Some(client)) = (weak.upgrade(), host.client()) else {
                    return;
                };
                app.send(
                    &client,
                    "session.move_block",
                    json!({"session_id": session_id, "block_id": block_id, "anchor_block_id": anchor}),
                );
                app.focus_tab(&window_id);
            }));
        }
        self.palette.open("Move pane to tab", items);
        Ok(Value::Null)
    }

    /// Moves the focused pane into a tab of its own: makes the tab with a
    /// stand-in terminal, moves the pane beside it, and closes the stand-in.
    pub(crate) fn move_pane_to_new_tab(self: &Rc<Self>) -> ActionResult {
        let (host, session_id) = self
            .selected()
            .ok_or_else(|| ActionError::new("conflict", "No session is selected."))?;
        let block_id = host
            .session(&session_id)
            .and_then(|session| session.active_window()?.focused_block_id.clone())
            .ok_or_else(|| ActionError::new("conflict", "No pane has the focus."))?;
        let client = host
            .client()
            .ok_or_else(|| ActionError::new("conflict", "The host is not connected."))?;
        let call = client.request(
            "session.new_window",
            json!({"session_id": session_id, "layout": self.new_block_layout(), "focus": true}),
        );
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = call.await;
            let Some(app) = weak.upgrade() else {
                return;
            };
            let stand_in = match result {
                Ok(response) => response
                    .payload
                    .get("block_ids")
                    .and_then(Value::as_array)
                    .and_then(|ids| ids.first())
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                Err(error) => {
                    app.toast(&format!("Couldn’t make the tab: {error}"));
                    return;
                }
            };
            let Some(stand_in) = stand_in else {
                return;
            };
            // Both run in order on this connection.
            app.send(
                &client,
                "session.move_block",
                json!({"session_id": session_id, "block_id": block_id, "anchor_block_id": stand_in}),
            );
            app.send(
                &client,
                "block.close",
                json!({"session_id": session_id, "block_id": stand_in}),
            );
        });
        Ok(Value::Null)
    }

    /// Quick Look: the links on the focused pane's screen, to open.
    fn open_links(self: &Rc<Self>) -> ActionResult {
        let pane = self
            .focused_pane()
            .ok_or_else(|| ActionError::new("conflict", "No pane has the focus."))?;
        let links = pane.terminal.visible_links();
        if links.is_empty() {
            return Err(ActionError::new("not_found", "There are no links on the screen."));
        }
        let items: Vec<Item> = links
            .into_iter()
            .map(|link| {
                let weak = Rc::downgrade(self);
                Item::new(link.clone(), move || {
                    if let Some(app) = weak.upgrade() {
                        app.open_url(&link);
                    }
                })
            })
            .collect();
        self.palette.open("Open a link", items);
        Ok(Value::Null)
    }

    /// Forward Port: the ports the session's programs listen on, or any
    /// port or URL typed in. The `rex` command line does the forwarding
    /// and opens the result.
    fn open_forward_port(self: &Rc<Self>) -> ActionResult {
        let (host, session_id) = self
            .selected()
            .ok_or_else(|| ActionError::new("conflict", "No session is selected."))?;
        if cli::rex_binary().is_none() {
            return Err(ActionError::new(
                "not_supported",
                "Forwarding ports needs the rex command on this computer.",
            ));
        }
        let client = host
            .client()
            .ok_or_else(|| ActionError::new("conflict", "The host is not connected."))?;
        let blocks: Vec<String> = host
            .session(&session_id)
            .map(|session| {
                session
                    .view
                    .windows
                    .iter()
                    .flat_map(|window| window.blocks().map(|block| block.block_id.clone()).collect::<Vec<_>>())
                    .collect()
            })
            .unwrap_or_default();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let mut ports: Vec<(u64, String)> = Vec::new();
            for block_id in blocks {
                let Ok(reply) = client
                    .call_block::<Value>("com.superlogical.terminal.ports", &session_id, &block_id, json!({}))
                    .await
                else {
                    continue;
                };
                let names: std::collections::HashMap<u64, String> = reply
                    .get("processes")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|process| {
                        Some((process.get("pid")?.as_u64()?, process.get("name")?.as_str()?.to_owned()))
                    })
                    .collect();
                for port in reply.get("ports").and_then(Value::as_array).into_iter().flatten() {
                    let Some(number) = port.get("port").and_then(Value::as_u64) else {
                        continue;
                    };
                    let process = port
                        .get("pid")
                        .and_then(Value::as_u64)
                        .and_then(|pid| names.get(&pid).cloned())
                        .unwrap_or_default();
                    if !ports.iter().any(|(known, _)| *known == number) {
                        ports.push((number, process));
                    }
                }
            }
            let Some(app) = weak.upgrade() else {
                return;
            };
            let mut items: Vec<Item> = ports
                .into_iter()
                .map(|(port, process)| {
                    let weak = Rc::downgrade(&app);
                    let host = host.clone();
                    let session_id = session_id.clone();
                    Item::new(format!("Port {port}"), move || {
                        if let Some(app) = weak.upgrade() {
                            app.forward(&host, &session_id, &port.to_string());
                        }
                    })
                    .detail(process)
                })
                .collect();
            for (label, _) in app.forwards.borrow().iter() {
                let weak = Rc::downgrade(&app);
                let label = label.clone();
                items.push(
                    Item::new(format!("Stop {label}"), move || {
                        if let Some(app) = weak.upgrade() {
                            app.forwards.borrow_mut().retain(|(known, _)| *known != label);
                            app.toast(&format!("Stopped {label}"));
                        }
                    })
                    .group("Forwarding"),
                );
            }
            let weak = Rc::downgrade(&app);
            app.palette
                .open_with_create("Port, host:port, or URL", items, "Forward", move |target| {
                    if let Some(app) = weak.upgrade() {
                        app.forward(&host, &session_id, target.trim());
                    }
                });
        });
        Ok(Value::Null)
    }

    /// Forwards a local port to a target the host can reach, and opens it.
    fn forward(self: &Rc<Self>, host: &Rc<Host>, session_id: &str, target: &str) {
        if target.is_empty() {
            return;
        }
        let Some(mut command) = cli::command_for(host) else {
            self.toast("Forwarding ports needs the rex command on this computer.");
            return;
        };
        command
            .args(["forward", "open", "--session", session_id, target])
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let child = crate::runtime::enter(|| command.spawn());
        let mut child = match child {
            Ok(child) => child,
            Err(error) => {
                self.toast(&format!("Couldn’t forward {target}: {error}"));
                return;
            }
        };
        let stdout = child.stdout.take();
        let label = format!("{target} on {}", host.label);
        self.forwards.borrow_mut().push((label.clone(), child));
        let weak = Rc::downgrade(self);
        let task = crate::runtime::spawn(async move {
            use tokio::io::AsyncBufReadExt;
            let stdout = stdout?;
            let mut lines = tokio::io::BufReader::new(stdout).lines();
            lines.next_line().await.ok().flatten()
        });
        glib::spawn_future_local(async move {
            let url = task.await.ok().flatten();
            let Some(app) = weak.upgrade() else {
                return;
            };
            match url {
                Some(url) => app.toast(&format!("Forwarding {label} at {url}")),
                None => {
                    app.forwards.borrow_mut().retain(|(known, _)| *known != label);
                    app.toast(&format!("Couldn’t forward {label}"));
                }
            }
        });
    }
}

fn host_state_text(host: &Host) -> String {
    if host.is_paused() {
        return "Disconnected".to_owned();
    }
    match host.state() {
        ConnectionState::Connected => "Connected".to_owned(),
        ConnectionState::Connecting => "Connecting…".to_owned(),
        ConnectionState::Disconnected(_) => "Offline".to_owned(),
    }
}

/// The recent paths of every host, by the host's label.
fn recent_paths_file() -> Value {
    std::fs::read_to_string(glib::user_config_dir().join("rex-gnome/recent-paths.json"))
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}))
}
