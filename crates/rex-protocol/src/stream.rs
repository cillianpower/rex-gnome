//! Splits a terminal's data stream into its parts.
//!
//! A terminal stream starts with a snapshot of the terminal in Ghostty's
//! snapshot format. Then comes everything the terminal's program writes, with
//! Rex's own messages in between. Each Rex message is an APC escape sequence
//! of the form `ESC _ rex1;<nonce>;<json> ESC \`, where `<nonce>` is the
//! channel nonce from the data connection's WELCOME. A sequence with another
//! nonce was printed by a program and belongs to the output.
//!
//! [`TerminalDemux`] takes the stream's bytes in whatever pieces they arrive
//! and yields [`TerminalItem`]s in stream order. It does no I/O.

use serde::Deserialize;
use serde_json::Value;

const SNAPSHOT_MAGIC: &[u8; 8] = b"GHOSTSNP";
const SNAPSHOT_ENVELOPE_LEN: usize = 10;
/// A record header: tag (u16), payload length (u32), CRC32C (u32).
const RECORD_HEADER_LEN: usize = 10;
const RECORD_TAG_FINISH: u16 = 6;

const MESSAGE_START: &[u8] = b"\x1b_rex1;";
const MESSAGE_END: &[u8] = b"\x1b\\";
/// A u64 nonce has at most 20 decimal digits.
const NONCE_MAX_DIGITS: usize = 20;
/// Rex's messages are small. A longer one is treated as program output so
/// that a missing terminator can't hold the stream back forever.
const MESSAGE_MAX_LEN: usize = 256 * 1024;

/// The most bytes a snapshot may take. A terminal keeps about 64 MiB of
/// scrollback, so a snapshot is far smaller than this. A stream that claims
/// more is damaged, and must not be buffered without end.
const SNAPSHOT_MAX_LEN: usize = 512 * 1024 * 1024;

/// The stream is damaged and can't be read any further. Start a new one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error("the terminal stream's snapshot is damaged")]
pub struct DamagedStream;

/// One part of a terminal stream, in stream order.
#[derive(Clone, Debug, PartialEq)]
pub enum TerminalItem {
    /// The complete snapshot that starts a stream, through its FINISH record.
    Snapshot(Vec<u8>),
    /// Bytes the terminal's program wrote. Feed them to the terminal emulator.
    Output(Vec<u8>),
    /// A message from Rex, placed where it is safe to apply.
    Message(RexMessage),
}

/// A message Rex placed in the terminal stream.
#[derive(Clone, Debug, PartialEq)]
pub enum RexMessage {
    /// The terminal's size. One follows the snapshot, and another comes each
    /// time the size changes.
    Resize(Resize),
    /// The terminal's default colors. Each one replaces the one before it.
    Theme(Theme),
    /// The terminal's program exited. The stream stays open.
    ChildExited { exit_code: i64 },
    /// A message type this crate does not know. Skip it.
    Unknown(Value),
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Resize {
    pub cols: u16,
    pub rows: u16,
    #[serde(default)]
    pub cell_width_px: u32,
    #[serde(default)]
    pub cell_height_px: u32,
    #[serde(default)]
    pub owner: Option<String>,
}

/// An sRGB color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Rgb {
    /// Parses `RRGGBB` or `#RRGGBB`.
    pub fn parse(value: &str) -> Option<Self> {
        let hex = value.strip_prefix('#').unwrap_or(value);
        if hex.len() != 6 || !hex.is_ascii() {
            return None;
        }
        let channel = |range: std::ops::Range<usize>| u8::from_str_radix(&hex[range], 16).ok();
        Some(Self {
            r: channel(0..2)?,
            g: channel(2..4)?,
            b: channel(4..6)?,
        })
    }

