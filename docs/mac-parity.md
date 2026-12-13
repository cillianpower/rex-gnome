# How rex-gnome compares with Rex for Mac

rex-gnome aims to feel familiar to Rex for Mac users, with GNOME parts. This page compares the two apps. The Mac measurements come from Rex 1.0.0 (build 2275).

Sizes are in points, from the accessibility tree and screenshots of the Mac app. Colors are from the opaque "Classic" interface style, which suits GTK better than the glass styles.

## Layout

| Part | Rex for Mac | rex-gnome |
| --- | --- | --- |
| Toolbar | 46 high. Window controls, session button, tab tray, then Activity, Command Palette, New Tab. | An `AdwHeaderBar`, 46 high. Sidebar toggle, session button, tab tray, then Activity, Command Palette, New Tab, window controls. |
| Tab tray | 34 high, fully rounded. Pills 30 high, 66 to 242 wide, no gap. Scrolls when full. | Same shape. Pills size to their title, up to 26 characters. Scrolls when full. |
| Selected tab | Raised pill with a hairline outline and a soft shadow. | Same. |
| Panes | Cards with a 10 radius, 8 apart, 8 from the window's edge. | Same. |
| Pane header | 36 high. Icon, program name, then the directory, dimmed. Buttons on the focused pane only: split right, split down, float, zoom, close. | Same. The icon follows the program, and a floating pane also has a minimize button. |
| Focus | The focused pane has full-strength text and a brighter border. Others drop to 70% opacity. | Same. |
| Terminal inset | 10 left, 2 below the header. | 10 left and right, 6 above and below. |
| Sidebar | 240 wide. Host, then sessions as small headings, then tabs as rows 30 high. No indentation. | Same structure, in an `AdwOverlaySplitView`. Tab rows drag to a new place, or onto another session. |
| Palette | 330 wide, rows 28 high, 16 radius, a footer with key hints. | 420 wide, to fit longer key names. Rows 28 high. The footer offers Ctrl+Return to change a command's shortcut. |
| Session picker | A small menu under the session button. | The palette, with sessions grouped by host and a row that creates one. |
| Settings | A window with nine sections. | A dialog with General, Appearance, Terminal, Shortcuts, Notifications, and Hosts. |

On the Mac, the tabs are either above the panes or in a sidebar on the left. In rex-gnome, the sidebar button switches between the two. When the sidebar is open, the toolbar shows the name of the tab in place of the tabs.

## Behavior

| Behavior | Rex for Mac | rex-gnome |
| --- | --- | --- |
| New tab | Opens in the focused pane's directory, with no menu. | Same. |
| Close | Closes the pane. The last pane closes the tab, and the last tab ends the session. | Same. |
| Tab title | The window's label, or the program and directory when the label is the default. | Same. |
| Rename | In the palette. | Same. |
| Ownership | The app in use owns the blocks on screen, which sets their size and colors. | Claims the visible blocks when the window becomes active. |
| Wheel | Scrolls the history, or goes to a program that tracks the mouse. | Same, and sends arrow keys to a full-screen program that doesn't. |
| Status | Tabs show working, blocked, done, and error indicators. | A spinner for working, as on the Mac, and a colored dot for the others. |
| Activity | A list of the programs that report a status, by session or by priority. | The same list in the palette, by priority or by session, with a dot on its button when a program is blocked or failed. |
| Find | Find, Find Next, and Find Previous. | A find bar over the pane's corner, with the same three actions. |
| Key bindings | From `init.lua`, with sequences and modes. Shortcuts can also be recorded in the app. | Same. Recorded shortcuts go to the server as the `overrides` layer. |
| Remote Control | Off by default. Other clients can run the app's actions when it is on. | Same. |
| Hosts | Local, HTTPS, and SSH, with prompts for passphrases and host keys. | Same. The app is `ssh`'s askpass program, so `ssh` asks in a dialog. |
| Themes | 41 built in, and import from Ghostty and iTerm. The theme colors the window too. | 34 built in from open source themes, Ghostty theme files, and import from Ghostty and iTerm. The theme colors the window too. Rex's own themes are its artwork, so they are not included. |
| Zoom | The pane fills the tab. | Same. |
| Floating panes | Drawn over the layout. Can be moved, resized, and minimized into chips. | Same: moved by the header, resized by the right and bottom edges, minimized into chips. |

## Keys

On the Mac, app shortcuts use Command, so Control stays free for the terminal. Linux terminals use Control+Shift for the same reason. Where Ghostty has a Linux default, rex-gnome uses it, because a Rex client from Superlogical would most likely do the same.

| Action | Rex for Mac | rex-gnome |
| --- | --- | --- |
| Command palette | ⇧⌘P | Ctrl+Shift+P |
| Change session | ⌘K | Ctrl+Shift+K |
| New session | ⌘N | Ctrl+Shift+N |
| New tab | ⌘T | Ctrl+Shift+T |
| Next, previous tab | ⌃⇥, ⌃⇧⇥ | Ctrl+Tab, Ctrl+Shift+Tab, or Ctrl+Page Down, Ctrl+Page Up |
| Go to tab | ⌘1 – ⌘9 | Alt+1 – Alt+9 |
| Split right, down | ⌘D, ⇧⌘D | Ctrl+Shift+O, Ctrl+Shift+E |
| Move focus | ⌥⌘ + arrow | Ctrl+Alt + arrow |
| Zoom pane | ⇧⌘↩ | Ctrl+Shift+Enter |
| Close | ⌘W | Ctrl+Shift+W |
| Undo close | ⇧⌘T | Ctrl+Shift+Z |
| Toggle sidebar | ⌘/ | Ctrl+Shift+B |
| Find | ⌘F | Ctrl+Shift+F |
| Activity | ⌘. | Ctrl+Shift+A |
| Settings | ⌘, | Ctrl+comma |

## Colors

Merino, the default theme of Rex for Mac, uses GitHub's Primer colors for the terminal. The default themes of rex-gnome, in `theme.rs`, use the same values. The window colors are in `style.rs`.

| Role | Light | Dark |
| --- | --- | --- |
| Window, toolbar, sidebar | `#f6f7f9` | `#090d13` |
| Terminal background | `#ffffff` | `#0d1117` |
| Text | `#1f2328` | `#e6edf3` |
| Secondary text | `#696d71` | `#82878c` |
| Selected tab | `#fafbfc` | `#2c3034` |
| Focused pane border | `#d1d2d5` | `#31353b` |
| Highlighted palette row | `#0062f6` | `#1c63c7` |

## Not the same

- **Copy mode** uses Vim keys, as on the Mac. Ctrl+Shift+Space starts it.
- **The quick terminal** is a separate window that shows the session named `quick`. GNOME does not let apps use global keys. To get a key for it, bind `gapplication action io.github.grikomsn.RexGnome do "'client.quick_terminal.toggle'"` in Settings > Keyboard > Custom Shortcuts.
- **Port forwarding** and **copying files to another machine** use the `rex` command, which Rex installs with its server.
- **Tab previews** show the last lines of text in the tab, not a picture.
- **Updates** come from the package manager, so the update actions of the Mac app are not here. The privacy permissions of the Mac app are not here either, because Linux does not need them.

## Not started

- Ligatures
- Kitty graphics
- Quick Look previews of files. Links open in their own app.
- Dropping files on a terminal
- A Settings window with all nine sections of the Mac app
