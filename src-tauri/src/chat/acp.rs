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
/// ACP's code for a session asked of an agent nobody signed in to.
const NO_SIGN_IN: i64 = -32000;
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
/// The most a snapshot takes on its way to the holder (`sent_size`: a text inside a text), so that
/// the checkpoint with the core's part and its envelope fits one message (`JOIN_CAP`). One bigger sheds what only a window that
/// comes back needs (`shed`), else isn't kept.
pub(super) const SNAPSHOT_BYTES: usize = 48 << 20;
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
    /// The calls the agent names itself that the window has a row of its own for.
    pub tools: Vec<(String, Drawn)>,
    /// The version its server is taken from on (`agentInfo.version`); none: any.
    pub oldest: Option<[u64; 3]>,
    /// Pitwall's word for the mode a chat falls back to when the agent doesn't offer the one asked,
    /// one that asks more; none: such a chat doesn't start. Planning never falls back.
    pub careful: Option<String>,
    /// The word of the mode that plans first, whose plan waits for the user's yes at its turn's end.
    pub planning: Option<String>,
    /// The folder the agent keeps a conversation's own papers in is `…/<papers>/<session>/`, and
    /// the field of a written paper's input that says it waits for the user's word.
    pub papers: Option<String>,
    pub waits_field: Option<[String; 2]>,
    /// What the agent is told once the user approved its plan.
    pub approved: String,
    /// The `_meta` a conversation is opened and loaded with: where the agent takes words for its
    /// instructions, it is told there that the user talks to it in Pitwall's chat (`agy` tells its
    /// model that its replies are read in a terminal or an editor); none: it isn't told.
    #[serde(default)]
    pub place: Option<Value>,
}

/// Where the user reads the agent. `agy` keeps these words with the conversation, so they hold
/// for one that goes on in a terminal too.
const PLACE: &str = "This conversation is held in the chat of Pitwall, a desktop app that runs you in the project's folder. The user \
     writes to you in that chat, reads your replies there as Markdown, and answers your questions and permission requests there, not in a \
     terminal or an editor, unless they say they went on with it elsewhere.";

/// How the window draws a call the agent names itself, by the fields of its input.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Drawn {
    /// A search of the web: its words.
    Search { query: String },
    /// A helper started: what it is, what it was told and its kind.
    Helper { note: String, prompt: String, kind: String },
    /// The steps of the work: the list, each one's words and where it stands.
    Steps { list: String, title: String, status: String },
    /// Questions for the user: the list, each one's words, its choices and whether it takes several.
    Questions { list: String, question: String, options: String, many: String },
}

impl Profile {
    /// Antigravity's (`agy acp`): its Normal is the agent's `auto`, Edits its `accept-edits` (which
    /// asks before commands alone), Asks its `default` (which asks before edits and commands), Plan
    /// its `plan`; a model's id names its thinking level too.
    pub fn antigravity() -> Self {
        Self {
            agent: "antigravity".into(),
            args: vec!["acp".into()],
            modes: vec![("normal".into(), "auto".into()), ("edits".into(), "accept-edits".into()), ("asks".into(), "default".into()), ("plan".into(), "plan".into())],
            model_option: None,
            command_field: Some("CommandLine".into()),
            note_field: Some("toolSummary".into()),
            mcp_fields: Some(["ServerName".into(), "ToolName".into(), "Arguments".into()]),
            prefixes: vec!["/plan".into()],
            tools: vec![
                ("search_web".into(), Drawn::Search { query: "query".into() }),
                ("invoke_subagent".into(), Drawn::Helper { note: "Role".into(), prompt: "Prompt".into(), kind: "TypeName".into() }),
                ("update_steps".into(), Drawn::Steps { list: "steps".into(), title: "title".into(), status: "status".into() }),
                ("ask_question".into(), Drawn::Questions { list: "questions".into(), question: "question".into(), options: "options".into(), many: "is_multi_select".into() }),
            ],
            // The first version seen asking before it writes a file in `default` (FACTS §12).
            oldest: Some([1, 6, 4]),
            careful: Some("asks".into()),
            planning: Some("plan".into()),
            papers: Some("brain".into()),
            waits_field: Some(["ArtifactMetadata".into(), "RequestFeedback".into()]),
            approved: "Approved. Go ahead with the plan.".into(),
            place: Some(json!({ "antigravity": { "systemPrompt": { "append": PLACE } } })),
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

    /// Whether the server's `version` is one Pitwall takes (`oldest`).
    fn takes_version(&self, version: Option<&str>) -> bool {
        let Some(oldest) = self.oldest else {
            return true;
        };
        let Some(version) = version else {
            return false;
        };
        let mut parts = version.split(['.', '-', '+']).map(|part| part.parse::<u64>().unwrap_or(0));
        [parts.next().unwrap_or(0), parts.next().unwrap_or(0), parts.next().unwrap_or(0)] >= oldest
    }

    /// The params a conversation is opened or loaded with, `place` with them.
    fn opening(&self, mut params: Value) -> Value {
        if let Some(place) = &self.place {
            params["_meta"] = place.clone();
        }
        params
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
    /// A copy of `from`, through the turn of its message `at` (the agent's own id for it, `step_of`)
    /// or whole: made by the agent, then loaded as one going on is.
    Fork { from: String, at: Option<String> },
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
    /// A copy of a conversation, loaded once it is made.
    Fork,
    Open,
    /// The conversation loaded again to work in the folder `folder` too, for the core's `request`.
    Folder { folder: String, request: String },
    /// The mode set to `id`, for the core's request `request` when it asked.
    Mode { id: String, request: Option<String> },
    Model { id: String, request: Option<String> },
    /// A turn with the messages `uuids`; `steer`: given to the turn under way, which goes on under
    /// this request.
    Prompt {
        uuids: Vec<String>,
        #[serde(default)]
        steer: bool,
    },
}

/// A message of the user's for the agent: its content blocks as ACP takes them.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Message {
    uuid: String,
    blocks: Vec<Value>,
    /// It joins the turn under way, else it waits for that turn's end.
    #[serde(default)]
    steer: bool,
    /// Pitwall's own (a plan's yes): no message of the user's, never echoed or given back.
    #[serde(default)]
    hidden: bool,
}

/// Messages given to the turn under way, until the agent says it took them (`prompt_ended`).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Steer {
    id: u64,
    messages: Vec<Message>,
}

/// What the agent, or the shim at a planning turn's end, asked the user, open as a card.
#[derive(Debug, Clone, Serialize, Deserialize)]
enum Card {
    /// A permission: its request's id and the two options taken.
    Permission { rpc: Value, allow: Option<String>, reject: Option<String> },
    /// Questions: its request's id, the call that asked and each question's field.
    Questions { rpc: Value, call: String, fields: Vec<Field> },
    /// A form of an MCP server's: its request's id.
    Form { rpc: Value },
    /// The plan of the turn that ended, with that turn's frames' uuid: nothing of the agent's waits.
    Plan { turn: Value },
}

impl Card {
    /// The agent's request it answers.
    fn rpc(&self) -> Option<&Value> {
        match self {
            Self::Permission { rpc, .. } | Self::Questions { rpc, .. } | Self::Form { rpc } => Some(rpc),
            Self::Plan { .. } => None,
        }
    }

