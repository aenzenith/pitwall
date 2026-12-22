//! A chat with an agent that speaks the Agent Client Protocol (ACP), version 1 alone, over stdio:
//! its JSON-RPC turned into the frames a chat's `claude` writes and what the core writes to a chat
//! turned into its requests, as `codex.rs` does for Codex's app server, so the core's chat
//! (`core/chat.rs`) and the window's store (`src/lib/chat/store.ts`) run it as they run a Claude
//! one. Nothing here is one agent's: what tells agents apart (the arguments that start its server,
//! its modes' ids, how a model is set, the fields of a call's input that name a command line or an
//! MCP tool) is its `Profile`, Antigravity's (`agy acp`) the first. `Shim` is the translation, a
//! state machine with no I/O of its own, tested on lines as agents wrote them; `wire` sets it
//! between the core and the process, which the core's holder runs.
//!
//! What goes through is held in the shim's memory only for as long as a turn needs it (a call's
//! last state until it ends), never written down or logged. A conversation opened again is replayed
//! by the agent itself (`session/load`), its last turns given to the window as the chat's past and
//! dropped. A permission the agent asks for goes to the window with two answers alone, once or no:
//! an "always" the agent offers is never taken.
//!
//! The process outlives the Pitwall that started it (its holder, CONTRACT.md §11), so the shim can
//! be brought back: each request goes to the holder's log with a note naming its call, and the
//! shim tells the core, after the frames of what it was given, a snapshot of itself to keep as the
//! holder's checkpoint. A Pitwall that comes back rebuilds the shim from it (`wire_back`) and hands
//! it the log's entries after it, so that nothing is asked of the agent twice: what the replay
//! would ask of it, and what the core writes meanwhile, is held until the shim read the log to the
//! entry it ended at as the core attached, which says what was asked already (`Replay`). No
//! checkpoint covers a line the log doesn't hold yet, and none outgrows what the holder takes. ACP
//! replays a conversation only as it is loaded into a new process: the window that comes back is
//! given the turns the shim kept of it (`keep`, its memory only), as it last showed them.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::Path;
use std::process::Command;
use std::sync::{mpsc, Arc, Mutex};
use std::thread;

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::codex::{ToCodex as ToAgent, CHECKPOINT_EVERY};
use super::reader::{self, End};
use crate::i18n::t;
use crate::start::new_uuid;

/// The one version of ACP the shim speaks: an agent that answers another is refused.
pub const PROTOCOL: u64 = 1;
/// The most turns of a conversation's past the window is given, the latest.
const HISTORY_TURNS: usize = 40;
/// The most of a call's output the window is given, its end.
const OUTPUT_MAX: usize = 64 * 1024;
/// The version of the shim's snapshot.
const SNAPSHOT: u64 = 1;
/// The largest note a request carries into the holder's log.
const NOTE_MAX: usize = 1 << 20;
/// JSON-RPC's code for a method the client doesn't serve.
const NO_METHOD: i64 = -32601;
/// What a shim keeps of the turns the window was shown, for a window that comes back after a
/// reattach: at most `HISTORY_TURNS` turns and this many bytes, the oldest let go first. It lives in
/// the checkpoint alone, which the holder keeps in its memory.
const KEPT_BYTES: usize = 2 << 20;
/// The most of one prompt's line: under the holder's line (`LINE_CAP`), with room for its envelope.
const PROMPT_BYTES: usize = pitwall_hold::wire::LINE_CAP - (1 << 20);
/// The most one message's blocks hold (`too_large`): one is refused before it is sent, so that it
/// fits a prompt's line and the checkpoint that holds it while it waits.
pub const MESSAGE_BYTES: usize = 24 << 20;
/// The most the messages waiting for the next turn hold together (`later`); one more is refused.
const QUEUE_BYTES: usize = 24 << 20;
/// The most a snapshot holds, so that the checkpoint (with the core's part and its envelope) fits
/// what the holder takes in one message (`JOIN_CAP`). One bigger sheds what only a window that
/// comes back needs (`shed`), else isn't kept.
const SNAPSHOT_BYTES: usize = 40 << 20;
/// The most of a conversation's past a load holds as it replays (its latest turns), so that a long
/// one never outgrows a checkpoint taken while it loads.
const PAST_BYTES: usize = 8 << 20;

/// What tells one ACP agent from another. Kept with the shim's setup, never read from the agent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Profile {
    /// The agent's id (`agent::Profile::id`): its cards and its refusals' keys.
    pub agent: String,
    /// What follows the program to start its server.
    pub args: Vec<String>,
    /// Pitwall's word for each mode and the agent's id for it, the first the one a chat runs in
    /// where nothing names one.
    pub modes: Vec<(String, String)>,
    /// A model is set through this config option (`session/set_config_option`); none: through
    /// `session/set_model`.
    pub model_option: Option<String>,
    /// The field of an `execute` call's input that holds the command line it runs, and the one
    /// with its note.
    pub command_field: Option<String>,
    pub note_field: Option<String>,
    /// The fields of an `execute` call's input that name an MCP tool's server, the tool and its
    /// arguments.
    pub mcp_fields: Option<[String; 3]>,
    /// What a replayed message of the user's begins with that the agent put there itself (a
    /// mode's own command): left out of the past.
    pub prefixes: Vec<String>,
}

impl Profile {
    /// Antigravity's (`agy acp`): its Normal is the agent's `auto`, Asks its `default` (which asks
    /// before edits and commands), Plan its `plan`; a model's id names its thinking level too.
    pub fn antigravity() -> Self {
        Self {
            agent: "antigravity".into(),
            args: vec!["acp".into()],
            modes: vec![("normal".into(), "auto".into()), ("asks".into(), "default".into()), ("plan".into(), "plan".into())],
            model_option: None,
            command_field: Some("CommandLine".into()),
            note_field: Some("toolSummary".into()),
            mcp_fields: Some(["ServerName".into(), "ToolName".into(), "Arguments".into()]),
            prefixes: vec!["/plan".into()],
        }
    }

    /// The agent's id for Pitwall's mode `word`.
    pub fn mode_id(&self, word: &str) -> Option<&str> {
        self.modes.iter().find(|(known, _)| known == word).map(|(_, id)| id.as_str())
    }

    /// Pitwall's word for the agent's mode `id`.
    pub fn word_of(&self, id: &str) -> Option<&str> {
        self.modes.iter().find(|(_, known)| known == id).map(|(word, _)| word.as_str())
    }

    /// The mode a chat runs in where nothing names one.
    pub fn first_mode(&self) -> &str {
        self.modes.first().map_or("", |(word, _)| word.as_str())
    }

    /// A fixed sentence of the agent's own key (`chatCore.<agent>.<what>`).
    fn say(&self, what: &str) -> String {
        t!(&format!("chatCore.{}.{what}", self.agent))
    }
}

/// What a chat's process opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Opening {
    /// A new conversation: the core takes its id as the tab's session.
    New,
    /// One going on, replayed by the agent as it is loaded.
    Load(String),
}

/// What the shim starts with.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Setup {
    pub profile: Profile,
    pub opening: Opening,
    pub cwd: String,
    /// One of the agent's models; none: its own.
    pub model: Option<String>,
    /// Pitwall's word for the mode (`Profile::modes`).
    pub mode: String,
    /// The conversation's earlier turns go to the window: the tab's first process only.
    pub history: bool,
    /// Pitwall's version, for `clientInfo`.
    pub version: String,
}

/// One line out of the shim: to the agent, or to the core as a chat's frame.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    Agent(Value),
    Core(Value),
}

/// What one of the shim's requests was for: what its note names in the holder's log.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "call")]
enum Call {
    Initialize,
    Open,
    /// The mode set to `id`, for the core's request `request` when it asked.
    Mode { id: String, request: Option<String> },
    Model { id: String, request: Option<String> },
    /// A turn with the messages `uuids`.
    Prompt { uuids: Vec<String> },
}

/// A message of the user's for the agent: its content blocks as ACP takes them.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Message {
    uuid: String,
    blocks: Vec<Value>,
}

/// A permission the agent asked for, open as a card: its request's id and the two options taken.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Card {
    rpc: Value,
    allow: Option<String>,
    reject: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Kind {
    Text,
    Thinking,
}

/// A message of the agent's under way: the window was shown its stream begin unless `unseen` (a
/// reattach), and is given it whole at its end.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Said {
    key: String,
    id: String,
    kind: Kind,
    text: String,
    #[serde(default)]
    unseen: bool,
}

/// A conversation's past as `session/load` replays it, by turn: its latest `HISTORY_TURNS` turns,
/// as many as `PAST_BYTES` hold. A checkpoint taken while it loads keeps it.
#[derive(Default, Serialize, Deserialize)]
struct Past {
    turns: Vec<Vec<Value>>,
    /// How big its turns are as lines.
    #[serde(default)]
    bytes: usize,
    /// The user's words of the message being replayed.
    user: Option<Vec<String>>,
    said: Option<(String, Kind, String)>,
}

