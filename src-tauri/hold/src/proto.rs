//! The control messages (CONTRACT.md §6–8), JSON in Control frames, `{"t": "<Name>", …}`.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The protocol versions this build speaks.
pub const PROTO_MIN: u32 = 1;
pub const PROTO_MAX: u32 = 1;
pub const MAGIC: &str = "pitwall-hold";
/// The meta file's schema.
pub const SCHEMA: u32 = 1;
/// What this holder can do beyond the frozen core of proto 1.
pub const FEATURES: &[&str] = &["replies-xterm6", "history-lines", "pending-bytes", "notes", "feed", "program-status", "owned-input"];

/// The largest terminal a holder takes (CONTRACT.md §8): a wider screen than any window draws,
/// and a model of it a few MiB at most.
pub const MAX_COLS: u16 = 2048;
pub const MAX_ROWS: u16 = 1024;
pub const MAX_CELLS: u32 = 1 << 20;

/// Whether `cols` × `rows` is a terminal size a holder takes.
pub fn size_ok(cols: u16, rows: u16) -> bool {
    (1..=MAX_COLS).contains(&cols) && (1..=MAX_ROWS).contains(&rows) && cols as u32 * rows as u32 <= MAX_CELLS
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Intent {
    #[default]
    End,
    Keep,
    Handover,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Pty,
    Pipe,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum State {
    Pending,
    Running,
    Exited,
}

/// Whom a terminal's input is for (the `owned-input` feature, CONTRACT.md §8): the program that
/// held the terminal as the input was judged. It goes as the input's note, which a holder without
/// the feature leaves unread.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    /// unix: the terminal's foreground process group. Windows: the program's process.
    pub pid: u32,
    /// Windows: that process's stamp (`meta::stamp`), since a pid is handed out again quickly.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stamp: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ExitInfo {
    pub code: Option<i32>,
    pub signal: Option<i32>,
}

/// A terminal's state as escape sequences (CONTRACT.md §10).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Screen {
    pub seq: u64,
    pub cols: u16,
    pub rows: u16,
    pub alt: bool,
    pub data: String,
    /// base64 of the bytes of a sequence begun and not finished.
    #[serde(default)]
    pub pending: String,
    /// The history's end at this snapshot (`History{before}`): the lines older than the screen it
    /// shows, none of those that scroll off after it.
    #[serde(default)]
    pub history_end: Option<u64>,
    /// The start of a logical line that had scrolled off while its rest was on the screen, as it
    /// stood at this snapshot: it goes below the history and above the screen. It is no line of
    /// the history before `history_end`, since output after the snapshot may still add to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub history_open: Option<String>,
}

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
#[serde(tag = "t")]
pub enum Ctl {
    // The handshake.
    ServerHello { magic: String, proto: [u32; 2], id: String, build: String, nonce: String },
    ClientHello { proto: u32, cid: u64, nonce: String, take: bool, intent: Intent, mac: String },
    Welcome {
        proto: u32,
        epoch: u64,
        kind: Kind,
        state: State,
        child: Option<u32>,
        cols: u16,
        rows: u16,
        exited: Option<ExitInfo>,
        tied: bool,
        features: Vec<String>,
        mac: String,
    },
    Refused { reason: String },

