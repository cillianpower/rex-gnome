---
title: Installation
description: Install rex-gnome with the install script, from the apt, dnf, or apk repository, or from a release download.
---

rex-gnome runs on Linux, on x86_64 systems with a recent GNOME platform.

## Quickstart

1. Install a Rex server. rex-gnome is only a client. [Installing Rex on Linux](https://www.superlogical.com/rex/docs/linux/installation) shows how.

2. Run the install script:

   ```sh
   curl -fsSL https://grikomsn.github.io/rex-gnome/install.sh | sh
   ```

3. Open **Rex** from the applications overview, or run `rex-gnome`.

## System Requirements

| Requirement | Supported |
| --- | --- |
| Architecture | x86_64 |
| Rex server | 1.0 or later |
| GTK | 4.18 or later |
| libadwaita | 1.7 or later |
| C library | glibc 2.39 or later, or musl on Alpine 3.22 or later |

Ubuntu 24.04 and other systems with an older GTK or libadwaita can't run rex-gnome.

## What the Script Does

The script picks a method for your system:

| System | What the script does |
| --- | --- |
| Debian 13 or later, Ubuntu 25.04 or later | Adds the apt repository and installs the package |
| Fedora 42 or later | Adds the dnf repository and installs the package |
| Alpine 3.22 or later | Adds the apk repository and installs the package |
| Arch Linux and its derivatives | Installs the package from the latest release |
| Other x86_64 systems | Installs the release tarball into `~/.local`, without root |

With a repository, the system's normal updates also update rex-gnome.

The script has these options:

| Option | Effect |
| --- | --- |
| `--method auto` | Picks the method from the table above. This is the default. |
| `--method repo` | Adds the package repository and installs the package. |
| `--method tarball` | Installs the release tarball into `~/.local`, without root. |
| `--version X.Y.Z` | Installs a release other than the latest. This works with the tarball and on Arch Linux only. |
| `--uninstall` | Removes what `--method tarball` installed. |
| `--help` | Shows the options. |

To pass an option, add `-s --` after `sh`. This command installs into `~/.local` on any system:

```sh
curl -fsSL https://grikomsn.github.io/rex-gnome/install.sh | sh -s -- --method tarball
```

## Debian and Ubuntu

For Debian 13 or later, and Ubuntu 25.04 or later. These commands add the apt repository and install the package:

```sh
sudo mkdir -p /etc/apt/keyrings
curl -fsSL https://grikomsn.github.io/rex-gnome/rex-gnome-packages.asc | sudo tee /etc/apt/keyrings/rex-gnome.asc >/dev/null
printf 'Types: deb\nURIs: https://grikomsn.github.io/rex-gnome/apt/\nSuites: ./\nSigned-By: /etc/apt/keyrings/rex-gnome.asc\n' | sudo tee /etc/apt/sources.list.d/rex-gnome.sources >/dev/null
sudo apt-get update && sudo apt-get install rex-gnome
```

## Fedora

For Fedora 42 or later. These commands add the dnf repository and install the package:

```sh
printf '[rex-gnome]\nname=rex-gnome\nbaseurl=https://grikomsn.github.io/rex-gnome/rpm/\ngpgcheck=1\nrepo_gpgcheck=1\ngpgkey=https://grikomsn.github.io/rex-gnome/rex-gnome-packages.asc\n' | sudo tee /etc/yum.repos.d/rex-gnome.repo >/dev/null
sudo dnf install rex-gnome
```

## Alpine

For Alpine 3.22 or later. These commands add the apk repository and install the package:

```sh
curl -fsSL https://grikomsn.github.io/rex-gnome/rex-gnome.rsa.pub | doas tee /etc/apk/keys/rex-gnome.rsa.pub >/dev/null
echo https://grikomsn.github.io/rex-gnome/apk | doas tee -a /etc/apk/repositories >/dev/null
doas apk add --update-cache rex-gnome
```

## Arch Linux

There is no repository for Arch Linux. Download the `.pkg.tar.zst` file from the [latest release](https://github.com/grikomsn/rex-gnome/releases/latest). Then install it:

```sh
sudo pacman -U rex-gnome-*-x86_64.pkg.tar.zst
```

To update, install the package of a newer release in the same way.

## Downloads

Each [release](https://github.com/grikomsn/rex-gnome/releases) has these files:

- A `.deb` for Debian and Ubuntu
- An `.rpm` for Fedora
- An `.apk` for Alpine
- A `.pkg.tar.zst` for Arch Linux
- A tarball for glibc systems, and a tarball for musl systems
- `SHA256SUMS`, which lists the checksums of the other files

You can also [build from source](/build-from-source/).

## Signing Keys

The repositories and the packages have signatures. Your package manager checks them with these keys:

| Key | Signs |
| --- | --- |
| [`rex-gnome-packages.asc`](https://grikomsn.github.io/rex-gnome/rex-gnome-packages.asc) | The apt and dnf repositories, and the `.rpm` files |
| [`rex-gnome.rsa.pub`](https://grikomsn.github.io/rex-gnome/rex-gnome.rsa.pub) | The apk repository, and the `.apk` files |

The fingerprint of `rex-gnome-packages.asc` is `716D 0BCF E973 5111 A303 A8A9 95FA 924C 216A DDF9`.

## Uninstall

Remove a package with your package manager:

```sh
sudo apt remove rex-gnome     # Debian and Ubuntu
sudo dnf remove rex-gnome     # Fedora
doas apk del rex-gnome        # Alpine
sudo pacman -R rex-gnome      # Arch Linux
```

To remove a tarball install, run the script with `--uninstall`:

```sh
curl -fsSL https://grikomsn.github.io/rex-gnome/install.sh | sh -s -- --uninstall
```
