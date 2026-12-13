---
title: What's rex-gnome
description: rex-gnome is an unofficial Rex client for the GNOME desktop, built with GTK 4, libadwaita, and libghostty-vt.
---

rex-gnome is an unofficial [Rex](https://www.superlogical.com/rex) client for the GNOME desktop.

Rex is a terminal multiplexer by Superlogical. A Rex server runs your shells and keeps them running. Clients on other devices show the same sessions. Superlogical makes clients for Mac, iOS, and Windows. rex-gnome is a client for Linux.

![The main window: three panes in a tab, with two more tabs](../../../../docs/screenshot.png)

[Install rex-gnome](/installation/) to get started.

## What rex-gnome Does

**It shows your sessions as they are on the server.** Sessions, tabs, and split panes come live from the server. A change that another client makes shows up here at once.

**It draws the terminal with libghostty-vt.** This is the terminal core of [Ghostty](https://ghostty.org). Colors, styles, wide characters, box drawing, and links all work.

**It connects to more than one server.** The app shows the local server, and each remote host that the server knows. It reaches a host over HTTPS or over SSH. See [Hosts](/hosts/).

**It uses your Rex key bindings.** The app reads the server's `init.lua`, the same as Rex's own apps. One file works with Rex for Mac and with rex-gnome. See [Keyboard Shortcuts](/keyboard-shortcuts/).

**Other programs can control it.** Every action is also a GIO application action, and other Rex clients can run the actions too. See [Scripting](/scripting/).

**It looks like a GNOME app.** The window uses libadwaita, follows the light and dark appearance of the desktop, and takes its colors from the terminal theme. See [Settings and Themes](/settings-and-themes/).

## The Server and the Client

rex-gnome is only a client. It needs a Rex server, which you install from Superlogical. The server runs the shells and keeps their screens and history. The client shows them and sends your keys.

The app keeps no server state of its own. When you close the window, your sessions keep running on the server.

## How Far Along It Is

rex-gnome is early. It is usable for daily terminal work with Rex server 1.0. [What Works](/features/) lists the parts that work and the parts that do not work yet. [Compared with Rex for Mac](/mac-parity/) compares each part with the Mac app.

## Who Makes It

rex-gnome is an independent project. It is not affiliated with or endorsed by Superlogical. The code has the MIT license, the same license as libghostty.

Rex and Superlogical are names of Superlogical, Inc. Ghostty is a name of its authors. This project uses these names only to say what it works with.
