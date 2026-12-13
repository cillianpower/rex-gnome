# Third-party notices

rex-gnome uses the MIT License, in [LICENSE](LICENSE). It uses the work of other projects. This page lists them with their licenses.

## Linked into the app

### libghostty-vt

The terminal core. The app links it statically. `crates/ghostty-vt/src/bindings.rs` comes from its headers.

- Source: https://github.com/ghostty-org/ghostty
- Version: 1.0.2, fetched by `scripts/bootstrap-deps.sh`
- License: MIT

```
MIT License

Copyright (c) 2024 Mitchell Hashimoto, Ghostty contributors

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

### Rust crates

`Cargo.lock` lists the Rust dependencies of the app. All use permissive licenses: MIT, Apache-2.0, ISC, BSD-3-Clause, Unicode-3.0, or a choice of them. `cargo metadata --format-version 1` shows the license of each crate.

### GTK and libadwaita

The app uses the shared libraries of the system.

- GTK 4: https://gtk.org, LGPL-2.1-or-later
- libadwaita: https://gnome.pages.gitlab.gnome.org/libadwaita, LGPL-2.1-or-later

## Used to build, not shipped

- Zig 0.17.1 builds libghostty-vt: https://ziglang.org, MIT
- nFPM 2.49.2 makes the packages: https://nfpm.goreleaser.com, MIT

## Color themes

The built-in themes in `crates/rex-gnome/data/themes` use the colors of these projects.

| Theme | From | License |
| --- | --- | --- |
| Primer Light, Primer Dark | GitHub Primer primitives, https://github.com/primer/primitives | MIT |
| Adwaita, Adwaita Dark | iTerm2 Color Schemes, https://github.com/mbadolato/iTerm2-Color-Schemes | MIT |
| Catppuccin Latte, Catppuccin Mocha | https://github.com/catppuccin/catppuccin | MIT |
| Dracula | https://github.com/dracula/dracula-theme | MIT |
| Gruvbox Light, Gruvbox Dark | https://github.com/morhetz/gruvbox | MIT |
| Nord | https://github.com/nordtheme/nord | MIT |
| Solarized Light, Solarized Dark | https://github.com/altercation/solarized | MIT |
| Tokyo Night | https://github.com/enkia/tokyo-night-vscode-theme | MIT |
| Atom One Dark, Atom One Light, Ayu, Ayu Light, Catppuccin Frappe, Catppuccin Macchiato, Everforest Dark Hard, GitHub Dark, GitHub Light Default, Kanagawa Wave, Material, Monokai Pro, Night Owl, Nord Light, One Half Dark, One Half Light, Rose Pine, Rose Pine Dawn, Selenized Dark, Selenized Light, Zenburn | Ghostty files from iTerm2 Color Schemes, https://github.com/mbadolato/iTerm2-Color-Schemes, which credits each theme's own authors | MIT |

## Names

Rex and Superlogical are names of Superlogical, Inc. Ghostty is a name of its authors. This project is not affiliated with or endorsed by them. It uses these names only to say what it works with. It contains no code, artwork, or other assets from Rex.
