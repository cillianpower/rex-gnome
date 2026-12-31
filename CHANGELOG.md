# Changelog

## Unreleased

### Speed

- Keys reach a remote host sooner over HTTP and HTTPS. A key no longer waits for the server to confirm the key before it.
- A tab shows after one round trip to the server, not two.
- A key that you type on this computer shows sooner. GTK held its echo back for about one refresh of the screen.

### Terminal

- A touchpad scrolls a full-screen program by as much as the fingers move. The program gets one step for each row. Before, it got one step for each report of the touchpad, so a slow swipe scrolled too far and a fast one not far enough.
- A flick runs on in full-screen programs too, as it does in the history. Fingers on the touchpad or a key stop it.
- Scrolling the history takes about a third of the time for each frame. Rows that only move are not shaped again.
- Text wraps anew in the frame in which a pane changes size. Before, it waited for the size to settle and for the server. The setting is Smooth Resizing, in Settings > Terminal, and it is on by default. A terminal with more than 10,000 rows of history still waits.
- The cursor can glide from one place to the next. The setting is Smooth Movement, and it is off by default.
- The cursor can leave a trail when it jumps. The settings are Cursor Effects, which is off by default, and Cursor Effect. The nine effects have the names of those in Rex for Mac. They are drawn anew for this app.
- Copied text can light up for a moment. The setting is Play Animation on Copy, and it is off by default.
- Smooth scrolling. The wheel moves the history over a few frames. A touchpad moves it by pixels, and a flick runs on. The view always stops on a whole line. The setting is in Settings > Terminal, and it is on by default.

### Panes

- Panes move when the layout changes. A new pane slides in from its edge, a closed pane slides out, and a zoomed pane grows over the others. The text in a pane stays still while the pane moves. The setting is in Settings > Interface > Animation. It is Snappy, Natural, or Off, as in Rex for Mac. It is for panes only. The sidebar slides as in other GNOME apps. The app does not animate when the desktop has animations off.
- Drag a pane by its header onto another pane. In the middle of that pane, the two swap. Near an edge, the dragged pane goes to that side. A mark shows the new place, and a small picture of the pane follows the pointer. Escape cancels the drag.
- Drop a pane on a tab to move it there, in the toolbar or in the sidebar. Drop it between two tabs to give it a tab of its own. Hold it over a tab for a moment to show that tab. The tabs scroll at their ends.
- Hold Ctrl+Alt to pick up a pane from anywhere on it. This also takes a floating pane back into the layout.
- Hold Ctrl+Alt while you drag a floating pane by its header, and a mark shows where it docks.
- Hold Ctrl+Alt+Shift to move a floating pane from anywhere on it.
- Floating panes have the style class `floating`. A `gtk.css` can use it.
- The command palette is a menu now. It hangs from the search button of the toolbar, the list of sessions from the session button, and Activity from its own button. It looks like the menus of a right click, and a `gtk.css` that styles menus styles it too. A desktop that blurs what is behind menus does the same for the palette. Tab moves down its list, and Shift+Tab moves up.
- A click beside the palette closes it. A question from a script stays, so you can work in a terminal before you answer. Escape cancels it.
- A hidden toolbar shows while the palette hangs from it.

### Sidebar

- Drag the edge of the sidebar to make it wider or narrower, on the left or on the right. The app keeps the width when the sidebar hides and when the app starts again.
- The filter is in the top bar of the sidebar. Before, the bar was empty and the filter was in a row below it.
- One plus button beside the filter opens a menu with New Session and Add Remote Host…. Before, two buttons below the list each had a plus, and looked alike.

### Settings

- Settings stays open when you change a shortcut in Settings > Shortcuts, or go back to its default keys. The row shows the new keys, and the list stays where it was. Before, Settings closed after each change.
- Recording a shortcut asks first when the key is in use. It says which action the key runs, or that the key starts a key sequence. Press Enter to use the key anyway, or press other keys.
- On niri, recording a shortcut also asks when niri takes the key, and says what niri does with it. niri leaves its keys alone while the app records.
- An action no longer shows a key that another action took. Before, both actions showed it.
- On niri, Settings > Shortcuts marks a key that niri takes.
- Settings that are open follow a change from a shortcut, from `rex do`, or from another window. Before, a switch could show the wrong state, and the first click on it did nothing.
- More actions have a default key, for each action that has one in Rex for Mac: split left and up, split where it fits best, next and previous pane, back and forward, next and previous match, and others. The README has the list.
- Mac Shortcuts on Super, in Settings > Shortcuts. It adds the keys of Rex for Mac, with Super in place of Command. It is off by default. On niri, the keys that niri takes are left out.

