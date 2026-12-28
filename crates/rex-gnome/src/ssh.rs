//! Reaches a Rex server on another machine through the user's own `ssh`.
//!
//! A server listens on a Unix socket on its machine. `ssh -L` forwards a
//! socket on this machine to it, and the app then talks to the local socket
//! as it does to a local server. The user's keys, agent, `ssh_config`, and
//! `known_hosts` all apply, because `ssh` itself makes the connection.
//!
//! With `rex` on this machine, its helper for apps opens the tunnel, as in
//! Rex for Mac. See `ssh_helper`. Without it, or with a `rex` whose helper
//! the app can't talk to, the app runs `ssh` itself, in the way below.
//!
//! `ssh` has no terminal to ask on for a password, a passphrase, or a new
//! host key. It asks through the app, which is its askpass program.

use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::Duration;

use tokio::io::AsyncReadExt;
use tokio::process::{Child, Command};

/// How long to wait for the forwarded socket to appear.
const FORWARD_TIMEOUT: Duration = Duration::from_secs(20);

/// Finds `rex` on the other machine and asks it where the server listens.
/// A non-interactive shell often has a short PATH, so the usual install
/// locations are tried too. `whoami_command` wraps this in single quotes, so
/// it must have no single quote and no backslash of its own.
const WHOAMI_SCRIPT: &str = r#"for rex in rex "$HOME/.local/bin/rex" /usr/local/bin/rex /opt/homebrew/bin/rex "/Applications/Rex.app/Contents/Helpers/Rex Server.rex/Contents/MacOS/rex"; do if command -v "$rex" >/dev/null 2>&1; then exec "$rex" whoami --json; fi; done; echo "rex not found on the host" >&2; exit 127"#;

/// The command that runs `WHOAMI_SCRIPT` on the other machine. `ssh` gives
/// its command to the login shell of the account there, which need not be a
/// POSIX shell: fish takes `for … do` for an error. So the command names
/// `sh` to run the script. Single quotes mean the same to sh, fish, and csh.
fn whoami_command() -> String {
    format!("sh -c '{WHOAMI_SCRIPT}'")
}

/// Where `ssh` should log in, from an `ssh://` address.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SshTarget {
    /// The host, with the user in front if the address named one.
    pub destination: String,
    pub port: Option<u16>,
}

impl SshTarget {
    /// Parses `ssh://[user@]host[:port]`.
    pub fn parse(address: &str) -> Option<Self> {
        let rest = address.trim().strip_prefix("ssh://")?.trim_end_matches('/');
        let (destination, port) = match rest.rsplit_once(':') {
            // A bracketed IPv6 address has colons of its own.
            Some((host, port)) if !port.contains(']') => (host, Some(port.parse::<u16>().ok()?)),
            _ => (rest, None),
        };
        // A name that starts with a dash would be read as an option.
        if destination.is_empty() || destination.starts_with('-') || destination.contains(char::is_whitespace) {
            return None;
        }
        Some(Self {
            destination: destination.to_owned(),
            port,
        })
    }
}

impl SshTarget {
    /// The address again, as `ssh://[user@]host[:port]`.
    pub fn address(&self) -> String {
        match self.port {
            Some(port) => format!("ssh://{}:{port}", self.destination),
            None => format!("ssh://{}", self.destination),
        }
    }
}

/// A forwarded socket. Dropping it ends the process that keeps it open.
pub struct Tunnel {
    /// The socket on this machine that reaches the server.
    pub socket: PathBuf,
    link: Link,
}

/// What keeps a tunnel open.
enum Link {
    /// The helper of `rex`, which also owns the socket.
    Helper(crate::ssh_helper::Helper),
    /// The app's own `ssh`.
    Ssh(Child),
}

impl Tunnel {
    /// What keeps the tunnel open: `helper` for the helper of `rex`, or
    /// `ssh` for the app's own. For tests.
    pub fn kind(&self) -> &'static str {
        match self.link {
            Link::Helper(_) => "helper",
            Link::Ssh(_) => "ssh",
        }
    }

    /// Whether the process that keeps the tunnel open is still running.
    pub fn is_alive(&mut self) -> bool {
        let child = match &mut self.link {
            Link::Helper(helper) => &mut helper.child,
            Link::Ssh(child) => child,
        };
        matches!(child.try_wait(), Ok(None))
    }
}

