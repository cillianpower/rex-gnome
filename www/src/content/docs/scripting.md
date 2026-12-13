---
title: Scripting
description: Run the actions of rex-gnome from other programs, with gapplication or with the rex command.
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

## Questions from Scripts

A Lua script on the server can ask you a question. The app shows `rex.ui.input` and `rex.ui.pick` in the command palette.

With `multiple = true`, `rex.ui.pick` lets you pick several items. Return ticks a row. Ctrl+Return sends the ticked rows.
