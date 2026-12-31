//! The keys that the desktop takes for itself, which an app never gets.
//!
//! Wayland has no way to ask for them, and neither has niri. niri keeps
//! them in its configuration file, so this reads that file. The keys of
//! other desktops are not known.

use std::path::{Path, PathBuf};

use gtk::{gdk, glib, pango};

/// niri stops here too, at a file that includes itself.
const MOST_INCLUDES: usize = 10;

/// A key that the desktop takes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DesktopKey {
    modifiers: gdk::ModifierType,
    /// The key's name in GDK, in small letters.
    key: String,
    /// The key as key bindings spell it, if they can.
    binding: Option<String>,
    /// What the desktop does with it. Empty when nothing says so.
    pub title: String,
}

pub struct DesktopKeys {
    /// The desktop's name, to show a person.
    pub desktop: &'static str,
    keys: Vec<DesktopKey>,
}

impl DesktopKeys {
    /// The keys of the desktop that the app runs on. `None` when they are
    /// not known.
    pub fn load() -> Option<Self> {
        // niri sets this for the programs of its session.
        std::env::var_os("NIRI_SOCKET")?;
        let keys = niri_keys(&niri_config()?)?;
        Some(Self { desktop: "niri", keys })
    }

    /// Whether the desktop takes a key, as key bindings spell it.
    pub fn takes(&self, binding: &str) -> bool {
        self.keys
            .iter()
            .any(|key| key.binding.as_deref().is_some_and(|taken| same_binding(taken, binding)))
    }

    /// What the desktop does with a key press. `names` are the names that
    /// the key can have: what it types without shift, and with it.
    pub fn find(&self, names: &[gdk::Key], state: gdk::ModifierType) -> Option<&DesktopKey> {
        let names: Vec<String> = names
            .iter()
            .filter_map(|key| key.name())
            .map(|name| name.to_lowercase())
            .collect();
        let state = state & bindable_modifiers();
        self.keys
            .iter()
            .find(|key| key.modifiers == state && names.contains(&key.key))
    }
}

/// Whether two spellings are one key, whatever the order of their modifiers.
fn same_binding(a: &str, b: &str) -> bool {
    // The key itself can be `+`, so it is not split off.
    let split = |key: &str| {
        let at = key[..key.len().saturating_sub(1)].rfind('+').map_or(0, |at| at + 1);
        let mut modifiers: Vec<String> = key[..at].split_terminator('+').map(str::to_owned).collect();
        modifiers.sort_unstable();
        (modifiers, key[at..].to_owned())
    };
    split(a) == split(b)
}

fn bindable_modifiers() -> gdk::ModifierType {
    gdk::ModifierType::CONTROL_MASK
        | gdk::ModifierType::ALT_MASK
        | gdk::ModifierType::SHIFT_MASK
        | gdk::ModifierType::SUPER_MASK
}

fn niri_config() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("NIRI_CONFIG") {
        return Some(path.into());
    }
    [
        glib::user_config_dir().join("niri/config.kdl"),
        "/etc/niri/config.kdl".into(),
    ]
    .into_iter()
    .find(|path| path.exists())
}

/// The bindings of a niri configuration file and the files it includes.
#[derive(Default)]
struct Niri {
    /// Each key as written, and what it does. A later one replaces an
    /// earlier one.
    binds: Vec<(String, String)>,
    /// The keys of the window switcher. They come after the others. `None`
    /// until the file has its own.
    switcher: Option<Vec<(String, String)>>,
    switcher_off: bool,
    mod_key: Option<String>,
}

fn niri_keys(path: &Path) -> Option<Vec<DesktopKey>> {
    let mut niri = Niri::default();
    niri.read(path, 0)?;
    let mod_key = niri
        .mod_key
        .as_deref()
        .and_then(|name| modifier(name, gdk::ModifierType::SUPER_MASK))
        .unwrap_or(gdk::ModifierType::SUPER_MASK);
    let switcher = niri.switcher.unwrap_or_else(|| {
        let mut keys = Vec::new();
        for modifier in ["Alt", "Mod"] {
            for key in ["Tab", "grave"] {
                keys.push((format!("{modifier}+{key}"), "next-window".to_owned()));
                keys.push((format!("{modifier}+Shift+{key}"), "previous-window".to_owned()));
            }
        }
        keys
    });
    let switcher = if niri.switcher_off { Vec::new() } else { switcher };
    Some(
        niri.binds
            .iter()
            .chain(&switcher)
            .filter_map(|(key, title)| parse_key(key, title, mod_key))
            .collect(),
    )
}

