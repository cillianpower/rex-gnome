---
title: Scripting
description: Run the actions of rex-gnome from other programs, with gapplication or with the rex command, and open rex:// links.
---

Other programs can run every action of the app. There are two ways.

## GIO Actions

Every action is also a GIO application action. Run one with `gapplication`:

```sh
gapplication action io.github.grikomsn.RexGnome client.tab.new
```

GIO action names can't contain `_`. To run an action with `_` in its name, or with arguments, use the `do` action:

```sh
gapplication action io.github.grikomsn.RexGnome do "'pane.split {\"direction\": \"down\"}'"
gapplication action io.github.grikomsn.RexGnome do "'client.quick_terminal.toggle'"
```

## Actions from Other Rex Clients

Other Rex clients can also run the actions. This is off by default. To turn it on, open the settings and select **Let Other Clients Run Actions**.

Then run an action with the `rex` command:

```sh
rex -C CLIENT do client.tab.new
rex -C CLIENT do pane.split direction=down
```

To list the actions of the app, run `rex -C CLIENT actions`.

## Links

The app opens `rex://` links, as Rex for Mac does. The desktop starts the app for one, or gives it to the app that runs.

```sh
xdg-open 'rex://session/session:01234567-89ab-cdef-0123-456789abcdef'
xdg-open 'rex://settings/terminal'
```

| Link | What it does |
| --- | --- |
| `rex://session/ID` | Shows the session with that ID, on the host that has it |
| `rex://session/ID?window_id=WINDOW&block_id=BLOCK` | Also shows a tab of the session, and gives a pane the focus. Each of the two is optional. |
| `rex://settings` | Opens Settings |
| `rex://settings/SECTION` | Opens a section: `server`, `general`, `hosts`, `interface`, `themes`, `terminal`, `shortcuts`, `integrations`, or `notifications` |

**Copy Session Link** in the menu of a session copies the first link.

A link does not name a host. The app looks for the session on each host, and waits up to 15 seconds for hosts that are still connecting.

## Questions from Scripts

A Lua script on the server can ask you a question. The app shows `rex.ui.input` and `rex.ui.pick` in the command palette.

With `multiple = true`, `rex.ui.pick` lets you pick several items. Return ticks a row. Ctrl+Return sends the ticked rows.