impl Drop for Tunnel {
    fn drop(&mut self) {
        if matches!(self.link, Link::Ssh(_)) {
            let _ = std::fs::remove_file(&self.socket);
        }
    }
}

/// The socket of the agent that `ssh` asks for keys, when the settings name
/// one. Otherwise `ssh` uses the desktop's agent.
static AGENT_SOCKET: Mutex<Option<String>> = Mutex::new(None);

/// Sets the agent that `ssh` asks for keys. `None` is the desktop's own.
pub fn set_agent_socket(socket: Option<String>) {
    if let Ok(mut current) = AGENT_SOCKET.lock() {
        *current = socket;
    }
}

fn ssh_command(target: &SshTarget) -> Command {
    // Tests point this at a wrapper that adds their own configuration.
    let program = std::env::var("REX_GNOME_SSH").unwrap_or_else(|_| "ssh".to_owned());
    let mut command = Command::new(program);
    if let Ok(socket) = AGENT_SOCKET.lock()
        && let Some(socket) = socket.as_deref()
    {
        command.env("SSH_AUTH_SOCK", socket);
    }
    command.arg("-T").args(["-o", "ConnectTimeout=10"]);
    // ssh has no terminal to ask on, so it asks through this app: a
    // passphrase, a password, or whether to trust a new host key.
    match std::env::current_exe() {
        Ok(program) => {
            command
                .env("SSH_ASKPASS", program)
                .env("SSH_ASKPASS_REQUIRE", "force")
                .env(crate::askpass::ASKPASS_ENV, "1");
        }
        Err(_) => {
            command.args(["-o", "BatchMode=yes"]);
        }
    }
    if let Some(port) = target.port {
        command.arg("-p").arg(port.to_string());
    }
    command.stdin(Stdio::null()).kill_on_drop(true);
    command
}

/// The last line of what `ssh` wrote, which is its error.
fn last_line(output: &[u8]) -> String {
    String::from_utf8_lossy(output)
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("ssh failed")
        .trim()
        .to_owned()
}

/// Asks the other machine where its Rex server listens. This also starts
/// the user's server there if none is running.
async fn remote_socket(target: &SshTarget) -> Result<String, String> {
    let output = ssh_command(target)
        .arg("--")
        .arg(&target.destination)
        .arg(whoami_command())
        .output()
        .await
        .map_err(|error| format!("could not run ssh: {error}"))?;
    if !output.status.success() {
        return Err(format!("ssh: {}", last_line(&output.stderr)));
    }
    let whoami: serde_json::Value =
        serde_json::from_slice(&output.stdout).map_err(|_| "the host's rex gave no server address".to_owned())?;
    let endpoint = whoami
        .get("endpoint")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    socket_path(endpoint).ok_or_else(|| format!("the host's server listens on {endpoint}, not a socket"))
}

/// The path of the socket in a `unix://` address. The address is a URL, so
/// a space in the path is `%20` there, as in the path of a server on a Mac.
fn socket_path(endpoint: &str) -> Option<String> {
    endpoint
        .strip_prefix("unix://")
        .filter(|path| path.starts_with('/'))
        .map(crate::links::percent_decode)
}

/// A socket path as `-L` takes it. `ssh` reads a `%` there as the start of
/// a token such as `%h`, and `%%` as the character.
fn forward_path(path: &str) -> String {
    path.replace('%', "%%")
}