impl Niri {
    /// `None` when the file can't be read.
    fn read(&mut self, path: &Path, depth: usize) -> Option<()> {
        let text = std::fs::read_to_string(path).ok()?;
        for node in parse(&text) {
            match node.name.as_str() {
                "binds" => {
                    for (key, title) in node.children.iter().map(bind) {
                        self.binds.retain(|(old, _)| !old.eq_ignore_ascii_case(&key));
                        self.binds.push((key, title));
                    }
                }
                "recent-windows" => {
                    for child in &node.children {
                        match child.name.as_str() {
                            "off" => self.switcher_off = true,
                            "binds" => self
                                .switcher
                                .get_or_insert_default()
                                .extend(child.children.iter().map(bind)),
                            _ => {}
                        }
                    }
                }
                "input" => {
                    if let Some(setting) = node.children.iter().find(|child| child.name == "mod-key") {
                        self.mod_key = setting.argument().map(str::to_owned);
                    }
                }
                "include" if depth < MOST_INCLUDES => {
                    if let Some(name) = node.argument() {
                        let included = match name.strip_prefix("~/") {
                            Some(rest) => glib::home_dir().join(rest),
                            // An absolute name takes the place of the directory.
                            None => path.parent().unwrap_or(Path::new("")).join(name),
                        };
                        self.read(&included, depth + 1);
                    }
                }
                _ => {}
            }
        }
        Some(())
    }
}

/// The key of a node in `binds`, and what to call what it does.
fn bind(node: &Node) -> (String, String) {
    let title = node
        .property("hotkey-overlay-title")
        // niri shows the title as Pango markup.
        .map(|title| pango::parse_markup(title, '\0').map_or_else(|_| title.to_owned(), |(_, text, _)| text.into()))
        .or_else(|| {
            let action = node.children.first()?.name.clone();
            // That it runs a program says nothing about which.
            (!action.starts_with("spawn")).then_some(action)
        })
        .unwrap_or_default();
    (node.name.clone(), title)
}

fn modifier(name: &str, mod_key: gdk::ModifierType) -> Option<gdk::ModifierType> {
    Some(match name.to_lowercase().as_str() {
        "ctrl" | "control" => gdk::ModifierType::CONTROL_MASK,
        "alt" => gdk::ModifierType::ALT_MASK,
        "shift" => gdk::ModifierType::SHIFT_MASK,
        "super" | "win" => gdk::ModifierType::SUPER_MASK,
        "mod" => mod_key,
        // GDK does not report the modifiers for a key's third and fifth levels.
        _ => return None,
    })
}

/// Reads a key as niri writes it, such as `Mod+Shift+Slash`.
fn parse_key(spec: &str, title: &str, mod_key: gdk::ModifierType) -> Option<DesktopKey> {
    let mut parts: Vec<&str> = spec.split('+').collect();
    let name = parts.pop()?;
    let mut modifiers = gdk::ModifierType::empty();
    for part in parts {
        modifiers |= modifier(part, mod_key)?;
    }
    // niri takes a name in small or capital letters, and GDK only in its
    // own. One key can have two names, such as Prior and Page_Up.
    let small = name.to_lowercase();
    let capitals: Vec<String> = small
        .split('_')
        .map(|part| part[..part.len().min(1)].to_uppercase() + part.get(1..).unwrap_or_default())
        .collect();
    let found = [name, &small, &capitals.join("_")]
        .into_iter()
        .find_map(gdk::Key::from_name);
    let key = found
        .and_then(|key| key.name())
        .map_or_else(|| name.to_lowercase(), |name| name.to_lowercase());
    Some(DesktopKey {
        modifiers,
        key,
        binding: found.and_then(|key| crate::keys::binding_spelling(key, modifiers)),
        title: title.to_owned(),
    })
}

/// A node of a KDL document, the format of niri's configuration.
#[derive(Debug, Default, PartialEq, Eq)]
struct Node {
    name: String,
    /// The arguments without a name, and the properties with one. `None` as
    /// the value stands for what is not a string.
    entries: Vec<(Option<String>, Option<String>)>,
    children: Vec<Node>,
}

impl Node {
    fn argument(&self) -> Option<&str> {
        self.entries.iter().find(|(name, _)| name.is_none())?.1.as_deref()
    }

    fn property(&self, wanted: &str) -> Option<&str> {
        self.entries
            .iter()
            .find(|(name, _)| name.as_deref() == Some(wanted))?
            .1
            .as_deref()
    }
}

/// Reads a KDL document. niri checks the file itself, so this does not
/// report mistakes. It reads what it can.
fn parse(text: &str) -> Vec<Node> {
    Parser { rest: text }.nodes()
}

struct Parser<'a> {
    rest: &'a str,
}