### Toolbar

- A title of up to 12 characters stays whole when the tabs do not fit. The active tab stays in view when the tabs before it get wider.
- The tabs use all of the free room in the toolbar. The active tab scrolls into view when the tabs do not fit.
- The session button shows the host beside the session's name, not under it. The toolbar is now 46 high, as in other GNOME apps. A `gtk.css` that makes header bars shorter works on it.
- The session button shortens a long name of a session or a host, so the tabs keep their room. Its tooltip has the names in full.
- The close button of a tab stays clear of the title when a `gtk.css` sets the padding of buttons.

## 0.3.0 - 2026-12-29

### Links

- The app opens `rex://` links, as Rex for Mac does. `rex://session/` and a session's ID shows the session. `window_id` and `block_id` in the link name a tab and a pane of it. The link that Copy Session Link copies is one of these.
- `rex://settings` opens Settings, and `rex://settings/terminal` opens a section of it.
- The desktop gives `rex://` links to the app, and starts the app for one. A `rex://` link in a terminal opens with Ctrl+click, and asks nothing.
- A `rex://pair` link shows a message. The app can't pair with a server from a link yet.

### Hosts

- Edit Host…, in the menu of a host and in Settings > Remote Hosts. It changes the address, the name, and the icon of a host. A new name or icon keeps the connection. A new address connects again, and the host keeps its place.
- A host shows its icon from the list of hosts, in the sidebar and in Settings. Rex for Mac sets the same icons.
- With `rex` on this machine, the app reaches an `ssh://` host with the helper that Rex has for its apps, as Rex for Mac does. The helper starts the server on the host if none runs there. It asks for a passphrase once for a connection. Without `rex`, the app runs `ssh` itself, as before.
- An `ssh://` host connects when your login shell there is fish, or another shell that is not a POSIX shell. Before, the host stayed offline, and the reason said only `ssh: ^~^`.
- An `ssh://` host connects when the path of its server's socket has a space, as on a Mac. Before, `ssh` refused the path.

### Sidebar

- The row of a host has a button that collapses the host, which hides its sessions. The row of a session has one that hides its tabs. The buttons show when the pointer is on the row.

### Closing

- Confirm Before Closing, in Settings > General. Closing a tab, a pane, or a session asks first while a program there is working, waits for you, or has just finished. The question names the program. The setting can also ask always, or never.
- The `client.setting.interface.undo_close.confirm` action changes the setting, with the name and the arguments of Rex for Mac.

### Tabs

- A middle click closes a tab of the toolbar. Before, the header bar took the click on Wayland, and nothing happened.
- The close button of a tab of the toolbar closes the tab. Before, it only showed the tab.
- A tab's row in the sidebar has a close button when the pointer is on it. A middle click on the row closes the tab too. Both work for a session that is not on screen, and leave the session on screen as it is.

### Notices

- Dismiss Notice takes away the notice on screen. Before, with a second notice waiting, it took away the waiting one, and the notice on screen stayed.

## 0.2.0 - 2026-12-28

### Colors

- Use System Colors, in Settings > Interface. The window takes the colors of libadwaita in place of the theme's, so it follows the accent color, high contrast, and your own `gtk.css`. Terminals show the same background, and programs that ask for the background color learn it. It is off by default.
- The `client.setting.interface.appearance.system_colors` action turns Use System Colors on and off.

### Menus

- Clicks and menus work while a program changes its title or a host tries to connect. Before, each change made the tabs and the sidebar rows again, which lost clicks and closed menus.
- The menu of a session has Copy Session Link, Move Session Up, and Move Session Down. Collapse Other Sessions keeps the session that you clicked open.
- The menu of a tab has Move into Current Tab, which puts its panes beside the focused pane on screen, and Move to Session.
- The menu of a tab has Mark as Read when the tab is unread. In the sidebar, its rows say Move Tab Up and Move Tab Down.
- The empty part of the toolbar and of the sidebar has a menu, with Customize View to change the color scheme, the toolbar, and the panes.
- The menus of a pane and a terminal have Reset Terminal. They follow the state of the pane, such as Restore Pane for a zoomed one.
- The menu of a host has Retry when the host is offline. Remove Host… there removes the host that you clicked, after a question. Before, it opened a list of all hosts.
- Rows of a menu that can't do anything now are dimmed.

### Hosts and the sidebar

- The sidebar has space above each host. The names and icons of hosts, sessions, and tabs line up.
- A host in the host list with a socket address no longer counts as this computer. The other hosts disappeared from the sidebar when it connected.
- A host that you connect again keeps its place in the sidebar.
- The sidebar in Settings has the colors of its dialog, not the colors of the theme.

