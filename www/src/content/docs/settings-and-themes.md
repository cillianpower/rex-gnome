---
title: Settings and Themes
description: Where rex-gnome keeps its settings, and how to use Ghostty and iTerm themes.
---

## Settings

Open the settings with Ctrl+comma, or with **Settings…** in the command palette.

The settings have the nine sections of Rex for Mac: Server, General, Remote Hosts, Interface, Themes, Terminal, Shortcuts, Integrations, and Notifications. A search field finds a setting by its name.

The app keeps the settings in `~/.config/rex-gnome/settings.ini`.

## Setting Actions

Each setting that Rex for Mac has an action for has the same action here. The names start with `client.setting`, such as `client.setting.interface.toolbar.layout`.

The command palette lists the switches and the choices. You can also bind a key to one in `init.lua`, or run one from a script:

```lua
rex.bind("ctrl+shift+l", "client.setting.interface.toolbar.layout", { value = "left" })
```

```sh
rex -C CLIENT do client.setting.interface.panes.density value=compact
```

The arguments are those of Rex for Mac:

| Kind of setting | Arguments |
| --- | --- |
| Switch | `value` is true or false. With no value, the switch turns over. |
| Choice | `value` is one of the choices. With no value, the next choice is selected. |
| Number | `value`, or steps as `increase` or `decrease`, or `reset`. |
| Text | `value` |

## Themes

A theme sets the terminal colors. The window colors follow from them.

To give the window the colors of other GTK apps, turn on Settings > Interface > Use System Colors. The window then follows the accent color, high contrast, and your own `gtk.css`. The theme colors only the text in the terminals.

The action for this setting is `client.setting.interface.appearance.system_colors`. Rex for Mac does not have it.

The app has 34 built-in themes. It follows the light and dark appearance of the desktop.

Rex's own 41 themes are Superlogical's artwork, so the app does not include them.

## Your Own Themes

The app reads themes in [Ghostty's format](https://ghostty.org/docs/features/theme) from these directories:

- `~/.config/rex-gnome/themes`
- `~/.config/ghostty/themes`

**Settings > Themes > Import Theme** also reads iTerm `.itermcolors` files.
