# How the client talks to a Rex server

Every Rex server documents its own API. Read that first: it is complete for
the control connection, and it always matches the server's version.

```sh
curl --unix-socket "$XDG_RUNTIME_DIR/rex/server.sock" http://localhost/llms.txt
rex api list
rex api describe session.view
```

This page covers what the client does with that API, what the server's
documentation leaves out, and a few details that are easy to miss. Everything
under [Findings](#findings) was checked against Rex server 1.0.1 (API
revision 31) and 1.0.2-snapshot (revision 37).

## The two connections

| Connection | Path | Subprotocol | Carries |
| --- | --- | --- | --- |
| Control | `/api/control` | `rex.control.v1` | JSON: one `hello`, then requests, responses, and events |
| Data, one per block | `/api/data` | `rex.data.terminal.v1` | Binary: a handshake, then the block's stream |

A local server listens on a Unix socket. A remote one is reached over HTTPS,
such as a server's Tailscale address, and the same two paths work there as
`wss://`. `rex-protocol` implements both in `control.rs` and `data.rs`.

## What the client does

1. **Connect.** Send `hello` with `api_revision` 37, `api_min_revision` 31,
   and the client's kind, platform, name, version, and label. The welcome's
   `api_revision` is the one the server chose for the connection. Keep the
   welcome's `reconnect_token` to continue the same client after a dropped
   connection.
2. **Bootstrap.** Call `session.list`, then `session.bootstrap` with
   `event_scope: "all"` and every session ID. The client is then attached to
   every session, as Rex for Mac is, so the sidebar can list their tabs.
3. **Follow events.** A `session_view_changed` event carries only a revision.
   If it is higher than the revision held, call `session.view` and replace the
   view. An `active_window_changed` event names the tab in `window_id`, so the
   client shows that tab at once and does not wait for the view. The other
   layout events are ignored, because the view change that follows each one
   carries the result.