    /// Formats the color as `RRGGBB`, the form `set_theme` accepts.
    pub fn to_hex(self) -> String {
        format!("{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }
}

/// A terminal's default colors. A color that is `None`, or missing from
/// `palette`, is the built-in one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Theme {
    pub foreground: Option<Rgb>,
    pub background: Option<Rgb>,
    pub cursor: Option<Rgb>,
    /// Changes to the 256-color palette, as `(index, color)`.
    pub palette: Vec<(u8, Rgb)>,
    /// `light` or `dark`, or `None` when the terminal decides from the
    /// background.
    pub scheme: Option<String>,
}

impl Theme {
    fn from_value(value: &Value) -> Self {
        let color = |name: &str| value.get(name).and_then(Value::as_str).and_then(Rgb::parse);
        let palette = value
            .get("palette")
            .and_then(Value::as_array)
            .map(|entries| {
                entries
                    .iter()
                    .filter_map(|entry| {
                        let (index, color) = entry.as_str()?.split_once('=')?;
                        Some((index.trim().parse().ok()?, Rgb::parse(color.trim())?))
                    })
                    .collect()
            })
            .unwrap_or_default();
        Self {
            foreground: color("foreground"),
            background: color("background"),
            cursor: color("cursor"),
            palette,
            scheme: value.get("scheme").and_then(Value::as_str).map(str::to_owned),
        }
    }
}

impl RexMessage {
    fn from_json(json: &[u8]) -> Option<Self> {
        let value: Value = serde_json::from_slice(json).ok()?;
        let message = match value.get("type").and_then(Value::as_str)? {
            "resize" => Resize::deserialize(&value).map(Self::Resize).ok(),
            "theme" => Some(Self::Theme(Theme::from_value(&value))),
            "child_exited" => Some(Self::ChildExited {
                exit_code: value.get("exit_code").and_then(Value::as_i64).unwrap_or(0),
            }),
            _ => None,
        };
        Some(message.unwrap_or(Self::Unknown(value)))
    }
}

enum State {
    /// Collecting the snapshot that starts the stream.
    Snapshot,
    /// Passing output through and picking out Rex's messages.
    Output,
}

/// Splits one terminal stream into snapshot, output, and Rex messages.
///
/// Keep one demux for the life of a stream, including across resumes, which
/// continue the stream at the next byte. A new stream, opened with a new
/// ticket, needs a new demux.
pub struct TerminalDemux {
    /// The channel nonce as the server writes it: in decimal, with no
    /// padding.
    nonce: String,
    state: State,
    /// Bytes received but not yet yielded.
    pending: Vec<u8>,
}

impl TerminalDemux {
    /// Creates a demux for a new stream whose WELCOME carried `nonce`.
    pub fn new(nonce: u64) -> Self {
        Self {
            nonce: nonce.to_string(),
            state: State::Snapshot,
            pending: Vec::new(),
        }
    }

    /// Takes the next bytes of the stream and appends the items they complete
    /// to `out`. After an error the stream can't be read any further.
    pub fn push(&mut self, data: &[u8], out: &mut Vec<TerminalItem>) -> Result<(), DamagedStream> {
        self.pending.extend_from_slice(data);
        if matches!(self.state, State::Snapshot) {
            match snapshot_len(&self.pending) {
                SnapshotScan::Damaged => {
                    // Drop what was buffered, so that a caller that keeps
                    // pushing doesn't keep growing it.
                    self.pending = Vec::new();
                    return Err(DamagedStream);
                }
                SnapshotScan::Incomplete => return Ok(()),
                SnapshotScan::Complete(len) => {
                    let rest = self.pending.split_off(len);
                    out.push(TerminalItem::Snapshot(std::mem::replace(&mut self.pending, rest)));
                }
                // Not a snapshot this crate can frame. Pass everything on as
                // output rather than stalling the stream.
                SnapshotScan::NotASnapshot => {}
            }
            self.state = State::Output;
        }
        self.drain_output(out);
        Ok(())
    }

