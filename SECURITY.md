# Security

rex-gnome sends what you type to a Rex server and shows what the server sends back. A flaw in the app can expose a terminal, so please report problems.

## Report a problem

Report it privately with [GitHub's private vulnerability reporting](https://github.com/grikomsn/rex-gnome/security/advisories/new). Do not open a public issue. Tell us:

- what you found
- how to make it happen again
- what an attacker can do with it

Report a flaw in the Rex server, or in Rex's own apps, to Superlogical.

## What the app trusts

- **The servers it connects to.** It connects to the local server and to the hosts in the host list of that server. A remote host can't add hosts.
- **Your own `ssh`.** The app reaches a host with an `ssh://` address through `ssh`, with your keys, agent, and `known_hosts`. When `ssh` asks for a key passphrase or about a new host key, the app shows the question in a dialog and gives your answer to `ssh`. The app does not keep your answer.
- **Other clients, only when you allow it.** Remote Control is off by default. While it is off, the app refuses actions that other clients send.

## What the app does not trust

The app does not trust the output of programs in a terminal. libghostty-vt parses that output, and the output can't make the app run actions.

A program can put text on the clipboard and can ask for a desktop notification, as in other terminals. The Let Programs Copy setting stops programs from using the clipboard. A program can't read the clipboard.

## Check a download

The release workflow signs the packages and the package repositories:

- `packaging/keys/rex-gnome-packages.asc` signs the `.rpm` files and the apt and dnf repositories. Its fingerprint is `716D 0BCF E973 5111 A303 A8A9 95FA 924C 216A DDF9`.
- `packaging/keys/rex-gnome.rsa.pub` signs the `.apk` files and the apk repository.

Each release has a `SHA256SUMS` file. To check a download against it:

```sh
sha256sum --ignore-missing -c SHA256SUMS
```