impl Parser<'_> {
    fn take(&mut self, prefix: &str) -> bool {
        match self.rest.strip_prefix(prefix) {
            Some(rest) => {
                self.rest = rest;
                true
            }
            None => false,
        }
    }

    /// Takes what comes before the first character that `end` accepts.
    fn take_until(&mut self, end: impl Fn(char) -> bool) -> String {
        let (taken, rest) = self.rest.split_at(self.rest.find(end).unwrap_or(self.rest.len()));
        self.rest = rest;
        taken.to_owned()
    }

    /// Skips spaces, block comments, and a line break after a backslash.
    fn skip_spaces(&mut self) {
        loop {
            self.rest = self
                .rest
                .trim_start_matches(|next: char| next.is_whitespace() && next != '\n');
            if self.take("/*") {
                let mut depth = 1;
                while depth > 0 && !self.rest.is_empty() {
                    if self.take("/*") {
                        depth += 1;
                    } else if self.take("*/") {
                        depth -= 1;
                    } else {
                        self.skip_one();
                    }
                }
            } else if self.take("\\") {
                self.skip_spaces();
                if self.rest.starts_with("//") {
                    self.take_until(|next| next == '\n');
                }
                self.take("\n");
            } else {
                return;
            }
        }
    }

    fn skip_one(&mut self) {
        let mut characters = self.rest.chars();
        characters.next();
        self.rest = characters.as_str();
    }

    /// The nodes up to the end of the block, or of the file.
    fn nodes(&mut self) -> Vec<Node> {
        let mut nodes = Vec::new();
        loop {
            self.skip_spaces();
            if self.rest.is_empty() || self.take("}") {
                return nodes;
            }
            if self.take("\n") || self.take(";") {
                continue;
            }
            if self.rest.starts_with("//") {
                self.take_until(|next| next == '\n');
            } else if self.take("/-") {
                self.skip_spaces();
                self.node();
            } else {
                let node = self.node();
                nodes.push(node);
            }
        }
    }

    fn node(&mut self) -> Node {
        let mut node = Node {
            name: self.value().unwrap_or_else(|word| word),
            ..Node::default()
        };
        loop {
            self.skip_spaces();
            let dropped = self.take("/-");
            if dropped {
                self.skip_spaces();
            }
            if self.rest.is_empty() || self.rest.starts_with(['\n', ';', '}']) || self.rest.starts_with("//") {
                return node;
            }
            if self.take("{") {
                let children = self.nodes();
                if !dropped {
                    node.children = children;
                }
                continue;
            }
            let first = self.value();
            let entry = if self.take("=") {
                (Some(first.unwrap_or_else(|word| word)), self.value().ok())
            } else {
                (None, first.ok())
            };
            if !dropped {
                node.entries.push(entry);
            }
        }
    }

    /// A string, or as the error a word without quotes: a name, a number,
    /// `true`, or `null`.
    fn value(&mut self) -> Result<String, String> {
        if self.take("(") {
            // The type of a value, which niri does not use.
            self.take_until(|next| next == ')');
            self.take(")");
        }
        let hashes = self.rest.strip_prefix('r').map(|rest| {
            let after = rest.trim_start_matches('#');
            (rest.len() - after.len(), after)
        });
        if let Some((hashes, after)) = hashes
            && let Some(raw) = after.strip_prefix('"')
        {
            let end = format!("\"{}", "#".repeat(hashes));
            let (text, rest) = raw.split_once(&end).unwrap_or((raw, ""));
            self.rest = rest;
            return Ok(text.to_owned());
        }
        if self.take("\"") {
            let mut text = String::new();
            loop {
                text.push_str(&self.take_until(|next| next == '"' || next == '\\'));
                if self.take("\\") {
                    let escaped = self.rest.chars().next();
                    self.skip_one();
                    match escaped {
                        Some('n') => text.push('\n'),
                        Some('t') => text.push('\t'),
                        Some(other) => text.push(other),
                        None => {}
                    }
                } else {
                    self.take("\"");
                    return Ok(text);
                }
            }
        }
        let word = self.take_until(|next| next.is_whitespace() || "{};=\"()\\".contains(next));
        if word.is_empty() {
            // A character out of place. Go past it, so the reading ends.
            self.skip_one();
        }
        Err(word)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUPER: gdk::ModifierType = gdk::ModifierType::SUPER_MASK;
    const SHIFT: gdk::ModifierType = gdk::ModifierType::SHIFT_MASK;
    const CONTROL: gdk::ModifierType = gdk::ModifierType::CONTROL_MASK;
    const ALT: gdk::ModifierType = gdk::ModifierType::ALT_MASK;

    /// Writes the files of a configuration, and reads the first.
    fn keys(files: &[(&str, &str)]) -> DesktopKeys {
        let directory = tempfile_dir();
        for (name, text) in files {
            std::fs::write(directory.join(name), text).unwrap();
        }
        let keys = niri_keys(&directory.join(files[0].0)).unwrap();
        std::fs::remove_dir_all(&directory).unwrap();
        DesktopKeys { desktop: "niri", keys }
    }

    fn tempfile_dir() -> PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let name = format!(
            "rex-gnome-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let directory = std::env::temp_dir().join(name);
        std::fs::create_dir(&directory).unwrap();
        directory
    }

    fn title(keys: &DesktopKeys, key: gdk::Key, state: gdk::ModifierType) -> Option<&str> {
        keys.find(&[key], state).map(|key| key.title.as_str())
    }

    #[test]
    fn reads_the_binds() {
        let keys = keys(&[(
            "config.kdl",
            r##"
            // binds { Mod+A { quit; } }
            spawn-at-startup "sh" "-c" "echo \"binds { Mod+B { quit; } }\""
            window-rule { match app-id=r#"^a"b}$"#; }
            /-binds { Mod+C { quit; } }
            binds {
                /* Mod+D { quit; } */
                Mod+Shift+Slash { show-hotkey-overlay; }
                Ctrl+Space hotkey-overlay-title="App <b>Launcher</b>" { spawn-sh "a; b }"; }
                Mod+T repeat=false \
                    cooldown-ms=150 { spawn "foot"; }
                mod+control+PRIOR { focus-workspace-up; }
                Mod+WheelScrollDown { focus-workspace-down; }
                Mod+Mod5+E { quit; }
                /-Mod+F { quit; }
                Mod+Q hotkey-overlay-title=null { close-window; }
            }
            "##,
        )]);
        assert_eq!(
            title(&keys, gdk::Key::slash, SUPER | SHIFT),
            Some("show-hotkey-overlay")
        );
        assert_eq!(title(&keys, gdk::Key::slash, SUPER), None);
        assert_eq!(title(&keys, gdk::Key::space, CONTROL), Some("App Launcher"));
        assert_eq!(title(&keys, gdk::Key::t, SUPER), Some(""));
        assert_eq!(
            title(&keys, gdk::Key::Page_Up, SUPER | CONTROL),
            Some("focus-workspace-up")
        );
        assert_eq!(title(&keys, gdk::Key::q, SUPER), Some("close-window"));
        for key in [
            gdk::Key::a,
            gdk::Key::b,
            gdk::Key::c,
            gdk::Key::d,
            gdk::Key::e,
            gdk::Key::f,
        ] {
            assert_eq!(title(&keys, key, SUPER), None, "{key:?}");
        }
        for (binding, taken) in [
            ("shift+cmd+/", true),
            ("cmd+shift+/", true),
            ("cmd+/", false),
            ("cmd+t", true),
            ("ctrl+space", true),
            ("ctrl+cmd+pageup", true),
            ("cmd++", false),
        ] {
            assert_eq!(keys.takes(binding), taken, "{binding}");
        }
        // Caps Lock is not a part of a shortcut.
        assert_eq!(
            title(&keys, gdk::Key::q, SUPER | gdk::ModifierType::LOCK_MASK),
            Some("close-window")
        );
    }

    #[test]
    fn a_later_bind_wins_over_an_included_one() {
        let keys = keys(&[
            (
                "config.kdl",
                "input { mod-key \"Alt\"; }\nbinds { Mod+A { quit; }; Mod+B { quit; }; }\ninclude \"more.kdl\"\ninclude optional=true \"none.kdl\"",
            ),
            ("more.kdl", "binds { Mod+A { close-window; }; }\ninclude \"config.kdl\""),
        ]);
        assert_eq!(title(&keys, gdk::Key::b, ALT), Some("quit"));
        assert_eq!(title(&keys, gdk::Key::a, SUPER), None);
        // The files include each other, which ends.
        assert!(title(&keys, gdk::Key::a, ALT).is_some());
    }

    #[test]
    fn knows_the_window_switcher() {
        let tab = gdk::Key::Tab;
        let next = Some("next-window");
        assert_eq!(title(&keys(&[("a.kdl", "")]), tab, ALT), next);
        assert_eq!(title(&keys(&[("a.kdl", "recent-windows { }")]), tab, SUPER), next);
        assert_eq!(title(&keys(&[("a.kdl", "recent-windows { off; }")]), tab, ALT), None);
        let own = keys(&[("a.kdl", "recent-windows { binds { Alt+J { next-window; }; }; }")]);
        assert_eq!(title(&own, tab, ALT), None);
        assert_eq!(title(&own, gdk::Key::j, ALT), next);
    }

    #[test]
    fn reading_ends_on_a_broken_file() {
        for text in [
            "binds {",
            "a \"b",
            "}}{{",
            "= = (",
            "/* /*",
            "\\",
            "r#\"a",
            "binds { Mod+A {",
        ] {
            parse(text);
        }
    }
}