    fn drain_output(&mut self, out: &mut Vec<TerminalItem>) {
        let mut consumed = 0;
        let mut output_start = 0;
        let pending = &self.pending;

        let flush = |out: &mut Vec<TerminalItem>, from: usize, to: usize| {
            if to > from {
                match out.last_mut() {
                    Some(TerminalItem::Output(bytes)) => bytes.extend_from_slice(&pending[from..to]),
                    _ => out.push(TerminalItem::Output(pending[from..to].to_vec())),
                }
            }
        };

        loop {
            let Some(found) = find(&pending[consumed..], MESSAGE_START) else {
                // Hold back a tail that could be the start of a message.
                let keep = partial_suffix_len(&pending[consumed..], MESSAGE_START);
                consumed = pending.len() - keep;
                break;
            };
            let start = consumed + found;
            let body = start + MESSAGE_START.len();

            match classify(&pending[body..], &self.nonce) {
                Candidate::NeedMore => {
                    consumed = start;
                    break;
                }
                Candidate::NotOurs => {
                    // A program printed it. Keep the bytes in the output and
                    // look for the next message after the marker.
                    consumed = body;
                }
                Candidate::Ours { json_start, end } => {
                    flush(out, output_start, start);
                    let json = &pending[body + json_start..body + end];
                    if let Some(message) = RexMessage::from_json(json) {
                        out.push(TerminalItem::Message(message));
                    }
                    consumed = body + end + MESSAGE_END.len();
                    output_start = consumed;
                }
            }
        }

        flush(out, output_start, consumed);
        self.pending.drain(..consumed);
    }
}

enum Candidate {
    /// The bytes so far could be one of Rex's messages, but it isn't complete.
    NeedMore,
    /// The sequence has another nonce or the wrong shape.
    NotOurs,
    /// One of Rex's messages. Offsets are relative to the body.
    Ours { json_start: usize, end: usize },
}

/// Decides what the bytes after `ESC _ rex1;` are.
fn classify(body: &[u8], nonce: &str) -> Candidate {
    let digits = body.iter().take_while(|byte| byte.is_ascii_digit()).count();
    if digits > NONCE_MAX_DIGITS {
        return Candidate::NotOurs;
    }
    match body.get(digits) {
        None => return Candidate::NeedMore,
        Some(b';') if digits > 0 => {}
        Some(_) => return Candidate::NotOurs,
    }
    // The digits must be the nonce as the server writes it. A program that
    // pads it with zeros hasn't written one of Rex's messages.
    if &body[..digits] != nonce.as_bytes() {
        return Candidate::NotOurs;
    }
    let json_start = digits + 1;
    match find(&body[json_start..], MESSAGE_END) {
        Some(len) => Candidate::Ours {
            json_start,
            end: json_start + len,
        },
        None if body.len() - json_start > MESSAGE_MAX_LEN => Candidate::NotOurs,
        None => Candidate::NeedMore,
    }
}

enum SnapshotScan {
    /// A record claims more bytes than a snapshot can have.
    Damaged,
    Incomplete,
    Complete(usize),
    NotASnapshot,
}

/// Finds where the snapshot at the start of `bytes` ends, by walking its
/// records to the FINISH marker.
fn snapshot_len(bytes: &[u8]) -> SnapshotScan {
    let magic_len = bytes.len().min(SNAPSHOT_MAGIC.len());
    if bytes[..magic_len] != SNAPSHOT_MAGIC[..magic_len] {
        return SnapshotScan::NotASnapshot;
    }
    let mut offset = SNAPSHOT_ENVELOPE_LEN;
    loop {
        let Some(header) = bytes.get(offset..offset + RECORD_HEADER_LEN) else {
            return SnapshotScan::Incomplete;
        };
        let tag = u16::from_le_bytes([header[0], header[1]]);
        let payload_len = u32::from_le_bytes([header[2], header[3], header[4], header[5]]) as usize;
        let end = offset + RECORD_HEADER_LEN + payload_len;
        if end > SNAPSHOT_MAX_LEN {
            return SnapshotScan::Damaged;
        }
        if bytes.len() < end {
            return SnapshotScan::Incomplete;
        }
        if tag == RECORD_TAG_FINISH {
            return SnapshotScan::Complete(end);
        }
        offset = end;
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|window| window == needle)
}

/// The length of the longest suffix of `bytes` that is a proper prefix of
/// `needle`.
fn partial_suffix_len(bytes: &[u8], needle: &[u8]) -> usize {
    let max = bytes.len().min(needle.len() - 1);
    (1..=max)
        .rev()
        .find(|&len| bytes[bytes.len() - len..] == needle[..len])
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONCE: u64 = 15272783452574943389;

    fn record(tag: u16, payload: &[u8]) -> Vec<u8> {
        let mut bytes = tag.to_le_bytes().to_vec();
        bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&[0; 4]);
        bytes.extend_from_slice(payload);
        bytes
    }

