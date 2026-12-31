---
title: Keyboard Shortcuts
description: The default keys of rex-gnome, how to change them, and how the app uses the key bindings in init.lua.
---

The default keys follow Ghostty on Linux. Where Ghostty has no key for an action, they follow Rex for Mac, with Ctrl+Shift in place of Command.

## Default Keys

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

## Change a Key

Select a command in the command palette and press Ctrl+Return. Then press the new keys.

You can also use **Settings > Shortcuts**, which stays open while you change more than one.

If the key is in use, the app says what it runs and asks first. On niri, the app also knows the keys that niri takes.

## Mac Shortcuts on Super

**Settings > Shortcuts > Mac Shortcuts on Super** adds the keys of Rex for Mac, with Super in place of Command. The keys above still work. On niri, the keys that niri takes are left out.

## The Quick Terminal

The quick terminal has no default key. To add one, open **GNOME Settings > Keyboard > Custom Shortcuts** and bind this command:

```sh
gapplication action io.github.grikomsn.RexGnome do "'client.quick_terminal.toggle'"
```

## Keys from init.lua

The app reads key bindings from the server's [configuration file](https://www.superlogical.com/rex/docs/customize/keyboard-shortcuts), `init.lua`, the same as Rex's own apps. Key sequences, modes, Lua functions, and custom actions all work:

```lua
rex.bind("ctrl+shift+y", "client.tab.new")
rex.bind("ctrl+b>c", "client.tab.new")
rex.bind("ctrl+shift+d", "pane.split", { direction = "down" })
rex.unbind("ctrl+shift+e")
```

Action names match Rex for Mac where both apps do the same thing, so one file works with both.

To list the actions of this app, run `rex -C CLIENT actions`.

## Hints for Key Sequences

After the first key of a sequence, the app shows the keys that can follow. Press Escape to cancel the sequence.

To turn the hints off, open **Settings > Terminal > Keyboard**. To see them on request, bind a key in the sequence to `client.key_hints.show`:

```lua
rex.bind("ctrl+b>shift+/", "client.key_hints.show")
```

When the server finds a problem in your bindings, the app shows it. **Diagnostics** in the command palette lists every problem.