## 0.1.1 - 2026-12-13

### Questions, keys, and status

- `rex.ui.pick` with `multiple`: Return ticks a row, and Ctrl+Return sends the ticked rows. Rows show their `icon`, and rows marked `selected` start ticked.
- Hints for key sequences. After the first key of a sequence, the keys that can follow show. The `client.key_hints.show` action shows them on request.
- Problems that the server finds in key bindings show in a toast and in Diagnostics.
- Tabs show how far along a program is, and a symbol for what a blocked program waits for. Activity shows both too.
- Sounds for programs that wait, fail, or finish. They are off by default.

### Hosts

- A host name with no scheme tries HTTPS on port 443, HTTPS on port 7297, and HTTP on port 7297.
- An account before the host, as in `https://root@build.example.ts.net`, asks a login server for that account.
- On a machine with no Rex server, the app keeps the hosts that you add.
- The app speaks API revision 37. Undo Close has a time limit that you set.

### Settings

- Settings has the nine sections of Rex for Mac, with a search field. The Server section shows the server, Tailscale, and paired devices.
- 63 `client.setting` actions, with the names and arguments of Rex for Mac.
- Tabs above or below the panes, or in a sidebar on the left or right. A toolbar that shows on hover or stays hidden.
- Compact panes, a highlight for the active pane, pane headers on hover, padding, and tabs that fill the toolbar.
- Autobalance, focus that follows the mouse, and a pinch that zooms a pane.
- Terminal settings: character spacing, ligatures, bold and italic, smoothing, fallback fonts, contrast, the theme palette for text, bright colors for bold text, cursor blink speed, and selection colors.
- A default folder and a startup command for new sessions, and a choice of SSH agent.
- A label for the app, for `rex -C`.

### Interface

- Menus on a right click: on a tab, a pane header, a terminal, and the rows of the sidebar.
- Files that you drop on a terminal. The app types their paths. For another machine, it copies the files there first.
- The sidebar has a filter for hosts, buttons for a new session and a new tab, and Activity. Sessions drag to a new place.
- A tab shows an icon for each of its panes, in color.
- A pane says when its program ended.
- Rename Tab has a row that restores the default title.
- New actions: Move Tab to New Window, Close Port Forward, and the two that move through a list.

### Changed

- The settings file has new keys. The app reads the old ones.
- Closing the last tab of a session follows the Closing Last Tab setting.
- Links that open another app, such as `ssh://` links, ask first.

## 0.1.0 - 2026-12-13

The first release. It works with Rex server 1.0.

### Install

- An install script.
- Signed package repositories: apt for Debian 13+ and Ubuntu 25.04+, dnf for Fedora 42+, and apk for Alpine 3.22+.
- Release downloads: a `.deb`, an `.rpm`, an `.apk`, an Arch package, and tarballs for glibc and musl systems.

### Sessions, tabs, and panes

- Sessions, tabs, and split panes, live from the server, with zoom and resizing by dragging borders.
- Floating panes that move, resize, and minimize into chips.
- Tabs that you move by dragging them in the toolbar or the sidebar, or with keys. A tab that you drop on another session in the sidebar moves to that session.
- Moving panes in a tab and between tabs, and balancing and resizing splits.
- More windows, and a quick terminal.
- New Tab starts a session when there is no session.

### Terminal

- A terminal drawn by libghostty-vt, with scrollback, selection, copy and paste, middle-click paste, search, and mouse and wheel reports.
- Copy mode with Vim keys.
- Input methods: the text that you compose shows at the cursor, and the input method window opens next to it.
- Ctrl+click opens links. Settings for the cursor shape and blink.
- Large copies from programs, which the app reads from the server in parts. The Let Programs Copy setting stops programs from copying.
- A paste that is larger than the server's message limit fails with a message. The connection stays open.

### Hosts

- The local server, and the hosts in its host list over HTTPS or SSH.
- Dialogs for SSH passphrases and host keys.
- Port forwarding, pairing a phone or tablet, and diagnostics.

### Commands and keys

- A command palette, a session picker, Go to Anything, Go to Directory, Insert Path, Insert File, Activity, and a sidebar with a filter.
- Key bindings from the server's `init.lua`, with key sequences and modes. The defaults follow Ghostty on Linux.
- Shortcuts that you record in Settings, or in the palette with Ctrl+Return.
- Actions that other clients can run when Remote Control is on.

### Appearance and notifications

- 34 built-in themes, and import of Ghostty and iTerm themes.
- Light and dark appearance that follows the desktop.
- Desktop notifications, muted tabs, and unread marks.
