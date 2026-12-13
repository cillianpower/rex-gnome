---
title: What Works
description: The parts of Rex that work in rex-gnome, and the parts that do not work yet.
---

rex-gnome is early. It is usable for daily terminal work with Rex server 1.0.

## Works

- Sessions, tabs, and split panes, live from the server
- Zoom, and floating panes that move, resize, and minimize
- The local server, and hosts over HTTPS and SSH
- Prompts for SSH passphrases and host keys
- Terminal drawing from libghostty-vt: colors, styles, wide characters, box drawing, and links
- Keyboard input, with dead keys, other layouts, and input methods such as Pinyin
- Mouse selection, copy, paste, middle-click paste, and copy mode with Vim keys
- Mouse and wheel reports to programs that ask for them
- Scrollback, search, jumps between prompts, and resizing panes by dragging their borders
- Key bindings from the server's `init.lua`, and shortcuts that you record in the app
- Command palette, Go to Anything, session picker, Activity, and a sidebar with a filter
- Tabs that you drag in the toolbar or the sidebar, with previews, icons, mute, and unread marks
- More windows, and a quick terminal
- Settings, 34 built-in themes, and themes in Ghostty and iTerm formats
- Actions that other clients run, such as `rex -C CLIENT do …`
- Questions from scripts, with `rex.ui.input` and `rex.ui.pick`
- Program status on tabs (OSC 7501), and desktop notifications
- Port forwarding and pairing, through the `rex` command and the server
- Light and dark appearance that follows the desktop

## Not Yet

| Part | Missing |
| --- | --- |
| Terminal drawing | Images (Kitty graphics), and ligatures |
| Mouse | Dropping files on a terminal |
| Tabs | Picture previews of tabs |
| Themes | Rex's own 41 themes, which are Superlogical's artwork |
| Questions from scripts | Picking more than one item |

[Compared with Rex for Mac](/mac-parity/) compares each part with Rex for Mac.
