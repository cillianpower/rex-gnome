# Changelog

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
