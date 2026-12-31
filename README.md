<img src="crates/rex-gnome/data/icons/hicolor/scalable/apps/io.github.grikomsn.RexGnome.svg" width="64" height="64" alt="">

# rex-gnome

An unofficial [Rex](https://www.superlogical.com/rex) client for the GNOME desktop.

Rex is a terminal multiplexer by Superlogical. A Rex server runs your shells and keeps them running. Clients on other devices show the same sessions. Superlogical makes clients for Mac, iOS, and Windows. rex-gnome is a client for Linux, built with GTK 4, libadwaita, and libghostty-vt. It follows the look and behavior of Rex for Mac.

This project is not affiliated with or endorsed by Superlogical.

The [documentation](https://grikomsn.github.io/rex-gnome/) has more about each part of this page.

![The main window: three panes in a tab, with two more tabs](docs/screenshot.png)

## Install

rex-gnome needs a Rex server. [Install Rex](https://www.superlogical.com/rex/docs/linux/installation) first.

Then run the install script:

```sh
curl -fsSL https://grikomsn.github.io/rex-gnome/install.sh | sh
```

The script picks a method for your system:

| System | What the script does |
| --- | --- |
| Debian 13 or later, Ubuntu 25.04 or later | Adds the apt repository and installs the package |
| Fedora 42 or later | Adds the dnf repository and installs the package |
| Alpine 3.22 or later | Adds the apk repository and installs the package |
| Arch Linux and its derivatives | Installs the package from the latest release |
| Other x86_64 systems | Installs the release tarball into `~/.local`, without root |

With a repository, the system's normal updates also update rex-gnome. To install into `~/.local` on any system, add `--method tarball`:

```sh
curl -fsSL https://grikomsn.github.io/rex-gnome/install.sh | sh -s -- --method tarball
```

rex-gnome needs GTK 4.18 and libadwaita 1.7 or later. Ubuntu 24.04 and other systems with older versions can't run it.

### Install without the script

- **Packages**: [Installation](https://grikomsn.github.io/rex-gnome/installation/) in the documentation shows how to add the apt, dnf, or apk repository yourself. It also lists the signing keys.
- **Downloads**: each [release](https://github.com/grikomsn/rex-gnome/releases) has a `.deb`, an `.rpm`, an `.apk`, an Arch package, and tarballs for glibc and musl systems. `SHA256SUMS` lists their checksums.
- **Source**: see [Build from source](#build-from-source).

### Uninstall

Remove a package with your package manager, for example `sudo apt remove rex-gnome`. To remove a tarball install:

```sh
curl -fsSL https://grikomsn.github.io/rex-gnome/install.sh | sh -s -- --uninstall
```

## What works

rex-gnome is early. It is usable for daily terminal work with Rex server 1.0.

| Works | Not yet |
| --- | --- |
| Sessions, tabs, and split panes, live from the server. Zoom, and floating panes that move, resize, and minimize. | |
| Panes that you drag, to swap with another pane, go beside it, go into another tab, or get a tab of their own | |
| The local server, and hosts over HTTPS, HTTP, and SSH. Prompts for SSH passphrases and host keys. | |
| Hosts that the app keeps itself, for a machine with no Rex server. Accounts of a login server. | |
| Terminal drawing from libghostty-vt: colors, styles, wide characters, box drawing, links, and ligatures | Images (Kitty graphics) |
| Keyboard input, with dead keys, other layouts, and input methods such as Pinyin | |
| Mouse selection, copy, paste, middle-click paste, and copy mode with Vim keys | |
| Menus on a right click, and files that you drop on a terminal | Quick Look previews of files |
| Mouse and wheel reports to programs that ask for them | |
| Scrollback, smooth scrolling, search, jumps between prompts, and resizing panes by dragging their borders | |
| Motion: panes that slide when they open and close, text that wraps as a pane changes size, and a cursor that can glide and leave a trail | |
| Key bindings from the server's `init.lua`, with hints for key sequences, and shortcuts that you record in the app | |
| Command palette, Go to Anything, session picker, Activity, and a sidebar with filters for tabs and hosts | |
| Tabs above or below the panes, or in a sidebar on the left or right that you can resize. A toolbar that hides, and that is smaller on a desktop with no buttons in title bars. | |
| Tabs and sessions that you drag to a new place, with previews, pane icons, mute, and unread marks | Picture previews of tabs |
| A question before a close that ends a program at work, and Undo Close | |
| More windows, and a quick terminal | A key that shows the quick terminal from any app |
| `rex://` links to a session, a tab, a pane, and a section of Settings | Pairing with a server from a `rex://pair` link |
| Settings in nine sections, and a `client.setting` action for each setting that Rex for Mac has one for | Some settings of Rex for Mac. [docs/mac-parity.md](docs/mac-parity.md) lists them. |
| 34 built-in themes, and themes in Ghostty and iTerm formats | Rex's own 41 themes, which are Superlogical's artwork |
| Actions that other clients run, such as `rex -C CLIENT do …` | |
| Questions from scripts, with `rex.ui.input` and `rex.ui.pick` | |
| Program status on tabs (OSC 7501), with progress, sounds, and desktop notifications | |
| Port forwarding, pairing, and Tailscale, through the `rex` command and the server | |
| Light and dark appearance that follows the desktop | |

[docs/mac-parity.md](docs/mac-parity.md) compares each part with Rex for Mac.

## Use

### Hosts

The app connects to the local Rex server at `$XDG_RUNTIME_DIR/rex/server.sock`, or to the address in `REX_SERVER`. It also connects to each host in that server's host list. All Rex clients on the machine share this list.

```sh
rex hosts add studio https://studio.example.ts.net
rex hosts add devbox ssh://you@devbox
```

Add Remote Host… in the command palette does the same thing. To change the address, the name, or the icon of a host, right click it in the sidebar and select Edit Host…. On a machine with no Rex server, the app keeps the hosts that you add in `~/.config/rex-gnome/hosts.json`.

An address can be a host name with no scheme, such as `studio.example.ts.net`. The app then tries HTTPS on port 443, HTTPS on port 7297, and HTTP on port 7297, in that order. To connect to a login server as an account, put the account before the host, as in `https://root@build.example.ts.net`.

The app reaches an `ssh://` host through your own `ssh`, with your keys, agent, `ssh_config`, and `known_hosts`. When `ssh` asks for a passphrase or about a new host key, the app shows the question in a dialog. With `rex` on this machine, the helper that Rex has for its apps runs `ssh`, as in Rex for Mac. It also starts the server on the host. Without `rex`, the app runs `ssh` itself.

### Links

The app opens `rex://` links, as Rex for Mac does. The desktop starts the app for one, or gives it to the app that runs.

```sh
xdg-open 'rex://session/session:01234567-89ab-cdef-0123-456789abcdef'
xdg-open 'rex://settings/terminal'
```

- `rex://session/ID` shows the session with that ID, on the host that has it. Copy Session Link in the menu of a session copies this link.
- `rex://session/ID?window_id=WINDOW&block_id=BLOCK` also shows a tab of the session and gives a pane the focus. Each of the two is optional.
- `rex://settings` opens Settings. `rex://settings/SECTION` opens a section: `server`, `general`, `hosts`, `interface`, `themes`, `terminal`, `shortcuts`, `integrations`, or `notifications`.

A link does not name a host. The app looks for the session on each host, and waits up to 15 seconds for hosts that are still connecting.

### Settings and themes

Open the settings with Ctrl+comma, or with Settings… in the command palette. The sections are those of Rex for Mac: Server, General, Remote Hosts, Interface, Themes, Terminal, Shortcuts, Integrations, and Notifications. The app keeps the settings in `~/.config/rex-gnome/settings.ini`.

Each setting that Rex for Mac has an action for has the same action here, such as `client.setting.interface.toolbar.layout`. The command palette lists the switches and the choices. Bind a key to one in `init.lua`, or run one with `rex -C CLIENT do`.

A theme sets the terminal colors, and the window colors follow from them. To give the window the colors of other GTK apps, turn on Settings > Interface > Use System Colors. The theme then colors only the text in the terminals. The app also reads themes in [Ghostty's format](https://ghostty.org/docs/features/theme) from `~/.config/rex-gnome/themes` and `~/.config/ghostty/themes`. Settings > Themes > Import Theme also reads iTerm `.itermcolors` files.

## Keys

The default keys follow Ghostty on Linux. Where Ghostty has no key for an action, they follow Rex for Mac, with Ctrl+Shift in place of Command.

| Action | Keys |
| --- | --- |
| Command palette | Ctrl+Shift+P |
| Change session | Ctrl+Shift+K |
| New session | Ctrl+Shift+N |
| New tab | Ctrl+Shift+T |
| Next tab, previous tab | Ctrl+Page Down, Ctrl+Page Up |
| Go to tab 1 to 8, last tab | Alt+1 to Alt+8, Alt+9 |
| Split right, split down | Ctrl+Shift+O, Ctrl+Shift+E |
| Split left, split up | Ctrl+Alt+O, Ctrl+Alt+E |
| Split where it fits best | Ctrl+Shift+D |
| Move focus | Ctrl+Alt+arrow |
| Next pane, previous pane | Ctrl+Shift+], Ctrl+Shift+[ |
| Go back, go forward | Ctrl+Alt+[, Ctrl+Alt+] |
| Zoom pane | Ctrl+Shift+Enter |
| Close pane | Ctrl+Shift+W |
| Undo close | Ctrl+Shift+Z |
| Copy, paste | Ctrl+Shift+C, Ctrl+Shift+V |
| Find, next match, previous match | Ctrl+Shift+F, Ctrl+Shift+G, Ctrl+Shift+H |
| Activity | Ctrl+Shift+A |
| Show or hide the sidebar | Ctrl+Shift+B |
| Font size | Ctrl+Plus, Ctrl+Minus, Ctrl+0 |
| Settings, Diagnostics | Ctrl+comma, Ctrl+Shift+comma |
| Change the toolbar layout | Ctrl+Shift+S |
| Show a hidden toolbar, show pane headers | Ctrl+Alt+B, Ctrl+Alt+Shift+B |
| Dismiss a notice | Ctrl+Shift+period |
| Full screen | F11 |
| Go to Anything | Ctrl+Alt+P |
| Go to Directory, Insert Path | Ctrl+Alt+G, Ctrl+Alt+I |
| Copy mode | Ctrl+Shift+Space, then Vim keys |
| Previous prompt, next prompt | Ctrl+Shift+Up, Ctrl+Shift+Down |
| Scroll a page, or to the top or bottom | Shift+Page Up, Shift+Page Down, Shift+Home, Shift+End |
| Move tab left, right | Ctrl+Shift+Page Up, Ctrl+Shift+Page Down |
| Move pane | Ctrl+Alt+Shift+arrow |
| Float pane, minimize it | Ctrl+Alt+Enter, Ctrl+Alt+M |
| New window, close window | Ctrl+Alt+Shift+N, Ctrl+Shift+Q |
| New session on a host | Ctrl+Alt+N |
| Mark a tab as unread | Ctrl+Alt+U |
| Open a link | Ctrl+click |
| Pick up a pane from anywhere | Ctrl+Alt+drag |
| Move a floating pane from anywhere | Ctrl+Alt+Shift+drag |
| Close a tab | Middle click |

To change a key, select its command in the palette and press Ctrl+Return. You can also use Settings > Shortcuts, which stays open while you change more than one. If the key is in use, the app says what it runs and asks first. On niri, the app also knows the keys that niri takes.

Settings > Shortcuts > Mac Shortcuts on Super adds the keys of Rex for Mac, with Super in place of Command. The keys above still work. On niri, the keys that niri takes are left out.

The quick terminal has no default key. To add one, open GNOME Settings > Keyboard > Custom Shortcuts and bind this command:

```sh
gapplication action io.github.grikomsn.RexGnome do "'client.quick_terminal.toggle'"
```

### Your own keys

The app reads key bindings from the server's [configuration file](https://www.superlogical.com/rex/docs/customize/keyboard-shortcuts), `init.lua`, the same as Rex's own apps. Key sequences, modes, Lua functions, and custom actions all work:

```lua
rex.bind("ctrl+shift+y", "client.tab.new")
rex.bind("ctrl+b>c", "client.tab.new")
rex.bind("ctrl+shift+d", "pane.split", { direction = "down" })
rex.unbind("ctrl+shift+e")
```

Action names match Rex for Mac where both apps do the same thing, so one file works with both. `rex -C CLIENT actions` lists the actions of this app.

After the first key of a sequence, the app shows the keys that can follow. Bind a key in the sequence to `client.key_hints.show` to see them on request. When the server finds a problem in your bindings, the app shows it, and Diagnostics lists every problem.

## Scripting

Every action is also a GIO application action, so other programs can run it. GIO action names can't contain `_`. To run an action with `_` in its name, or with arguments, use `do`:

```sh
gapplication action io.github.grikomsn.RexGnome client.tab.new
gapplication action io.github.grikomsn.RexGnome do "'pane.split {\"direction\": \"down\"}'"
gapplication action io.github.grikomsn.RexGnome do "'client.quick_terminal.toggle'"
```

Other Rex clients can also run actions, after you turn on Let Other Clients Run Actions in the settings:

```sh
rex -C CLIENT do client.tab.new
rex -C CLIENT do pane.split direction=down
rex -C CLIENT do client.setting.interface.panes.density value=compact
```

## Build from source

You need:

- Rust 1.92 or later
- GTK 4.18 and libadwaita 1.7 or later, with their development files
- `curl`, `tar`, `xz`, and a C compiler

libghostty-vt has no Linux packages. This script downloads its release and the Zig compiler that builds it, checks their checksums, and builds it into `vendor/`. It installs nothing outside the repository.

```sh
scripts/bootstrap-deps.sh
```

Then build. On Fedora:

```sh
sudo dnf install gtk4-devel libadwaita-devel gcc
cargo build --release
target/release/rex-gnome
```

To install your build for your account, with a launcher and an icon, run `scripts/install-local`.

To keep development packages off the host, for example on an image-based system, build in a [toolbox](https://containertoolbx.org). The binary runs on the host because both have the same libraries. `scripts/tb` runs a command in the `rex-gnome` toolbox, or directly when there is no toolbox.

```sh
toolbox create rex-gnome
toolbox run -c rex-gnome sudo dnf install -y gtk4-devel libadwaita-devel gcc
scripts/tb cargo build --release
```

## Develop

```sh
scripts/tb scripts/ci                  # format, lint, unit tests, release build
scripts/tb scripts/gui-test            # the app, with real key and pointer events
scripts/dev-run                        # build, and run in the desktop session
scripts/dev-shot window.png            # save a picture of the running window
scripts/desktop-input click 400 300    # real pointer and key events on a GNOME desktop
scripts/package                        # release packages, into dist/
cargo run -p rex-protocol --example probe   # try the protocol against the local server
```

`scripts/gui-test` starts a private Rex server, a virtual X screen (Xvfb), and a copy of the app. It controls the app with real key and pointer events. It does not touch your desktop, your server, or your settings. `scripts/gui-test --list` shows its tests. `scripts/tb scripts/gui-test readme-screenshot` makes `docs/screenshot.png` again.

`scripts/desktop-input` checks the app on a real GNOME Wayland desktop. It sends pointer and key events through GNOME's remote desktop service and can save a picture of the screen. It moves your pointer and types into the focused window.

The workspace has three crates:

| Crate | Contents |
| --- | --- |
| [`rex-protocol`](crates/rex-protocol) | The control and data WebSocket protocols, with no UI code |
| [`ghostty-vt`](crates/ghostty-vt) | Safe bindings to the parts of libghostty-vt that the app uses |
| [`rex-gnome`](crates/rex-gnome) | The GTK app |

[docs/protocol.md](docs/protocol.md) describes how the app uses the server API, including details that the server documentation does not give. [CONTRIBUTING.md](CONTRIBUTING.md) tells you how to send a change and how to make a release.

## License

MIT, the same license as libghostty. See [LICENSE](LICENSE). [THIRD-PARTY.md](THIRD-PARTY.md) lists the licenses of the code and data that the app uses.

Rex and Superlogical are names of Superlogical, Inc. Ghostty is a name of its authors. This project uses these names only to say what it works with.
