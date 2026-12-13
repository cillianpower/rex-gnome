//! Running the `rex` command line for work the app hands to it: forwarding
//! ports and copying files to a host.

use std::path::PathBuf;

use crate::host::Host;

/// The `rex` program: `REX_GNOME_REX`, or `rex` on the path, or the host's
/// own inside a toolbox.
pub fn rex_binary() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("REX_GNOME_REX") {
        return Some(PathBuf::from(path));
    }
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|directory| directory.join("rex"))
        .chain(std::iter::once(PathBuf::from("/run/host/usr/bin/rex")))
        .find(|candidate| candidate.is_file())
}

/// A `rex` command aimed at a host's server.
pub fn command_for(host: &Host) -> Option<tokio::process::Command> {
    let binary = rex_binary()?;
    let endpoint = host.endpoint()?;
    let mut command = tokio::process::Command::new(binary);
    command.arg("--server").arg(endpoint.to_string());
    command.arg("--autostart=false");
    command.kill_on_drop(true);
    Some(command)
}

/// Quotes a path for a POSIX shell, so that typing it gives the path back.
pub fn shell_quote(text: &str) -> String {
    if !text.is_empty()
        && text.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | '+' | ',' | ':' | '@' | '%' | '~')
        })
    {
        return text.to_owned();
    }
    format!("'{}'", text.replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_paths_for_the_shell() {
        assert_eq!(shell_quote("/usr/local/bin"), "/usr/local/bin");
        assert_eq!(shell_quote("My Files"), "'My Files'");
        assert_eq!(shell_quote("it's"), r"'it'\''s'");
        assert_eq!(shell_quote(""), "''");
    }
}
