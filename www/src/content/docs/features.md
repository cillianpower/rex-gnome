---
title: What Works
description: The parts of Rex that work in rex-gnome, and the parts that do not work yet.
---

rex-gnome is early. It is usable for daily terminal work with Rex server 1.0.

## Works

- Sessions, tabs, and split panes, live from the server
- Zoom, and floating panes that move, resize, and minimize
- Panes that you drag, to swap with another pane, go beside it, go into another tab, or get a tab of their own
- The local server, and hosts over HTTPS, HTTP, and SSH
- Hosts that the app keeps itself, for a machine with no Rex server
- Accounts of a login server
- Prompts for SSH passphrases and host keys
- Terminal drawing from libghostty-vt: colors, styles, wide characters, box drawing, links, and ligatures
- Keyboard input, with dead keys, other layouts, and input methods such as Pinyin
- Mouse selection, copy, paste, middle-click paste, and copy mode with Vim keys
- Menus on a right click, and files that you drop on a terminal
- Mouse and wheel reports to programs that ask for them
- Scrollback, smooth scrolling, search, jumps between prompts, and resizing panes by dragging their borders
- Motion: panes that slide when they open and close, text that wraps as a pane changes size, and a cursor that can glide and leave a trail
- Key bindings from the server's `init.lua`, with hints for key sequences, and shortcuts that you record in the app
- Command palette, Go to Anything, session picker, Activity, and a sidebar with filters for tabs and hosts
- Tabs above or below the panes, or in a sidebar on the left or right that you can resize
- A toolbar that hides, and that is smaller on a desktop with no buttons in title bars
- Tabs and sessions that you drag to a new place, with previews, pane icons, mute, and unread marks
- A question before a close that ends a program at work, and Undo Close
- More windows, and a quick terminal
- `rex://` links to a session, a tab, a pane, and a section of Settings
- Settings in nine sections, and a `client.setting` action for each setting that Rex for Mac has one for
- 34 built-in themes, and themes in Ghostty and iTerm formats
- Actions that other clients run, such as `rex -C CLIENT do …`
- Questions from scripts, with `rex.ui.input` and `rex.ui.pick`
- Program status on tabs (OSC 7501), with progress, sounds, and desktop notifications
- Port forwarding, pairing, and Tailscale, through the `rex` command and the server
- Light and dark appearance that follows the desktop

## Not Yet

| Part | Missing |
| --- | --- |
| Terminal drawing | Images (Kitty graphics) |
| Files | Quick Look previews of files |
| Tabs | Picture previews of tabs |
| Panes | Dropping a pane on a tab |
| Quick terminal | A key that shows it from any app |
| Links | Pairing with a server from a `rex://pair` link |
| Settings | Some settings of Rex for Mac |
| Themes | Rex's own 41 themes, which are Superlogical's artwork |

[Compared with Rex for Mac](/mac-parity/) compares each part with Rex for Mac.