    // Client to holder; each answered by one Done or Failed.
    Start { op: u64 },
    Resize { op: u64, cols: u16, rows: u16 },
    Snapshot { op: u64 },
    Feed { op: u64, data: String },
    History { op: u64, before: Option<u64>, max_lines: u32 },
    Checkpoint { op: Option<u64>, schema: u32, covers: u64, blob: String },
    SetIntent { op: u64, intent: Intent },
    SetMeta { op: u64, tab: Value },
    Signal { op: u64, signal: String },
    Kill { op: u64, #[serde(default)] grace_ms: u64 },
    CloseInput { op: u64 },
    Release { op: u64 },
    Detach { op: u64, intent: Intent },
    Status { op: u64 },
    Trace { op: u64 },

    // Holder to client.
    Done { op: u64, #[serde(default)] result: Value },
    Failed { op: u64, code: String },
    Unsupported { kind: u8 },
    Gap { from: u64, to: u64, screen: Option<Screen> },
    Exited { code: Option<i32>, signal: Option<i32>, seq: u64 },
    Fg { pgid: i32 },
    Evicted,
    Degraded { what: String },
    LogLost { through: u64 },
    /// What the program in the terminal last said of itself (OSC 7501, CONTRACT.md §10): `state`
    /// `idle`, `working`, `blocked`, `done` or `clear` (it took it back, ended or gave the
    /// terminal back to the shell); `kind` with `blocked` alone; `app` the name it gives itself.
    Program {
        state: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        kind: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app: Option<String>,
    },
}

const NAMES: &[&str] = &[
    "ServerHello", "ClientHello", "Welcome", "Refused", "Start", "Resize", "Snapshot", "History",
    "Checkpoint", "SetIntent", "SetMeta", "Signal", "Kill", "CloseInput", "Release", "Detach",
    "Status", "Trace", "Done", "Failed", "Unsupported", "Gap", "Exited", "Fg", "Evicted",
    "Degraded", "LogLost", "Feed", "Program",
];

impl Ctl {
    /// The op a request carries.
    pub fn op(&self) -> Option<u64> {
        use Ctl::*;
        match self {
            Start { op } | Feed { op, .. } | Resize { op, .. } | Snapshot { op } | History { op, .. } | SetIntent { op, .. }
            | SetMeta { op, .. } | Signal { op, .. } | Kill { op, .. } | CloseInput { op } | Release { op }
            | Detach { op, .. } | Status { op } | Trace { op } => Some(*op),
            Checkpoint { op, .. } => *op,
            _ => None,
        }
    }

    pub fn to_json(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("a control message serializes")
    }
}

/// Why a control frame can't be acted on.
#[derive(Debug, PartialEq, Eq)]
pub enum Bad {
    /// Not a JSON object with a string `t`.
    NotJson,
    /// A `t` this build doesn't know; answered `unsupported` when it has an op.
    Unknown { op: Option<u64> },
    /// A known `t` whose fields don't fit; answered `malformed` when it has an op.
    Malformed { op: Option<u64> },
}

pub fn parse(bytes: &[u8]) -> Result<Ctl, Bad> {
    let value: Value = serde_json::from_slice(bytes).map_err(|_| Bad::NotJson)?;
    let name = value.get("t").and_then(Value::as_str).ok_or(Bad::NotJson)?;
    let op = value.get("op").and_then(Value::as_u64);
    if !NAMES.contains(&name) {
        return Err(Bad::Unknown { op });
    }
    serde_json::from_value(value).map_err(|_| Bad::Malformed { op })
}

#[cfg(test)]
mod tests {
    use super::*;

    // An older client reading a newer holder's control, and the reverse, must neither act on a
    // half-understood request nor drop the answer it waits for.
    #[test]
    fn unknown_and_malformed_controls_are_told_apart() {
        assert_eq!(parse(br#"{"t":"Teleport","op":5}"#), Err(Bad::Unknown { op: Some(5) }));
        assert_eq!(parse(br#"{"t":"Resize","op":6,"cols":"wide"}"#), Err(Bad::Malformed { op: Some(6) }));
        assert_eq!(parse(br#"{"t":"Resize","cols":80,"rows":24}"#), Err(Bad::Malformed { op: None }));
        assert_eq!(parse(b"[1]"), Err(Bad::NotJson));
        // Fields a later version adds are skipped.
        assert_eq!(
            parse(br#"{"t":"Kill","op":7,"grace_ms":500,"reason":"quit"}"#),
            Ok(Ctl::Kill { op: 7, grace_ms: 500 })
        );
        let round = Ctl::Gap { from: 1, to: 2, screen: None };
        assert_eq!(parse(&round.to_json()), Ok(round));
    }
}