    fn snapshot() -> Vec<u8> {
        let mut bytes = b"GHOSTSNP\x01\x00".to_vec();
        bytes.extend(record(1, b"terminal state"));
        bytes.extend(record(5, b""));
        // A history payload that contains the message marker must not confuse
        // the demux: record lengths decide where the snapshot ends.
        bytes.extend(record(4, b"\x1b_rex1;history"));
        bytes.extend(record(RECORD_TAG_FINISH, b""));
        bytes
    }

    fn message(json: &str) -> Vec<u8> {
        format!("\x1b_rex1;{NONCE};{json}\x1b\\").into_bytes()
    }

    fn stream() -> Vec<u8> {
        let mut bytes = snapshot();
        bytes.extend(message(
            r#"{"type":"resize","cols":80,"rows":24,"cell_width_px":8,"cell_height_px":16,"owner":null}"#,
        ));
        bytes.extend(b"hello \x1b[1mworld\x1b[0m");
        bytes.extend(b"\x1b_rex1;42;{\"type\":\"resize\"}\x1b\\");
        bytes.extend(message(r##"{"type":"theme","background":"#101010","foreground":"f0f0f0","palette":["1=ff0000","300=00ff00"],"scheme":"dark"}"##));
        bytes.extend(b"tail");
        bytes.extend(message(r#"{"type":"child_exited","exit_code":3}"#));
        bytes.extend(message(r#"{"type":"from_the_future","x":1}"#));
        bytes
    }

    fn expected() -> Vec<TerminalItem> {
        vec![
            TerminalItem::Snapshot(snapshot()),
            TerminalItem::Message(RexMessage::Resize(Resize {
                cols: 80,
                rows: 24,
                cell_width_px: 8,
                cell_height_px: 16,
                owner: None,
            })),
            TerminalItem::Output(b"hello \x1b[1mworld\x1b[0m\x1b_rex1;42;{\"type\":\"resize\"}\x1b\\".to_vec()),
            TerminalItem::Message(RexMessage::Theme(Theme {
                foreground: Some(Rgb {
                    r: 0xf0,
                    g: 0xf0,
                    b: 0xf0,
                }),
                background: Some(Rgb {
                    r: 0x10,
                    g: 0x10,
                    b: 0x10,
                }),
                cursor: None,
                palette: vec![(1, Rgb { r: 0xff, g: 0, b: 0 })],
                scheme: Some("dark".to_owned()),
            })),
            TerminalItem::Output(b"tail".to_vec()),
            TerminalItem::Message(RexMessage::ChildExited { exit_code: 3 }),
            TerminalItem::Message(RexMessage::Unknown(
                serde_json::json!({"type": "from_the_future", "x": 1}),
            )),
        ]
    }

    /// Joins neighboring outputs, since chunking decides how output is split.
    fn normalize(items: Vec<TerminalItem>) -> Vec<TerminalItem> {
        let mut joined: Vec<TerminalItem> = Vec::new();
        for item in items {
            match (joined.last_mut(), item) {
                (Some(TerminalItem::Output(previous)), TerminalItem::Output(bytes)) => previous.extend(bytes),
                (_, item) => joined.push(item),
            }
        }
        joined
    }

    #[test]
    fn splits_a_stream_delivered_whole() {
        let mut demux = TerminalDemux::new(NONCE);
        let mut out = Vec::new();
        demux.push(&stream(), &mut out).unwrap();
        assert_eq!(normalize(out), expected());
    }

    #[test]
    fn splits_a_stream_delivered_in_any_chunking() {
        let bytes = stream();
        for chunk in [1, 2, 3, 7, 16, 61] {
            let mut demux = TerminalDemux::new(NONCE);
            let mut out = Vec::new();
            for piece in bytes.chunks(chunk) {
                demux.push(piece, &mut out).unwrap();
            }
            assert_eq!(normalize(out), expected(), "chunk size {chunk}");
        }
    }

    #[test]
    fn passes_output_through_without_delay() {
        let mut demux = TerminalDemux::new(NONCE);
        let mut out = Vec::new();
        demux.push(&snapshot(), &mut out).unwrap();
        out.clear();

        // A lone ESC could start a message, so it waits for the next byte.
        demux.push(b"abc\x1b", &mut out).unwrap();
        assert_eq!(out, vec![TerminalItem::Output(b"abc".to_vec())]);
        out.clear();
        demux.push(b"[0m", &mut out).unwrap();
        assert_eq!(out, vec![TerminalItem::Output(b"\x1b[0m".to_vec())]);
    }

    #[test]
    fn treats_look_alikes_as_output() {
        let mut demux = TerminalDemux::new(NONCE);
        let mut out = Vec::new();
        demux.push(&snapshot(), &mut out).unwrap();
        out.clear();

        // The wrong nonce, no nonce, and an unterminated sequence of another
        // nonce all pass through at once.
        demux
            .push(b"\x1b_rex1;7;{}\x1b\\\x1b_rex1;;x\x1b_rex1;9;never ends", &mut out)
            .unwrap();
        assert_eq!(
            normalize(out),
            vec![TerminalItem::Output(
                b"\x1b_rex1;7;{}\x1b\\\x1b_rex1;;x\x1b_rex1;9;never ends".to_vec()
            )]
        );
    }

    #[test]
    fn takes_only_the_nonce_as_the_server_writes_it() {
        let mut demux = TerminalDemux::new(1234567890);
        let mut out = Vec::new();
        demux.push(&snapshot(), &mut out).unwrap();
        out.clear();

        // The same number with a zero in front is a program's own text.
        let padded = b"\x1b_rex1;01234567890;{\"type\":\"child_exited\",\"exit_code\":1}\x1b\\";
        demux.push(padded, &mut out).unwrap();
        assert_eq!(normalize(out.clone()), vec![TerminalItem::Output(padded.to_vec())]);

        out.clear();
        demux
            .push(
                b"\x1b_rex1;1234567890;{\"type\":\"child_exited\",\"exit_code\":1}\x1b\\",
                &mut out,
            )
            .unwrap();
        assert_eq!(
            out,
            vec![TerminalItem::Message(RexMessage::ChildExited { exit_code: 1 })]
        );
    }

    #[test]
    fn gives_up_on_a_snapshot_that_claims_too_much() {
        let mut demux = TerminalDemux::new(NONCE);
        let mut out = Vec::new();
        let mut damaged = b"GHOSTSNP\x01\x00".to_vec();
        damaged.extend(1u16.to_le_bytes());
        damaged.extend(u32::MAX.to_le_bytes());
        damaged.extend([0; 4]);
        assert_eq!(demux.push(&damaged, &mut out), Err(DamagedStream));
        assert!(out.is_empty());
        // Nothing is kept from a damaged stream.
        assert!(demux.pending.is_empty());
    }

    #[test]
    fn passes_a_stream_without_a_snapshot_through() {
        let mut demux = TerminalDemux::new(NONCE);
        let mut out = Vec::new();
        demux.push(b"plain output", &mut out).unwrap();
        assert_eq!(out, vec![TerminalItem::Output(b"plain output".to_vec())]);
    }

    #[test]
    fn parses_colors() {
        assert_eq!(
            Rgb::parse("#0A1b2C"),
            Some(Rgb {
                r: 0x0a,
                g: 0x1b,
                b: 0x2c
            })
        );
        assert_eq!(Rgb::parse("0a1b2c").unwrap().to_hex(), "0a1b2c");
        assert_eq!(Rgb::parse("#fff"), None);
        assert_eq!(Rgb::parse("zzzzzz"), None);
    }
}