4. **Show a block.** Call `data.connect` for a ticket and open a data
   connection with it. See [The terminal stream](#the-terminal-stream).
5. **Own what is on screen.** While the window is active, call
   `session.own_block` with `mode: "take"` for the visible blocks, then
   `terminal.set_theme` and `terminal.resize`. A terminal follows its owner's
   size and colors. The server applies a size only for the owner, so the
   client asks for the size again after the claim succeeds.
6. **Send input.** Keys go to `client.key`, which lets the server's Lua key
   bindings see them first. Paste, mouse, wheel, and focus go to
   `block.event`. Nothing waits for the responses: the server runs these
   methods in the order they arrive.

7. **Share the keymap.** Call `client.keymap` with the app's actions and its
   default bindings. The server lays its configuration file over them and
   returns the bindings to use. See [Keys](#keys).
8. **Answer other clients.** A `client_perform_requested` event asks the
   app to run one of its actions, and a `client_prompt_requested` event
   asks it to put a question to the person. Both are answered with
   `client.reply`.

Focus and the active tab are the session's state, not the client's. Clicking
a pane calls `session.focus_block`, and choosing a tab calls
`session.focus_window`. Every client attached to the session follows.

## The terminal stream

After the handshake, the stream is:

1. A snapshot of the terminal in Ghostty's snapshot format.
2. Everything the program writes, as it writes it.
3. Rex's own messages, in between, as `ESC _ rex1;<nonce>;<json> ESC \`.

`rex_protocol::stream::TerminalDemux` splits these apart. The app restores a
libghostty-vt terminal from the snapshot, feeds it the output, and applies the
messages where they sit in the stream:

- `resize` changes the local terminal's size. The local terminal is never
  resized any other way, so it always matches the server's.
- `theme` sets the default colors and palette.
- `child_exited` says the program ended.

The client never encodes keys and never answers a program's queries. The
server's terminal does both.

## Keys

A key press is looked up before the terminal sees it. `keymap.rs` holds the
resolved bindings, and `actions.rs` the actions and default keys.

- The app spells a pressed key two ways: by what it types without shift,
  such as `ctrl+shift+t`, and by its place on the keyboard, such as
  `ctrl+shift+[KeyT]`. A binding can use either.
- Bindings are tried in the order the server returns them. The first one
  whose action something can perform wins, so a binding to an action this
  app doesn't have falls through to the next.
- A binding to `client.key.forward` is a Lua function. The key goes to
  `client.key` as usual, and the server runs the function. For a sequence,
  the last key is sent with the earlier ones in `prefix`.
- A binding to an action without a dot, or to a block's action, is the
  server's to perform. The app calls `client.action`. Its result's
  `client_actions` lists the app's own actions that the Lua action asked
  for with `rex.client.queue`. The app performs them in order and skips a
  name it doesn't know.
- Modes are the client's to keep. `client.mode.enter` pushes one, and an
  exclusive mode drops the keys it doesn't bind. A mode that isn't
  exclusive hides the key sequences in its `blocked` list from the
  bindings outside it, and those keys then go to the terminal.
  `rex.unbind("pass/ctrl+shift+y")` in `init.lua` blocks a key that way.

## Limits

- The welcome's `limits.max_message_bytes` (1 MiB from Rex 1.0) caps each
  message both ways. The server closes the connection on a larger one,
  which takes every other request with it, so `ControlClient` refuses such
  a request with `CallError::TooLarge` and sends nothing. A paste larger
  than that fails with a toast.
- A terminal stream's snapshot gives each record's length. The demuxer
  gives up on a stream whose snapshot claims more than 512 MiB, and the
  pane opens a new stream.
- The nonce in a stream's `rex1;` messages is compared as the decimal digits
  the server wrote, so `rex1;042;` doesn't match the nonce 42.

## Addresses

A person can type a host name with no scheme. `Endpoint::candidates` gives
the addresses to try, in the order the `rex` command uses:

| Typed | Tried |
| --- | --- |
| `build.example.ts.net` | HTTPS on port 443, HTTPS on port 7297, HTTP on port 7297 |
| `10.0.0.5:9000` | HTTPS on port 9000, HTTP on port 9000 |
| An address with a scheme | That address only |

The app keeps the first address that answers. Each attempt has 10 seconds.

## Revisions

The crate was written against API revisions 31 and 37. One request differs
between them. A close that Undo Close can take back sends `undoable: true`
in revision 31, and `undoable_for_secs` with a number of seconds in revision
37. `ControlClient::add_undo` writes the field for the connection's
revision. `block.close`, `session.close_window`, and `session.destroy` take
it.

A server that chooses a revision from 32 to 36 gets the revision 31 field.
Its own description says which field it takes.

## Hosts over SSH

A host with an `ssh://` address is reached without a new protocol. The app
runs `ssh HOST rex whoami --json` to learn where the server's socket is,
which also starts the user's server there. Then it runs
`ssh -N -L LOCAL:REMOTE HOST` and connects to the local end as it does to a
local server. `ssh.rs` has the details.

## Findings

These are not in the server's documentation.

### The snapshot is framed by records

The stream has no marker where the snapshot ends. The snapshot says so itself:
it is a 10-byte envelope (`GHOSTSNP`, then a little-endian `u16` version)
followed by records, each a `u16` tag, a `u32` payload length, a `u32`
CRC32C, and the payload. The record with tag 6 (FINISH) is the last. The
demux walks the records to find it, and hands the bytes through it to
`ghostty_snapshot_decoder_decode`.

The snapshot format has its own version, 1, with no compatibility promise
yet. libghostty-vt 1.0.2 reads the snapshots of both server versions above.

### Mouse and wheel events

`block.event` accepts `mouse` and `wheel` events but its documentation gives
no payloads. These work:

```json
{"type": "mouse", "payload": {"action": "press", "button": "left", "x": 10, "y": 20, "mods": "shift"}}
{"type": "wheel", "payload": {"delta_x": 0, "delta_y": 1, "delta_mode": 1, "x": 10, "y": 20, "mods": ""}}
```

- `action` is `press`, `release`, or `motion`. Another value is refused.
- `button` is `left`, `middle`, or `right`. Leave it out for a motion with no
  button held.
- `x` and `y` are a cell, counted from 0, as integers. A fraction is refused.
- `mods` is written like the `mods` of `client.key`.
- `delta_y` above zero scrolls down. `delta_mode` is 0 for pixels and 1 for
  lines.
- The server encodes the event for the program only if the program asked for
  mouse events. Otherwise it does nothing.
- One `wheel` event is one step for the program, whatever its delta and its
  mode are. A delta of 0.4 is a step, and so is a delta of 220 pixels. The
  client adds up what a touchpad reports, and sends an event for each row.
  Seen with server 1.0.2-snapshot.3443.

The server does not turn the wheel into arrow keys for a full-screen program
that doesn't track the mouse, such as `less`. The client does, by sending
`arrow_up` and `arrow_down` keys.

### How bindings spell keys

`client.keymap` returns keys in one spelling, whatever the configuration
file or the client wrote. To match a key press against them, spell it the
same way:

- Modifiers come in the order `ctrl`, `alt`, `shift`, `cmd`. `super`,
  `meta`, and `win` all come back as `cmd`.
- Named keys are `enter`, `esc`, `tab`, `space`, `backspace`, `delete`,
  `insert`, `left`, `right`, `up`, `down`, `home`, `end`, `pageup`,
  `pagedown`, and `f1` on. `escape` comes back as `esc`, and `page_up` as
  `pageup`.
- A name the server doesn't know, such as `return`, is kept as written, and
  never matches a key press.
- A key sequence written `ctrl+b>c` comes back as two keys.
- A key in a mode, written `nav/h`, comes back as the key `h` with `mode`
  set to `nav`.

### A status belongs to the process that reported it

A program status (OSC 7501) is removed when the process that was in the
foreground when it arrived exits. A status printed by a shell builtin
belongs to the shell, and stays until the shell exits.

### An exited shell leaves an empty session

When a session's last block closes, its window closes and the session
stays, with no windows. Rex for Mac ends such a session itself, and this
client does the same when its window is the one in use.

### Default window labels

A window's default label is `Window ` and the last eight hex digits of its
ID. Rex for Mac shows the program and its directory for such a window
instead, and so does this client.

### A login server takes the account as a subprotocol

The address `https://root@build.example.ts.net` asks a login server for the
account `root`. The account does not go in the request's address or in a
header of its own. The `rex` command offers a second WebSocket subprotocol,
`rex.as.` and the account's name:

```
Sec-WebSocket-Protocol: rex.control.v1,rex.as.root
```

The data connection does the same, as `rex.data.terminal.v1,rex.as.root`.
This was read from a request of `rex` 1.0.1. It was not tried against a
login server.

## Easy to miss

These are documented, but cost time when missed.

- `client.keymap` returns `diagnostics`: the problems in the key bindings,
  each with a `message` that is ready to show and often a `source` such as
  `init.lua:22`. The app shows the first one in a toast when the list
  changes, and all of them in Diagnostics.
- `terminal.resize` takes `columns` and `rows`. The `resize` message in the
  stream says `cols` and `rows`.
- A data connection is one per client and block. A second one is refused with
  REJECT reason `0x02` until the first is gone.
- A terminal sends `process_changed` again each time a client opens its
  stream, so a pane's header fills in without a separate call. For tabs that
  are not on screen, the client calls `terminal.process`, `terminal.pwd`, and
  `terminal.title` once.
- `session.attach_all` is not enough to open data connections or to own
  blocks. Only `session.attach` and `session.bootstrap` are.

## More that the docs leave out

- A terminal's `clipboard_written` event has `id` and `bytes`, and `text`
  only when the copy is small enough for one message. Otherwise read it with
  `com.superlogical.terminal.clipboard_read`, from offset 0, up to 960 KiB a
  call, until `eof`.
- A floating layer's `layout` rectangles are in the window's coordinates,
  like the layer's `bounds`, not the layer's own.
- `session.move_block` takes an `anchor_block_id` in any tab of the session, so
  it also moves a pane to another tab. The tab that it leaves closes when it was
  the only pane.
- No method makes a tab from a pane that exists, because `session.new_window`
  always starts new blocks. The app makes a tab with a `sleep` in it, moves the
  pane beside it, and detaches the `sleep`. A detached block ends with its
  program, and leaves nothing for Undo Close.
- `client.keymap` takes `overrides`, layers of recorded shortcuts above
  `init.lua`. The app sends the ones recorded in Settings there, with a
  removal for each default key they replace.
- `client.keymap` returns a binding also when one above it has the same key.
  The first in the list is the one that runs. In a layer, that is the one
  that the client wrote last.
- A `defaults` layer can't declare a mode exclusive. Copy mode's keys come
  in that layer, so the app treats the `copy_mode` mode as exclusive itself.
- `focus_history.reverse` goes back through focus changes, and its `cursor`
  continues from the last call. Nothing goes forward, so the app remembers
  where Navigate Back left from.
- Rex for Mac links to a session as `rex://session/` and the session's whole
  ID, such as `rex://session/session:01234567-89ab-cdef-0123-456789abcdef`.
  The link does not say which host has the session.
- Rex for Mac 1.0.2 opens these `rex://` links. Its log names what it does
  with each one.
  - `rex://session/ID?window_id=WINDOW&block_id=BLOCK` shows the session, the
    window, and the block. Both arguments are optional. It does not read
    `window` or `block`, or IDs after the session's in the path.
  - A session that no host has changes nothing, and so does `rex://session/`.
  - `rex://settings` opens Settings, and `rex://settings/terminal` opens a
    section of it.
  - `rex://pair?a=…&n=…&t=…` is the pairing link of `server.pairing.open`. `n`
    is the name of the server. `a` holds where a device reaches the server.
  - It ignores any other `rex://` link.
- `rex __internal ssh-tunnel ssh://[user@]host[:port]` is the helper that Rex
  for Mac runs for an `ssh://` host. rex 1.0.1 for Linux has it too. It is
  not a documented interface. It writes one JSON object to a line.
  - It first runs `sh -c` on the host with a script that calls
    `rex server start --json`, then forwards the server's socket with
    `ssh -L` on a connection that both share.
  - `{"type":"ready","version":1,"network":"unix","socket":…}` names the
    socket on this machine. The helper ends when its input closes.
  - `{"type":"prompt","id":…,"kind":…,"text":…}` is a question of `ssh`.
    `kind` is `confirm` for a host key and `secret` for a passphrase. The
    answer is `{"type":"answer","id":…,"text":…}`, and
    `{"type":"cancel","id":…}` gives none. An answer in a field named
    `answer` is read as an empty one.
  - `{"type":"done","id":…,"reason":…}` ends a question, with `answered` or
    `canceled`.
  - `{"type":"exit","reason":…,"error_kind":…}` ends the helper. The kinds
    seen are `connect`, `auth`, `host_key`, and `no_server`. The reason
    can have more lines, with what `ssh` printed.
  - On Linux it finds `ssh` on the path. `--no-prompt` makes `ssh` ask
    nothing.
- Nothing reports a device asking to pair. The pairing dialog calls
  `server.status` once a second while it is open.
- The `com.superlogical.terminal.upload_begin` stream's direction isn't
  documented, so Insert File copies files to another machine with
  `rex cp`, and Forward Port runs `rex forward open`.