/// A path for a new local socket, in a directory only the user can read.
fn local_socket() -> Result<PathBuf, String> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let directory = gtk::glib::user_runtime_dir().join("rex-gnome");
    std::fs::create_dir_all(&directory)
        .map_err(|error| format!("could not create {}: {error}", directory.display()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700));
    }
    let socket = directory.join(format!(
        "ssh-{}-{}.sock",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_file(&socket);
    Ok(socket)
}

/// Opens a tunnel to the Rex server on another machine: with the helper of
/// `rex` if this machine has one, and else with the app's own `ssh`.
pub async fn open(target: SshTarget) -> Result<Tunnel, String> {
    if let Some(rex) = crate::cli::rex_binary() {
        let agent = AGENT_SOCKET.lock().ok().and_then(|socket| socket.clone());
        match crate::ssh_helper::open(&rex, &target.address(), agent).await {
            Ok(helper) => {
                return Ok(Tunnel {
                    socket: helper.socket.clone(),
                    link: Link::Helper(helper),
                });
            }
            // The helper reached for the host, and says why it failed.
            Err(crate::ssh_helper::Failure::Failed(reason)) => return Err(reason),
            Err(crate::ssh_helper::Failure::Unusable(why)) => {
                tracing::info!(%why, "rex has no tunnel helper to use, so the app runs ssh itself");
            }
        }
    }
    open_with_ssh(target).await
}

/// Opens a tunnel with the app's own `ssh`.
async fn open_with_ssh(target: SshTarget) -> Result<Tunnel, String> {
    let remote = remote_socket(&target).await?;
    let socket = local_socket()?;
    let mut child = ssh_command(&target)
        .arg("-N")
        .args(["-o", "ExitOnForwardFailure=yes"])
        .args(["-o", "ServerAliveInterval=15"])
        .args(["-o", "ServerAliveCountMax=3"])
        .arg("-L")
        .arg(format!(
            "{}:{}",
            forward_path(&socket.display().to_string()),
            forward_path(&remote)
        ))
        .arg("--")
        .arg(&target.destination)
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|error| format!("could not run ssh: {error}"))?;

    let deadline = tokio::time::Instant::now() + FORWARD_TIMEOUT;
    loop {
        if socket.exists() {
            return Ok(Tunnel {
                socket,
                link: Link::Ssh(child),
            });
        }
        if let Ok(Some(_)) = child.try_wait() {
            let mut stderr = Vec::new();
            if let Some(mut pipe) = child.stderr.take() {
                let _ = pipe.read_to_end(&mut stderr).await;
            }
            return Err(format!("ssh: {}", last_line(&stderr)));
        }
        if tokio::time::Instant::now() >= deadline {
            return Err("ssh did not forward the server's socket in time".to_owned());
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ssh_addresses() {
        assert_eq!(
            SshTarget::parse("ssh://devbox"),
            Some(SshTarget {
                destination: "devbox".to_owned(),
                port: None
            })
        );
        assert_eq!(
            SshTarget::parse("ssh://alice@devbox:2222/"),
            Some(SshTarget {
                destination: "alice@devbox".to_owned(),
                port: Some(2222)
            })
        );
        assert_eq!(SshTarget::parse("ssh://[::1]").unwrap().destination, "[::1]");
        assert_eq!(
            SshTarget::parse("ssh://alice@devbox:2222/").unwrap().address(),
            "ssh://alice@devbox:2222"
        );
        assert_eq!(SshTarget::parse("ssh://devbox").unwrap().address(), "ssh://devbox");
        assert_eq!(SshTarget::parse("ssh://[::1]:22").unwrap().port, Some(22));
    }

    #[test]
    fn refuses_addresses_ssh_would_misread() {
        assert_eq!(SshTarget::parse("https://devbox"), None);
        assert_eq!(SshTarget::parse("ssh://"), None);
        assert_eq!(SshTarget::parse("ssh://-oProxyCommand=x"), None);
        assert_eq!(SshTarget::parse("ssh://dev box"), None);
        assert_eq!(SshTarget::parse("ssh://devbox:notaport"), None);
    }

    #[test]
    fn runs_the_script_with_sh_whatever_the_login_shell() {
        // What would end the single quotes, or mean something inside them
        // to a shell that is not sh.
        assert!(!WHOAMI_SCRIPT.contains(['\'', '\\']));
        let command = whoami_command();
        assert!(command.starts_with("sh -c 'for rex in "));
        assert!(command.ends_with("exit 127'"));
    }

    #[test]
    fn reads_a_socket_path_with_a_space() {
        assert_eq!(
            socket_path("unix:///run/user/1000/rex/server.sock").as_deref(),
            Some("/run/user/1000/rex/server.sock")
        );
        assert_eq!(
            socket_path("unix:///Users/ann/Library/Application%20Support/rex/server.sock").as_deref(),
            Some("/Users/ann/Library/Application Support/rex/server.sock")
        );
        assert_eq!(socket_path("https://studio.example"), None);
        assert_eq!(socket_path("unix://relative.sock"), None);
        assert_eq!(forward_path("/tmp/50% done/s.sock"), "/tmp/50%% done/s.sock");
    }

    #[test]
    fn reports_the_last_line_ssh_wrote() {
        assert_eq!(
            last_line(b"Warning: x\nPermission denied (publickey).\n\n"),
            "Permission denied (publickey)."
        );
        assert_eq!(last_line(b""), "ssh failed");
    }
}