    /// What the agent is told when the card closes unanswered.
    fn cancelled(&self) -> Option<Out> {
        let result = match self {
            Self::Permission { .. } => json!({ "outcome": { "outcome": "cancelled" } }),
            Self::Questions { .. } | Self::Form { .. } => json!({ "action": "cancel" }),
            Self::Plan { .. } => return None,
        };
        Some(Shim::reply_agent(self.rpc()?.clone(), result))
    }
}

/// A question of the agent's form: its key there, its words, its choices (each one's value and
/// words), whether it takes several, and the key of its free answer.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Field {
    key: String,
    question: String,
    options: Vec<(String, String)>,
    many: bool,
    other: Option<String>,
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
    /// The agent's latest message in the turn being replayed, by its own id (`Shim::step`).
    #[serde(default)]
    step: Option<String>,
    /// The turns before those, while they fit `PAST_BYTES` with them: given a page at a time as the
    /// window asks (`pitwall_older`), and in no checkpoint.
    #[serde(skip)]
    older: VecDeque<Vec<Value>>,
    #[serde(skip)]
    older_bytes: usize,
    /// How many turns before those were let go.
    #[serde(skip)]
    older_gone: usize,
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
    /// It takes documents (`embeddedContext`).
    #[serde(default)]
    documents: bool,
    session: Option<String>,
    /// The session is open and set as it was asked: the core's `initialize` may be answered.
    ready: bool,
    /// The requests still unanswered that set the session up as it opens.
    setting: u32,
    /// The conversation's replay is under way (`session/load` unanswered).
    loading: bool,
    /// The conversation is being loaded again for a folder more: what it replays is shown already.
    #[serde(default)]
    reloading: bool,
    /// The folders beside the project's that the user added.
    #[serde(default)]
    folders: Vec<String>,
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
    /// The messages given to that turn that the agent hasn't taken yet.
    #[serde(default)]
    steering: Option<Steer>,
    /// The agent's latest message in the turn, by its own id: what a fork is cut after (`uuid_now`).
    #[serde(default)]
    step: Option<String>,
    /// The plan the turn wrote, as it last stood.
    #[serde(default)]
    plan: Option<String>,
    /// The file it wrote it in.
    #[serde(default)]
    plan_at: String,
    /// How many messages of the agent's this turn was shown: each piece of one gets an id.
    #[serde(default)]
    pieces: u64,
    /// The user's answers to the agent's questions, by the call that asked, until its end.
    #[serde(default)]
    answered: HashMap<String, Value>,
    /// The core's interrupt, answered as the turn ends.
    stopping: Option<String>,
    /// The messages that interrupt took out of the queue, named in its answer.
    #[serde(default)]
    dropped: Vec<String>,
    /// The turn under way was told to end (a No, a Stop): nothing more is given to it.
    #[serde(default)]
    cancelling: bool,
    later: VecDeque<Message>,
    /// What `!` lines carried with a command of the agent's, for the next message.
    #[serde(default)]
    carried: Vec<String>,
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
    /// How many turns before those a window that comes back can't be given: it is told so (`back`).
    #[serde(default)]
    unkept: usize,
    #[serde(default)]
    going: Vec<Value>,
    /// How big that turn's frames are: past `KEPT_BYTES` none of them is kept.
    #[serde(default)]
    going_bytes: usize,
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
            documents: false,
            session: None,
            ready: false,
            setting: 0,
            loading: false,
            reloading: false,
            folders: Vec::new(),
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
            steering: None,
            step: None,
            plan: None,
            plan_at: String::new(),
            pieces: 0,
            answered: HashMap::new(),
            stopping: None,
            dropped: Vec::new(),
            cancelling: false,
            later: VecDeque::new(),
            carried: Vec::new(),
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
            unkept: 0,
            going: Vec::new(),
            going_bytes: 0,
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
        if sent_size(&snapshot) <= SNAPSHOT_BYTES {
            return Some((snapshot, false));
        }
        shed(&mut snapshot);
        (sent_size(&snapshot) <= SNAPSHOT_BYTES).then_some((snapshot, true))
    }

    /// The shim `snapshot` was taken of, with `setup` but for what it opens (the session it has, once
    /// it has one) and the mode and model it was last asked to run in, which the user may have picked
    /// since the chat began. None when the snapshot isn't one this version reads.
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
        shim.setup = Setup { opening, mode: shim.setup.mode.clone(), model: shim.setup.model.clone(), ..setup };
        Some(shim)
    }

    /// A shim brought back to a window that holds nothing: the message under way comes whole at
    /// its end, and the calls under way are shown again, so what comes of them has its row.
    fn back(&mut self) -> Vec<Out> {
        let turn = self.uuid_now();
        let mut out = Vec::new();
        if let Some(said) = self.said.as_mut() {
            said.unseen = true;
            // Its stream is over for the core, which held it as going on.
            out.push(stream(json!({ "type": "message_stop" })));
        }
        // The turns it was shown come first, the one under way with its calls drawn so far.
        if self.setup.history && (!self.kept.is_empty() || !self.going.is_empty() || self.unkept > 0) {
            let frames: Vec<Value> = self.kept.iter().flatten().chain(&self.going).cloned().collect();
            out.push(Out::Core(json!({ "type": "pitwall", "kind": "history", "frames": frames, "older": null, "gone": self.unkept })));
            if !self.going.is_empty() {
                self.waiting(&mut out);
                return out;
            }
        }
        let mut open: Vec<(&String, &String)> = self.drawn.iter().filter(|(id, _)| !self.done.contains(*id)).collect();
        open.sort();
        for (id, name) in open {
            if let Some(call) = self.tools.get(id) {
                let input = tool_of(&self.setup.profile, call, false).map_or_else(|| json!({}), |(_, input)| input);
                out.push(Out::Core(tool_use(&turn, id, name, input)));
            }
        }
        self.waiting(&mut out);
        out
    }

    /// The messages the agent hasn't taken yet, as the core shows one it sent (`sent`): the window
    /// that comes back lists them as waiting, and the echo of each takes it off that list.
    fn waiting(&self, out: &mut Vec<Out>) {
        let given = self.steering.iter().flat_map(|steer| &steer.messages).map(|message| (message, false));
        for (message, queued) in given.chain(self.later.iter().map(|message| (message, true))).filter(|(message, _)| !message.hidden) {
            let of = |kind: &str| message.blocks.iter().filter(move |block| block.get("type").and_then(Value::as_str) == Some(kind)).collect::<Vec<_>>();
            let text = of("text").iter().filter_map(|block| block.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n");
            let images: Vec<Value> = of("image").iter().map(|image| json!({ "mediaType": image.get("mimeType"), "data": null, "omitted": true })).collect();
            let documents: Vec<Value> = of("resource").iter().map(|each| json!({ "name": attachment_name(each.pointer("/resource/uri").and_then(Value::as_str).unwrap_or_default()) })).collect();
            let priority = if message.steer { "next" } else { "later" };
            out.push(Out::Core(json!({ "type": "pitwall", "kind": "sent", "uuid": message.uuid, "queued": queued, "message": { "text": text, "images": images, "documents": documents, "priority": priority } })));
        }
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
                Some("user" | "assistant") => self.goes(frame),
                Some("result") => {
                    self.goes(frame);
                    let turn = std::mem::take(&mut self.going);
                    self.going_bytes = 0;
                    self.kept_turn(turn);
                }
                _ => {}
            }
        }
    }

    /// A frame of the turn under way, kept while that turn is no bigger than all of them may be.
    fn goes(&mut self, frame: &Value) {
        self.going_bytes += frame.to_string().len();
        if self.going_bytes > KEPT_BYTES {
            self.going = Vec::new();
        } else {
            self.going.push(frame.clone());
        }
    }

    /// A turn kept: the last `HISTORY_TURNS` are, as many of them as `KEPT_BYTES` hold (a turn
    /// bigger than that alone is not).
    fn kept_turn(&mut self, turn: Vec<Value>) {
        if turn.is_empty() {
            return;
        }
        if size_of(&turn) > KEPT_BYTES {
            self.unkept += 1;
            return;
        }
        self.kept.push_back(turn);
        let mut bytes: usize = self.kept.iter().map(|turn| size_of(turn)).sum();
        while self.kept.len() > HISTORY_TURNS || bytes > KEPT_BYTES {
            let Some(gone) = self.kept.pop_front() else {
                break;
            };
            bytes -= size_of(&gone);
            self.unkept += 1;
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
                    if let Call::Prompt { uuids, steer } = &call {
                        let (messages, later): (VecDeque<Message>, VecDeque<Message>) = std::mem::take(&mut self.later).into_iter().partition(|message| uuids.contains(&message.uuid));
                        let mut messages = Vec::from(messages);
                        self.later = later;
                        if *steer && self.prompt.is_some() {
                            // Of messages that came after the checkpoint the line alone has the words.
                            if messages.is_empty() {
                                let blocks = line.pointer("/params/prompt").and_then(Value::as_array).cloned().unwrap_or_default();
                                messages = vec![Message { uuid: uuids.first().cloned().unwrap_or_else(new_uuid), blocks, steer: true, hidden: false }];
                            }
                            self.steering = Some(Steer { id, messages });
                        } else {
                            let messages = self.given(uuids, messages, &line);
                            self.prompt = Some(id);
                            self.begun(&messages, &mut out);
                        }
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

    /// The messages `uuids` of a prompt's `line`: those still waiting here (`known`), and of the ones
    /// that came after the checkpoint what the line alone holds, each beginning with its words.
    fn given(&self, uuids: &[String], known: Vec<Message>, line: &Value) -> Vec<Message> {
        let missing: Vec<&String> = uuids.iter().filter(|uuid| !known.iter().any(|message| message.uuid == **uuid)).collect();
        if missing.is_empty() {
            return known;
        }
        let held: usize = known.iter().map(|message| message.blocks.len()).sum();
        let blocks = line.pointer("/params/prompt").and_then(Value::as_array).into_iter().flatten().skip(held);
        let mut messages: Vec<Message> = Vec::new();
        for block in blocks {
            let words = block.get("type").and_then(Value::as_str) == Some("text");
            let full = messages.len() == missing.len();
            match messages.last_mut() {
                Some(message) if !words || full => message.blocks.push(block.clone()),
                _ => {
                    let hidden = block.get("text").and_then(Value::as_str) == Some(self.setup.profile.approved.as_str());
                    messages.push(Message { uuid: missing[messages.len()].clone(), blocks: vec![block.clone()], steer: false, hidden });
                }
            }
        }
        known.into_iter().chain(messages).collect()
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

    /// Pitwall's word for the mode the chat runs in: the one the agent was asked for and took. One it
    /// went to by itself is none of the user's: it is set back (`mode_kept`), and never told.
    fn mode_word(&self) -> String {
        self.asked.as_deref().and_then(|id| self.setup.profile.word_of(id)).unwrap_or(&self.setup.mode).to_string()
    }

    /// The uuid of the agent's frames now: made of its latest message's own id, so that a fork cut
    /// after one of them names it to the agent (`step_of`). None before the turn's first message: a
    /// fork can't be cut there.
    fn uuid_now(&self) -> Value {
        json!(self.step.as_deref().and_then(uuid_of))
    }

    /// A turn of its own begins.
    fn turn_begins(&mut self) {
        self.turn = Some(new_uuid());
        self.step = None;
        self.plan = None;
        self.pieces = 0;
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
                let params = json!({ "protocolVersion": PROTOCOL, "clientCapabilities": { "elicitation": { "form": {} } }, "clientInfo": { "name": "pitwall", "title": "Pitwall", "version": self.setup.version } });
                vec![self.rpc("initialize", params, Call::Initialize)]
            }
            "interrupt" => {
                let cancelled: Vec<String> = if body.get("cancel_queued").and_then(Value::as_bool) == Some(true) {
                    self.later.drain(..).map(|message| message.uuid).collect()
                } else {
                    Vec::new()
                };
                let (Some(session), Some(_)) = (self.session.clone(), self.prompt) else {
                    // A plan's yes that hasn't gone yet doesn't go.
                    self.later.retain(|message| !message.hidden);
                    let queued: Vec<&str> = self.later.iter().map(|message| message.uuid.as_str()).collect();
                    let mut out = vec![Self::reply_core(&request, json!({ "still_queued": queued, "cancelled": cancelled }))];
                    self.settled(&mut out);
                    return out;
                };
                let mut out = vec![Self::notify("session/cancel", json!({ "sessionId": session }))];
                self.cancelling = true;
                self.dropped.extend(cancelled);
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
                    // Not open yet: it opens in that mode.
                    _ if self.asked.is_none() => {
                        self.setup.mode = word.to_string();
                        vec![Self::reply_core(&request, json!({}))]
                    }
                    Some(session) if self.modes.is_empty() || self.modes.contains(&id) => {
                        vec![self.rpc("session/set_mode", json!({ "sessionId": session, "modeId": id }), Call::Mode { id, request: Some(request) })]
                    }
                    _ => unserved(self),
                }
            }
            "set_model" => {
                let model = body.get("model").and_then(Value::as_str).unwrap_or_default().to_string();
                // One picked before and not answered yet may still move it off the model it has.
                let moving = self.calls.values().any(|call| matches!(call, Call::Model { .. }));
                if model.is_empty() || model == "default" || (!moving && self.model.as_deref() == Some(model.as_str())) {
                    return vec![Self::reply_core(&request, json!({}))];
                }
                let known = self.models.iter().any(|(id, _)| *id == model);
                match self.session.clone() {
                    _ if self.asked.is_none() => {
                        self.setup.model = Some(model.clone());
                        self.model = Some(model);
                        vec![Self::reply_core(&request, json!({}))]
                    }
                    Some(session) if known => vec![self.set_model(&session, model, Some(request))],
                    _ => unserved(self),
                }
            }
            "get_context_usage" => {
                let (used, window) = (self.used.unwrap_or(0), self.window.unwrap_or(0));
                let share = if window > 0 { used as f64 * 100.0 / window as f64 } else { 0.0 };
                vec![Self::reply_core(&request, json!({ "totalTokens": used, "maxTokens": window, "percentage": share, "categories": [], "model": self.model }))]
            }
            // The conversation loaded again in the project's folder and this one: the agent takes a
            // folder with a load alone, never while a turn goes.
            "register_repo_root" => {
                let folder = body.get("directory").and_then(Value::as_str).unwrap_or_default().to_string();
                let Some(session) = self.session.clone().filter(|_| self.may_prompt() && self.load && !folder.is_empty()) else {
                    return vec![Self::fail_core(&request, &self.setup.profile.say("folderBusy"))];
                };
                if self.folders.contains(&folder) {
                    return vec![Self::reply_core(&request, json!({}))];
                }
                let folders: Vec<&String> = self.folders.iter().chain([&folder]).collect();
                let params = self.setup.profile.opening(json!({ "sessionId": session, "cwd": self.setup.cwd, "mcpServers": [], "additionalDirectories": folders }));
                self.reloading = true;
                vec![self.rpc("session/load", params, Call::Folder { folder, request })]
            }
            // A page of the conversation's earlier turns, before the one `cursor` counts to from
            // its first.
            "pitwall_older" => {
                let Some(end) = body.get("cursor").and_then(Value::as_str).and_then(|cursor| cursor.parse::<usize>().ok()) else {
                    return unserved(self);
                };
                let gone = self.past.older_gone;
                let end = end.saturating_sub(gone).min(self.past.older.len());
                let start = end.saturating_sub(HISTORY_TURNS);
                let frames: Vec<Value> = self.past.older.range(start..end).flatten().cloned().collect();
                vec![Self::reply_core(&request, json!({ "frames": frames, "older": older_of(gone, gone + start) }))]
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
        let mut attached: Vec<Value> = Vec::new();
        let mut untaken = false;
        for block in frame.pointer("/message/content").and_then(Value::as_array).into_iter().flatten() {
            match block.get("type").and_then(Value::as_str) {
                Some("text") => texts.push(block.get("text").and_then(Value::as_str).unwrap_or_default().to_string()),
                Some(what @ ("image" | "document")) => {
                    let source = |key: &str| block.get("source").and_then(|source| source.get(key)).and_then(Value::as_str);
                    let (Some(kind), Some(data)) = (source("media_type"), source("data")) else {
                        continue;
                    };
                    if what == "image" {
                        untaken |= !self.images;
                        attached.push(json!({ "type": "image", "mimeType": kind, "data": data }));
                    } else {
                        untaken |= !self.documents;
                        let name = block.get("title").and_then(Value::as_str).unwrap_or("document");
                        attached.push(json!({ "type": "resource", "resource": { "uri": attachment_uri(name), "mimeType": kind, "blob": data } }));
                    }
                }
                _ => {}
            }
        }
        // A command of the agent's stands first in its message, alone: what `!` lines carried goes
        // with the next one.
        let command = texts.iter().find(|text| !super::wire::is_carry(text)).is_some_and(|text| text.starts_with('/'));
        if command {
            self.carried.extend(texts.extract_if(.., |text| super::wire::is_carry(text)));
        } else if !texts.is_empty() {
            texts.splice(0..0, std::mem::take(&mut self.carried));
        }
        let text = texts.join("\n");
        let mut blocks = Vec::new();
        if !text.is_empty() {
            blocks.push(json!({ "type": "text", "text": text }));
        }
        blocks.extend(attached);
        if blocks.is_empty() {
            return Vec::new();
        }
        // What the agent runs itself (`/compact`) isn't put into a turn under way: it waits.
        let steer = frame.get("priority").and_then(Value::as_str).is_some_and(|priority| priority != "later") && !text.starts_with('/');
        let message = Message { uuid, blocks, steer, hidden: false };
        let mut out = Vec::new();
        let size = message_size(&message);
        if self.stopped || untaken || size > MESSAGE_BYTES {
            let why = if self.stopped {
                "modeLost"
            } else if untaken {
                "attachments"
            } else {
                "tooLarge"
            };
            self.give_back(vec![message], why, &mut out);
            return out;
        }
        if !self.may_prompt() {
            if self.later.iter().map(message_size).sum::<usize>() + size > QUEUE_BYTES {
                self.give_back(vec![message], "queueFull", &mut out);
                return out;
            }
            self.later.push_back(message);
            self.steer_on(&mut out);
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
            && self.steering.is_none()
            && self.set()
    }

    /// The agent runs as it was asked, and nothing that changes that waits for its word.
    fn set(&self) -> bool {
        !self.stopped
            && self.session.is_some()
            && self.asked.is_some()
            && self.current == self.asked
            && !self.calls.values().any(|call| matches!(call, Call::Mode { .. } | Call::Model { .. } | Call::Folder { .. }))
    }

    /// What was sent for the turn under way is given to it: the agent takes a prompt while a turn
    /// goes, and goes on under that one. Not while a card waits (it refuses it then), nor while it
    /// stops, nor before it took what was given last; what can't go now goes later, at the latest as
    /// the next turn.
    fn steer_on(&mut self, out: &mut Vec<Out>) {
        if !self.ready || self.prompt.is_none() || self.steering.is_some() || self.stopping.is_some() || self.cancelling || !self.cards.is_empty() || !self.set() {
            return;
        }
        let Some(session) = self.session.clone() else {
            return;
        };
        let (mut messages, mut bytes) = (Vec::new(), 0);
        while let Some(at) = self.later.iter().position(|message| message.steer) {
            let more = message_size(&self.later[at]);
            if !messages.is_empty() && bytes + more > PROMPT_BYTES {
                break;
            }
            bytes += more;
            messages.extend(self.later.remove(at));
        }
        if messages.is_empty() {
            return;
        }
        let blocks: Vec<Value> = messages.iter().flat_map(|message| message.blocks.clone()).collect();
        let uuids = messages.iter().map(|message| message.uuid.clone()).collect();
        out.push(self.rpc("session/prompt", json!({ "sessionId": session, "prompt": blocks }), Call::Prompt { uuids, steer: true }));
        self.steering = Some(Steer { id: self.next - 1, messages });
    }

    /// The agent took what was given to the turn under way (`turn_goes`), or it begins a turn of its
    /// own, the one before having just ended: the turn is that request's from now on.
    fn steered(&mut self, turn_goes: bool, out: &mut Vec<Out>) {
        let Some(steer) = self.steering.take() else {
            return;
        };
        self.said_end(out);
        self.prompt = Some(steer.id);
        if !turn_goes {
            self.turn_begins();
        }
        out.extend(steer.messages.iter().filter(|message| !message.hidden).map(echo));
        if self.cards.is_empty() {
            self.set_state("running", out);
        }
    }

    /// The agent's word on prompt `id`: the turn it belongs to ended. A turn given more messages
    /// ends its first prompt as it takes them; one it wouldn't take waits for the turn's end.
    fn prompt_ended(&mut self, id: u64, result: Option<&Value>, error: Option<&Value>) -> Vec<Out> {
        let mut out = Vec::new();
        if self.steering.as_ref().is_some_and(|steer| steer.id == id) {
            if error.is_some() {
                for mut message in self.steering.take().map(|steer| steer.messages).unwrap_or_default().into_iter().rev() {
                    message.steer = false;
                    self.later.push_front(message);
                }
            } else {
                self.steered(true, &mut out);
                self.turn_over(result, None, &mut out);
            }
        } else if self.prompt == Some(id) {
            if self.steering.is_some() {
                let goes = result.is_some_and(|result| result.get("stopReason").and_then(Value::as_str) == Some("end_turn"));
                if !goes {
                    self.turn_over(result, error, &mut out);
                }
                self.steered(goes, &mut out);
                self.steer_on(&mut out);
            } else {
                self.turn_over(result, error, &mut out);
            }
        }
        out
    }

    /// What waits goes as the next turn, once a prompt may go.
    fn go_on(&mut self, out: &mut Vec<Out>) {
        if self.may_prompt() && !self.later.is_empty() {
            let waiting: Vec<Message> = self.later.drain(..).collect();
            self.start(waiting, out);
        } else {
            self.steer_on(out);
        }
    }

    /// Messages the agent never got, handed back to the window with the reason (`why`, one of the
    /// profile's sentences): their words go back to the composer.
    fn give_back(&self, mut messages: Vec<Message>, why: &str, out: &mut Vec<Out>) {
        messages.retain(|message| !message.hidden);
        out.push(Out::Core(json!({ "type": "pitwall", "kind": "error", "reason": why, "text": self.setup.profile.say(why) })));
        Self::unsent(&messages, out);
    }

    /// The window is told that `messages` never went: their words go back to the composer.
    fn unsent(messages: &[Message], out: &mut Vec<Out>) {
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
        self.settled(out);
    }

    /// A turn with `messages`, one prompt of their blocks, each echoed as the agent took it: of
    /// those waiting, as many as one line to the holder takes (`PROMPT_BYTES`), the first always, and
    /// a command of the agent's (`/compact`) alone; the rest wait for the next turn.
    fn start(&mut self, mut messages: Vec<Message>, out: &mut Vec<Out>) {
        let Some(session) = self.session.clone() else {
            self.later.extend(messages);
            return;
        };
        let mut taken = 0;
        let mut bytes = 0;
        for message in &messages {
            let more = message_size(message);
            if taken > 0 && (is_command(message) || bytes + more > PROMPT_BYTES) {
                break;
            }
            bytes += more;
            taken += 1;
            if is_command(message) {
                break;
            }
        }
        for message in messages.split_off(taken).into_iter().rev() {
            self.later.push_front(message);
        }
        let blocks: Vec<Value> = messages.iter().flat_map(|message| message.blocks.clone()).collect();
        let uuids = messages.iter().map(|message| message.uuid.clone()).collect();
        out.push(self.rpc("session/prompt", json!({ "sessionId": session, "prompt": blocks }), Call::Prompt { uuids, steer: false }));
        self.again = false;
        self.prompt = Some(self.next - 1);
        self.begun(&messages, out);
    }

    /// The turn of `messages` begins: a plan still waiting is over, each message is echoed as the
    /// agent took it, and the chat is at work.
    fn begun(&mut self, messages: &[Message], out: &mut Vec<Out>) {
        self.plan_set_aside(messages.iter().any(|message| message.hidden), out);
        self.turn_begins();
        out.extend(messages.iter().filter(|message| !message.hidden).map(echo));
        self.set_state("running", out);
    }

    /// A plan still waiting for its yes when another turn starts is set aside: its card closes, and
    /// its row no longer waits, nor says it was approved, unless that turn is the one its yes began
    /// (`approved`: read from the holder's log). A yes to it that comes late finds no card.
    fn plan_set_aside(&mut self, approved: bool, out: &mut Vec<Out>) {
        let plans: Vec<String> = self.cards.iter().filter(|(_, card)| matches!(card, Card::Plan { .. })).map(|(id, _)| id.clone()).collect();
        for id in plans {
            if let Some(Card::Plan { turn }) = self.cards.remove(&id) {
                out.push(Out::Core(json!({ "type": "control_cancel_request", "request_id": id })));
                out.push(Out::Core(tool_result(&turn, &id, "", !approved, Value::Null)));
            }
        }
    }

    /// The user's answer to a card (`control::answer_body`), as the agent takes it: of a permission
    /// the option once or the one that refuses, as it offered them. A Stop ends the turn too, and so
    /// does a permission's No.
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
        let mut out = Vec::new();
        match card {
            Card::Permission { rpc, allow: once, reject } => {
                let picked = if allow { once } else { reject.filter(|_| ok && !stop) };
                let outcome = match picked {
                    Some(option) => json!({ "outcome": "selected", "optionId": option }),
                    None => json!({ "outcome": "cancelled" }),
                };
                out.push(Self::reply_agent(rpc, json!({ "outcome": outcome })));
                // Nothing else of the turn runs, and its other cards close; what the user wrote with
                // the No is the next message, since the agent's answer has no room for words.
                if !allow {
                    self.cancel_turn(&mut out);
                    self.words_of_no(ok && !stop, &body);
                }
            }
            Card::Questions { rpc, call, fields } => {
                let given = body.pointer("/updatedInput/answers").cloned().unwrap_or(Value::Null);
                let notes = body.pointer("/updatedInput/annotations").cloned().unwrap_or(Value::Null);
                let result = if allow {
                    json!({ "action": "accept", "content": content_of(&fields, &given, &notes) })
                } else {
                    json!({ "action": if ok && !stop { "decline" } else { "cancel" } })
                };
                if allow {
                    self.answered.insert(call, given);
                }
                out.push(Self::reply_agent(rpc, result));
                if stop {
                    self.cancel_turn(&mut out);
                }
            }
            Card::Form { rpc } => {
                let action = body.get("action").and_then(Value::as_str).filter(|_| ok).unwrap_or("cancel");
                let mut result = json!({ "action": action });
                if action == "accept" {
                    result["content"] = body.get("content").cloned().unwrap_or_else(|| json!({}));
                }
                out.push(Self::reply_agent(rpc, result));
            }
            Card::Plan { turn } => {
                self.plan_answered(&id, &turn, allow, stop, &body, &mut out);
                return out;
            }
        }
        self.settled(&mut out);
        self.steer_on(&mut out);
        out
    }

    /// The user's word on a plan: its row says what came of it. A yes sets the mode picked, and once
    /// the agent runs in it tells it to go ahead; a no's words are the next message.
    fn plan_answered(&mut self, id: &str, turn: &Value, allow: bool, stop: bool, body: &Value, out: &mut Vec<Out>) {
        out.push(Out::Core(tool_result(turn, id, "", !allow, Value::Null)));
        if !allow {
            out.push(self.system("permission_denied", json!({ "tool_use_id": id })));
        }
        if allow {
            let updates = body.get("updatedPermissions").and_then(Value::as_array);
            let picked = updates.into_iter().flatten().find(|update| update.get("type").and_then(Value::as_str) == Some("setMode")).and_then(|update| update.get("mode")).and_then(Value::as_str);
            let word = match picked {
                Some("auto") => "normal",
                Some("acceptEdits") => "edits",
                _ => "asks",
            };
            let Some(mode) = self.offered(word) else {
                self.settled(out);
                return;
            };
            self.set_state("running", out);
            self.later.push_back(Message { uuid: new_uuid(), blocks: vec![json!({ "type": "text", "text": self.setup.profile.approved })], steer: false, hidden: true });
            if let Some(session) = self.session.clone() {
                out.push(self.rpc("session/set_mode", json!({ "sessionId": session, "modeId": mode }), Call::Mode { id: mode, request: None }));
            }
            return;
        }
        self.words_of_no(!stop, body);
        self.go_on(out);
        self.settled(out);
    }

    /// The words the user wrote with a No, as their next message; none for a Stop, nor where there
    /// are none but the core's own (`chatCore.denied`).
    fn words_of_no(&mut self, said: bool, body: &Value) {
        let words = body.get("message").and_then(Value::as_str).map(str::trim).filter(|words| said && !words.is_empty() && *words != t!("chatCore.denied"));
        if let Some(words) = words {
            self.later.push_front(Message { uuid: new_uuid(), blocks: vec![json!({ "type": "text", "text": words })], steer: false, hidden: false });
        }
    }

    /// The agent's id for Pitwall's mode `word`, or for the one that asks more (`careful`), as the
    /// agent offers them; planning alone never gives way to another.
    fn offered(&self, word: &str) -> Option<String> {
        let profile = &self.setup.profile;
        let id = |word: &str| profile.mode_id(word).filter(|id| self.modes.is_empty() || self.modes.iter().any(|mode| mode == id)).map(str::to_string);
        id(word).or_else(|| profile.careful.as_deref().filter(|_| profile.mode_id(word).is_some() && profile.planning.as_deref() != Some(word)).and_then(id))
    }

    /// The turn under way, if the agent didn't end it already, is cancelled, and every card still
    /// open with it.
    fn cancel_turn(&mut self, out: &mut Vec<Out>) {
        if let Some(session) = self.session.clone().filter(|_| self.prompt.is_some()) {
            out.push(Self::notify("session/cancel", json!({ "sessionId": session })));
            self.cancelling = true;
            self.cards_cancelled(out);
        }
    }

    /// Every card still open is answered as cancelled and closed (a cancel: ACP's client answers
    /// what it was asked as cancelled).
    fn cards_cancelled(&mut self, out: &mut Vec<Out>) {
        let mut cards: Vec<(String, Card)> = self.cards.drain().collect();
        cards.sort_by(|a, b| (a.0.len(), &a.0).cmp(&(b.0.len(), &b.0)));
        for (id, card) in cards {
            out.extend(card.cancelled());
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
        // What is said or asked of another conversation is none of this chat's: nothing of it is
        // shown, and nothing it asks is allowed.
        let of = params.get("sessionId").and_then(Value::as_str);
        if method.is_some() && of.is_some() && self.session.is_some() && of != self.session.as_deref() {
            let answer = match method.as_deref() {
                Some("session/request_permission") => json!({ "outcome": { "outcome": "cancelled" } }),
                _ => json!({ "action": "cancel" }),
            };
            return id.map(|id| Self::reply_agent(id, answer)).into_iter().collect();
        }
        match (method, id) {
            (Some(method), Some(id)) => self.request(&method, id, params),
            (Some(method), None) if method == "session/update" => self.update(&params),
            (Some(_), None) => Vec::new(),
            (None, Some(id)) => {
                let Some(call) = id.as_u64().and_then(|id| self.calls.remove(&id)) else {
                    return Vec::new();
                };
                let error = line.get("error").filter(|error| !error.is_null());
                if let (Call::Prompt { .. }, Some(id)) = (&call, id.as_u64()) {
                    return self.prompt_ended(id, line.get("result"), error);
                }
                match error {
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
                self.documents = result.pointer("/agentCapabilities/promptCapabilities/embeddedContext").and_then(Value::as_bool) == Some(true);
                if !self.setup.profile.takes_version(self.version.as_deref()) {
                    self.failed("old", &mut out);
                    return out;
                }
                let cwd = self.setup.cwd.clone();
                match self.setup.opening.clone() {
                    Opening::New => {
                        let params = self.setup.profile.opening(json!({ "cwd": cwd, "mcpServers": [] }));
                        out.push(self.rpc("session/new", params, Call::Open));
                    }
                    Opening::Load(session) if self.load => {
                        self.loading = true;
                        self.session = Some(session.clone());
                        let params = self.setup.profile.opening(json!({ "sessionId": session, "cwd": cwd, "mcpServers": [] }));
                        out.push(self.rpc("session/load", params, Call::Open));
                    }
                    Opening::Fork { from, at } if self.load => {
                        let mut params = json!({ "sessionId": from, "cwd": cwd, "mcpServers": [] });
                        // Where to cut it goes in the field `agy` reads it from, JetBrains' own.
                        if let Some(at) = at {
                            params["_meta"] = json!({ "jetbrains": { "air": { "fork": { "messageId": at } } } });
                        }
                        out.push(self.rpc("session/fork", params, Call::Fork));
                    }
                    Opening::Load(_) | Opening::Fork { .. } => self.failed("noSession", &mut out),
                }
            }
            // The copy is loaded as any conversation is, for the turns it kept.
            Call::Fork => {
                let Some(session) = result.get("sessionId").and_then(Value::as_str).map(str::to_string) else {
                    self.failed("noSession", &mut out);
                    return out;
                };
                self.setup.opening = Opening::Load(session.clone());
                self.session = Some(session.clone());
                self.loading = true;
                let params = self.setup.profile.opening(json!({ "sessionId": session, "cwd": self.setup.cwd, "mcpServers": [] }));
                out.push(self.rpc("session/load", params, Call::Open));
            }
            // A load puts the session back into the agent's own mode and model: both are set again
            // before anything more goes.
            Call::Folder { folder, request } => {
                self.reloading = false;
                self.folders.push(folder);
                out.push(Self::reply_core(&request, json!({})));
                self.current = result.pointer("/modes/currentModeId").and_then(Value::as_str).map(str::to_string);
                // One the user picked while it loaded counts, not the one before it.
                let latest = |of: fn(&Call) -> Option<&String>| self.calls.iter().filter_map(|(id, call)| Some((id, of(call)?))).max_by_key(|(id, _)| **id).map(|(_, picked)| picked.clone());
                let mode = latest(|call| if let Call::Mode { id, .. } = call { Some(id) } else { None });
                let picked = latest(|call| if let Call::Model { id, .. } = call { Some(id) } else { None }).or_else(|| self.model.clone());
                if let Some(now) = result.pointer("/models/currentModelId").and_then(Value::as_str) {
                    self.model = Some(now.to_string());
                }
                if let (Some(session), Some(asked)) = (self.session.clone(), mode.or_else(|| self.asked.clone())) {
                    out.push(self.rpc("session/set_mode", json!({ "sessionId": session, "modeId": asked }), Call::Mode { id: asked, request: None }));
                    if let Some(model) = picked.filter(|model| self.models.iter().any(|(id, _)| id == model)) {
                        out.push(self.set_model(&session, model, None));
                    }
                }
            }
            Call::Open => {
                self.loading = false;
                // A session loaded is the one asked for, whatever the answer names.
                let loaded = match &self.setup.opening {
                    Opening::Load(id) => Some(id.clone()),
                    Opening::New | Opening::Fork { .. } => None,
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
                let Some(id) = self.offered(&self.setup.mode) else {
                    self.failed("mode", &mut out);
                    return out;
                };
                if self.setup.profile.mode_id(&self.setup.mode) != Some(id.as_str()) {
                    out.push(Out::Core(json!({ "type": "pitwall", "kind": "error", "reason": "modeFell", "text": self.setup.profile.say("modeFell") })));
                }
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
            // Told apart by its id (`prompt_ended`).
            Call::Prompt { .. } => {}
        }
        out
    }

    fn refused(&mut self, call: Call, error: &Value) -> Vec<Out> {
        let mut out = Vec::new();
        match call {
            Call::Initialize => self.failed("protocol", &mut out),
            Call::Open | Call::Fork => {
                self.loading = false;
                let why = if error.get("code").and_then(Value::as_i64) == Some(NO_SIGN_IN) { "signIn" } else { "noSession" };
                self.failed(why, &mut out);
            }
            // The conversation stays loaded as it was.
            Call::Folder { request, .. } => {
                self.reloading = false;
                out.push(Self::fail_core(&request, &self.setup.profile.say("unserved")));
                self.go_on(&mut out);
            }
            // The session stays as the agent has it; what the window asked for is refused. What waited
            // was to run in the mode picked, never in the one before: it goes back to the window.
            Call::Mode { request: Some(request), .. } => {
                out.push(Self::fail_core(&request, &self.setup.profile.say("unserved")));
                let (hidden, waiting): (VecDeque<Message>, VecDeque<Message>) = self.later.drain(..).partition(|message| message.hidden);
                self.later = hidden;
                Self::unsent(&Vec::from(waiting), &mut out);
                self.go_on(&mut out);
            }
            Call::Model { request: Some(request), .. } => {
                out.push(Self::fail_core(&request, &self.setup.profile.say("unserved")));
                self.go_on(&mut out);
            }
            // As it opens, the chat doesn't start: it would run in a mode or on a model not picked.
            // A mode set again after the agent left it, refused, stops the chat.
            Call::Mode { request: None, .. } if self.ready => self.stop(&mut out),
            Call::Mode { request: None, .. } => self.failed("mode", &mut out),
            // The conversation loaded again runs on the agent's own model: the user is told.
            Call::Model { request: None, .. } if self.ready => {
                out.push(Out::Core(json!({ "type": "pitwall", "kind": "error", "reason": "modelFell", "text": self.setup.profile.say("modelFell") })));
                out.push(self.system("init", json!({ "model": self.model, "permissionMode": self.mode_word(), "cwd": self.setup.cwd, "tools": [], "mcp_servers": [] })));
                self.go_on(&mut out);
            }
            Call::Model { request: None, .. } => self.failed("model", &mut out),
            Call::Prompt { .. } => {}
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
            let gone = self.past.older_gone;
            out.push(Out::Core(json!({ "type": "pitwall", "kind": "history", "frames": frames, "older": older_of(gone, gone + self.past.older.len()) })));
        }
        self.unkept += self.past.older_gone + self.past.older.len();
        // Kept for a window that comes back, whichever process showed them.
        for turn in past {
            self.kept_turn(turn);
        }
        let models: Vec<Value> = self.models.iter().map(|(id, name)| json!({ "value": id, "displayName": if name.is_empty() { id } else { name }, "description": null, "supportsEffort": false, "supportedEffortLevels": [] })).collect();
        let mode = self.mode_word();
        let modes: Vec<&str> = self.setup.profile.modes.iter().filter(|(_, id)| self.modes.is_empty() || self.modes.contains(id)).map(|(word, _)| word.as_str()).collect();
        out.push(Self::reply_core(
            &request,
            json!({ "claude_code_version": self.version, "commands": self.commands, "agents": [], "models": models, "modes": modes, "current_permission_mode": mode, "capabilities": ["acp", self.setup.profile.agent] }),
        ));
        out.push(self.system("init", json!({ "model": self.model, "permissionMode": mode, "cwd": self.setup.cwd, "tools": [], "mcp_servers": [] })));
        if let Some(title) = self.title.clone() {
            out.push(self.system("session_title_changed", json!({ "title": title })));
        }
        self.go_on(out);
    }

    /// The open card of the agent's request `id`, by the id and its type (`7` and `"7"` are two).
    fn card_of(&self, id: &Value) -> Option<String> {
        self.cards.iter().find(|(_, card)| card.rpc() == Some(id)).map(|(card, _)| card.clone())
    }

    fn request(&mut self, method: &str, id: Value, params: Value) -> Vec<Out> {
        if method == "elicitation/create" {
            return self.asked_for(id, &params);
        }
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
        let card = self.card_id();
        let call_id = call.get("toolCallId").and_then(Value::as_str).unwrap_or_default().to_string();
        let (name, input) = tool.unwrap_or_else(|| (call.get("title").and_then(Value::as_str).unwrap_or("tool").to_string(), json!({})));
        let tool_use_id = if call_id.is_empty() { card.clone() } else { call_id };
        self.cards.insert(card.clone(), Card::Permission { rpc: id, allow, reject });
        out.push(Out::Core(json!({ "type": "control_request", "request_id": card, "request": { "subtype": "can_use_tool", "tool_name": name, "input": input, "tool_use_id": tool_use_id, "agent": self.setup.profile.agent } })));
        self.set_state("requires_action", &mut out);
        out
    }

    fn card_id(&mut self) -> String {
        self.cards_made += 1;
        format!("acp-{}-{}", self.nonce, self.cards_made)
    }

    /// The agent asks for words of the user's (`elicitation/create`): its own questions as the
    /// window's question card, a form of an MCP server's as a form; anything but a form is declined,
    /// and so is a second one under an id still open.
    fn asked_for(&mut self, id: Value, params: &Value) -> Vec<Out> {
        let mut out = Vec::new();
        let schema = params.get("requestedSchema").cloned().unwrap_or(Value::Null);
        if params.get("mode").and_then(Value::as_str).unwrap_or("form") != "form" || !schema.is_object() || self.card_of(&id).is_some() {
            return vec![Self::reply_agent(id, json!({ "action": "decline" }))];
        }
        self.said_end(&mut out);
        let card = self.card_id();
        let call = params.get("toolCallId").and_then(Value::as_str).unwrap_or_default().to_string();
        let own = self.drawn.get(&call).is_some_and(|name| name == QUESTIONS);
        let request = match fields_of(&schema).filter(|_| own) {
            Some(fields) => {
                let questions: Vec<Value> = fields.iter().map(|field| json!({ "question": field.question, "header": "", "options": field.options.iter().map(|(_, label)| json!({ "label": label })).collect::<Vec<_>>(), "multiSelect": field.many })).collect();
                self.cards.insert(card.clone(), Card::Questions { rpc: id, call: call.clone(), fields });
                json!({ "subtype": "can_use_tool", "tool_name": QUESTIONS, "input": { "questions": questions }, "tool_use_id": call, "agent": self.setup.profile.agent })
            }
            None => {
                self.cards.insert(card.clone(), Card::Form { rpc: id });
                json!({ "subtype": "elicitation", "mcp_server_name": null, "message": params.get("message"), "mode": "form", "requested_schema": schema, "agent": self.setup.profile.agent })
            }
        };
        out.push(Out::Core(json!({ "type": "control_request", "request_id": card, "request": request })));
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
        if self.reloading && matches!(kind, "user_message_chunk" | "agent_message_chunk" | "agent_thought_chunk" | "tool_call" | "tool_call_update" | "plan" | "current_mode_update") {
            return out;
        }
        match kind {
            "agent_message_chunk" => self.chunk(&update, Kind::Text, &mut out),
            "agent_thought_chunk" => self.chunk(&update, Kind::Thinking, &mut out),
            "tool_call" | "tool_call_update" => {
                self.tool_heard(&update, false, &mut out);
            }
            // The steps of the work, as the agent keeps them.
            "plan" => {
                let steps = steps_of(update.get("entries"), "content", "status");
                if !steps.is_empty() {
                    self.said_end(&mut out);
                    let (turn, id) = (self.uuid_now(), format!("steps-{}", new_uuid()));
                    out.push(Out::Core(tool_use(&turn, &id, STEPS, json!({ "todos": steps }))));
                    out.push(Out::Core(tool_result(&turn, &id, "", false, Value::Null)));
                }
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
        if uuid_of(&key).is_some() {
            self.step = Some(key.clone());
        }
        if self.said.is_none() {
            // A message that goes on after a call or the user's words is another piece of it.
            self.pieces += 1;
            let id = if key.is_empty() { format!("acp-{}", new_uuid()) } else { format!("{}-{key}-{}", self.turn.as_deref().unwrap_or("turn"), self.pieces) };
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
        out.push(Out::Core(json!({ "type": "assistant", "uuid": self.uuid_now(), "message": message, "parent_tool_use_id": null })));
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
        let tool = tool_of(&self.setup.profile, &call, asked);
        // A paper of the conversation's own: its row, if it has one, comes once it is written (one
        // the user was asked about has its row already, and is the plan all the same).
        let shown = self.drawn.contains_key(&id);
        if !asked && !self.done.contains(&id) && is_paper(&self.setup.profile, &call, self.session.as_deref()) {
            if !ended && !shown {
                return tool;
            }
            // A later change of the plan's own file is the plan as it stands now, whatever it says of
            // waiting: the card never shows an older one.
            let paper = paper_of(&self.setup.profile, &call, self.session.as_deref());
            let paper = if matches!(paper, Some(Paper::Plan(_))) { paper } else { self.plan_changed(&call).or(paper) };
            match paper {
                Some(Paper::Plan(text)) => {
                    self.plan = Some(text);
                    self.plan_at = place_of(&call);
                    if !shown {
                        self.tools.remove(&id);
                        self.done.insert(id.clone());
                        self.drawn.insert(id, "ExitPlanMode".into());
                        return tool;
                    }
                }
                Some(Paper::Steps(steps)) if !shown => {
                    self.said_end(out);
                    let turn = self.uuid_now();
                    out.push(Out::Core(tool_use(&turn, &id, STEPS, json!({ "todos": steps }))));
                    out.push(Out::Core(tool_result(&turn, &id, "", false, Value::Null)));
                    self.tools.remove(&id);
                    self.done.insert(id.clone());
                    self.drawn.insert(id, STEPS.into());
                    return tool;
                }
                Some(Paper::Steps(_)) | None => {}
            }
        }
        let turn = self.uuid_now();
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
                let mut result = result_of(&turn, &id, &name, &call);
                if let Some(answers) = self.answered.remove(&id) {
                    result["tool_use_result"] = json!({ "answers": answers });
                }
                out.push(Out::Core(result));
                self.tools.remove(&id);
                self.done.insert(id);
            }
        }
        tool
    }

    /// The turn's plan with `call`'s change of its file in it; none for any other call.
    fn plan_changed(&self, call: &Value) -> Option<Paper> {
        let plan = self.plan.as_deref()?;
        if place_of(call) != self.plan_at || call.get("status").and_then(Value::as_str) != Some("completed") {
            return None;
        }
        let (_, old, new) = diff_of(call)?;
        Some(Paper::Plan(match old.filter(|old| !old.is_empty() && plan.contains(old.as_str())) {
            Some(old) => plan.replacen(&old, &new, 1),
            None => new,
        }))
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
        let turn = self.uuid_now();
        let mut open: Vec<(String, String)> = self.drawn.iter().filter(|(id, _)| !self.done.contains(*id)).map(|(id, name)| (id.clone(), name.clone())).collect();
        open.sort();
        for (id, _) in open {
            out.push(Out::Core(tool_result(&turn, &id, "", cancelled, Value::Null)));
        }
        self.tools.clear();
        self.drawn.clear();
        self.done.clear();
        self.answered.clear();
        // The plan it wrote is a row of the chat's, as Claude's is, under what it said.
        let plan = self.plan.take().map(|plan| (format!("{}-plan-{}", self.setup.profile.agent, new_uuid()), plan));
        if let Some((id, plan)) = &plan {
            out.push(Out::Core(tool_use(&turn, id, "ExitPlanMode", json!({ "plan": plan }))));
        }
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
        // A turn that planned waits for the user's yes to it; anywhere else (it was stopped, the mode
        // changed, a message waits) the row shows the plan, neither approved nor declined.
        let waits = plan.is_some() && reason == "end_turn" && !failed && self.later.is_empty() && self.steering.is_none() && self.setup.profile.planning.as_deref() == Some(self.mode_word().as_str());
        if let Some((id, _)) = plan.as_ref().filter(|_| !waits) {
            out.push(Out::Core(tool_result(&turn, id, "", true, Value::Null)));
        }
        out.push(Out::Core(frame));
        self.prompt = None;
        self.turn = None;
        self.cancelling = false;
        if let Some(request) = self.stopping.take() {
            let queued: Vec<&str> = self.later.iter().map(|message| message.uuid.as_str()).collect();
            out.push(Self::reply_core(&request, json!({ "still_queued": queued, "cancelled": std::mem::take(&mut self.dropped) })));
        }
        self.set_state("idle", out);
        if let Some((card, plan)) = plan.filter(|_| waits) {
            self.cards.insert(card.clone(), Card::Plan { turn });
            out.push(Out::Core(json!({ "type": "control_request", "request_id": card, "request": { "subtype": "can_use_tool", "tool_name": "ExitPlanMode", "input": { "plan": plan }, "tool_use_id": card, "agent": self.setup.profile.agent } })));
            self.set_state("requires_action", out);
        }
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
                // Each piece is a message of its own (several may have gone in one turn), but for a
                // mode's prefix, which comes before the words it stands for.
                if self.past.user.as_ref().is_some_and(|user| !user.is_empty()) {
                    self.past_user();
                    self.past.user = Some(Vec::new());
                }
                if self.past.user.is_none() {
                    self.past.step = None;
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
                if uuid_of(&key).is_some() {
                    self.past.step = Some(key.clone());
                }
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
                let turn = json!(self.past.step.as_deref().and_then(uuid_of));
                let drawn = match paper_of(&self.setup.profile, update, None) {
                    Some(Paper::Plan(plan)) => Some(("ExitPlanMode".to_string(), json!({ "plan": plan }))),
                    Some(Paper::Steps(steps)) => Some((STEPS.to_string(), json!({ "todos": steps }))),
                    None => None,
                };
                if let Some((name, input)) = drawn {
                    let plan = name != STEPS;
                    self.past_push(tool_use(&turn, id, &name, input));
                    self.past_push(tool_result(&turn, id, "", plan, Value::Null));
                } else if let Some((name, input)) = tool_of(&self.setup.profile, update, false) {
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
            let bytes = size_of(&gone);
            self.past.bytes = self.past.bytes.saturating_sub(bytes);
            self.past.older_bytes += bytes;
            self.past.older.push_back(gone);
            while self.past.older_bytes > PAST_BYTES {
                let Some(gone) = self.past.older.pop_front() else {
                    break;
                };
                self.past.older_bytes = self.past.older_bytes.saturating_sub(size_of(&gone));
                self.past.older_gone += 1;
            }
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
        // Nor what Pitwall itself told the agent once the user approved its plan.
        if text.is_empty() || text == self.setup.profile.approved {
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
        let uuid = uuid_of(&key);
        let frame = json!({ "type": "assistant", "uuid": uuid, "message": { "id": id, "role": "assistant", "content": [{ "type": "text", "text": text }] }, "parent_tool_use_id": null });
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

/// How big a snapshot is as the text the holder is sent, quoted inside its message.
pub(super) fn sent_size(snapshot: &Value) -> usize {
    serde_json::to_vec(snapshot).map_or(usize::MAX, |bytes| bytes.len() + bytes.iter().filter(|byte| matches!(byte, b'"' | b'\\')).count())
}

/// Whether `message` is a command the agent runs itself (`/compact`): it stands first in it.
fn is_command(message: &Message) -> bool {
    message.blocks.iter().find_map(|block| block.get("text").and_then(Value::as_str)).is_some_and(|text| text.starts_with('/'))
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
        let count = |key: &str| fields.get(key).and_then(Value::as_array).map_or(0, Vec::len) as u64;
        let unkept = fields.get("unkept").and_then(Value::as_u64).unwrap_or(0) + count("kept");
        fields.insert("unkept".into(), json!(unkept));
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

/// The tool names the window draws the user's questions and the work's steps by.
const QUESTIONS: &str = "AskUserQuestion";
const STEPS: &str = "TodoWrite";

/// The uuid of the frames of the agent's message `id`, made of the number its id ends with: the
/// window names it back where a fork is cut (`step_of`). None for an id of another shape.
fn uuid_of(id: &str) -> Option<String> {
    let step: u64 = id.strip_prefix(STEP)?.parse().ok().filter(|step| *step < 1 << 48)?;
    Some(format!("{STEP_UUID}{step:012x}"))
}

/// The agent's id of the message whose frames' uuid is `uuid`, when `uuid_of` made it.
pub fn step_of(uuid: &str) -> Option<String> {
    let step = u64::from_str_radix(uuid.strip_prefix(STEP_UUID).filter(|step| step.len() == 12)?, 16).ok()?;
    Some(format!("{STEP}{step}"))
}

/// What a message's own id begins with, and the uuids made of them.
const STEP: &str = "step-";
const STEP_UUID: &str = "ac9f0a3e-57e9-4000-8000-";

/// A `history` frame's or a page's `older`: how many turns come before it, and that count from the
/// conversation's first as the cursor; none once it holds the first there is.
fn older_of(gone: usize, before: usize) -> Value {
    if before <= gone {
        return Value::Null;
    }
    json!({ "cursor": before.to_string(), "turns": before - gone })
}

/// The address an attached document goes under: its name, no file's place.
fn attachment_uri(name: &str) -> String {
    let name: String = name
        .bytes()
        .map(|byte| if byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_') { char::from(byte).to_string() } else { format!("%{byte:02X}") })
        .collect();
    format!("attachment:///{name}")
}

/// The name an attached document's address holds.
fn attachment_name(uri: &str) -> String {
    let name = uri.rsplit('/').next().unwrap_or_default().as_bytes();
    let (mut bytes, mut at) = (Vec::new(), 0);
    while at < name.len() {
        let code = (name[at] == b'%').then(|| name.get(at + 1..at + 3)).flatten().and_then(|code| std::str::from_utf8(code).ok()).and_then(|code| u8::from_str_radix(code, 16).ok());
        bytes.push(code.unwrap_or(name[at]));
        at += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The questions of a form that holds nothing but choices, each with its free answer beside it
/// (`<key>_other`); none for any other form, and for one whose questions or choices the user's
/// answers, which name them by their words, couldn't tell apart.
fn fields_of(schema: &Value) -> Option<Vec<Field>> {
    let properties = schema.get("properties").and_then(Value::as_object)?;
    let choices = |of: Option<&Value>| -> Option<Vec<(String, String)>> {
        of?.as_array()?.iter().map(|choice| Some((choice.get("const")?.as_str()?.to_string(), choice.get("title").and_then(Value::as_str).or_else(|| choice.get("const")?.as_str())?.to_string()))).collect()
    };
    let mut fields: Vec<Field> = Vec::new();
    for (key, property) in properties {
        let many = property.get("type").and_then(Value::as_str) == Some("array");
        let options = if many { choices(property.pointer("/items/anyOf")) } else { choices(property.get("oneOf")) };
        match options {
            Some(options) if !options.is_empty() => {
                let question = property.get("title").and_then(Value::as_str).unwrap_or(key).to_string();
                let repeats = |at: usize| options[..at].iter().any(|(_, label)| *label == options[at].1);
                // Nor may one choice's words begin another's list ("A", "B" and "A, B").
                let begins = options.iter().any(|(_, label)| options.iter().any(|(_, other)| other.strip_prefix(label.as_str()).is_some_and(|rest| rest.starts_with(", "))));
                if fields.iter().any(|field| field.question == question) || (0..options.len()).any(repeats) || begins {
                    return None;
                }
                fields.push(Field { key: key.clone(), question, options, many, other: None });
            }
            _ => {
                let of = key.strip_suffix("_other").and_then(|of| fields.iter_mut().find(|field| field.key == of))?;
                of.other = Some(key.clone());
            }
        }
    }
    (!fields.is_empty()).then_some(fields)
}

/// The form's content for the window's `answers` (by question: the labels picked and the user's own
/// words, parted by commas). `notes` says apart which words are the user's own (each question's
/// `notes`), so that none of them is taken for a label.
fn content_of(fields: &[Field], answers: &Value, notes: &Value) -> Value {
    let mut content = serde_json::Map::new();
    for field in fields {
        let Some(mut rest) = answers.get(&field.question).and_then(Value::as_str).map(str::trim).filter(|answer| !answer.is_empty()) else {
            continue;
        };
        let mut picked: Vec<Value> = Vec::new();
        let own = notes.get(&field.question).and_then(|note| note.get("notes")).and_then(Value::as_str).map(str::trim).filter(|own| !own.is_empty());
        if let (Some(other), Some(own)) = (field.other.as_ref(), own) {
            if let Some(labels) = rest.strip_suffix(own).filter(|labels| labels.is_empty() || labels.ends_with(", ")) {
                content.insert(other.clone(), json!(own));
                rest = labels.trim_end_matches(", ");
                if rest.is_empty() {
                    continue;
                }
            }
        }
        // One choice is one of the labels whole, or words of the user's own.
        if let Some(other) = field.other.as_ref().filter(|_| !field.many && !field.options.iter().any(|(_, label)| label == rest)) {
            content.insert(other.clone(), json!(rest));
            continue;
        }
        // The labels stand first, each whole: the longest that fits, since one may hold a comma.
        while let Some((value, label)) = field.options.iter().filter(|(value, label)| !picked.iter().any(|known| known == value) && rest.strip_prefix(label.as_str()).is_some_and(|after| after.is_empty() || after.starts_with(", "))).max_by_key(|(_, label)| label.len()) {
            picked.push(json!(value));
            rest = rest[label.len()..].strip_prefix(", ").unwrap_or_default();
            if !field.many {
                break;
            }
        }
        if field.many {
            if !picked.is_empty() {
                content.insert(field.key.clone(), Value::Array(picked));
            }
        } else if let Some(value) = picked.pop() {
            content.insert(field.key.clone(), value);
        }
        if let Some(other) = field.other.as_ref().filter(|_| !rest.is_empty()) {
            content.insert(other.clone(), json!(rest));
        }
    }
    Value::Object(content)
}

/// The steps of `list` as the window's list holds them, by the fields `title` and `status`.
fn steps_of(list: Option<&Value>, title: &str, status: &str) -> Vec<Value> {
    list.and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|step| {
            let words = step.get(title).and_then(Value::as_str)?;
            let stands = match step.get(status).and_then(Value::as_str).unwrap_or_default() {
                "" | "pending" => "pending",
                "in_progress" => "in_progress",
                _ => "completed",
            };
            Some(json!({ "content": words, "status": stands, "activeForm": words }))
        })
        .collect()
}

/// A paper the agent keeps for the conversation: a plan that waits for the user's word, or a list
/// of steps.
enum Paper {
    Plan(String),
    Steps(Vec<Value>),
}

/// Whether call writes one of the papers of conversation `session` (`Profile::papers`), or of any
/// where none is named: a copy's past holds those of the conversation it was made of.
fn is_paper(profile: &Profile, call: &Value, session: Option<&str>) -> bool {
    let Some(folder) = profile.papers.as_deref() else {
        return false;
    };
    let of = session;
    let place = place_of(call).replace('\\', "/");
    let mut parts = place.rsplit('/');
    let (name, session, holds) = (parts.next(), parts.next(), parts.next());
    call.get("kind").and_then(Value::as_str) == Some("edit") && name.is_some_and(|name| name.ends_with(".md")) && session.is_some_and(crate::start::is_uuid) && of.is_none_or(|of| session == Some(of)) && holds == Some(folder) && !diffs_of(call).any(|(path, _, _)| path != place_of(call))
}

/// The paper a finished call wrote: a plan by the field that says it waits, a list by its boxes.
fn paper_of(profile: &Profile, call: &Value, session: Option<&str>) -> Option<Paper> {
    if !is_paper(profile, call, session) || call.get("status").and_then(Value::as_str) != Some("completed") {
        return None;
    }
    let (_, _, text) = diff_of(call)?;
    let waits = profile.waits_field.as_ref().is_some_and(|[about, field]| call.get("rawInput").and_then(|raw| raw.get(about)).and_then(|about| about.get(field)).and_then(Value::as_bool) == Some(true));
    let steps: Vec<Value> = text
        .lines()
        .filter_map(|line| {
            let line = line.trim_start().strip_prefix(['-', '*'])?.trim_start().strip_prefix('[')?;
            let (mark, words) = line.split_once(']')?;
            let status = match mark {
                "x" | "X" => "completed",
                "/" | "~" => "in_progress",
                " " | "" => "pending",
                _ => return None,
            };
            let words = words.trim();
            (!words.is_empty()).then(|| json!({ "content": words, "status": status, "activeForm": words }))
        })
        .collect();
    if waits && !text.trim().is_empty() {
        return Some(Paper::Plan(text));
    }
    (!steps.is_empty()).then_some(Paper::Steps(steps))
}

/// Whether a message would be refused by an ACP chat for its size (`MESSAGE_BYTES`): its text,
/// pictures and documents as the shim puts them into a prompt.
pub fn too_large(message: &super::wire::ChatOutgoing) -> bool {
    let text = json!({ "type": "text", "text": message.text }).to_string().len() + 1;
    let pictures: usize = message.images.iter().map(|image| image.data.len() + image.media_type.len() + 48).sum();
    let documents: usize = message.documents.iter().map(|document| document.data.len() + 3 * document.name.len() + 128).sum();
    text + pictures + documents > MESSAGE_BYTES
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
            Some("resource") => {
                let resource = |key: &str| block.get("resource").and_then(|resource| resource.get(key)).and_then(Value::as_str).unwrap_or_default();
                json!({ "type": "document", "title": attachment_name(resource("uri")), "source": { "type": "base64", "media_type": resource("mimeType"), "data": null }, "omitted": true })
            }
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
    diffs_of(call).next()
}

/// Every change of a file a call makes, as `diff_of` gives the first.
fn diffs_of(call: &Value) -> impl Iterator<Item = (String, Option<String>, String)> + '_ {
    call.get("content").and_then(Value::as_array).into_iter().flatten().filter(|part| part.get("type").and_then(Value::as_str) == Some("diff")).filter_map(|diff| {
        let path = diff.get("path").and_then(Value::as_str)?.to_string();
        let old = diff.get("oldText").and_then(Value::as_str).map(str::to_string);
        let new = diff.get("newText").and_then(Value::as_str).unwrap_or_default().to_string();
        Some((path, old, new))
    })
}

/// The places a call names.
fn places_of(call: &Value) -> impl Iterator<Item = &str> {
    call.get("locations").and_then(Value::as_array).into_iter().flatten().filter_map(|place| place.get("path").and_then(Value::as_str))
}

/// A call by its own name, with all it was given: its input, the places it names and each change it
/// makes, texts cut at `most`.
fn whole_of(call: &Value, kind: &str, title: &str, raw: Value, most: usize) -> (String, Value) {
    let named = |name: &&str| !name.is_empty();
    let name = call.get("name").and_then(Value::as_str).filter(named).unwrap_or(kind).to_string();
    let mut input = raw.as_object().cloned().unwrap_or_default();
    if input.is_empty() && !title.is_empty() {
        input.insert("title".into(), json!(title));
    }
    let places: Vec<&str> = places_of(call).collect();
    if !places.is_empty() {
        input.insert("paths".into(), json!(places));
    }
    let changes: Vec<Value> = diffs_of(call)
        .map(|(path, old, new)| {
            let (old, new) = changed(old.as_deref().unwrap_or_default(), &new);
            json!({ "path": path, "old": head(&old, most), "new": head(&new, most) })
        })
        .collect();
    if !changes.is_empty() {
        input.insert("changes".into(), json!(changes));
    }
    (name, Value::Object(input))
}

/// The first place a call names, else its title.
fn place_of(call: &Value) -> String {
    places_of(call).next().or_else(|| call.get("title").and_then(Value::as_str)).unwrap_or_default().to_string()
}

/// A call as the window draws one: an edit is a `Write` or an `Edit` with its change, a read a
/// `Read`, a command a `Bash` with its line (the profile's field, else its title) and note, an MCP
/// tool `mcp__server__tool`, a search a `Grep`, a fetch a `WebFetch`, anything else by its name.
/// The agent's thinking has none. What the user is `asked` about is shown whole, and a call such a
/// row would show only a part of (several changes, a file deleted or moved, a fetch or a search with
/// more than its words) is shown by its own name with all of it.
fn tool_of(profile: &Profile, call: &Value, asked: bool) -> Option<(String, Value)> {
    let most = if asked { usize::MAX } else { OUTPUT_MAX };
    let raw = call.get("rawInput").cloned().unwrap_or(Value::Null);
    let title = call.get("title").and_then(Value::as_str).unwrap_or_default().to_string();
    let field = |name: &Option<String>| name.as_deref().and_then(|name| raw.get(name)).and_then(Value::as_str).map(str::to_string);
    let own = call.get("name").and_then(Value::as_str).and_then(|name| profile.tools.iter().find(|(known, _)| known == name));
    if let Some((_, drawn)) = own.filter(|_| raw.is_object()) {
        let text = |field: &str| raw.get(field).and_then(Value::as_str).unwrap_or_default();
        return Some(match drawn {
            Drawn::Search { query } => ("WebSearch".into(), json!({ "query": text(query) })),
            Drawn::Helper { note, prompt, kind } => ("Task".into(), json!({ "description": text(note), "prompt": text(prompt), "subagent_type": text(kind) })),
            Drawn::Steps { list, title, status } => (STEPS.into(), json!({ "todos": steps_of(raw.get(list), title, status) })),
            Drawn::Questions { list, question, options, many } => {
                let questions: Vec<Value> = raw
                    .get(list)
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|each| {
                        let options: Vec<Value> = each.get(options).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(|label| json!({ "label": label })).collect();
                        json!({ "question": each.get(question), "header": "", "options": options, "multiSelect": each.get(many).and_then(Value::as_bool) == Some(true) })
                    })
                    .collect();
                (QUESTIONS.into(), json!({ "questions": questions }))
            }
        });
    }
    let kind = call.get("kind").and_then(Value::as_str).unwrap_or("other");
    let filled = raw.as_object().is_some_and(|raw| !raw.is_empty());
    let whole = match kind {
        "edit" => diffs_of(call).count() > 1 || (asked && diff_of(call).is_none()),
        "delete" | "move" => true,
        "read" => asked && places_of(call).count() > 1,
        "search" | "fetch" => asked && filled,
        _ => false,
    };
    if whole {
        return Some(whole_of(call, kind, &title, raw, most));
    }
    match kind {
        "think" => None,
        "edit" => Some(match diff_of(call) {
            Some((path, None, new)) => ("Write".into(), json!({ "file_path": path, "content": head(&new, most) })),
            Some((path, Some(old), new)) => {
                let (old, new) = changed(&old, &new);
                ("Edit".into(), json!({ "file_path": path, "old_string": head(&old, most), "new_string": head(&new, most) }))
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
            let line = field(&profile.command_field).filter(|line| !line.trim().is_empty());
            // A command asked about without its line is no command to say yes to: all there is of
            // it is shown, by its own name.
            if asked && line.is_none() && profile.command_field.is_some() {
                return Some(whole_of(call, kind, &title, raw, most));
            }
            let mut input = json!({ "command": line.unwrap_or(title) });
            // Whatever else is asked beside it (a folder, say) is shown with it; its timers aren't.
            for (name, value) in raw.as_object().into_iter().flatten().filter(|_| asked) {
                let known = [&profile.command_field, &profile.note_field].into_iter().flatten().any(|field| field == name);
                let empty = value.is_null() || value.is_number() || value.as_str().is_some_and(|text| text.trim().is_empty());
                if !known && !empty && name != "command" && name != "description" {
                    input[name] = value.clone();
                }
            }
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
