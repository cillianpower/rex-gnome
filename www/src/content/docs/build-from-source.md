---
title: Build from Source
description: Build rex-gnome with Rust, GTK 4, and libadwaita, on the host or in a toolbox.
---

## What You Need

- Rust 1.92 or later
- GTK 4.18 and libadwaita 1.7 or later, with their development files
- `curl`, `tar`, `xz`, and a C compiler

## Get libghostty-vt

libghostty-vt has no Linux packages. This script downloads its release and the Zig compiler that builds it, checks their checksums, and builds it into `vendor/`. It installs nothing outside the repository.

```sh
scripts/bootstrap-deps.sh
```

## Build

On Fedora:

```sh
sudo dnf install gtk4-devel libadwaita-devel gcc
cargo build --release
target/release/rex-gnome
```

To install your build for your account, with a launcher and an icon, run `scripts/install-local`.

## Build in a Toolbox

A [toolbox](https://containertoolbx.org) keeps development packages off the host. This is useful on an image-based system. The binary runs on the host because both have the same libraries.

`scripts/tb` runs a command in the `rex-gnome` toolbox, or directly when there is no toolbox.

```sh
toolbox create rex-gnome
toolbox run -c rex-gnome sudo dnf install -y gtk4-devel libadwaita-devel gcc
scripts/tb cargo build --release
```

## Develop

```sh
scripts/tb scripts/ci                  # format, lint, unit tests, release build
scripts/tb scripts/gui-test            # the app, with real key and pointer events
scripts/dev-run                        # build, and run in the desktop session
scripts/dev-shot window.png            # save a picture of the running window
scripts/desktop-input click 400 300    # real pointer and key events on a GNOME desktop
scripts/package                        # release packages, into dist/
cargo run -p rex-protocol --example probe   # try the protocol against the local server
```

`scripts/gui-test` starts a private Rex server, a virtual X screen (Xvfb), and a copy of the app. It controls the app with real key and pointer events. It does not touch your desktop, your server, or your settings. `scripts/gui-test --list` shows its tests.

`scripts/desktop-input` checks the app on a real GNOME Wayland desktop. It sends pointer and key events through GNOME's remote desktop service and can save a picture of the screen. It moves your pointer and types into the focused window.

## The Crates

The workspace has three crates:

| Crate | Contents |
| --- | --- |
| [`rex-protocol`](https://github.com/grikomsn/rex-gnome/tree/main/crates/rex-protocol) | The control and data WebSocket protocols, with no UI code |
| [`ghostty-vt`](https://github.com/grikomsn/rex-gnome/tree/main/crates/ghostty-vt) | Safe bindings to the parts of libghostty-vt that the app uses |
| [`rex-gnome`](https://github.com/grikomsn/rex-gnome/tree/main/crates/rex-gnome) | The GTK app |

[Protocol Notes](/protocol/) describes how the app uses the server API. [Contributing](/contributing/) tells you how to send a change and how to make a release.