#[derive(Serialize, Deserialize)]
pub struct Shim {
    setup: Setup,
    next: u64,
    calls: HashMap<u64, Call>,
    /// The core's `initialize`, until the session is ready.
    init: Option<String>,
    version: Option<String>,
    /// The agent loads a conversation (`loadSession`), takes pictures.
    load: bool,
    images: bool,
    session: Option<String>,
    /// The session is open and set as it was asked: the core's `initialize` may be answered.
    ready: bool,
    /// The requests still unanswered that set the session up as it opens.
    setting: u32,
    /// The conversation's replay is under way (`session/load` unanswered).
    loading: bool,
    #[serde(default)]
    past: Past,
    models: Vec<(String, String)>,
    model: Option<String>,
    modes: Vec<String>,
    /// The agent's mode now, by its id, and the one the chat was asked to run in: no prompt goes
    /// while they differ (`may_prompt`).
    current: Option<String>,
    #[serde(default)]
    asked: Option<String>,
    /// The agent left the asked mode by itself and was set to it again (`mode_kept`): once more,
    /// before a prompt went, stops the chat (`stopped`).
    #[serde(default)]
    again: bool,
    #[serde(default)]
    stopped: bool,
    title: Option<String>,
    commands: Vec<Value>,
    /// The `session/prompt` under way, and the turn's id for its frames.
    prompt: Option<u64>,
    turn: Option<String>,
    /// The core's interrupt, answered as the turn ends.
    stopping: Option<String>,
    later: VecDeque<Message>,
    /// The open cards, each by an id no other card of this chat had (`card_id`: the shim's own
    /// nonce, which a snapshot keeps, and a count).
    cards: HashMap<String, Card>,
    #[serde(default)]
    nonce: String,
    #[serde(default)]
    cards_made: u64,
    /// The turn's calls, each by its id as it last stood.
    tools: HashMap<String, Value>,
    /// The calls the window was shown, by id with the name drawn, and those it was told the end of.
    drawn: HashMap<String, String>,
    done: HashSet<String>,
    said: Option<Said>,
    window: Option<u64>,
    used: Option<u64>,
    state: String,
    /// The latest entry of the holder's log the shim was given.
    seq: u64,
    /// The turns the window was shown, whole, each as its frames (`keep`), and the one under way.
    #[serde(default)]
    kept: VecDeque<Vec<Value>>,
    #[serde(default)]
    going: Vec<Value>,
}

impl Shim {
    pub fn new(setup: Setup) -> Self {
        let model = setup.model.clone();
        Self {
            setup,
            next: 1,
            calls: HashMap::new(),
            init: None,
            version: None,
            load: false,
            images: false,
            session: None,
            ready: false,
            setting: 0,
            loading: false,
            past: Past::default(),
            models: Vec::new(),
            model,
            modes: Vec::new(),
            current: None,
            asked: None,
            again: false,
            stopped: false,
            title: None,
            commands: Vec::new(),
            prompt: None,
            turn: None,
            stopping: None,
            later: VecDeque::new(),
            cards: HashMap::new(),
            nonce: new_uuid().chars().filter(char::is_ascii_hexdigit).take(12).collect(),
            cards_made: 0,
            tools: HashMap::new(),
            drawn: HashMap::new(),
            done: HashSet::new(),
            said: None,
            window: None,
            used: None,
            state: "idle".into(),
            seq: 0,
            kept: VecDeque::new(),
            going: Vec::new(),
        }
    }

    /* ---------- a reattach ---------- */

    /// What the shim is, for a holder's checkpoint.
    pub fn snapshot(&self) -> Value {
        let mut snapshot = serde_json::to_value(self).unwrap_or(Value::Null);
        if let Some(snapshot) = snapshot.as_object_mut() {
            snapshot.insert("v".into(), json!(SNAPSHOT));
        }
        snapshot
    }

    /// `snapshot`, under `SNAPSHOT_BYTES`: one bigger sheds what only a window that comes back
    /// needs (`shed`), and whether it did; none when even that is too big.
    fn bounded(&self) -> Option<(Value, bool)> {
        let mut snapshot = self.snapshot();
        if serde_json::to_vec(&snapshot).map_or(usize::MAX, |bytes| bytes.len()) <= SNAPSHOT_BYTES {
            return Some((snapshot, false));
        }
        shed(&mut snapshot);
        (serde_json::to_vec(&snapshot).map_or(usize::MAX, |bytes| bytes.len()) <= SNAPSHOT_BYTES).then_some((snapshot, true))
    }

    /// The shim `snapshot` was taken of, with `setup` but for what it opens: the session it has,
    /// once it has one. None when the snapshot isn't one this version reads.
    pub fn restore(setup: Setup, snapshot: Value) -> Option<Self> {
        if snapshot.get("v").and_then(Value::as_u64) != Some(SNAPSHOT) {
            return None;
        }
        let mut shim: Self = serde_json::from_value(snapshot).ok()?;
        if shim.nonce.is_empty() {
            shim.nonce = new_uuid().chars().filter(char::is_ascii_hexdigit).take(12).collect();
        }
        let opening = match &shim.session {
            Some(session) => Opening::Load(session.clone()),
            None => shim.setup.opening.clone(),
        };
        shim.setup = Setup { opening, ..setup };
        Some(shim)
    }

    /// A shim brought back to a window that holds nothing: the message under way comes whole at
    /// its end, and the calls under way are shown again, so what comes of them has its row.
    fn back(&mut self) -> Vec<Out> {
        if let Some(said) = self.said.as_mut() {
            said.unseen = true;
        }
        let turn = self.turn_id();
        let mut out = Vec::new();
        // The turns it was shown come first, the one under way with its calls drawn so far (while
        // it is no bigger than all of them may be).
        let going = if size_of(&self.going) <= KEPT_BYTES { self.going.as_slice() } else { &[] };
        if self.setup.history && (!self.kept.is_empty() || !going.is_empty()) {
            let frames: Vec<Value> = self.kept.iter().flatten().chain(going).cloned().collect();
            out.push(Out::Core(json!({ "type": "pitwall", "kind": "history", "frames": frames, "older": null })));
            return out;
        }
        let mut open: Vec<(&String, &String)> = self.drawn.iter().filter(|(id, _)| !self.done.contains(*id)).collect();
        open.sort();
        for (id, name) in open {
            if let Some(call) = self.tools.get(id) {
                let input = tool_of(&self.setup.profile, call).map_or_else(|| json!({}), |(_, input)| input);
                out.push(Out::Core(tool_use(&turn, id, name, input)));
            }
        }
        out
    }

    /// What the window is shown, kept for one that comes back (`back`): a message, its calls and
    /// their results, a turn's end; streams, cards and the shim's own words are not, nor the past
    /// a load replayed, which `finish` keeps by its turns.
    fn keep(&mut self, out: &[Out]) {
        for frame in out.iter().filter_map(|out| match out {
            Out::Core(frame) => Some(frame),
            Out::Agent(_) => None,
        }) {
            match frame.get("type").and_then(Value::as_str) {
                Some("user" | "assistant") => self.going.push(frame.clone()),
                Some("result") => {
                    self.going.push(frame.clone());
                    let turn = std::mem::take(&mut self.going);
                    self.kept_turn(turn);
                }
                _ => {}
            }
        }
    }

    /// A turn kept: the last `HISTORY_TURNS` are, as many of them as `KEPT_BYTES` hold (a turn
    /// bigger than that alone is not).
    fn kept_turn(&mut self, turn: Vec<Value>) {
        if turn.is_empty() || size_of(&turn) > KEPT_BYTES {
            return;
        }
        self.kept.push_back(turn);
        let mut bytes: usize = self.kept.iter().map(|turn| size_of(turn)).sum();
        while self.kept.len() > HISTORY_TURNS || bytes > KEPT_BYTES {
            let Some(gone) = self.kept.pop_front() else {
                break;
            };
            bytes -= size_of(&gone);
        }
    }

    /// A line the shim wrote to the agent, as the holder's log has it with its note: in use the
    /// echo of what was just sent, which changes nothing; after a reattach what was sent after the
    /// snapshot. A request at or past `next` is one this shim never made, its call given back from
    /// its note; an answer to the agent's own request closes the card it answered.
    pub fn written(&mut self, line: &[u8], note: Option<&[u8]>) -> Vec<Out> {
        let mut out = Vec::new();
        let Ok(line) = serde_json::from_slice::<Value>(line) else {
            return out;
        };
        match (line.get("method"), line.get("id")) {
            (Some(_), Some(id)) => {
                let Some(id) = id.as_u64().filter(|id| *id >= self.next) else {
                    return out;
                };
                self.next = id + 1;
                if let Some(call) = note.and_then(|note| serde_json::from_slice::<Call>(note).ok()) {
                    if let Call::Prompt { uuids } = &call {
                        self.later.retain(|message| !uuids.contains(&message.uuid));
                        self.prompt = Some(id);
                        self.turn = Some(new_uuid());
                    }
                    self.calls.insert(id, call);
                }
            }
            (None, Some(id)) => {
                if let Some(card) = self.card_of(id) {
                    self.cards.remove(&card);
                    out.push(Out::Core(json!({ "type": "control_cancel_request", "request_id": card })));
                    self.settled(&mut out);
                }
            }
            _ => {}
        }
        out
    }

    /* ---------- what goes out ---------- */

