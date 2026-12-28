---
title: Hosts
description: How rex-gnome finds the local Rex server, and how to add remote hosts over HTTPS and SSH.
---

A host is a machine that runs a Rex server. rex-gnome shows the sessions of the local server and of each remote host.

## The Local Server

The app connects to the local Rex server at `$XDG_RUNTIME_DIR/rex/server.sock`. To use another address, set `REX_SERVER` before you start the app.

## Remote Hosts

The app also connects to each host in the host list of the local server. All Rex clients on the machine share this list. Add a host with the `rex` command:

```sh
rex hosts add studio https://studio.example.ts.net
rex hosts add devbox ssh://you@devbox
```

**Add Remote Host…** in the command palette does the same thing.

To change the address, the name, or the icon of a host, right click it in the sidebar and select **Edit Host…**.

On a machine with no Rex server, the app keeps the hosts that you add in `~/.config/rex-gnome/hosts.json`.

## Addresses

An address can be a host name with no scheme, such as `studio.example.ts.net`. The app then tries these addresses, in this order:

1. HTTPS on port 443
2. HTTPS on port 7297
3. HTTP on port 7297

To connect to a login server as an account, put the account before the host, as in `https://root@build.example.ts.net`.

In the session picker, sessions are in groups by host.

## Hosts over SSH

The app reaches an `ssh://` host through your own `ssh` program. It uses your keys, your agent, your `ssh_config`, and your `known_hosts`.

When `ssh` asks for a passphrase or about a new host key, the app shows the question in a dialog.

With `rex` on this machine, the helper that Rex has for its apps runs `ssh`, as in Rex for Mac. It also starts the server on the host. Without `rex`, the app runs `ssh` itself.

## More from the Server

Port forwarding and pairing a phone or tablet work through the `rex` command and the server. **Settings > Server** shows the server, its Tailscale device, and the paired devices. See the [Rex documentation](https://www.superlogical.com/rex/docs/linux/remote-access) for remote access to a server.
