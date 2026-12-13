# Contributing

Changes of any size are welcome. This page tells you how to set up, check a change, and make a release.

## Before you start

- **Bugs**: open an issue. Say what you did, what you expected, and what happened. Add the app version (`rex-gnome --version`), the Rex server version (`rex version`), and the output of the app when you run it with `RUST_LOG=rex_gnome=debug`.
- **Features**: for a change that is more than small, open an issue first. Then we can agree on the design before you write the code.
- **Ideas**: [docs/mac-parity.md](docs/mac-parity.md) lists what Rex for Mac does that this client does not do yet.

## Set up

The [README](README.md#build-from-source) has the full build steps. In short:

```sh
scripts/bootstrap-deps.sh          # download and build libghostty-vt, once
scripts/tb cargo build             # in the toolbox, or without scripts/tb
scripts/dev-run                    # run the app in your desktop session
```

## Check your change

```sh
scripts/tb scripts/ci              # format, lint, unit tests, release build
scripts/tb scripts/gui-test        # the app, with real key and pointer events
```

CI runs `scripts/ci` on each push and pull request. It also checks that the code builds with Rust 1.92, the oldest supported version.

CI can't run `scripts/gui-test`, because it needs a Rex server. Run it yourself before you send a change. It needs `rex`, `Xvfb`, and `xdotool`. Two of its tests also need `sshd`, `sway`, and `wtype`. Add a test for each thing that a person does with the app.

To check a change on your own GNOME desktop with real input, run the app with `scripts/dev-run`. Then control it with `scripts/desktop-input`. The first lines of that script list the steps it can do.

## The website

The documentation website is in `www/`. It is an [Astro](https://astro.build) site. It needs Node.js 22 or later.

```sh
cd www
npm ci
npm run dev                        # the site, with live updates
npm run build                      # the site and its search index, into www/dist/
npm run preview                    # the built site, with search
```

- The pages are Markdown files in `www/src/content/docs`. `www/src/nav.mjs` lists them in the order of the sidebar.
- The site shows `CHANGELOG.md`, `CONTRIBUTING.md`, `docs/mac-parity.md`, and `docs/protocol.md` as they are. Do not copy them into `www/`.
- Some pages repeat a part of the README. When you change that part of the README, change the page too.

The Pages workflow deploys the site to GitHub Pages on each push to `main` that changes it. It deploys the package repositories of the latest release with it, because a deploy replaces the whole site.

## Style

- `cargo fmt` formats the code. `cargo clippy` must pass with no warnings.
- A comment says why the code is as it is, or what the code alone can't show. It does not repeat the code.
- Action names match the names in Rex for Mac when both apps do the same thing. Then one configuration file works with both. See `actions.rs`.
- The client mirrors the server. It does not keep state that the server has, and it does not guess. When the server documentation leaves out a detail, test it against a server and write the result in [docs/protocol.md](docs/protocol.md).

## Make a release

1. Change `version` in `Cargo.toml`, and run `cargo check` to update `Cargo.lock`.
2. In `CHANGELOG.md`, put the changes under a heading with the version and the date, such as `## 0.2.0 - 2027-01-15`.
3. Add a `<release>` entry to `crates/rex-gnome/data/io.github.grikomsn.RexGnome.metainfo.xml`.
4. Commit, then push a tag that matches the version:

   ```sh
   git tag v0.2.0
   git push origin v0.2.0
   ```

Two workflows then do the rest:

1. The release workflow builds the packages on Debian 13 and Alpine 3.22, the oldest systems that the packages are for.
2. It publishes a GitHub release with the packages, the tarballs, and `SHA256SUMS`. The release notes come from `CHANGELOG.md`.
3. When the release workflow finishes, the Pages workflow starts. It builds the apt, dnf, and apk repositories from the packages of the latest release, and deploys them with the website and the install script.

The workflows sign the packages and the repositories with two keys. They read them from these repository secrets:

| Secret | Contents |
| --- | --- |
| `PACKAGES_GPG_PRIVATE_KEY` | The OpenPGP private key that signs the `.rpm` files and the apt and dnf repositories |
| `APK_PRIVATE_KEY` | The RSA private key, in PEM format, that signs the `.apk` files and the apk repository |

The public keys are in [packaging/keys](packaging/keys). If you replace a key, also replace its public key there. Users who installed from a repository must then import the new key.

`scripts/package` makes the same packages on your own machine, into `dist/`. Without the key variables, the packages are not signed.

## Licensing

The project uses the [MIT License](LICENSE). When you contribute, you agree that your contribution uses the same license. Do not add code, artwork, or other assets from Rex. Rex is not open source.
