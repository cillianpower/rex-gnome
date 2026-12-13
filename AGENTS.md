# Agent directives

rex-gnome is an unofficial GTK 4 client for the Rex terminal multiplexer. The workspace has three crates: `rex-protocol`, `ghostty-vt`, and `rex-gnome`.

## Build and check

- Run builds in the `rex-gnome` toolbox. Use `scripts/tb <command>`.
- Run `scripts/bootstrap-deps.sh` once before the first build. It builds libghostty-vt into `vendor/`.
- Run `scripts/tb scripts/ci` before you finish a change. It runs format, clippy, tests, a release build, and file validators.
- Run `scripts/tb scripts/gui-test` for each change that a person can see or touch. CI does not run it.
- Run one GUI test with `scripts/tb scripts/gui-test <name>`. `--list` shows the names.
- Run `npm run build` in `www/` for each change to the website, or to a Markdown file that it shows.
- Fix all clippy warnings. CI uses `-D warnings`.
- Keep the code buildable with Rust 1.92. CI checks this version.

## Write code

- Add a GUI test in `scripts/gui-test` for each new user-facing behavior.
- Write a comment only to say why, or to say what the code can't show.
- Use the action names of Rex for Mac when the behavior is the same. See `crates/rex-gnome/src/actions.rs`.
- Keep server state on the server. Do not cache or guess server state in the client.
- Test undocumented server behavior against a real server. Record the result in `docs/protocol.md`.
- Keep GIO action names free of `_`. Use the `do` action for names with `_`.

## Do not

- Do not copy code, artwork, themes, or other assets from Rex. Rex is not open source.
- Do not put personal data in tracked files. This includes email addresses, host names, and IP addresses.
- Do not commit `vendor/`, `target/`, `dist/`, or `reference/`.
- Do not commit signing keys. The private keys are repository secrets only.
- Do not run `pkill -f PATTERN` when PATTERN is in your own command line. Write `pkill -f '[r]ex …'`.
- Do not touch the desktop session of the user without a request. Use `scripts/gui-test`, which is private.

## Write docs

- Write short sentences in active voice. Use one idea per sentence.
- Do not use semicolons or em dashes in prose.
- Keep commands, paths, and versions exact.
- Update `README.md`, `CHANGELOG.md`, and `docs/mac-parity.md` when behavior changes.
- Update the page in `www/src/content/docs` when you change the part of `README.md` that it repeats.

## Release

- Follow "Make a release" in `CONTRIBUTING.md`.
- Push a `vX.Y.Z` tag that matches `Cargo.toml`. The release workflow does the rest.
- Build packages on your machine with `scripts/package`. Output goes to `dist/`.
