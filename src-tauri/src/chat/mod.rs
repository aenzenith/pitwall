//! A chat: the user's `claude` run by the core with no terminal, over stream-json both ways
//! (docs/SOHBET.md; the window's side of every shape is `src/lib/chat/wire.ts`). What is here
//! knows nothing of the core: the process and its environment (`process.rs`), the NDJSON reader
//! (`reader.rs`), what goes over the wire each way (`wire.rs`, `control.rs`), a session's earlier
//! turns read from its log (`history.rs`) and Pitwall's own files about chats (`meta.rs`). The
//! tab, its buffer, its state and its commands are `core/chat.rs`'s.
//!
//! What the process writes (the conversation, thinking, tools' inputs and outputs) is held in
//! the core's memory for its tab alone: never written down, logged, in a snapshot, a record or a
//! backup.

pub mod acp;
pub mod codex;
pub mod control;
pub mod history;
pub mod meta;
pub mod process;
pub mod reader;
pub mod wire;

use serde::{Deserialize, Serialize};

/// A line the core sends down a chat's writer to learn that what it sent before reached the
/// holder (a quit that lets the process run on, `Flushed`): never written to the process. U+001E
/// is a byte no JSON line holds unescaped.
pub const FENCE: &str = "\u{1e}fence";

/// What a chat's shim starts from: Codex's app server's, or an ACP agent's (`acp.rs`).
#[derive(Debug, Clone)]
pub enum Setup {
    Codex(Box<codex::Setup>),
    Acp(Box<acp::Setup>),
}

impl Setup {
    /// The same, its session's earlier turns given to the window (a chat taken back from its
    /// holder).
    pub fn with_history(self) -> Self {
        match self {
            Self::Codex(setup) => Self::Codex(Box::new(codex::Setup { history: true, ..*setup })),
            Self::Acp(setup) => Self::Acp(Box::new(acp::Setup { history: true, ..*setup })),
        }
    }
}

/// The agent's side of a chat's shim (`codex::Codex`, `acp::Acp`): the holder's log handed on.
#[derive(Clone)]
pub enum Side {
    Codex(codex::Codex),
    Acp(acp::Acp),
}

impl Side {
    pub fn heard(&self, line: serde_json::Value, seq: u64) {
        match self {
            Self::Codex(side) => side.heard(line, seq),
            Self::Acp(side) => side.heard(line, seq),
        }
    }

    pub fn written(&self, line: &[u8], note: Option<&[u8]>, seq: u64) {
        match self {
            Self::Codex(side) => side.written(line, note, seq),
            Self::Acp(side) => side.written(line, note, seq),
        }
    }

    pub fn checkpoint(&self) {
        match self {
            Self::Codex(side) => side.checkpoint(),
            Self::Acp(side) => side.checkpoint(),
        }
    }

    /// The holder's log's entry `seq` was read, whatever it held: where a shim's replay ends.
    pub fn seen(&self, seq: u64) {
        match self {
            Self::Codex(side) => side.seen(seq),
            Self::Acp(side) => side.seen(seq),
        }
    }

    pub fn ended(&self, end: reader::End) {
        match self {
            Self::Codex(side) => side.ended(end),
            Self::Acp(side) => side.ended(end),
        }
    }
}

/// A shim set between the core and a chat's process: the core writes `input` and reads `output`,
/// and `side` is handed what the process writes.
pub struct Wire {
    pub input: std::sync::mpsc::Sender<String>,
    pub output: std::sync::mpsc::Receiver<serde_json::Value>,
    pub side: Side,
}

/// A line to the agent and the note the holder keeps beside it.
pub use codex::ToCodex as ToAgent;

/// The shim for `setup`, its lines to the agent going to `to_agent`.
pub fn wire(setup: Setup, to_agent: std::sync::mpsc::Sender<ToAgent>) -> Wire {
    match setup {
        Setup::Codex(setup) => {
            let wire = codex::wire(*setup, to_agent);
            Wire { input: wire.input, output: wire.output, side: Side::Codex(wire.codex) }
        }
        Setup::Acp(setup) => {
            let wire = acp::wire(*setup, to_agent);
            Wire { input: wire.input, output: wire.output, side: Side::Acp(wire.acp) }
        }
    }
}

/// A shim brought back from a checkpoint's snapshot `shim`, its holder's log ending at the entry
/// `until` as the core attached; none when it isn't one this version reads.
pub fn wire_back(setup: Setup, shim: serde_json::Value, until: u64, to_agent: std::sync::mpsc::Sender<ToAgent>) -> Option<Wire> {
    match setup {
        Setup::Codex(setup) => codex::wire_back(*setup, shim, until, to_agent).map(|wire| Wire { input: wire.input, output: wire.output, side: Side::Codex(wire.codex) }),
        Setup::Acp(setup) => acp::wire_back(*setup, shim, until, to_agent).map(|wire| Wire { input: wire.input, output: wire.output, side: Side::Acp(wire.acp) }),
    }
}

/// Where a chat's process stands: the CLI's own `session_state_changed`, and the core's ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatState {
    /// Started, its `initialize` not answered yet.
    Starting,
    Idle,
    Running,
    /// A card waits on the user (a permission, a question, a plan).
    RequiresAction,
    /// The process is gone; the tab stays until it is closed or started again.
    Exited,
}

impl ChatState {
    /// The CLI's word for it, or nothing.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "idle" => Some(Self::Idle),
            "running" => Some(Self::Running),
            "requires_action" => Some(Self::RequiresAction),
            _ => None,
        }
    }
}

/// Why a chat's process ended (`chat-exit`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ChatExitReason {
    /// It was closed (the tab, a quit, chat ↔ terminal), or ended well by itself.
    Closed,
    /// It ended with a failure, or wrote what can't be read.
    Error,
    /// The session it was to go on with has no conversation.
    NotFound,
    /// It ended before it answered its `initialize`.
    StartFailed,
    /// Its session runs elsewhere.
    Elsewhere,
}

/// A chat tab's own part of its `TerminalView` (`wire.ts` `ChatView`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChatView {
    /// Its session's id; known before the process starts (Pitwall makes it).
    pub session: Option<String>,
    pub state: ChatState,
    /// Its session's name, as the CLI or the log names it.
    pub title: Option<String>,
    /// Remote Control is on (`core/chat.rs` `Shared::remote`): the tab shows a phone's mark.
    pub remote: bool,
    /// The agent it talks to: Claude Code's CLI, or Codex's app server through `codex::Shim`.
    pub agent: crate::agent::Agent,
}