    fn rpc(&mut self, method: &str, params: Value, call: Call) -> Out {
        let id = self.next;
        self.next += 1;
        self.calls.insert(id, call);
        Out::Agent(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
    }

    fn notify(method: &str, params: Value) -> Out {
        Out::Agent(json!({ "jsonrpc": "2.0", "method": method, "params": params }))
    }

    fn reply_agent(id: Value, result: Value) -> Out {
        Out::Agent(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
    }

    fn reply_core(request: &str, response: Value) -> Out {
        Out::Core(json!({ "type": "control_response", "response": { "subtype": "success", "request_id": request, "response": response } }))
    }

    fn fail_core(request: &str, error: &str) -> Out {
        Out::Core(json!({ "type": "control_response", "response": { "subtype": "error", "request_id": request, "error": error } }))
    }

    fn system(&self, subtype: &str, fields: Value) -> Out {
        let mut frame = json!({ "type": "system", "subtype": subtype, "session_id": self.session });
        if let (Some(frame), Value::Object(fields)) = (frame.as_object_mut(), fields) {
            frame.extend(fields);
        }
        Out::Core(frame)
    }

    fn set_state(&mut self, state: &str, out: &mut Vec<Out>) {
        if self.state != state {
            self.state = state.to_string();
            out.push(self.system("session_state_changed", json!({ "state": state })));
        }
    }

    /// Pitwall's word for the mode the agent runs in now: its own as the profile names it, else
    /// the one asked for.
    fn mode_word(&self) -> String {
        self.current.as_deref().and_then(|id| self.setup.profile.word_of(id)).unwrap_or(&self.setup.mode).to_string()
    }

    fn turn_id(&self) -> Value {
        json!(self.turn)
    }

    /* ---------- from the core ---------- */

    /// A line the core wrote to the chat's process.
    pub fn heard_core(&mut self, frame: Value) -> Vec<Out> {
        match frame.get("type").and_then(Value::as_str) {
            Some("control_request") => self.control(&frame),
            Some("control_response") => self.answer(&frame),
            Some("user") => self.message(&frame),
            _ => Vec::new(),
        }
    }

    fn control(&mut self, frame: &Value) -> Vec<Out> {
        let Some(request) = frame.get("request_id").and_then(Value::as_str).map(str::to_string) else {
            return Vec::new();
        };
        let body = frame.get("request").cloned().unwrap_or(Value::Null);
        let unserved = |shim: &Self| vec![Self::fail_core(&request, &shim.setup.profile.say("unserved"))];
        match body.get("subtype").and_then(Value::as_str).unwrap_or_default() {
            "initialize" => {
                self.init = Some(request);
                // A core that came back to a chat whose last Pitwall never saw its `initialize`
                // answered asks again: answered from what the shim has once it is ready, the agent
                // asked nothing more.
                if self.version.is_some() || self.session.is_some() || self.calls.values().any(|call| matches!(call, Call::Initialize)) {
                    let mut out = Vec::new();
                    self.finish(&mut out);
                    return out;
                }
                let params = json!({ "protocolVersion": PROTOCOL, "clientCapabilities": {}, "clientInfo": { "name": "pitwall", "title": "Pitwall", "version": self.setup.version } });
                vec![self.rpc("initialize", params, Call::Initialize)]
            }
            "interrupt" => {
                let cancelled: Vec<String> = if body.get("cancel_queued").and_then(Value::as_bool) == Some(true) {
                    self.later.drain(..).map(|message| message.uuid).collect()
                } else {
                    Vec::new()
                };
                let (Some(session), Some(_)) = (self.session.clone(), self.prompt) else {
                    let queued: Vec<&str> = self.later.iter().map(|message| message.uuid.as_str()).collect();
                    return vec![Self::reply_core(&request, json!({ "still_queued": queued, "cancelled": cancelled }))];
                };
                let mut out = vec![Self::notify("session/cancel", json!({ "sessionId": session }))];
                self.cards_cancelled(&mut out);
                if let Some(earlier) = self.stopping.replace(request) {
                    out.push(Self::reply_core(&earlier, json!({ "still_queued": [], "cancelled": [] })));
                }
                out
            }
            "set_permission_mode" => {
                let word = body.get("mode").and_then(Value::as_str).unwrap_or_default();
                let Some(id) = self.setup.profile.mode_id(word).map(str::to_string) else {
                    return unserved(self);
                };
                match self.session.clone() {
                    Some(session) if self.modes.is_empty() || self.modes.contains(&id) => {
                        vec![self.rpc("session/set_mode", json!({ "sessionId": session, "modeId": id }), Call::Mode { id, request: Some(request) })]
                    }
                    // Not open yet: it opens in that mode.
                    None => {
                        self.setup.mode = word.to_string();
                        vec![Self::reply_core(&request, json!({}))]
                    }
                    Some(_) => unserved(self),
                }
            }
            "set_model" => {
                let model = body.get("model").and_then(Value::as_str).unwrap_or_default().to_string();
                if model.is_empty() || model == "default" || self.model.as_deref() == Some(model.as_str()) {
                    return vec![Self::reply_core(&request, json!({}))];
                }
                let known = self.models.iter().any(|(id, _)| *id == model);
                match self.session.clone() {
                    Some(session) if known => vec![self.set_model(&session, model, Some(request))],
                    None => {
                        self.model = Some(model);
                        vec![Self::reply_core(&request, json!({}))]
                    }
                    Some(_) => unserved(self),
                }
            }
            "get_settings" => vec![Self::reply_core(&request, json!({ "applied": { "effort": null, "model": self.model } }))],
            "cancel_async_message" => {
                let uuid = body.get("message_uuid").and_then(Value::as_str).unwrap_or_default();
                let before = self.later.len();
                self.later.retain(|message| message.uuid != uuid);
                vec![Self::reply_core(&request, json!({ "cancelled": self.later.len() != before }))]
            }
            "mcp_status" => vec![Self::reply_core(&request, json!({ "mcpServers": [] }))],
            "file_suggestions" => vec![Self::reply_core(&request, json!({ "suggestions": [] }))],
            _ => unserved(self),
        }
    }

    fn set_model(&mut self, session: &str, id: String, request: Option<String>) -> Out {
        match self.setup.profile.model_option.clone() {
            Some(option) => self.rpc("session/set_config_option", json!({ "sessionId": session, "configId": option, "value": id }), Call::Model { id, request }),
            None => self.rpc("session/set_model", json!({ "sessionId": session, "modelId": id }), Call::Model { id, request }),
        }
    }

    /// The user's message (`wire::user_message`): a turn, or one that waits for the turn under way.
    fn message(&mut self, frame: &Value) -> Vec<Out> {
        let uuid = frame.get("uuid").and_then(Value::as_str).map_or_else(new_uuid, str::to_string);
        let mut texts: Vec<String> = Vec::new();
        let mut pictures: Vec<Value> = Vec::new();
        for block in frame.pointer("/message/content").and_then(Value::as_array).into_iter().flatten() {
            match block.get("type").and_then(Value::as_str) {
                Some("text") => texts.push(block.get("text").and_then(Value::as_str).unwrap_or_default().to_string()),
                Some("image") if self.images => {
                    let source = block.get("source");
                    let kind = source.and_then(|source| source.get("media_type")).and_then(Value::as_str);
                    let data = source.and_then(|source| source.get("data")).and_then(Value::as_str);
                    if let (Some(kind), Some(data)) = (kind, data) {
                        pictures.push(json!({ "type": "image", "mimeType": kind, "data": data }));
                    }
                }
                _ => {}
            }
        }
        let text = texts.join("\n");
        let mut blocks = Vec::new();
        if !text.is_empty() {
            blocks.push(json!({ "type": "text", "text": text }));
        }
        blocks.extend(pictures);
        if blocks.is_empty() {
            return Vec::new();
        }
        let message = Message { uuid, blocks };
        let mut out = Vec::new();
        let size = message_size(&message);
        if self.stopped || size > MESSAGE_BYTES {
            let why = if self.stopped { "modeLost" } else { "tooLarge" };
            self.give_back(vec![message], why, &mut out);
            return out;
        }
        if !self.may_prompt() {
            if self.later.iter().map(message_size).sum::<usize>() + size > QUEUE_BYTES {
                self.give_back(vec![message], "queueFull", &mut out);
                return out;
            }
            self.later.push_back(message);
            return out;
        }
        self.start(vec![message], &mut out);
        out
    }

    /// A prompt may go now: the session is open and ready, no turn is under way, no change of its
    /// mode or model waits for the agent's word, and the agent last said it runs in the mode asked.
    fn may_prompt(&self) -> bool {
        self.ready
            && self.init.is_none()
            && self.prompt.is_none()
            && !self.stopped
            && self.session.is_some()
            && self.asked.is_some()
            && self.current == self.asked
            && !self.calls.values().any(|call| matches!(call, Call::Mode { .. } | Call::Model { .. }))
    }

    /// What waits goes as the next turn, once a prompt may go.
    fn go_on(&mut self, out: &mut Vec<Out>) {
        if self.may_prompt() && !self.later.is_empty() {
            let waiting: Vec<Message> = self.later.drain(..).collect();
            self.start(waiting, out);
        }
    }

    /// Messages the agent never got, handed back to the window with the reason (`why`, one of the
    /// profile's sentences): their words go back to the composer.
    fn give_back(&self, messages: Vec<Message>, why: &str, out: &mut Vec<Out>) {
        out.push(Out::Core(json!({ "type": "pitwall", "kind": "error", "reason": why, "text": self.setup.profile.say(why) })));
        if messages.is_empty() {
            return;
        }
        let uuids: Vec<&str> = messages.iter().map(|message| message.uuid.as_str()).collect();
        let text = messages.iter().flat_map(|message| message.blocks.iter()).filter_map(|block| block.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n\n");
        out.push(Out::Core(json!({ "type": "pitwall", "kind": "unsent", "uuids": uuids, "text": text })));
    }

    /// The agent says it runs in a mode other than the one asked, unasked (no change of it under
    /// way): it is set to it again, once; a second time before a prompt went in it, the chat stops.
    fn mode_kept(&mut self, out: &mut Vec<Out>) {
        let (Some(asked), Some(session)) = (self.asked.clone(), self.session.clone()) else {
            return;
        };
        if self.stopped || self.current.as_deref() == Some(asked.as_str()) || self.calls.values().any(|call| matches!(call, Call::Mode { .. })) {
            return;
        }
        if self.again {
            self.stop(out);
            return;
        }
        self.again = true;
        if !self.ready {
            self.setting += 1;
        }
        out.push(self.rpc("session/set_mode", json!({ "sessionId": session, "modeId": asked }), Call::Mode { id: asked, request: None }));
    }

    /// The agent won't stay in the mode asked: the chat takes no more messages. One that hasn't
    /// started doesn't; in one that has, its turn under way ends and what waited goes back to the
    /// window, with the reason.
    fn stop(&mut self, out: &mut Vec<Out>) {
        if self.stopped {
            return;
        }
        self.stopped = true;
        let starting = self.init.is_some() && !self.ready;
        self.failed("mode", out);
        self.cancel_turn(out);
        let waiting: Vec<Message> = self.later.drain(..).collect();
        if !starting || !waiting.is_empty() {
            self.give_back(waiting, "modeLost", out);
        }
    }

    /// A turn with `messages`, one prompt of their blocks, each echoed as the agent took it: of
    /// those waiting, as many as one line to the holder takes (`PROMPT_BYTES`), the first always;
    /// the rest wait for the next turn.
    fn start(&mut self, mut messages: Vec<Message>, out: &mut Vec<Out>) {
        let Some(session) = self.session.clone() else {
            self.later.extend(messages);
            return;
        };
        let mut taken = 0;
        let mut bytes = 0;
        for message in &messages {
            let more = message_size(message);
            if taken > 0 && bytes + more > PROMPT_BYTES {
                break;
            }
            bytes += more;
            taken += 1;
        }
        for message in messages.split_off(taken).into_iter().rev() {
            self.later.push_front(message);
        }
        let blocks: Vec<Value> = messages.iter().flat_map(|message| message.blocks.clone()).collect();
        let uuids = messages.iter().map(|message| message.uuid.clone()).collect();
        out.push(self.rpc("session/prompt", json!({ "sessionId": session, "prompt": blocks }), Call::Prompt { uuids }));
        self.again = false;
        self.prompt = Some(self.next - 1);
        self.turn = Some(new_uuid());
        out.extend(messages.iter().map(echo));
        self.set_state("running", out);
    }

    /// The user's answer to a card (`control::answer_body`): the option once or the one that
    /// refuses, as the agent offered them; a Stop ends the turn too.
    fn answer(&mut self, frame: &Value) -> Vec<Out> {
        let Some(response) = frame.get("response") else {
            return Vec::new();
        };
        let id = response.get("request_id").and_then(Value::as_str).unwrap_or_default().to_string();
        let Some(card) = self.cards.remove(&id) else {
            return Vec::new();
        };
        let body = response.get("response").cloned().unwrap_or(Value::Null);
        let ok = response.get("subtype").and_then(Value::as_str) == Some("success");
        let allow = ok && body.get("behavior").and_then(Value::as_str) == Some("allow");
        let stop = body.get("interrupt").and_then(Value::as_bool) == Some(true);
        let picked = if allow { card.allow } else { card.reject.filter(|_| ok && !stop) };
        let outcome = match picked {
            Some(option) => json!({ "outcome": "selected", "optionId": option }),
            None => json!({ "outcome": "cancelled" }),
        };
        let mut out = vec![Self::reply_agent(card.rpc, json!({ "outcome": outcome }))];
        // A No, as a Stop, ends the turn under way: nothing else of it runs, and its other cards
        // close.
        if !allow {
            self.cancel_turn(&mut out);
        }
        self.settled(&mut out);
        out
    }

    /// The turn under way, if the agent didn't end it already, is cancelled, and every card still
    /// open with it.
    fn cancel_turn(&mut self, out: &mut Vec<Out>) {
        if let Some(session) = self.session.clone().filter(|_| self.prompt.is_some()) {
            out.push(Self::notify("session/cancel", json!({ "sessionId": session })));
            self.cards_cancelled(out);
        }
    }

    /// Every card still open is answered as cancelled and closed (a cancel: ACP's client answers
    /// what it was asked as cancelled).
    fn cards_cancelled(&mut self, out: &mut Vec<Out>) {
        let mut cards: Vec<(String, Card)> = self.cards.drain().collect();
        cards.sort_by(|a, b| (a.0.len(), &a.0).cmp(&(b.0.len(), &b.0)));
        for (id, card) in cards {
            out.push(Self::reply_agent(card.rpc, json!({ "outcome": { "outcome": "cancelled" } })));
            out.push(Out::Core(json!({ "type": "control_cancel_request", "request_id": id })));
        }
    }

    /// No card left open: the turn under way runs on, and with none nothing waits any more.
    fn settled(&mut self, out: &mut Vec<Out>) {
        if !self.cards.is_empty() {
            return;
        }
        let state = if self.prompt.is_some() { "running" } else { "idle" };
        self.set_state(state, out);
    }

    /* ---------- from the agent ---------- */

    /// A line the agent wrote: a reply to one of the shim's requests, a request of its own, or
    /// what it tells.
    pub fn heard_agent(&mut self, line: Value) -> Vec<Out> {
        let method = line.get("method").and_then(Value::as_str).map(str::to_string);
        let id = line.get("id").cloned().filter(|id| !id.is_null());
        let params = line.get("params").cloned().unwrap_or(Value::Null);
        match (method, id) {
            (Some(method), Some(id)) => self.request(&method, id, params),
            (Some(method), None) if method == "session/update" => self.update(&params),
            (Some(_), None) => Vec::new(),
            (None, Some(id)) => {
                let Some(call) = id.as_u64().and_then(|id| self.calls.remove(&id)) else {
                    return Vec::new();
                };
                match line.get("error").filter(|error| !error.is_null()) {
                    Some(error) => self.refused(call, error),
                    None => self.replied(call, line.get("result").cloned().unwrap_or(Value::Null)),
                }
            }
            (None, None) => Vec::new(),
        }
    }

    fn replied(&mut self, call: Call, result: Value) -> Vec<Out> {
        let mut out = Vec::new();
        match call {
            Call::Initialize => {
                if result.get("protocolVersion").and_then(Value::as_u64) != Some(PROTOCOL) {
                    self.failed("protocol", &mut out);
                    return out;
                }
                self.version = result.pointer("/agentInfo/version").and_then(Value::as_str).map(str::to_string);
                self.load = result.pointer("/agentCapabilities/loadSession").and_then(Value::as_bool) == Some(true);
                self.images = result.pointer("/agentCapabilities/promptCapabilities/image").and_then(Value::as_bool) == Some(true);
                let cwd = self.setup.cwd.clone();
                match self.setup.opening.clone() {
                    Opening::New => out.push(self.rpc("session/new", json!({ "cwd": cwd, "mcpServers": [] }), Call::Open)),
                    Opening::Load(session) if self.load => {
                        self.loading = true;
                        self.session = Some(session.clone());
                        out.push(self.rpc("session/load", json!({ "sessionId": session, "cwd": cwd, "mcpServers": [] }), Call::Open));
                    }
                    Opening::Load(_) => self.failed("noSession", &mut out),
                }
            }
            Call::Open => {
                self.loading = false;
                // A session loaded is the one asked for, whatever the answer names.
                let loaded = match &self.setup.opening {
                    Opening::Load(id) => Some(id.clone()),
                    Opening::New => None,
                };
                let Some(session) = loaded.or_else(|| result.get("sessionId").and_then(Value::as_str).map(str::to_string)).or_else(|| self.session.clone()) else {
                    self.failed("noSession", &mut out);
                    return out;
                };
                self.session = Some(session.clone());
                self.took_models(&result);
                if let Some(modes) = result.get("modes").filter(|modes| modes.is_object()) {
                    self.modes = modes.get("availableModes").and_then(Value::as_array).into_iter().flatten().filter_map(|mode| mode.get("id").and_then(Value::as_str)).map(str::to_string).collect();
                    self.current = modes.get("currentModeId").and_then(Value::as_str).map(str::to_string);
                }
                // Neither a new session nor one loaded keeps a mode or a model: the mode is set
                // again, and a model picked, whatever the agent says it runs, and no prompt goes
                // before it took them. One it doesn't offer, or won't take, starts no chat.
                let Some(id) = self.setup.profile.mode_id(&self.setup.mode).map(str::to_string).filter(|id| self.modes.is_empty() || self.modes.contains(id)) else {
                    self.failed("mode", &mut out);
                    return out;
                };
                self.setting += 1;
                self.asked = Some(id.clone());
                out.push(self.rpc("session/set_mode", json!({ "sessionId": session, "modeId": id }), Call::Mode { id, request: None }));
                let now = result.pointer("/models/currentModelId").and_then(Value::as_str).map(str::to_string);
                let picked = self.setup.model.clone();
                self.model = now.or_else(|| self.model.clone().filter(|model| self.models.iter().any(|(id, _)| id == model)));
                if let Some(model) = picked {
                    if !self.models.iter().any(|(id, _)| *id == model) {
                        self.failed("model", &mut out);
                        return out;
                    }
                    self.setting += 1;
                    out.push(self.set_model(&session, model, None));
                }
            }
            // The mode taken is the one asked from then on.
            Call::Mode { id, request } => {
                if let Some(word) = self.setup.profile.word_of(&id).map(str::to_string) {
                    self.setup.mode = word;
                }
                self.current = Some(id.clone());
                self.asked = Some(id);
                if self.ready && self.init.is_none() {
                    out.push(self.system("status", json!({ "status": null, "permissionMode": self.mode_word() })));
                }
                self.settle_setting(request, &mut out);
                self.go_on(&mut out);
            }
            Call::Model { id, request } => {
                self.model = Some(id);
                self.settle_setting(request, &mut out);
                self.go_on(&mut out);
            }
            Call::Prompt { .. } => self.turn_over(Some(&result), None, &mut out),
        }
        out
    }

    fn refused(&mut self, call: Call, error: &Value) -> Vec<Out> {
        let mut out = Vec::new();
        match call {
            Call::Initialize => self.failed("protocol", &mut out),
            Call::Open => {
                self.loading = false;
                self.failed("noSession", &mut out);
            }
            // The session stays as the agent has it; what the window asked for is refused.
            Call::Mode { request: Some(request), .. } | Call::Model { request: Some(request), .. } => {
                out.push(Self::fail_core(&request, &self.setup.profile.say("unserved")));
                self.go_on(&mut out);
            }
            // As it opens, the chat doesn't start: it would run in a mode or on a model not picked.
            // A mode set again after the agent left it, refused, stops the chat.
            Call::Mode { request: None, .. } if self.ready => self.stop(&mut out),
            Call::Mode { request: None, .. } => self.failed("mode", &mut out),
            Call::Model { request: None, .. } => self.failed("model", &mut out),
            Call::Prompt { .. } => self.turn_over(None, Some(error), &mut out),
        }
        out
    }

    /// A request that set the session up was answered (`request`: the core's, answered now); once
    /// none is left as the session opens, it is ready.
    fn settle_setting(&mut self, request: Option<String>, out: &mut Vec<Out>) {
        match request {
            Some(request) => out.push(Self::reply_core(&request, json!({}))),
            None => {
                self.setting = self.setting.saturating_sub(1);
                if self.setting == 0 && !self.ready && self.session.is_some() {
                    self.ready = true;
                    self.finish(out);
                }
            }
        }
    }

    /// The chat can't start: the core's `initialize` fails with the agent's fixed reason.
    fn failed(&mut self, what: &str, out: &mut Vec<Out>) {
        if let Some(request) = self.init.take() {
            out.push(Self::fail_core(&request, &self.setup.profile.say(what)));
        }
    }

    /// The models the agent offers and the one it runs, from its `models` or its model option.
    fn took_models(&mut self, result: &Value) {
        if let Some(models) = result.pointer("/models/availableModels").and_then(Value::as_array) {
            self.models = models.iter().filter_map(|model| Some((model.get("modelId")?.as_str()?.to_string(), model.get("name").and_then(Value::as_str).unwrap_or_default().to_string()))).collect();
        }
        self.took_options(result.get("configOptions"));
    }

    fn took_options(&mut self, options: Option<&Value>) {
        let Some(option) = self.setup.profile.model_option.clone() else {
            return;
        };
        let Some(found) = options.and_then(Value::as_array).into_iter().flatten().find(|found| found.get("id").and_then(Value::as_str) == Some(option.as_str())) else {
            return;
        };
        if let Some(choices) = found.get("options").and_then(Value::as_array) {
            self.models = choices.iter().filter_map(|choice| Some((choice.get("value")?.as_str()?.to_string(), choice.get("name").and_then(Value::as_str).unwrap_or_default().to_string()))).collect();
        }
        if let Some(value) = found.get("currentValue").and_then(Value::as_str) {
            self.model = Some(value.to_string());
        }
    }

    /// The session is ready and the core asked: its past, the answer to its `initialize`, the
    /// session's `init` and its title.
    fn finish(&mut self, out: &mut Vec<Out>) {
        if !self.ready {
            return;
        }
        let Some(request) = self.init.take() else {
            return;
        };
        let past = self.past_turns();
        if self.setup.history && !past.is_empty() {
            let frames: Vec<Value> = past.iter().flatten().cloned().collect();
            out.push(Out::Core(json!({ "type": "pitwall", "kind": "history", "frames": frames, "older": null })));
        }
        // Kept for a window that comes back, whichever process showed them.
        for turn in past {
            self.kept_turn(turn);
        }
        let models: Vec<Value> = self.models.iter().map(|(id, name)| json!({ "value": id, "displayName": if name.is_empty() { id } else { name }, "description": null, "supportsEffort": false, "supportedEffortLevels": [] })).collect();
        let mode = self.mode_word();
        out.push(Self::reply_core(
            &request,
            json!({ "claude_code_version": self.version, "commands": self.commands, "agents": [], "models": models, "current_permission_mode": mode, "capabilities": ["acp", self.setup.profile.agent] }),
        ));
        out.push(self.system("init", json!({ "model": self.model, "permissionMode": mode, "cwd": self.setup.cwd, "tools": [], "mcp_servers": [] })));
        if let Some(title) = self.title.clone() {
            out.push(self.system("session_title_changed", json!({ "title": title })));
        }
        self.go_on(out);
    }

    /// The open card of the agent's request `id`, by the id and its type (`7` and `"7"` are two).
    fn card_of(&self, id: &Value) -> Option<String> {
        self.cards.iter().find(|(_, card)| card.rpc == *id).map(|(card, _)| card.clone())
    }

    fn request(&mut self, method: &str, id: Value, params: Value) -> Vec<Out> {
        if method != "session/request_permission" {
            return vec![Out::Agent(json!({ "jsonrpc": "2.0", "id": id, "error": { "code": NO_METHOD, "message": "Method not found" } }))];
        }
        let mut out = Vec::new();
        let call = params.get("toolCall").cloned().unwrap_or(Value::Null);
        let tool = self.tool_heard(&call, true, &mut out);
        let options = params.get("options").and_then(Value::as_array).cloned().unwrap_or_default();
        let option = |kind: &str| options.iter().find(|option| option.get("kind").and_then(Value::as_str) == Some(kind)).and_then(|option| option.get("optionId")).and_then(Value::as_str).map(str::to_string);
        let (allow, reject) = (option("allow_once"), option("reject_once"));
        // Only "once" is ever allowed: an agent that offers no such answer is refused at once, and
        // its turn ends as a No ends it. So is a request whose id a card still open has.
        let open = self.card_of(&id).is_some();
        if allow.is_none() || open {
            let outcome = reject.filter(|_| !open).map_or_else(|| json!({ "outcome": "cancelled" }), |option| json!({ "outcome": "selected", "optionId": option }));
            out.push(Self::reply_agent(id, json!({ "outcome": outcome })));
            self.cancel_turn(&mut out);
            self.settled(&mut out);
            return out;
        }
        self.cards_made += 1;
        let card = format!("acp-{}-{}", self.nonce, self.cards_made);
        let call_id = call.get("toolCallId").and_then(Value::as_str).unwrap_or_default().to_string();
        let (name, input) = tool.unwrap_or_else(|| (call.get("title").and_then(Value::as_str).unwrap_or("tool").to_string(), json!({})));
        let tool_use_id = if call_id.is_empty() { card.clone() } else { call_id };
        self.cards.insert(card.clone(), Card { rpc: id, allow, reject });
        out.push(Out::Core(json!({ "type": "control_request", "request_id": card, "request": { "subtype": "can_use_tool", "tool_name": name, "input": input, "tool_use_id": tool_use_id, "agent": self.setup.profile.agent } })));
        self.set_state("requires_action", &mut out);
        out
    }

    fn update(&mut self, params: &Value) -> Vec<Out> {
        let mut out = Vec::new();
        let update = params.get("update").cloned().unwrap_or(Value::Null);
        let kind = update.get("sessionUpdate").and_then(Value::as_str).unwrap_or_default();
        if self.loading && matches!(kind, "user_message_chunk" | "agent_message_chunk" | "agent_thought_chunk" | "tool_call" | "tool_call_update") {
            self.replayed(kind, &update);
            return out;
        }
        match kind {
            "agent_message_chunk" => self.chunk(&update, Kind::Text, &mut out),
            "agent_thought_chunk" => self.chunk(&update, Kind::Thinking, &mut out),
            "tool_call" | "tool_call_update" => {
                self.tool_heard(&update, false, &mut out);
            }
            "available_commands_update" => {
                self.commands = update
                    .get("availableCommands")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|command| {
                        let name = command.get("name").and_then(Value::as_str)?;
                        let mut entry = json!({ "name": name, "description": command.get("description").and_then(Value::as_str).unwrap_or_default() });
                        if let Some(hint) = command.pointer("/input/hint").and_then(Value::as_str) {
                            entry["argumentHint"] = json!(hint);
                        }
                        Some(entry)
                    })
                    .collect();
                if self.init.is_none() && self.ready {
                    out.push(self.system("commands_changed", json!({ "commands": self.commands })));
                }
            }
            "current_mode_update" => {
                self.current = update.get("currentModeId").and_then(Value::as_str).map(str::to_string);
                if self.ready && self.init.is_none() {
                    out.push(self.system("status", json!({ "status": null, "permissionMode": self.mode_word() })));
                }
                self.mode_kept(&mut out);
            }
            "config_option_update" => self.took_options(update.get("configOptions")),
            "session_info_update" => {
                if let Some(title) = update.get("title").and_then(Value::as_str).map(str::trim).filter(|title| !title.is_empty()) {
                    if self.title.as_deref() != Some(title) {
                        self.title = Some(title.to_string());
                        if self.init.is_none() && self.ready {
                            out.push(self.system("session_title_changed", json!({ "title": title })));
                        }
                    }
                }
            }
            "usage_update" => {
                self.used = update.get("used").and_then(Value::as_u64).or(self.used);
                self.window = update.get("size").and_then(Value::as_u64).or(self.window);
            }
            _ => {}
        }
        out
    }

    /// A piece of the agent's message or thinking: its stream begins with the first, by the
    /// message's id (a question the agent puts has none).
    fn chunk(&mut self, update: &Value, kind: Kind, out: &mut Vec<Out>) {
        let Some(text) = update.pointer("/content/text").and_then(Value::as_str) else {
            return;
        };
        let key = update.get("messageId").and_then(Value::as_str).unwrap_or_default().to_string();
        if self.said.as_ref().is_some_and(|said| said.key != key || said.kind != kind) {
            self.said_end(out);
        }
        if self.said.is_none() {
            let id = if key.is_empty() { format!("acp-{}", new_uuid()) } else { format!("{}-{key}", self.turn.as_deref().unwrap_or("turn")) };
            let block = match kind {
                Kind::Text => json!({ "type": "text", "text": "" }),
                Kind::Thinking => json!({ "type": "thinking", "thinking": "" }),
            };
            out.push(stream(json!({ "type": "message_start", "message": { "id": id, "role": "assistant" } })));
            out.push(stream(json!({ "type": "content_block_start", "index": 0, "content_block": block })));
            self.said = Some(Said { key, id, kind, text: String::new(), unseen: false });
        }
        let Some(said) = self.said.as_mut() else {
            return;
        };
        said.text.push_str(text);
        if !said.unseen {
            let delta = match kind {
                Kind::Text => json!({ "type": "text_delta", "text": text }),
                Kind::Thinking => json!({ "type": "thinking_delta", "thinking": text }),
            };
            out.push(stream(json!({ "type": "content_block_delta", "index": 0, "delta": delta })));
        }
    }

    /// The message under way ends: its stream, and the message whole with what the context holds.
    fn said_end(&mut self, out: &mut Vec<Out>) {
        let Some(said) = self.said.take() else {
            return;
        };
        if !said.unseen {
            out.push(stream(json!({ "type": "content_block_stop", "index": 0 })));
            out.push(stream(json!({ "type": "message_stop" })));
        }
        let block = match said.kind {
            Kind::Text => json!({ "type": "text", "text": said.text }),
            Kind::Thinking => json!({ "type": "thinking", "thinking": said.text }),
        };
        let mut message = json!({ "id": said.id, "role": "assistant", "content": [block] });
        if let Some(used) = self.used.filter(|_| said.kind == Kind::Text) {
            message["usage"] = json!({ "input_tokens": used, "output_tokens": 0, "cache_read_input_tokens": 0, "cache_creation_input_tokens": 0 });
        }
        out.push(Out::Core(json!({ "type": "assistant", "uuid": self.turn, "message": message, "parent_tool_use_id": null })));
    }

    /// A call as it stands now (`tool_call`, `tool_call_update`, a permission's `toolCall`): its
    /// row once there is enough of it to draw (an edit with its change, or its end), what came of
    /// it once it ended. Its name and input as the window draws it, when it has a row.
    fn tool_heard(&mut self, update: &Value, asked: bool, out: &mut Vec<Out>) -> Option<(String, Value)> {
        let id = update.get("toolCallId").and_then(Value::as_str)?.to_string();
        let call = self.tools.entry(id.clone()).or_insert_with(|| json!({}));
        if let (Some(call), Some(update)) = (call.as_object_mut(), update.as_object()) {
            for (key, value) in update {
                if key != "sessionUpdate" {
                    call.insert(key.clone(), value.clone());
                }
            }
        }
        let call = call.clone();
        let status = call.get("status").and_then(Value::as_str).unwrap_or_default();
        let ended = matches!(status, "completed" | "failed");
        let tool = tool_of(&self.setup.profile, &call);
        let turn = self.turn_id();
        if !self.drawn.contains_key(&id) {
            let ready = asked || ended || call.get("kind").and_then(Value::as_str) != Some("edit") || diff_of(&call).is_some();
            if let Some((name, input)) = tool.clone().filter(|_| ready) {
                self.said_end(out);
                out.push(Out::Core(tool_use(&turn, &id, &name, input)));
                self.drawn.insert(id.clone(), name);
            }
        }
        if ended && !self.done.contains(&id) {
            if let Some(name) = self.drawn.get(&id).cloned() {
                self.said_end(out);
                out.push(Out::Core(result_of(&turn, &id, &name, &call)));
                self.done.insert(id);
            }
        }
        tool
    }

    /// The prompt ended (`result`) or failed (`error`): every stream, card and call of it closes,
    /// the window is told how it ended, and what waited for it starts.
    fn turn_over(&mut self, result: Option<&Value>, error: Option<&Value>, out: &mut Vec<Out>) {
        self.said_end(out);
        let reason = result.and_then(|result| result.get("stopReason")).and_then(Value::as_str).unwrap_or(if error.is_some() { "error" } else { "end_turn" });
        let cancelled = reason == "cancelled";
        let mut cards: Vec<String> = self.cards.drain().map(|(id, _)| id).collect();
        cards.sort_by(|a, b| (a.len(), a).cmp(&(b.len(), b)));
        for card in cards {
            out.push(Out::Core(json!({ "type": "control_cancel_request", "request_id": card })));
        }
        let turn = self.turn_id();
        let mut open: Vec<(String, String)> = self.drawn.iter().filter(|(id, _)| !self.done.contains(*id)).map(|(id, name)| (id.clone(), name.clone())).collect();
        open.sort();
        for (id, _) in open {
            out.push(Out::Core(tool_result(&turn, &id, "", cancelled, Value::Null)));
        }
        self.tools.clear();
        self.drawn.clear();
        self.done.clear();
        if cancelled {
            out.push(Out::Core(json!({ "type": "user", "message": { "role": "user", "content": [{ "type": "text", "text": "[Request interrupted by user]" }] }, "parent_tool_use_id": null })));
        }
        let errors: Vec<String> = match (error, reason) {
            (Some(error), _) => vec![super::wire::short_error(error.get("message").and_then(Value::as_str).unwrap_or_default())],
            (None, "refusal") => vec![self.setup.profile.say("refusal")],
            _ => Vec::new(),
        };
        let failed = !errors.is_empty();
        let mut frame = json!({
            "type": "result",
            "subtype": if failed || cancelled { "error_during_execution" } else { "success" },
            "is_error": failed,
            "session_id": self.session,
            "errors": errors,
        });
        if cancelled {
            frame["terminal_reason"] = json!("aborted_streaming");
        }
        if let Some(usage) = result.and_then(|result| result.get("usage")).filter(|usage| usage.is_object()) {
            let count = |key: &str| usage.get(key).and_then(Value::as_u64).unwrap_or(0);
            frame["usage"] = json!({
                "input_tokens": count("inputTokens"),
                "output_tokens": count("outputTokens"),
                "cache_read_input_tokens": count("cachedReadTokens"),
                "cache_creation_input_tokens": count("cachedWriteTokens"),
            });
        }
        if let Some(window) = self.window {
            let model = self.model.clone().unwrap_or_else(|| self.setup.profile.agent.clone());
            frame["modelUsage"] = json!({ model: { "contextWindow": window } });
        }
        out.push(Out::Core(frame));
        self.prompt = None;
        self.turn = None;
        if let Some(request) = self.stopping.take() {
            let queued: Vec<&str> = self.later.iter().map(|message| message.uuid.as_str()).collect();
            out.push(Self::reply_core(&request, json!({ "still_queued": queued, "cancelled": [] })));
        }
        self.set_state("idle", out);
        self.go_on(out);
    }

    /* ---------- a conversation's past ---------- */

    /// What `session/load` replays, put into the turns of its past: the user's words (pictures
    /// aren't replayed), what the agent said and the calls it made as they ended; its thinking
    /// left out.
    fn replayed(&mut self, kind: &str, update: &Value) {
        match kind {
            "user_message_chunk" => {
                self.past_said();
                let text = update.pointer("/content/text").and_then(Value::as_str).unwrap_or_default();
                if self.past.user.is_none() {
                    self.past.turns.push(Vec::new());
                    self.past_bounded(0);
                }
                let user = self.past.user.get_or_insert_with(Vec::new);
                let prefix = user.is_empty() && self.setup.profile.prefixes.iter().any(|prefix| text.trim() == prefix);
                if !prefix {
                    user.push(text.to_string());
                }
            }
            "agent_message_chunk" => {
                self.past_user();
                let text = update.pointer("/content/text").and_then(Value::as_str).unwrap_or_default();
                let key = update.get("messageId").and_then(Value::as_str).unwrap_or_default().to_string();
                if self.past.said.as_ref().is_some_and(|(known, _, _)| *known != key) {
                    self.past_said();
                }
                match self.past.said.as_mut() {
                    Some((_, _, said)) => said.push_str(text),
                    None => self.past.said = Some((key, Kind::Text, text.to_string())),
                }
            }
            "tool_call" | "tool_call_update" => {
                self.past_user();
                self.past_said();
                let id = update.get("toolCallId").and_then(Value::as_str).unwrap_or_default();
                if let Some((name, input)) = tool_of(&self.setup.profile, update) {
                    let turn = json!(null);
                    self.past_push(tool_use(&turn, id, &name, input));
                    self.past_push(result_of(&turn, id, &name, update));
                }
            }
            _ => {}
        }
    }

    /// A frame of the past's last turn, while it fits `PAST_BYTES` once the oldest turns went:
    /// one that doesn't is left out of what the window is shown.
    fn past_push(&mut self, frame: Value) {
        if self.past.turns.is_empty() {
            self.past.turns.push(Vec::new());
        }
        let size = frame.to_string().len();
        if !self.past_bounded(size) {
            return;
        }
        self.past.bytes += size;
        if let Some(turn) = self.past.turns.last_mut() {
            turn.push(frame);
        }
    }

    /// The oldest turns of the past go while there are more than `HISTORY_TURNS`, or `more` bytes
    /// wouldn't fit beside them; whether they fit then.
    fn past_bounded(&mut self, more: usize) -> bool {
        while self.past.turns.len() > HISTORY_TURNS || (self.past.turns.len() > 1 && self.past.bytes + more > PAST_BYTES) {
            let gone = self.past.turns.remove(0);
            self.past.bytes = self.past.bytes.saturating_sub(size_of(&gone));
        }
        self.past.bytes + more <= PAST_BYTES
    }

    /// The user's message being replayed, as one frame: a mode's own prefix left out.
    fn past_user(&mut self) {
        let Some(parts) = self.past.user.take() else {
            return;
        };
        // After a mode's prefix comes the space that parted it from the words.
        let text = parts.concat().trim_start().to_string();
        if text.is_empty() {
            return;
        }
        let frame = json!({ "type": "user", "uuid": new_uuid(), "message": { "role": "user", "content": [{ "type": "text", "text": text }] }, "parent_tool_use_id": null });
        self.past_push(frame);
    }

    fn past_said(&mut self) {
        let Some((key, _, text)) = self.past.said.take() else {
            return;
        };
        let id = if key.is_empty() { format!("acp-{}", new_uuid()) } else { format!("past-{key}") };
        let frame = json!({ "type": "assistant", "uuid": null, "message": { "id": id, "role": "assistant", "content": [{ "type": "text", "text": text }] }, "parent_tool_use_id": null });
        self.past_push(frame);
    }

    /// The past's last turns, once: never held after the core is given it but as `kept`.
    fn past_turns(&mut self) -> Vec<Vec<Value>> {
        self.past_user();
        self.past_said();
        let turns = std::mem::take(&mut self.past.turns);
        self.past.bytes = 0;
        let skip = turns.len().saturating_sub(HISTORY_TURNS);
        turns.into_iter().skip(skip).filter(|turn| !turn.is_empty()).collect()
    }
}

/* ---------- frames ---------- */

/// How big `frames` are as lines.
fn size_of(frames: &[Value]) -> usize {
    frames.iter().map(|frame| frame.to_string().len()).sum()
}

/// How big a message's blocks are in a prompt's line.
fn message_size(message: &Message) -> usize {
    message.blocks.iter().map(|block| block.to_string().len() + 1).sum()
}

/// A snapshot made smaller: the turns kept for a window that comes back go, so does the past a load
/// replayed so far, and each call under way keeps only what names it (a call shed is drawn by its
/// place, its change and output unshown).
fn shed(snapshot: &mut Value) {
    if let Some(fields) = snapshot.as_object_mut() {
        fields.insert("kept".into(), json!([]));
        fields.insert("going".into(), json!([]));
        if let Some(past) = fields.get_mut("past").and_then(Value::as_object_mut) {
            past.insert("turns".into(), json!([]));
            past.insert("bytes".into(), json!(0));
        }
    }
    if let Some(tools) = snapshot.get_mut("tools").and_then(Value::as_object_mut) {
        for call in tools.values_mut() {
            if call.to_string().len() > OUTPUT_MAX {
                let kept: serde_json::Map<String, Value> = ["toolCallId", "kind", "title", "status", "locations"].iter().filter_map(|key| call.get(*key).map(|value| (key.to_string(), value.clone()))).collect();
                *call = Value::Object(kept);
            }
        }
    }
}

/// Whether a message would be refused by an ACP chat for its size (`MESSAGE_BYTES`): its text and
/// pictures as the shim puts them into a prompt.
pub fn too_large(message: &super::wire::ChatOutgoing) -> bool {
    let text = json!({ "type": "text", "text": message.text }).to_string().len() + 1;
    let pictures: usize = message.images.iter().map(|image| image.data.len() + image.media_type.len() + 48).sum();
    text + pictures > MESSAGE_BYTES
}

/// A stream event of the turn's (`--include-partial-messages`).
fn stream(event: Value) -> Out {
    Out::Core(json!({ "type": "stream_event", "event": event, "parent_tool_use_id": null }))
}

/// The echo of a message the agent took: the window takes it out of the queue.
fn echo(message: &Message) -> Out {
    let content: Vec<Value> = message
        .blocks
        .iter()
        .map(|block| match block.get("type").and_then(Value::as_str) {
            Some("image") => json!({ "type": "image", "source": { "type": "base64", "media_type": block.get("mimeType"), "data": null }, "omitted": true }),
            _ => json!({ "type": "text", "text": block.get("text") }),
        })
        .collect();
    Out::Core(json!({ "type": "user", "uuid": message.uuid, "isReplay": true, "message": { "role": "user", "content": content }, "parent_tool_use_id": null }))
}

fn tool_use(turn: &Value, id: &str, name: &str, input: Value) -> Value {
    json!({ "type": "assistant", "uuid": turn, "message": { "id": format!("call-{id}"), "role": "assistant", "content": [{ "type": "tool_use", "id": id, "name": name, "input": input }] }, "parent_tool_use_id": null })
}

fn tool_result(turn: &Value, id: &str, text: &str, error: bool, data: Value) -> Value {
    let mut frame = json!({ "type": "user", "uuid": turn, "message": { "role": "user", "content": [{ "type": "tool_result", "tool_use_id": id, "content": text, "is_error": error }] }, "parent_tool_use_id": null });
    if !data.is_null() {
        frame["tool_use_result"] = data;
    }
    frame
}


/// A call's change of a file: its path, the text before it (none: a new file) and after it.
fn diff_of(call: &Value) -> Option<(String, Option<String>, String)> {
    let diff = call.get("content").and_then(Value::as_array)?.iter().find(|part| part.get("type").and_then(Value::as_str) == Some("diff"))?;
    let path = diff.get("path").and_then(Value::as_str)?.to_string();
    let old = diff.get("oldText").and_then(Value::as_str).map(str::to_string);
    let new = diff.get("newText").and_then(Value::as_str).unwrap_or_default().to_string();
    Some((path, old, new))
}

/// The first place a call names, else its title.
fn place_of(call: &Value) -> String {
    call.get("locations").and_then(Value::as_array).and_then(|places| places.first()).and_then(|place| place.get("path")).and_then(Value::as_str).or_else(|| call.get("title").and_then(Value::as_str)).unwrap_or_default().to_string()
}

/// A call as the window draws one: an edit is a `Write` or an `Edit` with its change, a read a
/// `Read`, a command a `Bash` with its line (the profile's field, else its title) and note, an MCP
/// tool `mcp__server__tool`, a search a `Grep`, a fetch a `WebFetch`, anything else by its name.
/// The agent's thinking has none.
fn tool_of(profile: &Profile, call: &Value) -> Option<(String, Value)> {
    let raw = call.get("rawInput").cloned().unwrap_or(Value::Null);
    let title = call.get("title").and_then(Value::as_str).unwrap_or_default().to_string();
    let field = |name: &Option<String>| name.as_deref().and_then(|name| raw.get(name)).and_then(Value::as_str).map(str::to_string);
    match call.get("kind").and_then(Value::as_str).unwrap_or("other") {
        "think" => None,
        "edit" | "delete" | "move" => Some(match diff_of(call) {
            Some((path, None, new)) => ("Write".into(), json!({ "file_path": path, "content": head(&new, OUTPUT_MAX) })),
            Some((path, Some(old), new)) => {
                let (old, new) = changed(&old, &new);
                ("Edit".into(), json!({ "file_path": path, "old_string": head(&old, OUTPUT_MAX), "new_string": head(&new, OUTPUT_MAX) }))
            }
            None => ("Edit".into(), json!({ "file_path": place_of(call) })),
        }),
        "read" => Some(("Read".into(), json!({ "file_path": place_of(call) }))),
        "execute" => {
            if let Some([server, tool, arguments]) = &profile.mcp_fields {
                if let (Some(server), Some(tool)) = (raw.get(server).and_then(Value::as_str), raw.get(tool).and_then(Value::as_str)) {
                    let arguments = match raw.get(arguments) {
                        Some(Value::String(text)) => serde_json::from_str(text).unwrap_or_else(|_| json!({ "arguments": text })),
                        Some(value) if value.is_object() => value.clone(),
                        _ => json!({}),
                    };
                    return Some((format!("mcp__{server}__{tool}"), arguments));
                }
            }
            let mut input = json!({ "command": field(&profile.command_field).unwrap_or(title) });
            if let Some(note) = field(&profile.note_field) {
                input["description"] = json!(note);
            }
            Some(("Bash".into(), input))
        }
        "search" => Some(("Grep".into(), json!({ "pattern": title }))),
        "fetch" => Some(("WebFetch".into(), json!({ "url": title }))),
        _ => {
            let name = call.get("name").and_then(Value::as_str).map(str::to_string).filter(|name| !name.is_empty()).unwrap_or(title);
            Some((name, if raw.is_object() { raw } else { json!({}) }))
        }
    }
}

/// What came of a call drawn as `name`: its output's end, an error when it failed (a command's
/// exit code too), and an edit's change as the window draws one (`structuredPatch`).
fn result_of(turn: &Value, id: &str, name: &str, call: &Value) -> Value {
    let failed = call.get("status").and_then(Value::as_str) == Some("failed");
    let said: Vec<&str> = call.get("content").and_then(Value::as_array).into_iter().flatten().filter_map(|part| part.pointer("/content/text").and_then(Value::as_str)).collect();
    let raw = call.get("rawOutput");
    let text = if said.iter().any(|text| !text.is_empty()) {
        said.join("\n")
    } else {
        raw.and_then(Value::as_str).or_else(|| raw.and_then(|raw| raw.get("output")).and_then(Value::as_str)).unwrap_or_default().to_string()
    };
    let text = tail(&text, OUTPUT_MAX).to_string();
    match name {
        "Bash" => {
            let code = raw.and_then(|raw| raw.get("exit_code").or_else(|| raw.get("exitCode"))).and_then(Value::as_i64);
            let error = failed || code.is_some_and(|code| code != 0);
            tool_result(turn, id, &text, error, json!({ "stdout": text, "stderr": "", "interrupted": false }))
        }
        "Write" | "Edit" if !failed => match diff_of(call) {
            Some((path, old, new)) => {
                let data = json!({ "filePath": path, "structuredPatch": hunks(old.as_deref().unwrap_or_default(), &new), "type": if old.is_none() { "create" } else { "update" } });
                tool_result(turn, id, "", false, data)
            }
            None => tool_result(turn, id, &text, false, Value::Null),
        },
        _ => tool_result(turn, id, &text, failed, Value::Null),
    }
}

/// The lines of `old` and `new` between what they begin and end with alike.
fn changed(old: &str, new: &str) -> (String, String) {
    let (old, new): (Vec<&str>, Vec<&str>) = (old.split('\n').collect(), new.split('\n').collect());
    let start = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let end = old[start..].iter().rev().zip(new[start..].iter().rev()).take_while(|(a, b)| a == b).count();
    (old[start..old.len() - end].join("\n"), new[start..new.len() - end].join("\n"))
}

/// One hunk of a change, as the window draws an edit: the lines taken out and put in, between
/// those alike.
fn hunks(old: &str, new: &str) -> Vec<Value> {
    let lines = |text: &str| -> Vec<String> {
        if text.is_empty() {
            Vec::new()
        } else {
            text.strip_suffix('\n').unwrap_or(text).split('\n').map(str::to_string).collect()
        }
    };
    let (old, new) = (lines(old), lines(new));
    let start = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
    let end = old[start..].iter().rev().zip(new[start..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (gone, put) = (&old[start..old.len() - end], &new[start..new.len() - end]);
    if gone.is_empty() && put.is_empty() {
        return Vec::new();
    }
    let lines: Vec<String> = gone.iter().map(|line| format!("-{line}")).chain(put.iter().map(|line| format!("+{line}"))).collect();
    let at = |count: usize| if count == 0 { start } else { start + 1 };
    vec![json!({ "oldStart": at(gone.len()), "oldLines": gone.len(), "newStart": at(put.len()), "newLines": put.len(), "lines": lines })]
}

/// The first `max` bytes of `text`, on a character's edge.
fn head(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// The last `max` bytes of `text`, on a character's edge.
fn tail(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut start = text.len() - max;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}

/* ---------- the process ---------- */

/// The command an ACP agent's chat runs, not started: the program with its profile's arguments in
/// the project's folder, through no shell, with a Codex chat's environment rules (Claude's, Codex's
/// and Antigravity's session variables and npm's taken out, never `CLAUDE_CONFIG_DIR`) and its
/// pipes. The core's holder starts it.
pub fn command(program: &Path, profile: &Profile, cwd: &str) -> Command {
    let mut command = crate::process::terminal_command(program, &[]);
    command.args(&profile.args).current_dir(cwd);
    super::codex::prepare(&mut command, None);
    command
}

/// The shim between the core and an ACP agent's process, as `codex::Wire` is.
pub struct Wire {
    pub input: mpsc::Sender<String>,
    pub output: mpsc::Receiver<Value>,
    pub acp: Acp,
}

/// The agent's side of the shim: the holder's log of the chat, its entries handed on as they come
/// (or come again, after a reattach), each with its seq.
#[derive(Clone)]
pub struct Acp {
    wired: Arc<Mutex<Wired>>,
}

impl Acp {
    /// A line the agent wrote, read: the log's entry `seq`, live or replayed.
    pub fn heard(&self, line: Value, seq: u64) {
        let mut wired = lock(&self.wired);
        wired.shim.seq = wired.shim.seq.max(seq);
        let out = wired.shim.heard_agent(line);
        let sent = out.iter().any(|line| matches!(line, Out::Agent(_)));
        wired.send(out);
        if sent || wired.due() {
            wired.mark();
        }
        wired.reached();
    }

    /// A line the shim wrote to the agent and its note, the log's entry `seq`: the echo of what it
    /// just sent, now in the holder's log, or one replayed after a reattach, which the replay need
    /// not ask again.
    pub fn written(&self, line: &[u8], note: Option<&[u8]>, seq: u64) {
        let mut wired = lock(&self.wired);
        wired.shim.seq = wired.shim.seq.max(seq);
        match wired.replay.as_mut() {
            Some(replay) => {
                if let Ok(written) = serde_json::from_slice::<Value>(line) {
                    if let Some(at) = replay.held.iter().position(|held| held.0 == written) {
                        replay.held.remove(at);
                    }
                }
            }
            None => wired.unlogged = wired.unlogged.saturating_sub(1),
        }
        let out = wired.shim.written(line, note);
        wired.send(out);
        if wired.due() || (wired.owed && wired.unlogged == 0) {
            wired.mark();
        }
        wired.reached();
    }

    /// The log's entry `seq` was read, whatever it was (a line of the agent's stderr too): a replay
    /// ends once it reached the entry its holder's log ended at as the core attached.
    pub fn seen(&self, seq: u64) {
        let mut wired = lock(&self.wired);
        wired.shim.seq = wired.shim.seq.max(seq);
        wired.reached();
    }

    /// A checkpoint is marked now (a quit that leaves the agent running), or once what was sent
    /// before it is in the holder's log.
    pub fn checkpoint(&self) {
        lock(&self.wired).mark();
    }

    /// The agent's stdout ended, or what it wrote can't be read: the core is told so, and both
    /// sides close.
    pub fn ended(&self, end: End) {
        let mut wired = lock(&self.wired);
        if end != End::Eof {
            let text = if end == End::TooLong { t!("chatCore.error.lineTooLong") } else { t!("chatCore.error.wire") };
            wired.send(vec![Out::Core(json!({ "type": "pitwall", "kind": "error", "reason": "wire", "text": text }))]);
        }
        wired.core = None;
        wired.agent = None;
        wired.replay = None;
    }
}

/// A reattach's replay under way, until the shim read the holder's log through `until`, the entry
/// it ended at as the core attached: the lines the shim would write to the agent meanwhile, each
/// with its note, held, since the log may hold them written already (a crash before the checkpoint
/// after them), and the core's lines, read once the replay is over.
struct Replay {
    until: u64,
    held: Vec<(Value, Option<Vec<u8>>)>,
    core: Vec<String>,
}

/// The shim and where its lines go, under one lock.
struct Wired {
    shim: Shim,
    agent: Option<mpsc::Sender<ToAgent>>,
    core: Option<mpsc::Sender<Value>>,
    marked: u64,
    replay: Option<Replay>,
    /// The lines handed to the holder whose entry in its log hasn't come back yet (`Acp::written`),
    /// and whether a checkpoint waits for them: none covers a line the log doesn't hold.
    unlogged: u64,
    owed: bool,
    /// The window was told the checkpoints shed or couldn't keep the chat (`Shim::bounded`).
    told: Option<bool>,
}

impl Wired {
    /// Each request goes with the note of its call; what the window is shown is kept (`keep`).
    fn send(&mut self, out: Vec<Out>) {
        self.shim.keep(&out);
        self.pass(out);
    }

    /// `send`, keeping nothing: what a reattach shows of what was kept.
    fn pass(&mut self, out: Vec<Out>) {
        for line in out {
            match line {
                Out::Agent(line) => {
                    let request = line.get("method").and(line.get("id")).and_then(Value::as_u64);
                    let note = request.and_then(|id| self.shim.calls.get(&id)).and_then(|call| serde_json::to_vec(call).ok()).filter(|note| note.len() <= NOTE_MAX);
                    if let Some(replay) = self.replay.as_mut() {
                        replay.held.push((line, note));
                        continue;
                    }
                    self.hand(line.to_string(), note);
                }
                Out::Core(line) => {
                    if let Some(core) = &self.core {
                        let _ = core.send(line);
                    }
                }
            }
        }
    }

    /// A line to the holder for the agent, counted until its entry in the log comes back.
    fn hand(&mut self, line: String, note: Option<Vec<u8>>) {
        if let Some(agent) = &self.agent {
            if agent.send(ToAgent { line, note }).is_ok() {
                self.unlogged += 1;
            }
        }
    }

    fn due(&self) -> bool {
        self.shim.seq >= self.marked + CHECKPOINT_EVERY
    }

    /// The replay reached the entry it runs to: what it held goes to the agent, in order, then the
    /// core's lines that came meanwhile, and a checkpoint says so.
    fn reached(&mut self) {
        if self.replay.as_ref().is_some_and(|replay| self.shim.seq >= replay.until) {
            self.live();
        }
    }

    fn live(&mut self) {
        let Some(replay) = self.replay.take() else {
            return;
        };
        for (line, note) in replay.held {
            self.hand(line.to_string(), note);
        }
        for line in replay.core {
            if !self.core_line(line) {
                break;
            }
        }
        self.mark();
    }

    /// A line the core wrote: what the shim makes of it, then a checkpoint, since what the user did
    /// is no line of the log. False once what it wrote can't be read: nothing more of it is.
    fn core_line(&mut self, line: String) -> bool {
        if line == super::FENCE {
            if let Some(agent) = &self.agent {
                let _ = agent.send(ToAgent { line, note: None });
            }
            return true;
        }
        match reader::line(line.as_bytes(), false) {
            Ok(Some(frame)) => {
                let out = self.shim.heard_core(frame);
                self.send(out);
                self.mark();
                true
            }
            Ok(None) => true,
            Err(_) => {
                self.agent = None;
                false
            }
        }
    }

    /// Tells the core the shim as it is, after every frame made of the log's entries through the
    /// latest it was given (`{"type":"pitwall","kind":"checkpoint","seq":…,"shim":…}`): never while
    /// a replay goes, nor while a line sent isn't in the holder's log yet (then once it is), and
    /// within `SNAPSHOT_BYTES` (`Shim::bounded`), the window told once when that cut it or left the
    /// chat unkept.
    fn mark(&mut self) {
        if self.core.is_none() || self.replay.is_some() {
            return;
        }
        if self.unlogged > 0 {
            self.owed = true;
            return;
        }
        self.owed = false;
        self.marked = self.shim.seq;
        let bounded = self.shim.bounded();
        let cut = bounded.as_ref().is_none_or(|(_, cut)| *cut);
        if cut && self.told != Some(bounded.is_some()) {
            self.told = Some(bounded.is_some());
            let why = if bounded.is_some() { "keptCut" } else { "notKept" };
            let text = self.shim.setup.profile.say(why);
            self.pass(vec![Out::Core(json!({ "type": "pitwall", "kind": "error", "reason": why, "text": text }))]);
        }
        if let Some((snapshot, _)) = bounded {
            self.pass(vec![Out::Core(json!({ "type": "pitwall", "kind": "checkpoint", "seq": self.shim.seq, "shim": snapshot }))]);
        }
    }
}

fn lock(wired: &Mutex<Wired>) -> std::sync::MutexGuard<'_, Wired> {
    wired.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Sets the shim up with `to_agent`, where its lines to the agent go: a thread reads the core's
/// lines. The core closing its side closes the agent's stdin; the agent's stdout ending
/// (`Acp::ended`) closes the core's.
pub fn wire(setup: Setup, to_agent: mpsc::Sender<ToAgent>) -> Wire {
    wire_shim(Shim::new(setup), Vec::new(), None, to_agent)
}

/// A shim brought back from a checkpoint's snapshot, whose holder's log ended at its entry `until`
/// as the core attached (its `Status`): what comes of the entries after the checkpoint through it
/// is a replay. None when the snapshot isn't one this version reads.
pub fn wire_back(setup: Setup, shim: Value, until: u64, to_agent: mpsc::Sender<ToAgent>) -> Option<Wire> {
    let mut shim = Shim::restore(setup, shim)?;
    let first = shim.back();
    let replay = (until > shim.seq).then(|| Replay { until, held: Vec::new(), core: Vec::new() });
    Some(wire_shim(shim, first, replay, to_agent))
}

fn wire_shim(shim: Shim, first: Vec<Out>, replay: Option<Replay>, to_agent: mpsc::Sender<ToAgent>) -> Wire {
    let (input, core_lines) = mpsc::channel::<String>();
    let (to_core, output) = mpsc::channel();
    let marked = shim.seq;
    let wired = Arc::new(Mutex::new(Wired { shim, agent: Some(to_agent), core: Some(to_core), marked, replay, unlogged: 0, owed: false, told: None }));
    lock(&wired).pass(first);
    {
        let wired = Arc::clone(&wired);
        thread::spawn(move || {
            for line in core_lines {
                let mut wired = lock(&wired);
                // While a replay goes, what the core writes waits for its end.
                if let Some(replay) = wired.replay.as_mut() {
                    replay.core.push(line);
                    continue;
                }
                if !wired.core_line(line) {
                    break;
                }
            }
            lock(&wired).agent = None;
        });
    }
    Wire { input, output, acp: Acp { wired } }
}

#[cfg(test)]
mod tests;
