---
title: Settings and Themes
description: Where rex-gnome keeps its settings, and how to use Ghostty and iTerm themes.
---

## Settings

Open the settings with Ctrl+comma, or with **Settings…** in the command palette.

The settings have six sections: General, Appearance, Terminal, Shortcuts, Notifications, and Hosts.

The app keeps the settings in `~/.config/rex-gnome/settings.ini`.

## Themes

A theme sets the terminal colors. The window colors follow from them.

The app has 34 built-in themes. It follows the light and dark appearance of the desktop.

Rex's own 41 themes are Superlogical's artwork, so the app does not include them.

## Your Own Themes

The app reads themes in [Ghostty's format](https://ghostty.org/docs/features/theme) from these directories:

- `~/.config/rex-gnome/themes`
- `~/.config/ghostty/themes`

**Settings > Terminal > Import Theme** also reads iTerm `.itermcolors` files.
