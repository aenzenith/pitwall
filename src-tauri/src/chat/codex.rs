//! A Codex chat: Codex's own `codex app-server` over stdio, its JSON-RPC turned into the frames a
//! chat's `claude` writes and what the core writes to a chat turned into Codex's requests, so the
//! core's chat (`core/chat.rs`) and the window's store (`src/lib/chat/store.ts`) run a Codex chat
//! as they run a Claude one. `Shim` is that translation, a state machine with no I/O of its own,
//! tested here on lines as Codex wrote them; `wire` sets it between the core and the process,
//! which the core's holder runs, with two channels and two threads.
//!
//! What goes through is held in the shim's memory only for as long as a turn needs it (a file
//! change's diff until its card is answered, the plan a turn proposed), never written down or
//! logged, as the core's buffer holds the frames. A thread's earlier turns are asked of Codex
//! itself (`thread/turns/list`) when the tab first opens, for the tab's memory alone. A new
//! thread's title is asked of Codex as its own terminal asks it, in a thread of its own that
//! writes nothing and reaches nothing of the chat (`Asking`).
//!
//! The process outlives the Pitwall that started it (its holder, CONTRACT.md §11), so the shim can
//! be brought back: each request goes to the holder's log with a note naming its call, and the
//! shim tells the core, after the frames of what it was given, a snapshot of itself to keep as the
//! holder's checkpoint (`Wired::mark`). A Pitwall that comes back to the holder rebuilds the shim
//! from it (`wire_back`) and hands it the log's entries after it, Codex's lines and its own, so
//! that nothing is asked of Codex twice.

use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};

use super::reader::{self, End};
use crate::accounts::codex::ENV as CODEX_HOME;
use crate::i18n::t;
use crate::start::{new_uuid, CodexChatMode};

/// The most turns of a thread's past the window is given, the latest.
const HISTORY_TURNS: u32 = 40;
/// The most of a command's output a tool row is given.
const OUTPUT_MAX: usize = 64 * 1024;
/// The most a tool's row says of how far an MCP tool is, in characters.
const PROGRESS_CHARS: usize = 120;
/// Who answers what Codex asks: the user, on the chat's cards. Left out, a Codex from 0.180.0 on
/// has a model of its own answer in the user's place.
const REVIEWER: &str = "user";
/// What a plan the user approved is carried on with: Codex's own words for it.
const IMPLEMENT: &str = "Implement the plan.";
/// The efforts the window knows (`ChatEffort` in `src/lib/chat/wire.ts`) of Codex's own.
const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
/// The slash commands a Codex chat runs itself, beside the window's own.
const COMMANDS: [(&str, &str); 2] = [("compact", "Summarize the conversation to free context"), ("review", "Review the changes not committed yet, a branch, a commit or what you say")];
/// The words a skill of the same name never takes: the commands above, and those the window
/// answers itself (`routeCodex` in `src/lib/chat/commands.ts`).
const TAKEN: [&str; 10] = ["compact", "review", "model", "effort", "plan", "mcp", "context", "rename", "config", "settings"];

/// A thread's title as Codex's own terminal asks for it (`tui/src/app/thread_title.rs` and
/// `temporary_structured_request.rs`, 0.174.0): the model it asks when Codex lists it, the longest
/// title, prompt and answer, and how long it is waited for.
const TITLE_MODEL: &str = "gpt-5.6-luna";
const TITLE_CHARS: usize = 36;
const TITLE_PROMPT_MAX: usize = 960;
const TITLE_ANSWER_MAX: usize = 8 * 1024;
const TITLE_WAIT: Duration = Duration::from_secs(30);
/// How often the shim looks at what waits on time (a title asked for, the thread's past after a
/// reattach).
const TICK: Duration = Duration::from_secs(5);
/// How far the holder's log may run past the last checkpoint the shim marked before it marks the
/// next (CONTRACT.md §11).
pub const CHECKPOINT_EVERY: u64 = 256;

/// How long a chat's opening waits for the folder's skills.
const SKILLS_WAIT: Duration = Duration::from_secs(3);
/// How long a message that may name a skill waits for them, where Codex took longer than that.
const HELD_WAIT: Duration = Duration::from_secs(20);

/// What the messages of one request may weigh together, and those that wait: under the holder's
/// line (`LINE_CAP` in `core/hold.rs`), which would refuse it whole, and what a checkpoint may hold.
const BATCH_BYTES: usize = 40 << 20;

/// The id of the request for a thread's past after a reattach (`Shim::ask_back`): past any id a
/// shim gives its own requests, so that it never stands for one the last Pitwall sent.
const BACK_ID: u64 = 1 << 52;
/// The id of the request for the folder's skills after a reattach, as `BACK_ID`.
const SKILLS_BACK_ID: u64 = BACK_ID + 1;
/// The version of the shim's snapshot (`Shim::snapshot`): one of another is none this one reads.
const SNAPSHOT: u64 = 1;
/// The most a note holds (`NOTE_CAP`, CONTRACT.md §8): a request whose note would be larger goes
/// without one.
const NOTE_MAX: usize = 1 << 20;
/// How long what the shim tells the core after a reattach waits for the thread's past.
const BACK_WAIT: Duration = Duration::from_secs(10);
/// What the title's thread runs without, as Codex's terminal starts it: no tool, hook, memory,
/// plugin or skill; its MCP servers are turned off by name besides, and web search.
const TITLE_OFF: [&str; 26] = [
    "features.apps",
    "features.code_mode",
    "features.code_mode_only",
    "features.context_management",
    "features.current_time_reminder",
    "features.deferred_executor",
    "features.enable_fanout",
    "features.goals",
    "features.hooks",
    "features.image_generation",
    "features.memories",
    "features.multi_agent",
    "features.multi_agent_v2",
    "features.plugins",
    "features.request_permissions_tool",
    "features.shell_snapshot",
    "features.shell_tool",
    "features.standalone_web_search",
    "features.token_budget",
    "features.tool_suggest",
    "features.unified_exec",
    "features.view_image",
    "cloud.skills.enabled",
    "skills.include_instructions",
    "tools.experimental_request_user_input.enabled",
    "tools.update_plan.enabled",
];

/// What a Codex chat's process opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Opening {
    /// A new thread: the core takes its id as the tab's session.
    New,
    Resume(String),
    /// A copy of `from` through its turn `at` (all of it with none).
    Fork { from: String, at: Option<String> },
}

/// What the shim starts with.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Setup {
    pub opening: Opening,
    pub cwd: String,
    /// One of `start::CodexModel`, or Codex's own.
    pub model: Option<String>,
    #[serde(with = "mode_word")]
    pub mode: CodexChatMode,
    pub effort: Option<String>,
    /// The thread's earlier turns go to the window: the tab's first process only.
    pub history: bool,
    /// Pitwall's version, for `clientInfo`.
    pub version: String,
    /// Delta's chat (`core/assistant.rs`): its instructions and its line to the radio.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pilot: Option<Pilot>,
}

/// What Delta's Codex thread opens with beside a chat's: its instructions, given as the thread's
/// developer instructions, and the radio's server for it alone (`mcp_servers.pitwall`, which puts
/// the user's own entry of that name out of this thread), every turn asking nothing (`never`)
/// in its read-only sandbox: Pitwall itself asks the user before an act (`propose`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Pilot {
    pub instructions: String,
    pub server: Value,
}

/// One line out of the shim: to Codex, or to the core as a chat's frame.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    Codex(Value),
    Core(Value),
}

/// What one of the shim's requests to Codex was for: what its note names (`note_of`).
#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "call")]
enum Call {
    Initialize,
    Models,
    Thread,
    Turns,
    /// A turn started with these messages, and what it runs with once Codex took it (none from a
    /// Pitwall before it was kept here, which counted it as taken as it went).
    Start {
        messages: Vec<Message>,
        #[serde(default)]
        applied: Option<Applied>,
    },
    /// The mode, model or effort picked since the last turn, given to the thread before a review
    /// (`review/start` takes none of its own and runs with the thread's), and that review.
    Review {
        applied: Applied,
        review: Value,
        #[serde(default)]
        uuid: Option<String>,
    },
    /// Messages added to the turn under way.
    Steer { messages: Vec<Message> },
    Interrupt { request: String, cancelled: Vec<String> },
    /// A control of the core's, answered as Codex answers it.
    Answer { request: String, how: Reply },
    /// The first accepted message names an unnamed thread through Codex itself.
    Name { title: String, version: u64 },
    /// The title's own requests (`Asking`): the configuration, for its MCP servers' names; its
    /// thread; its turn.
    TitleConfig { version: u64 },
    /// Delta's thread waits for Codex's configuration, for its MCP servers' names.
    PilotConfig,
    TitleThread { version: u64 },
    TitleTurn { version: u64, thread: String },
    /// A review under way, by the message that asked for it.
    Ignore {
        #[serde(default)]
        uuid: Option<String>,
    },
    /// The user's own `/compact`: what it compacts says so (`compacting`).
    Compact {
        #[serde(default)]
        uuid: Option<String>,
    },
    /// The skills of the chat's folder.
    Skills,
    /// Nothing waits for it: its answer and its failure are let go.
    Quiet,
    /// The thread's past asked again after a reattach, cut where the window was (`wire_back`).
    Back,
    /// A page of the turns before those the window holds, for the core's `pitwall_older`.
    Older { request: String },
}

#[derive(Debug, Serialize, Deserialize)]
enum Reply {
    Rename { title: String, version: u64 },
    Files,
}

/// A message of the user's, as Codex takes it.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct Message {
    uuid: String,
    input: Vec<Value>,
    text: String,
    /// Plain user text alone, without shell output carried with the message: what the thread's
    /// title is asked about, and its first words, the title when none comes.
    about: Option<String>,
    title: Option<String>,
    /// Pitwall's own (a plan's yes): no message of the user's, never echoed or given back.
    quiet: bool,
    /// A command of Codex's typed alone: it runs by itself once no turn is under way, never as
    /// words given to one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    run: Option<Run>,
    /// The mode picked as it was sent: it never runs in one that lets Codex do more (`runs_in`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mode: Option<CodexChatMode>,
    /// What the user typed of it, where alone a skill is named (`skill_items`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    words: Option<String>,
}

/// What Codex runs itself (`Shim::command`): `/compact`, and `/review` with what it looks at.
#[derive(Debug, Clone, Serialize, Deserialize)]
enum Run {
    Compact,
    Review(Value),
}

impl Message {
    /// How much of a request's line it takes.
    fn weight(&self) -> usize {
        self.input.iter().map(|input| input.to_string().len() + 1).sum()
    }

    fn text(uuid: String, text: &str, quiet: bool) -> Self {
        let about = (!quiet).then(|| plain(text)).flatten();
        Self { uuid, input: vec![json!({ "type": "text", "text": text, "text_elements": [] })], text: text.to_string(), title: about.as_deref().and_then(message_title), about, quiet, run: None, mode: None, words: None }
    }
}

/// A card open in the window, by what answers it.
#[derive(Debug, Serialize, Deserialize)]
enum Card {
    Command { rpc: Value, amendment: Option<Value>, session: bool },
    Patch { rpc: Value, session: bool },
    /// Codex's questions, each by its words with its id; `free` when the turn doesn't wait for them
    /// (`isBlocking` false): they stay past its end, until answered or taken back.
    Question {
        rpc: Value,
        ids: Vec<(String, String)>,
        #[serde(default)]
        free: bool,
    },
    /// An MCP server's form, or with `tool` Codex's own approval of an MCP tool's call, drawn as
    /// a tool's card (`mcp_approval`). An older Pitwall given such a card back takes every answer
    /// to it for a cancel: nothing is allowed, and Codex asks again.
    Elicitation {
        rpc: Value,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool: Option<Keeps>,
    },
    Permissions { rpc: Value, permissions: Value },
    /// The plan a turn in plan mode proposed: nothing of Codex's waits, a turn starts on a yes.
    /// Its row (an `ExitPlanMode` call) is under that turn's id.
    Plan { turn: Value },
}

/// Where Codex offered to keep an MCP tool's approval: for this chat (`persist` `session`), or in
/// its own configuration, written by Codex (`always`).
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Keeps {
    session: bool,
    always: bool,
}

/// Codex's approval of an MCP tool's call (`_meta.codex_approval_kind` `mcp_tool_call`, a form
/// with nothing to fill) as the card a Claude chat shows for an MCP tool: the server, the tool,
/// its arguments, and "always" only to the places Codex offered. Delta's (`lasting` false) is
/// never kept past its chat: its server is the thread's alone, and an approval Codex kept would
/// go to the user's own entry of that name. The server's and the tool's names go apart
/// (`mcp_server`): either may hold the `__` that joins them. A connector's call (an app of
/// ChatGPT's) is named by its app, with Codex's own sentence of it and the arguments as Codex
/// words them (`shown`).
fn mcp_approval(params: &Value, lasting: bool) -> Option<(Value, Keeps)> {
    let meta = params.get("_meta")?;
    if meta.get("codex_approval_kind").and_then(Value::as_str) != Some("mcp_tool_call") || params.get("mode").and_then(Value::as_str) != Some("form") {
        return None;
    }
    if params.pointer("/requestedSchema/properties").and_then(Value::as_object).is_some_and(|fields| !fields.is_empty()) {
        return None;
    }
    let server = params.get("serverName").and_then(Value::as_str).filter(|server| !server.is_empty())?;
    let tool = meta.get("tool_name").and_then(Value::as_str).filter(|tool| !tool.is_empty())?;
    let offered = |place: &str| match meta.get("persist") {
        Some(Value::String(word)) => word == place,
        Some(Value::Array(words)) => words.iter().any(|word| word.as_str() == Some(place)),
        _ => false,
    };
    let keeps = Keeps { session: offered("session"), always: lasting && offered("always") };
    let name = format!("mcp__{server}__{tool}");
    let input = meta.get("tool_params").filter(|given| given.is_object()).cloned().unwrap_or_else(|| json!({}));
    let word = |value: Option<&Value>| value.and_then(Value::as_str).map(str::trim).filter(|word| !word.is_empty()).map(str::to_string);
    let connector = meta.get("source").and_then(Value::as_str) == Some("connector");
    let app = word(meta.get("connector_name")).filter(|_| connector);
    let mut request = json!({ "subtype": "can_use_tool", "tool_name": name, "input": input, "mcp_server": { "name": app.as_deref().unwrap_or(server), "tool": tool } });
    if connector {
        if let Some(message) = word(params.get("message")) {
            request["title"] = json!(message);
        }
        let shown: Vec<Value> = meta
            .get("tool_params_display")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|param| Some(json!({ "label": word(param.get("display_name")).or_else(|| word(param.get("name")))?, "value": param.get("value")? })))
            .collect();
        if !shown.is_empty() {
            request["shown"] = json!(shown);
        }
    }
    let places: Vec<&str> = [(keeps.session, "session"), (keeps.always, "userSettings")].into_iter().filter_map(|(on, place)| on.then_some(place)).collect();
    if let Some(first) = places.first() {
        request["permission_suggestions"] = json!([{ "type": "addRules", "behavior": "allow", "rules": [{ "toolName": name }], "destination": first }]);
        request["places"] = json!(places);
    }
    Some((request, keeps))
}

/// A thread's title asked of Codex in a thread of its own that no one sees (ephemeral: no rollout,
/// read-only, never asking), as Codex's terminal asks it.
#[derive(Debug, Serialize, Deserialize)]
struct Asking {
    /// A reply to an ask that was given up is let go.
    version: u64,
    /// A shim brought back waits for it anew.
    #[serde(skip, default = "Instant::now")]
    since: Instant,
    prompt: String,
    /// Codex's own small model, asked with low effort; else the chat's model as it is.
    light: bool,
    thread: Option<String>,
    turn: Option<String>,
    said: Option<String>,
}

/// What a turn runs with, as Codex last took it.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
struct Applied {
    model: Option<String>,
    effort: Option<String>,
    approval: Option<String>,
    writes: Option<bool>,
    plan: bool,
}

/// What a streaming item is drawn as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Stream {
    Text,
    Thinking,
}

/// A skill Codex lists for the chat's folder: named in a message as `/name`, it goes with it as
/// Codex takes one (`skill_items`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Skill {
    name: String,
    path: String,
    about: String,
}

/// How far the window was shown the thread, for its past a reattach asks of Codex again to stop
/// there (`cut`): what came after it comes again from the holder's log.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Shown {
    /// The turn it was last shown of; none for every turn the thread had as it opened.
    turn: Option<String>,
    /// That turn ended: it was shown whole.
    whole: bool,
    /// The last of its items the window was given done (`drawn`), by id, and how many were: Codex
    /// may name an item of its past otherwise than it did as it ran.
    item: Option<String>,
    items: usize,
    /// How many of its user messages were shown: each `turn/start` or `turn/steer` Codex took is one
    /// item of the turn.
    users: usize,
}

/// What waits for the thread's past after a reattach (`wire_back`): where the window was as the
/// snapshot had it, the calls it had been shown begin and not end, and the frames for the core
/// made meanwhile, in order.
struct Back {
    since: Instant,
    shown: Shown,
    begun: Vec<Value>,
    held: Vec<Value>,
}

/// The chat's state as the shim last told it (`Shim::set_state`): a snapshot holds it by its word
/// (`state_word`), never borrowed from what it was read from.
type State = &'static str;

#[derive(Serialize, Deserialize)]
pub struct Shim {
    setup: Setup,
    next: u64,
    calls: HashMap<u64, Call>,
    /// The core's `initialize`, until the thread is ready.
    init: Option<String>,
    models: Option<Vec<Value>>,
    ready: bool,
    turns_due: bool,
    /// The thread's past as it first opened, until the core's `initialize` is answered: never in a
    /// snapshot.
    #[serde(skip)]
    history: Vec<Value>,
    /// Where the turns before that past begin (Codex's `nextCursor`), given with it: never in a
    /// snapshot.
    #[serde(skip)]
    older: Option<String>,
    version: Option<String>,
    thread: Option<String>,
    title: Option<String>,
    /// A failed save retries at the turn's end and with the next message, keeping the original title.
    title_from: Option<String>,
    naming: bool,
    /// Supersedes pending automatic saves when a user or another client gives a name.
    name_version: u64,
    /// The turn may have written the thread (its message's item came, or it ended): its name can
    /// be saved.
    written: bool,
    asking: Option<Asking>,
    asks: u64,
    /// The title's threads: nothing of them reaches the chat.
    apart: HashSet<String>,
    /// What the next turn runs with.
    model: Option<String>,
    effort: Option<String>,
    #[serde(with = "mode_word")]
    mode: CodexChatMode,
    applied: Applied,
    /// The thread's own workspace-write policy, as Codex gave it (the user's network setting).
    workspace: Option<Value>,
    turn: Option<String>,
    /// A `turn/start` went and wasn't answered: what comes meanwhile waits for its id.
    starting: bool,
    /// The core's interrupt that came while the turn started, sent once the turn has its id.
    stop: Option<(String, Vec<String>)>,
    /// That interrupt went: nothing waiting is steered into the turn it stops.
    stopping: bool,
    waiting: Vec<Message>,
    /// Messages for after the turn (`later`).
    later: VecDeque<Message>,
    cards: HashMap<String, Card>,
    /// The cards of Codex's own helpers (threads the chat's thread started), each with its thread:
    /// the chat's turn ending closes none of them (`helper_heard`).
    #[serde(default)]
    helpers: HashMap<String, String>,
    /// The helper's turn each of those cards came in: what its Stop ends.
    #[serde(default)]
    helper_turns: HashMap<String, String>,
    /// A file change's changes, by item, for its card.
    changes: HashMap<String, Value>,
    /// Those of the helpers' threads among them, each with its thread: the chat's turn ending lets
    /// none of them go.
    #[serde(default)]
    helper_changes: HashMap<String, String>,
    /// What `!` lines carried with a command Codex runs itself (`Shim::command`), which takes no
    /// words: it goes with the next message.
    #[serde(default)]
    carried: Vec<String>,
    streams: HashMap<String, (Stream, usize)>,
    plan: Option<String>,
    window: Option<u64>,
    /// How much of that window the thread holds, as Codex last counted it.
    #[serde(default)]
    used: Option<u64>,
    /// The turn under way compacts at the user's own `/compact`.
    #[serde(default)]
    compacting: bool,
    #[serde(default)]
    skills: Vec<Skill>,
    /// Each MCP server's name, state and, for one that failed to start, Codex's reason.
    servers: Vec<(String, String, Option<String>)>,
    todos: u64,
    #[serde(with = "state_word")]
    state: State,
    /// How far the window was shown the thread.
    shown: Option<Shown>,
    /// The calls of the items under way the window was shown begin (their `tool_use` frames), by
    /// item: a reattach shows them again, since their past is cut before them.
    begun: Vec<(String, Vec<Value>)>,
    /// The latest entry of the holder's log the shim was given (`Codex::heard`, `Codex::written`).
    seq: u64,
    /// The thread's past asked after a reattach, and what waits for it.
    #[serde(skip)]
    back: Option<Back>,
    /// What the `/review` on its way in looks at, found before the shim's lock was taken.
    #[serde(skip)]
    review: Option<Value>,
    /// The folder's skills were asked as the chat opened and aren't known yet: its first message
    /// may name one, so the chat isn't ready before them (for `SKILLS_WAIT` at most).
    #[serde(skip)]
    skills_since: Option<Instant>,
    /// A message that may name a skill waits for the folder's skills since then (`HELD_WAIT` at
    /// most).
    #[serde(skip)]
    held_since: Option<Instant>,
}

impl Shim {
    pub fn new(setup: Setup) -> Self {
        let mode = setup.mode;
        let (model, effort) = (setup.model.clone(), setup.effort.clone());
        Self {
            review: None,
            skills_since: None,
            held_since: None,
            setup,
            next: 1,
            calls: HashMap::new(),
            init: None,
            models: None,
            ready: false,
            turns_due: false,
            history: Vec::new(),
            older: None,
            version: None,
            thread: None,
            title: None,
            title_from: None,
            naming: false,
            name_version: 0,
            written: false,
            asking: None,
            asks: 0,
            apart: HashSet::new(),
            model,
            effort,
            mode,
            applied: Applied::default(),
            workspace: None,
            turn: None,
            starting: false,
            stop: None,
            stopping: false,
            waiting: Vec::new(),
            later: VecDeque::new(),
            cards: HashMap::new(),
            helpers: HashMap::new(),
            helper_turns: HashMap::new(),
            changes: HashMap::new(),
            helper_changes: HashMap::new(),
            carried: Vec::new(),
            streams: HashMap::new(),
            plan: None,
            window: None,
            used: None,
            compacting: false,
            skills: Vec::new(),
            servers: Vec::new(),
            todos: 0,
            state: "idle",
            shown: None,
            begun: Vec::new(),
            seq: 0,
            back: None,
        }
    }

    /* ---------- a reattach ---------- */

    /// What the shim is, for a holder's checkpoint: everything it goes on with but the thread's
    /// past it holds for the core's `initialize`.
    pub fn snapshot(&self) -> Value {
        let mut snapshot = serde_json::to_value(self).unwrap_or(Value::Null);
        if let Some(snapshot) = snapshot.as_object_mut() {
            snapshot.insert("v".into(), json!(SNAPSHOT));
            snapshot.insert("held".into(), json!(self.held_since.is_some()));
        }
        snapshot
    }

    /// The shim `snapshot` was taken of, with `setup` but for what it opens: the thread it has,
    /// once it has one. None when the snapshot isn't one this version reads.
    pub fn restore(setup: Setup, snapshot: Value) -> Option<Self> {
        if snapshot.get("v").and_then(Value::as_u64) != Some(SNAPSHOT) {
            return None;
        }
        let held = snapshot.get("held").and_then(Value::as_bool);
        let mut shim: Self = serde_json::from_value(snapshot).ok()?;
        let opening = match &shim.thread {
            Some(thread) => Opening::Resume(thread.clone()),
            None => shim.setup.opening.clone(),
        };
        shim.setup = Setup { opening, ..setup };
        // It waited for the folder's skills, which are asked again. Only then: held for no reason, a
        // start the log already has would be made a second time after the replay.
        if held.unwrap_or(!shim.waiting.is_empty()) {
            shim.held_since = Some(Instant::now());
        }
        Some(shim)
    }

    /// A shim brought back to a window that holds nothing: the thread's past is asked of Codex
    /// again, and what the shim tells the core meanwhile waits behind it (`pass`). Nothing is asked
    /// when the window was shown nothing, or isn't to be given the past.
    fn ask_back(&mut self) -> Vec<Out> {
        let (Some(thread), Some(shown), true) = (self.thread.clone(), self.shown.clone(), self.setup.history) else {
            return Vec::new();
        };
        // The window saw no stream begin: the messages under way come whole as they end.
        self.streams.clear();
        let begun = self.begun.iter().flat_map(|(_, frames)| frames.iter().cloned()).collect();
        self.back = Some(Back { since: Instant::now(), shown, begun, held: Vec::new() });
        // Under an id no request of the last Pitwall's has: what it sent after the snapshot comes
        // in the log under the ids from `next` on (`written`).
        self.calls.insert(BACK_ID, Call::Back);
        vec![Out::Codex(json!({ "id": BACK_ID, "method": "thread/turns/list", "params": { "threadId": thread, "limit": HISTORY_TURNS, "sortDirection": "desc", "itemsView": "full" } }))]
    }

    /// What goes to the core now of `out`: while the thread's past is awaited after a reattach,
    /// none of it, held in order for after it.
    fn pass(&mut self, out: Vec<Out>) -> Vec<Out> {
        let Some(back) = self.back.as_mut() else {
            return out;
        };
        out.into_iter()
            .filter_map(|line| match line {
                Out::Core(frame) => {
                    back.held.push(frame);
                    None
                }
                codex => Some(codex),
            })
            .collect()
    }

    /// The thread's past isn't waited for any longer (it failed, or was too long coming): what
    /// waited goes on without it.
    fn let_back(&mut self, out: &mut Vec<Out>) {
        if let Some(back) = self.back.take() {
            out.extend(back.begun.into_iter().chain(back.held).map(Out::Core));
        }
    }

    /// A line the shim wrote to Codex, as the holder's log has it with its note: in use the echo of
    /// what was just sent, which changes nothing; after a reattach what was sent after the
    /// snapshot. A request at or past `next` is one this shim never made, its call given back from
    /// its note; one below it is its own, waiting or answered, and stays so. An answer to Codex's
    /// own request closes the card it answered.
    pub fn written(&mut self, line: &[u8], note: Option<&[u8]>) -> Vec<Out> {
        let mut out = Vec::new();
        let Ok(line) = serde_json::from_slice::<Value>(line) else {
            return out;
        };
        match (line.get("method"), line.get("id")) {
            (Some(_), Some(id)) => {
                let Some(id) = id.as_u64().filter(|id| *id >= self.next && *id < BACK_ID) else {
                    return out;
                };
                self.next = id + 1;
                if let Some(call) = note.and_then(|note| call_of(note, &line)) {
                    self.sent(&call);
                    self.calls.insert(id, call);
                }
            }
            (None, Some(id)) => {
                let card = card_of(id);
                if self.cards.remove(&card).is_some() {
                    out.push(Out::Core(json!({ "type": "control_cancel_request", "request_id": card })));
                    self.cards_settled(&mut out);
                }
            }
            _ => {}
        }
        out
    }

    /// What sending `call` had set, for a request the shim learns of from the log alone (an action
    /// of the user's, which the log doesn't hold, sent after the snapshot): the turn starting, a
    /// name on its way, the queued messages it took or cancelled.
    fn sent(&mut self, call: &Call) {
        let taken: Vec<&str> = match call {
            Call::Start { messages, .. } | Call::Steer { messages } => messages.iter().map(|message| message.uuid.as_str()).collect(),
            Call::Interrupt { cancelled, .. } => cancelled.iter().map(String::as_str).collect(),
            Call::Review { uuid, .. } | Call::Ignore { uuid } | Call::Compact { uuid } => uuid.iter().map(String::as_str).collect(),
            _ => Vec::new(),
        };
        self.waiting.retain(|message| !taken.contains(&message.uuid.as_str()));
        self.later.retain(|message| !taken.contains(&message.uuid.as_str()));
        match call {
            Call::Start { .. } | Call::Review { .. } | Call::Ignore { .. } | Call::Compact { .. } if self.turn.is_none() => {
                self.starting = true;
                self.compacting = matches!(call, Call::Compact { .. });
                self.plan = None;
            }
            Call::Name { version, .. } | Call::Answer { how: Reply::Rename { version, .. }, .. } => {
                self.name_version = self.name_version.max(*version);
                self.naming = true;
            }
            _ => {}
        }
    }

    /// The messages no turn took yet, for a window that came back holding none of them: those on
    /// their way to Codex, then those waiting, each under its own id, so that it can still be taken
    /// back.
    fn unanswered(&self, out: &mut Vec<Out>) {
        let mut calls: Vec<(&u64, &Call)> = self.calls.iter().collect();
        calls.sort_by_key(|(id, _)| **id);
        let going = calls.into_iter().flat_map(|(_, call)| match call {
            Call::Start { messages, .. } | Call::Steer { messages } => messages.as_slice(),
            _ => &[],
        });
        let next = going.map(|message| (message, "next", false)).chain(self.waiting.iter().map(|message| (message, "next", true)));
        for (message, priority, queued) in next.chain(self.later.iter().map(|message| (message, "later", true))).filter(|(message, ..)| !message.quiet) {
            let images: Vec<Value> = message.input.iter().filter(|input| input.get("type").and_then(Value::as_str) == Some("image")).map(|_| json!({ "mediaType": "image/png", "data": null, "omitted": true })).collect();
            out.push(Out::Core(json!({ "type": "pitwall", "kind": "sent", "uuid": message.uuid, "queued": queued, "message": { "text": message.text, "words": message.words, "mode": message.mode, "images": images, "documents": [], "priority": priority } })));
        }
    }

    /// Where the window was shown `turn`: from its start when it is another than the last.
    fn shown_in(&mut self, turn: &str) -> &mut Shown {
        let shown = self.shown.get_or_insert_with(Shown::default);
        if shown.turn.as_deref() != Some(turn) {
            *shown = Shown { turn: Some(turn.to_string()), ..Shown::default() };
        }
        shown
    }

    /* ---------- what goes out ---------- */

    fn rpc(&mut self, method: &str, params: Value, call: Call) -> Out {
        let id = self.next;
        self.next += 1;
        self.calls.insert(id, call);
        Out::Codex(json!({ "id": id, "method": method, "params": params }))
    }

    fn reply_core(request: &str, response: Value) -> Out {
        Out::Core(json!({ "type": "control_response", "response": { "subtype": "success", "request_id": request, "response": response } }))
    }

    fn fail_core(request: &str, error: &str) -> Out {
        Out::Core(json!({ "type": "control_response", "response": { "subtype": "error", "request_id": request, "error": error } }))
    }

    fn system(&self, subtype: &str, fields: Value) -> Out {
        let mut frame = json!({ "type": "system", "subtype": subtype, "session_id": self.thread });
        if let (Some(frame), Value::Object(fields)) = (frame.as_object_mut(), fields) {
            frame.extend(fields);
        }
        Out::Core(frame)
    }

    /// The chat's state, told when it changed.
    fn set_state(&mut self, state: &'static str, out: &mut Vec<Out>) {
        if self.state != state {
            self.state = state;
            out.push(self.system("session_state_changed", json!({ "state": state })));
        }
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
        let unserved = || vec![Self::fail_core(&request, &t!("chatCore.codex.unserved"))];
        match body.get("subtype").and_then(Value::as_str).unwrap_or_default() {
            "initialize" => {
                self.init = Some(request);
                let params = json!({ "clientInfo": { "name": crate::codex::CHAT_CLIENT, "title": "Pitwall", "version": self.setup.version }, "capabilities": { "experimentalApi": true } });
                vec![self.rpc("initialize", params, Call::Initialize)]
            }
            "interrupt" => {
                let cancelled: Vec<String> = if body.get("cancel_queued").and_then(Value::as_bool) == Some(true) {
                    self.later.drain(..).map(|message| message.uuid).collect()
                } else {
                    Vec::new()
                };
                match (self.thread.clone(), self.turn.clone()) {
                    (Some(thread), Some(turn)) => vec![self.rpc("turn/interrupt", json!({ "threadId": thread, "turnId": turn }), Call::Interrupt { request, cancelled })],
                    // Codex hasn't given the turn its id yet: it is stopped as soon as it has one.
                    (Some(_), None) if self.starting => {
                        let mut out = Vec::new();
                        self.stop_answered(&mut out);
                        self.stop = Some((request, cancelled));
                        out
                    }
                    _ => {
                        let queued: Vec<&str> = self.later.iter().map(|message| message.uuid.as_str()).collect();
                        vec![Self::reply_core(&request, json!({ "still_queued": queued, "cancelled": cancelled }))]
                    }
                }
            }
            // Delta's thread stays read-only, whatever is asked of it (`Pilot`).
            "set_permission_mode" if self.setup.pilot.is_some() => unserved(),
            "set_permission_mode" => match body.get("mode").and_then(Value::as_str).and_then(CodexChatMode::parse) {
                Some(mode) => {
                    self.mode = mode;
                    vec![Self::reply_core(&request, json!({})), self.system("status", json!({ "status": null, "permissionMode": mode.word() }))]
                }
                None => unserved(),
            },
            "set_model" => {
                let model = body.get("model").and_then(Value::as_str).unwrap_or_default();
                self.model = (model != "default" && !model.is_empty()).then(|| model.to_string());
                vec![Self::reply_core(&request, json!({}))]
            }
            "apply_flag_settings" => {
                let settings = body.get("settings").and_then(Value::as_object).cloned().unwrap_or_default();
                if settings.len() != 1 || !settings.contains_key("effortLevel") {
                    return unserved();
                }
                self.effort = settings.get("effortLevel").and_then(Value::as_str).map(str::to_string);
                vec![Self::reply_core(&request, json!({}))]
            }
            "get_settings" => {
                let effort = self.effort.clone().or_else(|| self.applied.effort.clone());
                let model = self.model.clone().or_else(|| self.applied.model.clone());
                vec![Self::reply_core(&request, json!({ "applied": { "effort": effort, "model": model } }))]
            }
            "rename_session" => {
                let title = body.get("title").and_then(Value::as_str).unwrap_or_default().to_string();
                let Some(thread) = self.thread.clone().filter(|_| !title.is_empty()) else {
                    return unserved();
                };
                self.name_version += 1;
                self.naming = true;
                let version = self.name_version;
                vec![self.rpc("thread/name/set", json!({ "threadId": thread, "name": title }), Call::Answer { request, how: Reply::Rename { title, version } })]
            }
            "cancel_async_message" => {
                let uuid = body.get("message_uuid").and_then(Value::as_str).unwrap_or_default();
                let before = self.later.len() + self.waiting.len();
                self.later.retain(|message| message.uuid != uuid);
                self.waiting.retain(|message| message.uuid != uuid);
                let cancelled = self.later.len() + self.waiting.len() != before;
                let mut out = vec![Self::reply_core(&request, json!({ "cancelled": cancelled }))];
                // Nothing waits for the folder's skills any more: what stood behind it goes on.
                if cancelled && self.waiting.is_empty() {
                    self.skills_known(&mut out);
                }
                out
            }
            "file_suggestions" => {
                let query = body.get("query").and_then(Value::as_str).unwrap_or_default().to_string();
                let params = json!({ "query": query, "roots": [self.setup.cwd], "cancellationToken": null });
                vec![self.rpc("fuzzyFileSearch", params, Call::Answer { request, how: Reply::Files })]
            }
            // A page of the thread's earlier turns, from the cursor Codex gave with the last one
            // (`Core::chat_older`).
            "pitwall_older" => {
                let (Some(thread), Some(cursor)) = (self.thread.clone(), body.get("cursor").and_then(Value::as_str).filter(|cursor| !cursor.is_empty())) else {
                    return unserved();
                };
                let params = json!({ "threadId": thread, "cursor": cursor, "limit": HISTORY_TURNS, "sortDirection": "desc", "itemsView": "full" });
                vec![self.rpc("thread/turns/list", params, Call::Older { request })]
            }
            "get_context_usage" => {
                let used = self.used.unwrap_or(0);
                let share = self.window.filter(|window| *window > 0).map_or(0, |window| (used.saturating_mul(100) / window).min(100));
                let model = self.model.clone().or_else(|| self.applied.model.clone());
                vec![Self::reply_core(&request, json!({ "totalTokens": used, "maxTokens": self.window, "percentage": share, "categories": [], "model": model }))]
            }
            "mcp_status" => {
                let servers: Vec<Value> = self
                    .servers
                    .iter()
                    .map(|(name, status, error)| {
                        let mut server = json!({ "name": name, "status": status });
                        if let Some(error) = error {
                            server["error"] = json!(error);
                        }
                        server
                    })
                    .collect();
                vec![Self::reply_core(&request, json!({ "mcpServers": servers }))]
            }
            _ => unserved(),
        }
    }

    /// The user's message (`wire::user_message`): a slash command Codex runs itself, a turn, or
    /// what joins the turn under way.
    fn message(&mut self, frame: &Value) -> Vec<Out> {
        let uuid = frame.get("uuid").and_then(Value::as_str).map_or_else(new_uuid, str::to_string);
        let blocks = frame.pointer("/message/content").and_then(Value::as_array).cloned().unwrap_or_default();
        let mut texts: Vec<String> = Vec::new();
        let mut input: Vec<Value> = Vec::new();
        for block in &blocks {
            match block.get("type").and_then(Value::as_str) {
                Some("text") => texts.push(block.get("text").and_then(Value::as_str).unwrap_or_default().to_string()),
                Some("image") => {
                    let source = block.get("source");
                    let kind = source.and_then(|source| source.get("media_type")).and_then(Value::as_str);
                    let data = source.and_then(|source| source.get("data")).and_then(Value::as_str);
                    if let (Some(kind), Some(data)) = (kind, data) {
                        input.push(json!({ "type": "image", "url": format!("data:{kind};base64,{data}") }));
                    }
                }
                _ => {}
            }
        }
        // A command Codex runs itself takes no words: what `!` lines carried goes with the next message.
        let own: Vec<String> = texts.iter().filter(|text| !super::wire::is_carry(text)).cloned().collect();
        let run = match own.as_slice() {
            [line] if input.is_empty() => self.run_of(line),
            _ => None,
        };
        if run.is_some() {
            self.carried.extend(texts.into_iter().filter(|text| super::wire::is_carry(text)));
            texts = own.clone();
        } else {
            texts.splice(0..0, std::mem::take(&mut self.carried));
        }
        let text = texts.join("\n");
        if !text.is_empty() {
            input.insert(0, json!({ "type": "text", "text": text, "text_elements": [] }));
        }
        let words = frame.get("words").and_then(Value::as_str).map(str::to_string);
        let named = words.as_deref().unwrap_or_default();
        input.extend(skill_items(named, &self.skills));
        // The folder's skills aren't known yet, and it may name one: it waits for them.
        let held = run.is_none() && self.calls.values().any(|call| matches!(call, Call::Skills)) && names(named).iter().any(|name| !TAKEN.contains(name) && !self.skills.iter().any(|skill| skill.name == *name));
        let about = plain(&own.join("\n"));
        let first = frame.get("mode").and_then(Value::as_str).and_then(CodexChatMode::parse);
        let message = Message { uuid, input, text, title: about.as_deref().and_then(message_title), about, quiet: false, run, mode: Some(first.map_or(self.mode, |first| self.mode.stricter(first))), words };
        let mut out = Vec::new();
        let held = held || (self.turn.is_none() && !self.starting && !self.waiting.is_empty());
        // A turn keeps the mode it started in: what is sent after another was picked waits for the
        // next one, never run in the mode the user left. A command runs between turns.
        let priority = frame.get("priority").and_then(Value::as_str).unwrap_or("next");
        let later = priority == "later" || message.run.is_some() || (self.turn.is_some() && self.mode_moved(self.runs_in(&message)));
        // More than a checkpoint could hold never waits: it goes back to the composer.
        let waits = held || self.starting || (self.turn.is_some() && later);
        let more: usize = self.unsettled().map(Message::weight).sum();
        if (waits || more > 0) && more + message.weight() > BATCH_BYTES {
            out.push(Out::Core(json!({ "type": "pitwall", "kind": "error", "reason": "queueFull", "text": t!("chatCore.codex.queueFull") })));
            out.push(Out::Core(json!({ "type": "pitwall", "kind": "unsent", "uuids": [message.uuid], "text": own.join("\n") })));
            self.carried.extend(texts.into_iter().filter(|text| super::wire::is_carry(text)));
            return out;
        }
        if held {
            self.held_since.get_or_insert_with(Instant::now);
            self.waiting.push(message);
            return out;
        }
        if self.turn.is_some() || self.starting {
            if later {
                self.later.push_back(message);
            } else if let (Some(thread), Some(turn), false) = (self.thread.clone(), self.turn.clone(), self.starting) {
                let params = json!({ "threadId": thread, "expectedTurnId": turn, "input": message.input });
                out.push(self.rpc("turn/steer", params, Call::Steer { messages: vec![message] }));
            } else {
                self.waiting.push(message);
            }
            return out;
        }
        self.go_on(VecDeque::from([message]), &mut out);
        out
    }

    /// The messages no turn answered for yet: on their way to Codex, or waiting.
    fn unsettled(&self) -> impl Iterator<Item = &Message> {
        let going = self.calls.values().flat_map(|call| match call {
            Call::Start { messages, .. } | Call::Steer { messages } => messages.as_slice(),
            _ => &[],
        });
        going.chain(&self.waiting).chain(&self.later)
    }

    /// The folder's skills came, or aren't waited for any longer: what waited for them goes on, with
    /// those it names.
    fn skills_known(&mut self, out: &mut Vec<Out>) {
        if self.held_since.take().is_none() {
            return;
        }
        for message in self.waiting.iter_mut().chain(&mut self.later) {
            for skill in skill_items(message.words.as_deref().unwrap_or_default(), &self.skills) {
                if !message.input.contains(&skill) {
                    message.input.push(skill);
                }
            }
        }
        // While a turn's request is unanswered, its answer lets them go (`replied`).
        if !self.calls.values().any(|call| matches!(call, Call::Start { .. })) {
            self.flush(out);
        }
    }

    /// The mode `message` runs in: the one picked now, unless it was sent in one that lets Codex do
    /// less.
    fn runs_in(&self, message: &Message) -> CodexChatMode {
        message.mode.map_or(self.mode, |mode| self.mode.stricter(mode))
    }

    /// Whether `mode` isn't the one the turn under way runs in.
    fn mode_moved(&self, mode: CodexChatMode) -> bool {
        self.applied.approval.as_deref() != Some(self.approval(mode)) || self.applied.writes != Some(self.writes(mode)) || self.applied.plan != (mode == CodexChatMode::Plan)
    }

    /// The first of `next` that go in one turn start it, a command alone; the rest wait for its end.
    /// What waited for a turn's end already goes before them.
    fn go_on(&mut self, next: VecDeque<Message>, out: &mut Vec<Out>) {
        let mut next: VecDeque<Message> = self.later.drain(..).chain(next).collect();
        if next.front().is_some_and(|first| first.run.is_some()) {
            if let Some(command) = next.pop_front() {
                self.later = next;
                self.command(&command, out);
            }
            return;
        }
        // Those sent in another mode wait for a turn of their own.
        let mode = next.front().map(|first| self.runs_in(first));
        let apart = next.iter().position(|message| Some(self.runs_in(message)) != mode).map(|at| next.split_off(at));
        let batch = batch_of(&mut next);
        next.extend(apart.into_iter().flatten());
        self.later = next;
        if !batch.is_empty() {
            self.start(batch, out);
        }
    }

    /// The command `text` is, when it is one alone.
    fn run_of(&mut self, text: &str) -> Option<Run> {
        let line = text.trim();
        let (name, rest) = line.strip_prefix('/')?.split_once(char::is_whitespace).map_or((line.trim_start_matches('/'), ""), |(name, rest)| (name, rest.trim()));
        match name {
            "compact" if rest.is_empty() => Some(Run::Compact),
            "review" => Some(Run::Review(self.review.take().unwrap_or_else(|| review_target(&self.setup.cwd, rest)))),
            _ => None,
        }
    }

    /// `/compact` and `/review [what]` (`review_target`), typed alone: Codex runs them itself.
    fn command(&mut self, message: &Message, out: &mut Vec<Out>) {
        let (Some(thread), Some(run)) = (self.thread.clone(), message.run.clone()) else {
            return;
        };
        let uuid = Some(message.uuid.clone());
        let compacting = matches!(run, Run::Compact);
        let request = match run {
            Run::Compact => self.rpc("thread/compact/start", json!({ "threadId": thread }), Call::Compact { uuid }),
            Run::Review(target) => {
                let review = json!({ "threadId": thread, "target": target, "delivery": "inline" });
                let (mut overrides, applied) = self.overrides(self.runs_in(message));
                // A null (the effort left to Codex) changes nothing of the thread's.
                overrides.retain(|_, value| !value.is_null());
                if overrides.is_empty() {
                    self.rpc("review/start", review, Call::Ignore { uuid })
                } else {
                    let mut params = Map::new();
                    params.insert("threadId".into(), json!(thread));
                    params.extend(overrides);
                    self.rpc("thread/settings/update", Value::Object(params), Call::Review { applied, review, uuid })
                }
            }
        };
        self.plan_set_aside(out);
        self.starting = true;
        self.compacting = compacting;
        out.extend([request, replay(message)]);
    }

    /// What the next turn runs with that Codex wasn't given yet, as `turn/start` and
    /// `thread/settings/update` take it, and what Codex runs with once it took that.
    fn overrides(&self, mode: CodexChatMode) -> (Map<String, Value>, Applied) {
        let mut params = Map::new();
        let mut now = self.applied.clone();
        let model = self.model.clone().or_else(|| self.applied.model.clone());
        if self.model.is_some() && self.model != self.applied.model {
            params.insert("model".into(), json!(self.model));
            now.model = self.model.clone();
        }
        if self.effort != self.applied.effort && (self.effort.is_some() || self.applied.effort.is_some()) {
            params.insert("effort".into(), json!(self.effort));
            now.effort = self.effort.clone();
        }
        let approval = self.approval(mode).to_string();
        if self.applied.approval.as_deref() != Some(approval.as_str()) {
            params.insert("approvalPolicy".into(), json!(approval));
            now.approval = Some(approval);
        }
        let writes = self.writes(mode);
        if self.applied.writes != Some(writes) {
            params.insert("sandboxPolicy".into(), if writes { self.workspace.clone().unwrap_or_else(workspace_write) } else { json!({ "type": "readOnly", "networkAccess": false }) });
            now.writes = Some(writes);
        }
        let plan = mode == CodexChatMode::Plan;
        if plan != self.applied.plan || (plan && (now.model != self.applied.model || now.effort != self.applied.effort)) {
            if let Some(model) = model {
                params.insert("collaborationMode".into(), json!({ "mode": if plan { "plan" } else { "default" }, "settings": { "model": model, "reasoning_effort": self.effort, "developer_instructions": null } }));
                now.plan = plan;
            }
        }
        (params, now)
    }

    /// A turn with `messages`, and what it runs with as it changed since the last: counted as
    /// Codex's own only once it took the turn, so one it refused sends it again.
    fn start(&mut self, messages: Vec<Message>, out: &mut Vec<Out>) {
        let Some(thread) = self.thread.clone() else {
            return;
        };
        let input: Vec<Value> = messages.iter().flat_map(|message| message.input.clone()).collect();
        let (overrides, applied) = self.overrides(messages.first().map_or(self.mode, |first| self.runs_in(first)));
        let mut params = Map::new();
        params.insert("threadId".into(), json!(thread));
        params.insert("input".into(), Value::Array(input));
        params.insert("approvalsReviewer".into(), json!(REVIEWER));
        params.extend(overrides);
        self.plan_set_aside(out);
        self.starting = true;
        self.plan = None;
        out.push(self.rpc("turn/start", Value::Object(params), Call::Start { messages, applied: Some(applied) }));
    }

    /// A plan still waiting for its yes when another turn starts (a message sent with it folded, a
    /// command) is set aside as a turn's end sets it aside: its card closes, and its row no longer
    /// waits, nor says it was approved. A yes to it that comes late finds no card.
    fn plan_set_aside(&mut self, out: &mut Vec<Out>) {
        let plans: Vec<String> = self.cards.iter().filter(|(_, card)| matches!(card, Card::Plan { .. })).map(|(id, _)| id.clone()).collect();
        for id in plans {
            if let Some(Card::Plan { turn }) = self.cards.remove(&id) {
                out.push(Out::Core(json!({ "type": "control_cancel_request", "request_id": id })));
                out.push(Out::Core(tool_result(&turn, &id, "", true, Value::Null)));
            }
        }
    }

    /// The user's answer to a card (`control::answer_body`), as Codex takes it.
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
        let updates = body.get("updatedPermissions").and_then(Value::as_array).cloned().unwrap_or_default();
        let place = updates.iter().find(|update| update.get("type").and_then(Value::as_str) == Some("addRules")).and_then(|update| update.get("destination")).and_then(Value::as_str).map(str::to_string);
        let refused = if stop { "cancel" } else { "decline" };
        let helper = self.helpers.remove(&id);
        let helper = helper.map(|thread| (thread, self.helper_turns.remove(&id)));
        let mut out = Vec::new();
        match card {
            Card::Command { rpc, amendment, session } => {
                let decision = match (allow, place.as_deref(), amendment) {
                    (false, _, _) => json!(refused),
                    (true, None, _) => json!("accept"),
                    // This chat alone: never a rule kept in Codex's, where Codex offers no session.
                    (true, Some("session"), _) => json!(if session { "acceptForSession" } else { "accept" }),
                    (true, Some(_), Some(amendment)) => json!({ "acceptWithExecpolicyAmendment": { "execpolicy_amendment": amendment } }),
                    (true, Some(_), None) if session => json!("acceptForSession"),
                    (true, Some(_), None) => json!("accept"),
                };
                out.push(Out::Codex(json!({ "id": rpc, "result": { "decision": decision } })));
            }
            Card::Patch { rpc, session } => {
                let decision = match (allow, place.is_some() && session) {
                    (false, _) => refused,
                    (true, true) => "acceptForSession",
                    (true, false) => "accept",
                };
                out.push(Out::Codex(json!({ "id": rpc, "result": { "decision": decision } })));
            }
            Card::Question { rpc, ids, .. } => {
                let given = body.pointer("/updatedInput/answers").and_then(Value::as_object).cloned().unwrap_or_default();
                let mut answers = Map::new();
                if allow {
                    for (question, id) in ids {
                        if let Some(answer) = given.get(&question).and_then(Value::as_str).filter(|answer| !answer.is_empty()) {
                            answers.insert(id, json!({ "answers": [answer] }));
                        }
                    }
                }
                out.push(Out::Codex(json!({ "id": rpc, "result": { "answers": answers } })));
            }
            Card::Elicitation { rpc, tool: Some(keeps) } => {
                // "Always" goes only where Codex offered it; Codex keeps it, Pitwall writes nothing.
                let (action, meta) = match (allow, place.as_deref()) {
                    (false, _) if !ok => ("cancel", Value::Null),
                    (false, _) if stop => ("cancel", json!({ "codex_approval_cancellation_reason": "user" })),
                    (false, _) => ("decline", Value::Null),
                    (true, Some("session")) if keeps.session => ("accept", json!({ "persist": "session" })),
                    (true, Some("userSettings")) if keeps.always => ("accept", json!({ "persist": "always" })),
                    (true, _) => ("accept", Value::Null),
                };
                out.push(Out::Codex(json!({ "id": rpc, "result": { "action": action, "content": null, "_meta": meta } })));
                if stop {
                    self.end_turn(helper, &mut out);
                }
            }
            Card::Elicitation { rpc, tool: None } => {
                let action = body.get("action").and_then(Value::as_str).filter(|_| ok).unwrap_or("cancel");
                let content = body.get("content").cloned().filter(|_| action == "accept").unwrap_or(Value::Null);
                out.push(Out::Codex(json!({ "id": rpc, "result": { "action": action, "content": content, "_meta": null } })));
            }
            Card::Permissions { rpc, permissions } => {
                let granted = if allow { permissions } else { json!({}) };
                out.push(Out::Codex(json!({ "id": rpc, "result": { "permissions": granted, "scope": "turn" } })));
                if stop {
                    self.end_turn(helper, &mut out);
                }
            }
            Card::Plan { turn } => {
                // Its row says what came of it: approved, or declined.
                out.push(Out::Core(tool_result(&turn, &id, "", !allow, Value::Null)));
                if !allow {
                    out.push(Out::Core(json!({ "type": "system", "subtype": "permission_denied", "tool_use_id": id })));
                }
                if allow {
                    let picked = updates.iter().find(|update| update.get("type").and_then(Value::as_str) == Some("setMode")).and_then(|update| update.get("mode")).and_then(Value::as_str);
                    self.mode = match picked {
                        Some("acceptEdits" | "auto") => CodexChatMode::Auto,
                        _ => CodexChatMode::Default,
                    };
                    out.push(self.system("status", json!({ "status": null, "permissionMode": self.mode.word() })));
                    self.start(vec![Message::text(new_uuid(), IMPLEMENT, true)], &mut out);
                } else if let Some(words) = body.get("message").and_then(Value::as_str).map(str::trim).filter(|words| !words.is_empty() && *words != t!("chatCore.denied") && !stop) {
                    let message = Message::text(new_uuid(), words, false);
                    out.push(replay(&message));
                    self.start(vec![message], &mut out);
                } else {
                    self.cards_settled(&mut out);
                }
                return out;
            }
        }
        self.cards_settled(&mut out);
        out
    }

    /// A card's Stop where Codex's answer to the card turns down the call alone: the turn is
    /// interrupted too, the helper's (its thread and turn) when the card was one's. A command's and
    /// a file change's `cancel` ends it by itself.
    fn end_turn(&mut self, helper: Option<(String, Option<String>)>, out: &mut Vec<Out>) {
        if let Some((thread, turn)) = helper {
            if let Some(turn) = turn {
                out.push(self.rpc("turn/interrupt", json!({ "threadId": thread, "turnId": turn }), Call::Quiet));
            }
            return;
        }
        let (Some(thread), Some(turn)) = (self.thread.clone(), self.turn.clone()) else {
            return;
        };
        self.stopping = true;
        out.push(self.rpc("turn/interrupt", json!({ "threadId": thread, "turnId": turn }), Call::Quiet));
    }

    /// No card left open: the turn under way runs on, and with none (an MCP server's form that
    /// came between turns) nothing waits any more.
    fn cards_settled(&mut self, out: &mut Vec<Out>) {
        if self.blocked() {
            return;
        }
        if self.turn.is_some() {
            self.set_state("running", out);
        } else if !self.starting {
            self.set_state("idle", out);
        }
    }

    /// Whether a card the turn waits on is open.
    fn blocked(&self) -> bool {
        self.cards.values().any(|card| !matches!(card, Card::Question { free: true, .. }))
    }

    /* ---------- from Codex ---------- */

    /// A line Codex wrote: a reply to one of the shim's requests, a request of its own, or what it
    /// tells.
    pub fn heard_codex(&mut self, line: Value) -> Vec<Out> {
        let method = line.get("method").and_then(Value::as_str).map(str::to_string);
        let params = line.get("params").cloned().unwrap_or(Value::Null);
        // The title's thread is no part of the chat: its turn, items and words go nowhere.
        let thread = params.get("threadId").and_then(Value::as_str);
        let apart = thread.is_some_and(|thread| self.apart.contains(thread));
        // A helper Codex started in a thread of its own: its turns and words aren't the chat's, and
        // what it asks is still the user's to answer.
        let helper = thread.filter(|thread| !apart && self.thread.as_deref().is_some_and(|own| own != *thread)).map(str::to_string);
        match (method, line.get("id").cloned()) {
            (Some(_), Some(id)) if apart => vec![Out::Codex(json!({ "id": id, "error": { "code": -32601, "message": "Pitwall serves no such request" } }))],
            (Some(method), None) if apart => self.title_heard(&method, &params),
            (Some(method), Some(id)) => {
                if let Some(thread) = helper {
                    if let Some(turn) = params.get("turnId").and_then(Value::as_str) {
                        self.helper_turns.insert(card_of(&id), turn.to_string());
                    }
                    self.helpers.insert(card_of(&id), thread);
                }
                let out = self.request(&method, id, params);
                self.helpers.retain(|card, _| self.cards.contains_key(card));
                self.helper_turns.retain(|card, _| self.cards.contains_key(card));
                out
            }
            (Some(method), None) => match helper {
                Some(thread) => self.helper_heard(&method, &thread, params),
                None => self.notification(&method, params),
            },
            (None, Some(id)) => {
                let call = id.as_u64().and_then(|id| self.calls.remove(&id));
                match (call, line.get("error")) {
                    (Some(call), None) => self.replied(call, line.get("result").cloned().unwrap_or(Value::Null)),
                    (Some(call), Some(error)) => self.refused(call, error),
                    (None, _) => Vec::new(),
                }
            }
            (None, None) => Vec::new(),
        }
    }

    /// The thread the chat opens: new, resumed or forked. Delta's (`Pilot`) gets its instructions
    /// and the radio's server alone: `others`, every MCP server of the user's own turned off, and
    /// no app or plugin.
    fn open_thread(&mut self, others: Option<Map<String, Value>>) -> Out {
        let opening = self.setup.opening.clone();
        let mut params = json!({ "cwd": self.setup.cwd, "approvalPolicy": self.approval(self.mode), "approvalsReviewer": REVIEWER, "sandbox": if self.writes(self.mode) { "workspace-write" } else { "read-only" } });
        if let Some(pilot) = &self.setup.pilot {
            let mut servers = others.unwrap_or_default();
            servers.insert(crate::mcp::SERVER_NAME.to_string(), pilot.server.clone());
            params["developerInstructions"] = json!(pilot.instructions);
            params["config"] = json!({ "mcp_servers": servers, "features.apps": false, "features.plugins": false });
        }
        if let Some(model) = &self.model {
            params["model"] = json!(model);
        }
        let method = match opening {
            Opening::New => "thread/start",
            Opening::Resume(thread) => {
                params["threadId"] = json!(thread);
                params["excludeTurns"] = json!(true);
                "thread/resume"
            }
            Opening::Fork { from, at } => {
                params["threadId"] = json!(from);
                params["excludeTurns"] = json!(true);
                if let Some(at) = at {
                    params["lastTurnId"] = json!(at);
                }
                "thread/fork"
            }
        };
        self.rpc(method, params, Call::Thread)
    }

    fn replied(&mut self, call: Call, result: Value) -> Vec<Out> {
        let mut out = Vec::new();
        match call {
            Call::Initialize => {
                // `pitwall/0.174.0 (Mac OS …)`: the version Codex runs as.
                self.version = result.get("userAgent").and_then(Value::as_str).and_then(|agent| agent.split_whitespace().next()).and_then(|first| first.split_once('/')).map(|(_, version)| version.to_string());
                out.push(Out::Codex(json!({ "method": "initialized" })));
                out.push(self.rpc("model/list", json!({ "includeHidden": false }), Call::Models));
                if self.setup.pilot.is_some() {
                    // Delta's thread opens once the user's own MCP servers are known, each turned
                    // off for it (`PilotConfig`).
                    out.push(self.rpc("config/read", json!({ "includeLayers": false, "cwd": self.setup.cwd }), Call::PilotConfig));
                } else {
                    out.push(self.open_thread(None));
                    self.skills_since = Some(Instant::now());
                    out.push(self.ask_skills());
                }
            }
            Call::PilotConfig => {
                // Of Codex's configuration only its MCP servers' names are read, to turn each off.
                let servers: Map<String, Value> = result.pointer("/config/mcp_servers").and_then(Value::as_object).map(|servers| servers.keys().map(|name| (name.clone(), json!({ "enabled": false }))).collect()).unwrap_or_default();
                out.push(self.open_thread(Some(servers)));
            }
            Call::Models => {
                self.models = Some(result.get("data").and_then(Value::as_array).cloned().unwrap_or_default());
                self.finish(&mut out);
            }
            Call::Thread => {
                let thread = result.get("thread");
                self.thread = thread.and_then(|thread| thread.get("id")).and_then(Value::as_str).map(str::to_string);
                self.title = thread.and_then(|thread| thread.get("name")).and_then(Value::as_str).filter(|name| !name.trim().is_empty()).map(str::to_string);
                self.applied = Applied {
                    model: result.get("model").and_then(Value::as_str).map(str::to_string),
                    effort: result.get("reasoningEffort").and_then(Value::as_str).map(str::to_string),
                    approval: result.get("approvalPolicy").and_then(Value::as_str).map(str::to_string),
                    writes: result.pointer("/sandbox/type").and_then(Value::as_str).map(|kind| kind == "workspaceWrite"),
                    plan: result.pointer("/collaborationMode/mode").and_then(Value::as_str) == Some("plan"),
                };
                if self.applied.writes == Some(true) {
                    self.workspace = result.get("sandbox").cloned();
                }
                // A thread opened again: the window holds its past, given now or by the last process.
                if self.setup.opening != Opening::New {
                    self.shown = Some(Shown::default());
                }
                self.ready = true;
                match self.thread.clone() {
                    Some(thread) if self.setup.history && self.setup.opening != Opening::New => {
                        self.turns_due = true;
                        out.push(self.rpc("thread/turns/list", json!({ "threadId": thread, "limit": HISTORY_TURNS, "sortDirection": "desc", "itemsView": "full" }), Call::Turns));
                    }
                    Some(_) => self.finish(&mut out),
                    None => {
                        if let Some(request) = self.init.take() {
                            out.push(Self::fail_core(&request, &t!("chatCore.codex.noThread")));
                        }
                    }
                }
            }
            Call::Turns => {
                let mut turns = result.get("data").and_then(Value::as_array).cloned().unwrap_or_default();
                turns.reverse();
                self.history = turns.iter().flat_map(past_turn).collect();
                self.older = next_cursor(&result);
                self.turns_due = false;
                self.finish(&mut out);
            }
            Call::Older { request } => {
                let mut turns = result.get("data").and_then(Value::as_array).cloned().unwrap_or_default();
                turns.reverse();
                let frames: Vec<Value> = turns.iter().flat_map(past_turn).collect();
                out.push(Self::reply_core(&request, json!({ "frames": frames, "older": older_of(next_cursor(&result)) })));
            }
            // The past after a reattach: up to where the window was, then what waited for it. Nothing
            // else changes with it; one given up on is let go.
            Call::Back => {
                if let Some(back) = self.back.take() {
                    let mut turns = result.get("data").and_then(Value::as_array).cloned().unwrap_or_default();
                    turns.reverse();
                    let frames: Vec<Value> = cut(turns, &back.shown).iter().flat_map(past_turn).collect();
                    if !frames.is_empty() {
                        out.push(Out::Core(json!({ "type": "pitwall", "kind": "history", "frames": frames, "older": older_of(next_cursor(&result)) })));
                    }
                    out.extend(back.begun.into_iter().chain(back.held).map(Out::Core));
                }
            }
            Call::Start { messages, applied } => {
                self.starting = false;
                if let Some(applied) = applied {
                    self.applied = applied;
                }
                if let Some(turn) = result.pointer("/turn/id").and_then(Value::as_str) {
                    self.turn = Some(turn.to_string());
                    self.shown_in(turn).users += 1;
                }
                out.extend(messages.iter().filter(|message| !message.quiet).map(replay));
                self.note_title(&messages, &mut out);
                if !self.stop_due(&mut out) {
                    self.flush(&mut out);
                }
            }
            Call::Steer { messages } => {
                if let Some(turn) = self.turn.clone() {
                    self.shown_in(&turn).users += 1;
                }
                out.extend(messages.iter().filter(|message| !message.quiet).map(replay));
                self.note_title(&messages, &mut out);
            }
            Call::Interrupt { request, cancelled } => {
                let queued: Vec<&str> = self.later.iter().map(|message| message.uuid.as_str()).collect();
                out.push(Self::reply_core(&request, json!({ "still_queued": queued, "cancelled": cancelled })));
            }
            Call::Answer { request, how } => match how {
                Reply::Rename { title, version } => {
                    out.push(Self::reply_core(&request, json!({})));
                    self.name_saved(title, version, &mut out);
                }
                Reply::Files => {
                    let files: Vec<Value> = result.get("files").and_then(Value::as_array).into_iter().flatten().filter_map(|file| file.get("path").and_then(Value::as_str)).take(50).map(|path| json!({ "path": path, "type": "file" })).collect();
                    out.push(Self::reply_core(&request, json!({ "suggestions": files })));
                }
            },
            Call::Name { title, version } => self.name_saved(title, version, &mut out),
            Call::TitleConfig { version } => {
                // Of Codex's configuration only its MCP servers' names are read, to turn each off.
                let servers: Map<String, Value> = result.pointer("/config/mcp_servers").and_then(Value::as_object).map(|servers| servers.keys().map(|name| (name.clone(), json!({ "enabled": false }))).collect()).unwrap_or_default();
                self.title_thread(version, servers, &mut out);
            }
            Call::TitleThread { version } => {
                let thread = result.pointer("/thread/id").and_then(Value::as_str).map(str::to_string);
                // Read-only and written nowhere, else no prompt goes to it (a Codex that doesn't know
                // `ephemeral` would keep it as a session of the user's).
                let apart = result.pointer("/sandbox/type").and_then(Value::as_str) == Some("readOnly") && result.pointer("/thread/ephemeral").and_then(Value::as_bool) == Some(true);
                if let Some(thread) = thread {
                    self.apart.insert(thread.clone());
                    match self.asking.as_mut().filter(|asking| asking.version == version) {
                        Some(asking) if apart => {
                            asking.thread = Some(thread.clone());
                            let mut params = json!({ "threadId": thread, "input": [{ "type": "text", "text": asking.prompt, "text_elements": [] }], "outputSchema": title_schema() });
                            if asking.light {
                                params["effort"] = json!("low");
                            }
                            out.push(self.rpc("turn/start", params, Call::TitleTurn { version, thread }));
                        }
                        _ => {
                            out.push(self.rpc("thread/unsubscribe", json!({ "threadId": thread }), Call::Quiet));
                            self.title_given_up(version, &mut out);
                        }
                    }
                } else {
                    self.title_given_up(version, &mut out);
                }
            }
            Call::TitleTurn { version, thread } => {
                let turn = result.pointer("/turn/id").and_then(Value::as_str).map(str::to_string);
                match self.asking.as_mut().filter(|asking| asking.version == version) {
                    Some(asking) => asking.turn = turn,
                    // Given up meanwhile: the turn goes no further.
                    None => {
                        if let Some(turn) = turn {
                            out.push(self.rpc("turn/interrupt", json!({ "threadId": thread, "turnId": turn }), Call::Quiet));
                        }
                    }
                }
            }
            // The thread took the review's settings: the review runs in them.
            Call::Review { applied, review, uuid } => {
                self.applied = applied;
                out.push(self.rpc("review/start", review, Call::Ignore { uuid }));
            }
            Call::Skills => {
                let skills = skills_of(&result);
                if skills != self.skills {
                    self.skills = skills;
                    // Before the core's `initialize` is answered they go with that answer.
                    if self.init.is_none() {
                        out.push(self.system("commands_changed", json!({ "commands": self.commands() })));
                    }
                }
                self.skills_since = None;
                self.finish(&mut out);
                self.skills_known(&mut out);
            }
            Call::Ignore { .. } | Call::Compact { .. } | Call::Quiet => {}
        }
        out
    }

    /// App-server does not run the TUI's automatic naming. The first message Codex accepted
    /// has Codex asked for a short title as its terminal asks (`ask_title`), saved with Codex's own
    /// API (`name_thread`) so every session list sees it; the message's first words are saved
    /// when none comes. A rename of the user's on its way asks for none.
    fn note_title(&mut self, messages: &[Message], out: &mut Vec<Out>) {
        if self.title.is_some() || self.title_from.is_some() {
            return;
        }
        let Some(message) = messages.iter().filter(|message| !message.quiet).find(|message| message.title.is_some()) else {
            return;
        };
        self.title_from = message.title.clone();
        if let (Some(about), false) = (message.about.clone(), self.naming) {
            self.ask_title(&about, out);
        }
    }

    /// The title's ask begins with Codex's configuration, for the names of the MCP servers its
    /// thread turns off.
    fn ask_title(&mut self, about: &str, out: &mut Vec<Out>) {
        self.asks += 1;
        let version = self.asks;
        self.asking = Some(Asking { version, since: Instant::now(), prompt: title_prompt(about), light: false, thread: None, turn: None, said: None });
        out.push(self.rpc("config/read", json!({ "includeLayers": false, "cwd": self.setup.cwd }), Call::TitleConfig { version }));
    }

    /// The title's thread: ephemeral, read-only, never asking, with nothing to act with.
    fn title_thread(&mut self, version: u64, servers: Map<String, Value>, out: &mut Vec<Out>) {
        if self.asking.as_ref().is_none_or(|asking| asking.version != version) {
            return;
        }
        let mut config: Map<String, Value> = TITLE_OFF.iter().map(|key| (key.to_string(), json!(false))).collect();
        config.insert("web_search".into(), json!("disabled"));
        config.insert("mcp_servers".into(), Value::Object(servers));
        let mut params = json!({ "cwd": self.setup.cwd, "approvalPolicy": "never", "sandbox": "read-only", "ephemeral": true, "threadSource": "thread_title", "config": config });
        let light = self.models.iter().flatten().any(|model| model.get("id").or_else(|| model.get("model")).and_then(Value::as_str) == Some(TITLE_MODEL));
        if let Some(model) = if light { Some(TITLE_MODEL.to_string()) } else { self.model.clone().or_else(|| self.applied.model.clone()) } {
            params["model"] = json!(model);
        }
        if let Some(asking) = self.asking.as_mut() {
            asking.light = light;
        }
        out.push(self.rpc("thread/start", params, Call::TitleThread { version }));
    }

    /// What the title's thread tells: its answer, then its turn's end, which names the chat's
    /// thread with it (or with the message's first words) and lets the title's thread go.
    fn title_heard(&mut self, method: &str, params: &Value) -> Vec<Out> {
        let mut out = Vec::new();
        let thread = params.get("threadId").and_then(Value::as_str);
        let Some(asking) = self.asking.as_mut().filter(|asking| asking.thread.as_deref() == thread) else {
            return out;
        };
        match method {
            "item/completed" if params.pointer("/item/type").and_then(Value::as_str) == Some("agentMessage") => {
                asking.said = params.pointer("/item/text").and_then(Value::as_str).filter(|text| text.len() <= TITLE_ANSWER_MAX).map(str::to_string);
            }
            "turn/completed" => {
                let title = (params.pointer("/turn/status").and_then(Value::as_str) == Some("completed")).then(|| asking.said.as_deref().and_then(parse_title)).flatten();
                if let Some(thread) = asking.thread.clone() {
                    out.push(self.rpc("thread/unsubscribe", json!({ "threadId": thread }), Call::Quiet));
                }
                if let Some(title) = title.filter(|_| self.title.is_none()) {
                    self.title_from = Some(title);
                }
                self.asking = None;
                self.name_thread(&mut out);
            }
            _ => {}
        }
        out
    }

    /// No title came (a refusal, a thread that wasn't read-only or ephemeral, the wait ran out):
    /// the message's first words name the thread, and a title's thread under way is stopped and
    /// let go.
    fn title_given_up(&mut self, version: u64, out: &mut Vec<Out>) {
        if self.asking.as_ref().is_none_or(|asking| asking.version != version) {
            return;
        }
        let Some(asking) = self.asking.take() else {
            return;
        };
        if let Some(thread) = asking.thread {
            if let Some(turn) = asking.turn {
                out.push(self.rpc("turn/interrupt", json!({ "threadId": thread, "turnId": turn }), Call::Quiet));
            }
            out.push(self.rpc("thread/unsubscribe", json!({ "threadId": thread }), Call::Quiet));
        }
        self.name_thread(out);
    }

    /// What waits on time: a title asked for longer than Codex's terminal waits for one, and the
    /// thread's past after a reattach, waited for `BACK_WAIT` at most.
    pub fn tick(&mut self) -> Vec<Out> {
        let mut out = Vec::new();
        if self.back.as_ref().is_some_and(|back| back.since.elapsed() >= BACK_WAIT) {
            self.let_back(&mut out);
        }
        if self.skills_since.is_some_and(|since| since.elapsed() >= SKILLS_WAIT) {
            self.skills_since = None;
            self.finish(&mut out);
        }
        if self.held_since.is_some_and(|since| since.elapsed() >= HELD_WAIT) {
            self.skills_known(&mut out);
        }
        if let Some(version) = self.asking.as_ref().filter(|asking| asking.since.elapsed() >= TITLE_WAIT).map(|asking| asking.version) {
            self.title_given_up(version, &mut out);
        }
        out
    }

    /// Saves the noted title once the turn wrote the user's message into the thread (its
    /// `userMessage` item), else at the turn's end. Not as the turn is accepted: until the turn
    /// writes its first line a new thread's rollout is empty (in a Git repository Codex writes its
    /// `session_meta` with the turn), and `thread/name/set` fails on it ("rollout … is empty",
    /// Codex 0.174.0).
    fn name_thread(&mut self, out: &mut Vec<Out>) {
        if self.title.is_some() || self.naming || self.asking.is_some() || !self.written {
            return;
        }
        let (Some(thread), Some(title)) = (self.thread.clone(), self.title_from.clone()) else {
            return;
        };
        self.name_version += 1;
        self.naming = true;
        let version = self.name_version;
        out.push(self.rpc("thread/name/set", json!({ "threadId": thread, "name": title }), Call::Name { title, version }));
    }

    fn name_saved(&mut self, title: String, version: u64, out: &mut Vec<Out>) {
        if version != self.name_version {
            return;
        }
        self.naming = false;
        self.title_from = None;
        self.title = Some(title.clone());
        out.push(self.system("session_title_changed", json!({ "title": title })));
    }

    fn refused(&mut self, call: Call, error: &Value) -> Vec<Out> {
        let text = error.get("message").and_then(Value::as_str).map(super::wire::short_error).unwrap_or_else(|| t!("chatCore.error.refusedByCli"));
        let mut out = Vec::new();
        match call {
            // Delta's thread never opens with the user's own MCP servers unknown.
            Call::Initialize | Call::Thread | Call::PilotConfig => {
                if let Some(request) = self.init.take() {
                    out.push(Self::fail_core(&request, &text));
                }
            }
            Call::Models => {
                self.models = Some(Vec::new());
                self.finish(&mut out);
            }
            Call::Turns => {
                self.turns_due = false;
                self.finish(&mut out);
            }
            Call::Back => self.let_back(&mut out),
            Call::Older { request } => out.push(Self::fail_core(&request, &text)),
            Call::Start { messages, .. } => {
                self.starting = false;
                self.stop_answered(&mut out);
                let uuids: Vec<&str> = messages.iter().filter(|message| !message.quiet).map(|message| message.uuid.as_str()).collect();
                let words: Vec<&str> = messages.iter().filter(|message| !message.quiet && !message.text.is_empty()).map(|message| message.text.as_str()).collect();
                out.push(Out::Core(json!({ "type": "pitwall", "kind": "error", "reason": "codex", "text": text })));
                out.push(Out::Core(json!({ "type": "pitwall", "kind": "unsent", "uuids": uuids, "text": words.join("\n\n") })));
                self.flush(&mut out);
            }
            // The turn ended as the message went: it starts the next one.
            Call::Steer { messages } => {
                if self.turn.is_some() || self.starting {
                    self.later.extend(messages);
                } else {
                    self.start(messages, &mut out);
                }
            }
            Call::Interrupt { request, cancelled } => out.push(Self::reply_core(&request, json!({ "still_queued": [], "cancelled": cancelled }))),
            Call::Answer { request, how } => {
                if matches!(how, Reply::Rename { version, .. } if version == self.name_version) {
                    self.naming = false;
                }
                out.push(Self::fail_core(&request, &text));
            }
            Call::Name { version, .. } => {
                if version == self.name_version {
                    self.naming = false;
                }
            }
            Call::TitleConfig { version } | Call::TitleThread { version } => self.title_given_up(version, &mut out),
            Call::TitleTurn { version, thread } => {
                if self.asking.as_ref().is_some_and(|asking| asking.version == version) {
                    if let Some(asking) = self.asking.as_mut() {
                        asking.thread = Some(thread);
                    }
                    self.title_given_up(version, &mut out);
                }
            }
            // A Codex that lists no skills: the chat goes on with those it knew.
            Call::Skills => {
                self.skills_since = None;
                self.finish(&mut out);
                self.skills_known(&mut out);
            }
            Call::Quiet => {}
            // A review whose settings the thread refused doesn't run in the old ones.
            Call::Ignore { .. } | Call::Compact { .. } | Call::Review { .. } => {
                self.starting = false;
                self.compacting = false;
                self.stop_answered(&mut out);
                out.push(Out::Core(json!({ "type": "pitwall", "kind": "error", "reason": "codex", "text": text })));
                // What was sent behind the command goes on without it.
                self.flush(&mut out);
            }
        }
        out
    }

    /// The approval policy the thread's turns ask for: Delta's never asks (`Pilot`), a chat's as
    /// its mode says.
    fn approval(&self, mode: CodexChatMode) -> &'static str {
        if self.setup.pilot.is_some() {
            "never"
        } else {
            mode.approval()
        }
    }

    /// Whether the thread's turns may write: Delta's never, a chat's as its mode says.
    fn writes(&self, mode: CodexChatMode) -> bool {
        self.setup.pilot.is_none() && mode.writes()
    }

    /// The core's `initialize` is answered once the thread and the models are known: with what
    /// the window reads of a Claude process's (`ChatInfo::of_initialize`), the thread's past
    /// before it and its `init` after.
    fn finish(&mut self, out: &mut Vec<Out>) {
        if !self.ready || self.models.is_none() || self.turns_due || self.skills_since.is_some() {
            return;
        }
        let Some(request) = self.init.take() else {
            return;
        };
        if !self.history.is_empty() {
            out.push(Out::Core(json!({ "type": "pitwall", "kind": "history", "frames": std::mem::take(&mut self.history), "older": older_of(self.older.take()) })));
        }
        let models: Vec<Value> = self.models.iter().flatten().filter(|model| model.get("hidden").and_then(Value::as_bool) != Some(true)).filter_map(model_info).collect();
        out.push(Self::reply_core(
            &request,
            json!({ "claude_code_version": self.version, "commands": self.commands(), "agents": [], "models": models, "current_permission_mode": self.mode.word(), "capabilities": ["codex"] }),
        ));
        let model = self.model.clone().or_else(|| self.applied.model.clone());
        out.push(self.system("init", json!({ "model": model, "permissionMode": self.mode.word(), "cwd": self.setup.cwd, "tools": [], "mcp_servers": [] })));
        if let Some(title) = self.title.clone() {
            out.push(self.system("session_title_changed", json!({ "title": title })));
        }
    }

    /// What the chat's slash menu offers of Codex's: its own commands, then the folder's skills.
    fn commands(&self) -> Vec<Value> {
        let own = COMMANDS.iter().map(|(name, description)| json!({ "name": name, "description": description, "builtin": true }));
        own.chain(self.skills.iter().map(|skill| json!({ "name": skill.name, "description": skill.about }))).collect()
    }

    /// The folder's skills asked again after a reattach: they may have changed meanwhile, or the
    /// snapshot may be of a Pitwall that asked for none.
    fn ask_skills_back(&mut self) -> Option<Out> {
        if self.thread.is_none() || self.setup.pilot.is_some() {
            return None;
        }
        self.calls.insert(SKILLS_BACK_ID, Call::Skills);
        Some(Out::Codex(json!({ "id": SKILLS_BACK_ID, "method": "skills/list", "params": { "cwds": [self.setup.cwd] } })))
    }

    fn ask_skills(&mut self) -> Out {
        let cwd = self.setup.cwd.clone();
        self.rpc("skills/list", json!({ "cwds": [cwd] }), Call::Skills)
    }

    /// An interrupt that came while the turn started goes to Codex once the turn has its id;
    /// whether it went.
    fn stop_due(&mut self, out: &mut Vec<Out>) -> bool {
        let (Some(thread), Some(turn)) = (self.thread.clone(), self.turn.clone()) else {
            return false;
        };
        let Some((request, cancelled)) = self.stop.take() else {
            return false;
        };
        self.stopping = true;
        out.push(self.rpc("turn/interrupt", json!({ "threadId": thread, "turnId": turn }), Call::Interrupt { request, cancelled }));
        true
    }

    /// An interrupt that waited for a turn that never came, or ended first: answered as one with
    /// no turn under way.
    fn stop_answered(&mut self, out: &mut Vec<Out>) {
        if let Some((request, cancelled)) = self.stop.take() {
            let queued: Vec<&str> = self.later.iter().map(|message| message.uuid.as_str()).collect();
            out.push(Self::reply_core(&request, json!({ "still_queued": queued, "cancelled": cancelled })));
        }
    }

    /// What waited for the turn's id goes into it; what waited for its end starts the next. Nothing
    /// goes into a turn being stopped: it waits for that turn's end; nor before the folder's skills
    /// are known, while a message waits for them.
    fn flush(&mut self, out: &mut Vec<Out>) {
        if self.starting || (self.stopping && self.turn.is_some()) || self.held_since.is_some() {
            return;
        }
        let waiting = std::mem::take(&mut self.waiting);
        match (self.thread.clone(), self.turn.clone()) {
            // Another mode was picked while the turn started, or a command stands among them, which
            // runs between turns: they wait for the next one.
            (Some(thread), Some(turn)) => {
                let mut waiting = VecDeque::from(waiting);
                if let Some(at) = waiting.iter().position(|message| message.run.is_some() || self.mode_moved(self.runs_in(message))) {
                    waiting.split_off(at).into_iter().rev().for_each(|message| self.later.push_front(message));
                }
                while !waiting.is_empty() {
                    let messages = batch_of(&mut waiting);
                    let input: Vec<Value> = messages.iter().flat_map(|message| message.input.clone()).collect();
                    out.push(self.rpc("turn/steer", json!({ "threadId": thread, "expectedTurnId": turn, "input": input }), Call::Steer { messages }));
                }
            }
            (_, None) => {
                let mut next = VecDeque::from(waiting);
                next.extend(self.later.drain(..));
                self.go_on(next, out);
            }
            _ => {}
        }
    }

    fn request(&mut self, method: &str, id: Value, params: Value) -> Vec<Out> {
        let card = card_of(&id);
        let mut out = Vec::new();
        let request = match method {
            "item/commandExecution/requestApproval" => {
                let decisions = params.get("availableDecisions").and_then(Value::as_array).cloned().unwrap_or_default();
                let amendment = decisions.iter().find_map(|decision| decision.pointer("/acceptWithExecpolicyAmendment/execpolicy_amendment").cloned()).or_else(|| params.get("proposedExecpolicyAmendment").cloned().filter(|_| decisions.is_empty()));
                let session = decisions.is_empty() || decisions.iter().any(|decision| decision.as_str() == Some("acceptForSession"));
                // An answer Codex doesn't offer is never given it, so a request with no plain yes is
                // turned down, and the chat says so.
                let offered = |word: &str| decisions.is_empty() || decisions.iter().any(|decision| decision.as_str() == Some(word));
                if !offered("accept") {
                    let no = if offered("decline") { "decline" } else { "cancel" };
                    let text = t!("chatCore.codex.unserved");
                    return vec![Out::Codex(json!({ "id": id, "result": { "decision": no } })), self.system("informational", json!({ "level": "warning", "content": text }))];
                }
                // What the yes allows beside the command: shown with it, all of it.
                let mut input = json!({ "command": command_of(&params) });
                if let Some(kind) = params.get("kind").and_then(Value::as_str).filter(|kind| *kind != "command") {
                    input["kind"] = json!(kind);
                }
                if let Some(cwd) = params.get("cwd").and_then(Value::as_str).filter(|cwd| *cwd != self.setup.cwd) {
                    input["cwd"] = json!(cwd);
                }
                for (key, asked) in [("network", "networkApprovalContext"), ("permissions", "additionalPermissions")] {
                    if let Some(asked) = params.get(asked).filter(|asked| !asked.is_null()) {
                        input[key] = asked.clone();
                    }
                }
                let mut request = json!({ "subtype": "can_use_tool", "tool_name": "Bash", "input": input });
                // One of several approvals of the same command's row asks about a part of it: the
                // card is its own, never that row's.
                if params.get("approvalId").is_none_or(Value::is_null) {
                    request["tool_use_id"] = json!(params.get("itemId"));
                }
                if let Some(reason) = params.get("reason").and_then(Value::as_str) {
                    request["decision_reason"] = json!(reason);
                }
                let rule = amendment.as_ref().and_then(Value::as_array).map(|words| words.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "));
                let mut places = Vec::new();
                if session {
                    places.push("session");
                }
                if amendment.is_some() {
                    places.push("userSettings");
                }
                if !places.is_empty() {
                    request["permission_suggestions"] = json!([{ "type": "addRules", "behavior": "allow", "rules": [{ "toolName": "Bash", "ruleContent": rule }], "destination": places[0] }]);
                    request["places"] = json!(places);
                }
                self.cards.insert(card.clone(), Card::Command { rpc: id, amendment, session });
                request
            }
            "item/fileChange/requestApproval" => {
                let item = params.get("itemId").and_then(Value::as_str).unwrap_or_default();
                // Changes the card couldn't show are never allowed.
                let Some(changes) = self.changes.get(item).filter(|changes| changes.as_array().is_some_and(|changes| !changes.is_empty())).cloned() else {
                    let text = t!("chatCore.codex.unserved");
                    return vec![Out::Codex(json!({ "id": id, "result": { "decision": "decline" } })), self.system("informational", json!({ "level": "warning", "content": text }))];
                };
                let mut request = json!({ "subtype": "can_use_tool", "tool_name": "ApplyPatch", "input": { "changes": changes }, "tool_use_id": item, "permission_suggestions": [{ "type": "addRules", "behavior": "allow", "rules": [{ "toolName": "Edit" }], "destination": "session" }], "places": ["session"] });
                if let Some(reason) = params.get("reason").and_then(Value::as_str) {
                    request["decision_reason"] = json!(reason);
                }
                self.cards.insert(card.clone(), Card::Patch { rpc: id, session: true });
                request
            }
            "item/tool/requestUserInput" => {
                let mut ids: Vec<(String, String)> = Vec::new();
                let free = params.get("isBlocking").and_then(Value::as_bool) == Some(false);
                let questions: Vec<Value> = params
                    .get("questions")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|question| {
                        // Answers come back by the question's words: two that read the same are told apart.
                        let asked = question.get("question").and_then(Value::as_str).unwrap_or_default();
                        let mut text = asked.to_string();
                        let mut nth = 1;
                        while ids.iter().any(|(known, _)| *known == text) {
                            nth += 1;
                            text = format!("{asked} ({nth})");
                        }
                        ids.push((text.clone(), question.get("id").and_then(Value::as_str).unwrap_or_default().to_string()));
                        let options: Vec<Value> = question.get("options").and_then(Value::as_array).into_iter().flatten().map(|option| json!({ "label": option.get("label"), "description": option.get("description") })).collect();
                        json!({ "question": text, "header": question.get("header"), "options": options, "multiSelect": false })
                    })
                    .collect();
                self.cards.insert(card.clone(), Card::Question { rpc: id, ids, free });
                let mut request = json!({ "subtype": "can_use_tool", "tool_name": "AskUserQuestion", "input": { "questions": questions }, "tool_use_id": params.get("itemId") });
                if free {
                    request["non_blocking"] = json!(true);
                }
                request
            }
            "mcpServer/elicitation/request" => match mcp_approval(&params, self.setup.pilot.is_none()) {
                Some((request, keeps)) => {
                    self.cards.insert(card.clone(), Card::Elicitation { rpc: id, tool: Some(keeps) });
                    request
                }
                None => {
                    let server = params.get("serverName").cloned().unwrap_or(Value::Null);
                    let message = params.get("message").cloned().unwrap_or(Value::Null);
                    let request = match params.get("mode").and_then(Value::as_str) {
                        Some("url") => json!({ "subtype": "elicitation", "mcp_server_name": server, "message": message, "mode": "url", "url": params.get("url") }),
                        Some("form" | "openai/form" | "openaiForm") => json!({ "subtype": "elicitation", "mcp_server_name": server, "message": message, "mode": "form", "requested_schema": params.get("requestedSchema") }),
                        _ => return vec![Out::Codex(json!({ "id": id, "result": { "action": "decline", "content": null, "_meta": null } }))],
                    };
                    self.cards.insert(card.clone(), Card::Elicitation { rpc: id, tool: None });
                    request
                }
            },
            "item/permissions/requestApproval" => {
                let permissions = params.get("permissions").cloned().unwrap_or_else(|| json!({}));
                let request = json!({ "subtype": "can_use_tool", "tool_name": "Permissions", "input": { "permissions": permissions }, "description": params.get("reason"), "tool_use_id": params.get("itemId") });
                self.cards.insert(card.clone(), Card::Permissions { rpc: id, permissions });
                request
            }
            _ => return vec![Out::Codex(json!({ "id": id, "error": { "code": -32601, "message": "Pitwall serves no such request" } }))],
        };
        // The card is Codex's: its "no" takes no words, and "always" goes to the places it names.
        let mut request = request;
        request["agent"] = json!("codex");
        // A helper's outlives the chat's turn, in the core as here.
        if let Some(thread) = self.helpers.get(&card) {
            request["agent_id"] = json!(thread);
        }
        out.push(Out::Core(json!({ "type": "control_request", "request_id": card, "request": request })));
        if self.blocked() {
            self.set_state("requires_action", &mut out);
        }
        out
    }

    /// What a helper's thread tells: only what its own cards need (a file change's changes, a
    /// request settled elsewhere, its turn's end, which closes them). Nothing else of it reaches the
    /// chat, whose own turn runs on.
    fn helper_heard(&mut self, method: &str, thread: &str, params: Value) -> Vec<Out> {
        match method {
            "item/started" if params.pointer("/item/type").and_then(Value::as_str) == Some("fileChange") => {
                if let (Some(item), Some(changes)) = (params.pointer("/item/id").and_then(Value::as_str), params.pointer("/item/changes")) {
                    self.changes.insert(item.to_string(), changes.clone());
                    self.helper_changes.insert(item.to_string(), thread.to_string());
                }
                Vec::new()
            }
            "item/completed" => {
                if let Some(item) = params.pointer("/item/id").and_then(Value::as_str) {
                    self.changes.remove(item);
                    self.helper_changes.remove(item);
                }
                Vec::new()
            }
            "item/fileChange/patchUpdated" => {
                if let Some(item) = params.get("itemId").and_then(Value::as_str) {
                    self.helper_changes.insert(item.to_string(), thread.to_string());
                }
                self.notification(method, params)
            }
            "serverRequest/resolved" => self.notification(method, params),
            "turn/completed" | "thread/closed" => {
                let gone: Vec<String> = self.helpers.iter().filter(|(_, of)| *of == thread).map(|(card, _)| card.clone()).filter(|card| method == "thread/closed" || !matches!(self.cards.get(card), Some(Card::Question { free: true, .. }))).collect();
                let mut out = Vec::new();
                let items: Vec<String> = self.helper_changes.iter().filter(|(_, of)| *of == thread).map(|(item, _)| item.clone()).collect();
                for item in items {
                    self.helper_changes.remove(&item);
                    self.changes.remove(&item);
                }
                for card in gone {
                    self.helpers.remove(&card);
                    self.helper_turns.remove(&card);
                    if self.cards.remove(&card).is_some() {
                        out.push(Out::Core(json!({ "type": "control_cancel_request", "request_id": card })));
                        self.cards_settled(&mut out);
                    }
                }
                out
            }
            _ => Vec::new(),
        }
    }

    fn notification(&mut self, method: &str, params: Value) -> Vec<Out> {
        let mut out = Vec::new();
        match method {
            "turn/started" => {
                self.starting = false;
                self.turn = params.pointer("/turn/id").and_then(Value::as_str).map(str::to_string);
                self.set_state(if self.blocked() { "requires_action" } else { "running" }, &mut out);
                // What the turn runs in is known with its request's answer, which lets the rest go.
                let answered = !self.calls.values().any(|call| matches!(call, Call::Start { .. }));
                if !self.stop_due(&mut out) && answered {
                    self.flush(&mut out);
                }
            }
            "turn/completed" => self.turn_over(&params, &mut out),
            "item/started" => {
                let turn = params.get("turnId").and_then(Value::as_str).unwrap_or_default().to_string();
                if let Some(item) = params.get("item") {
                    self.item_started(item, &turn, &mut out);
                }
            }
            "item/completed" => {
                let turn = params.get("turnId").and_then(Value::as_str).unwrap_or_default().to_string();
                if let Some(item) = params.get("item") {
                    self.item_completed(item, &turn, &mut out);
                }
            }
            // A command's output as it comes: the core keeps the latest of it alone, until its result
            // (`OUTPUT_LIVE` in `core/chat.rs`), and the shim none.
            "item/commandExecution/outputDelta" => {
                if let (Some(item), Some(delta)) = (params.get("itemId").and_then(Value::as_str), params.get("delta").and_then(Value::as_str)) {
                    out.push(Out::Core(json!({ "type": "tool_progress", "tool_use_id": item, "tool_name": "Bash", "output": super::wire::strip_ansi(tail(delta, OUTPUT_MAX)) })));
                }
            }
            // What an MCP tool says of how far it is.
            "item/mcpToolCall/progress" => {
                if let (Some(item), Some(message)) = (params.get("itemId").and_then(Value::as_str), params.get("message").and_then(Value::as_str).and_then(plain)) {
                    let message: String = message.chars().take(PROGRESS_CHARS).collect();
                    out.push(Out::Core(json!({ "type": "tool_progress", "tool_use_id": item, "tool_name": "mcp", "message": message })));
                }
            }
            "skills/changed" if self.setup.pilot.is_none() => out.push(self.ask_skills()),
            // Codex went on with another model than the one asked for.
            "model/rerouted" => {
                if let (Some(from), Some(to)) = (params.get("fromModel").and_then(Value::as_str), params.get("toModel").and_then(Value::as_str)) {
                    let text = t!("chatCore.codex.rerouted", from = self.model_name(from), to = self.model_name(to));
                    out.push(self.system("informational", json!({ "level": "warning", "content": text })));
                }
            }
            "item/agentMessage/delta" => self.delta(&params, Stream::Text, &mut out),
            "item/reasoning/summaryTextDelta" => self.delta(&params, Stream::Thinking, &mut out),
            "item/reasoning/summaryPartAdded" => {
                let item = params.get("itemId").and_then(Value::as_str).unwrap_or_default();
                if let Some((Stream::Thinking, parts)) = self.streams.get_mut(item) {
                    *parts += 1;
                    if *parts > 1 {
                        out.push(stream(json!({ "type": "content_block_delta", "index": 0, "delta": { "type": "thinking_delta", "thinking": "\n\n" } })));
                    }
                }
            }
            "item/fileChange/patchUpdated" => {
                if let (Some(item), Some(changes)) = (params.get("itemId").and_then(Value::as_str), params.get("changes")) {
                    self.changes.insert(item.to_string(), changes.clone());
                }
            }
            "turn/plan/updated" => {
                let todos: Vec<Value> = params
                    .get("plan")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|step| {
                        let content = step.get("step").and_then(Value::as_str).unwrap_or_default();
                        let status = match step.get("status").and_then(Value::as_str) {
                            Some("completed") => "completed",
                            Some("inProgress") => "in_progress",
                            _ => "pending",
                        };
                        json!({ "content": content, "status": status, "activeForm": content })
                    })
                    .collect();
                self.todos += 1;
                let id = format!("todo-{}", self.todos);
                let turn = params.get("turnId").cloned().unwrap_or(Value::Null);
                out.push(Out::Core(tool_use(&turn, &id, "TodoWrite", json!({ "todos": todos }))));
                out.push(Out::Core(tool_result(&turn, &id, "", false, Value::Null)));
            }
            "thread/tokenUsage/updated" => {
                if let Some(window) = params.pointer("/tokenUsage/modelContextWindow").and_then(Value::as_u64) {
                    self.window = Some(window);
                }
                if let Some(used) = params.pointer("/tokenUsage/last/totalTokens").and_then(Value::as_u64) {
                    self.used = Some(used);
                }
                if let Some(last) = params.pointer("/tokenUsage/last") {
                    let number = |key: &str| last.get(key).and_then(Value::as_u64).unwrap_or(0);
                    let cached = number("cachedInputTokens");
                    let usage = json!({ "input_tokens": number("inputTokens").saturating_sub(cached), "cache_read_input_tokens": cached, "cache_creation_input_tokens": 0, "output_tokens": number("outputTokens") });
                    out.push(Out::Core(json!({ "type": "assistant", "message": { "id": format!("usage-{}", new_uuid()), "role": "assistant", "content": [], "usage": usage }, "parent_tool_use_id": null })));
                }
            }
            "thread/name/updated" => {
                if let Some(name) = params.get("threadName").and_then(Value::as_str).filter(|name| !name.is_empty()) {
                    self.name_version += 1;
                    self.naming = false;
                    self.title_from = None;
                    self.title = Some(name.to_string());
                    out.push(self.system("session_title_changed", json!({ "title": name })));
                }
            }
            "error" => {
                if params.get("willRetry").and_then(Value::as_bool) == Some(true) {
                    let text = params.pointer("/error/message").and_then(Value::as_str).map(super::wire::short_error);
                    out.push(self.system("api_retry", json!({ "attempt": null, "max_retries": null, "retry_delay_ms": null, "error_status": null, "error": text })));
                }
            }
            // Codex's own words while a turn runs; those of its start (its configuration) are its
            // terminal's business.
            "warning" if self.turn.is_some() => {
                if let Some(text) = params.get("message").and_then(Value::as_str) {
                    out.push(self.system("informational", json!({ "level": "warning", "content": super::wire::strip_ansi(text) })));
                }
            }
            "mcpServer/startupStatus/updated" => {
                let name = params.get("name").and_then(Value::as_str).unwrap_or_default().to_string();
                let status = match params.get("status").and_then(Value::as_str) {
                    Some("ready") => "connected",
                    Some("failed") => "failed",
                    Some("cancelled") => "disabled",
                    _ => "pending",
                };
                let error = params.get("error").and_then(Value::as_str).map(super::wire::strip_ansi).map(|error| error.trim().to_string()).filter(|error| status == "failed" && !error.is_empty());
                if !name.is_empty() {
                    self.servers.retain(|(known, _, _)| *known != name);
                    self.servers.push((name, status.to_string(), error));
                }
            }
            "serverRequest/resolved" => {
                if let Some(card) = params.get("requestId").map(card_of).filter(|card| self.cards.contains_key(card)) {
                    self.cards.remove(&card);
                    out.push(Out::Core(json!({ "type": "control_cancel_request", "request_id": card })));
                    self.cards_settled(&mut out);
                }
            }
            _ => {}
        }
        out
    }

    /// The name Codex lists the model `id` by, else the id.
    fn model_name(&self, id: &str) -> String {
        let listed = self.models.iter().flatten().find(|model| ["id", "model"].iter().any(|key| model.get(key).and_then(Value::as_str) == Some(id)));
        listed.and_then(|model| model.get("displayName")).and_then(Value::as_str).unwrap_or(id).to_string()
    }

    /// The turn ended: what streams is closed, its cards are gone, the result told; a plan it
    /// proposed is a row of the chat's (an `ExitPlanMode` call, as Claude's), which in plan mode
    /// waits for its yes, and what was queued for its end starts.
    fn turn_over(&mut self, params: &Value, out: &mut Vec<Out>) {
        let turn = params.get("turn").cloned().unwrap_or(Value::Null);
        let status = turn.get("status").and_then(Value::as_str).unwrap_or("completed");
        let turn_id = turn.get("id").cloned().unwrap_or(Value::Null);
        self.stop_answered(out);
        self.stopping = false;
        for _ in std::mem::take(&mut self.streams) {
            out.push(stream(json!({ "type": "content_block_stop", "index": 0 })));
            out.push(stream(json!({ "type": "message_stop" })));
        }
        // A helper's card stays: its thread runs on, and waits for the answer. So do questions the
        // turn didn't wait for.
        let (kept, gone): (HashMap<_, _>, HashMap<_, _>) = std::mem::take(&mut self.cards).into_iter().partition(|(id, card)| self.helpers.contains_key(id) || matches!(card, Card::Question { free: true, .. }));
        self.cards = kept;
        for (card, was) in gone {
            out.push(Out::Core(json!({ "type": "control_cancel_request", "request_id": card })));
            // A plan set aside for another turn: its row no longer waits, nor says it was approved.
            if let Card::Plan { turn } = was {
                out.push(Out::Core(tool_result(&turn, &card, "", true, Value::Null)));
            }
        }
        self.changes.retain(|item, _| self.helper_changes.contains_key(item));
        self.compacting = false;
        self.begun.clear();
        if let Some(turn) = turn_id.as_str() {
            self.shown_in(turn).whole = true;
        }
        self.turn = None;
        self.starting = false;
        // A turn that ended without its message's item (or whose save failed) names it now.
        self.written = true;
        self.name_thread(out);
        let plan = self.plan.take().map(|plan| (format!("codex-plan-{}", new_uuid()), plan));
        if let Some((id, plan)) = &plan {
            out.push(Out::Core(tool_use(&turn_id, id, "ExitPlanMode", json!({ "plan": plan }))));
        }
        if status == "interrupted" {
            out.push(Out::Core(json!({ "type": "user", "message": { "role": "user", "content": [{ "type": "text", "text": "[Request interrupted by user]" }] }, "parent_tool_use_id": null })));
        }
        let error = turn.pointer("/error/message").and_then(Value::as_str).map(super::wire::short_error);
        let (subtype, reason) = match status {
            "interrupted" => ("error_during_execution", Some("aborted_streaming")),
            "failed" => ("error_during_execution", None),
            _ => ("success", None),
        };
        let model = self.model.clone().or_else(|| self.applied.model.clone()).unwrap_or_else(|| "codex".into());
        let mut result = json!({
            "type": "result",
            "subtype": subtype,
            "is_error": status == "failed",
            "duration_ms": turn.get("durationMs"),
            "session_id": self.thread,
            "errors": error.map(|error| vec![error]).unwrap_or_default(),
        });
        if let Some(reason) = reason {
            result["terminal_reason"] = json!(reason);
        }
        if let Some(window) = self.window {
            result["modelUsage"] = json!({ model: { "contextWindow": window } });
        }
        out.push(Out::Core(result));
        self.set_state(if self.blocked() { "requires_action" } else { "idle" }, out);
        match plan {
            Some((card, plan)) if status == "completed" && self.mode == CodexChatMode::Plan && self.later.is_empty() => {
                self.cards.insert(card.clone(), Card::Plan { turn: turn_id });
                out.push(Out::Core(json!({ "type": "control_request", "request_id": card, "request": { "subtype": "can_use_tool", "tool_name": "ExitPlanMode", "input": { "plan": plan }, "tool_use_id": card } })));
                self.set_state("requires_action", out);
            }
            // Not asked about (the turn didn't finish, the mode changed, a message waits for the
            // turn's end): the row shows the plan, neither approved nor declined.
            Some((card, _)) => {
                out.push(Out::Core(tool_result(&turn_id, &card, "", true, Value::Null)));
                self.flush(out);
            }
            None => self.flush(out),
        }
    }

    fn item_started(&mut self, item: &Value, turn: &str, out: &mut Vec<Out>) {
        let id = item.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let kind = item.get("type").and_then(Value::as_str).unwrap_or_default();
        let turn = json!(turn);
        match kind {
            "agentMessage" | "reasoning" => {
                let stream_kind = if kind == "reasoning" { Stream::Thinking } else { Stream::Text };
                self.streams.insert(id.clone(), (stream_kind, 0));
                let block = if stream_kind == Stream::Thinking { json!({ "type": "thinking", "thinking": "" }) } else { json!({ "type": "text", "text": "" }) };
                out.push(stream(json!({ "type": "message_start", "message": { "id": id, "role": "assistant" } })));
                out.push(stream(json!({ "type": "content_block_start", "index": 0, "content_block": block })));
            }
            _ => {
                if kind == "fileChange" {
                    if let Some(changes) = item.get("changes") {
                        self.changes.insert(id.clone(), changes.clone());
                    }
                }
                let calls = tool_uses(item, &turn);
                if !calls.is_empty() {
                    self.begun.push((id, calls.clone()));
                }
                out.extend(calls.into_iter().map(Out::Core));
            }
        }
    }

    fn item_completed(&mut self, item: &Value, turn: &str, out: &mut Vec<Out>) {
        let id = item.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let kind = item.get("type").and_then(Value::as_str).unwrap_or_default();
        self.begun.retain(|(begun, _)| *begun != id);
        if drawn(item) {
            let shown = self.shown_in(turn);
            shown.item = Some(id.clone());
            shown.items += 1;
        }
        let turn = json!(turn);
        match kind {
            "agentMessage" | "reasoning" => {
                if self.streams.remove(&id).is_some() {
                    out.push(stream(json!({ "type": "content_block_stop", "index": 0 })));
                    out.push(stream(json!({ "type": "message_stop" })));
                }
                if let Some(frame) = said(item, &turn) {
                    out.push(Out::Core(frame));
                }
            }
            "plan" => self.plan = item.get("text").and_then(Value::as_str).map(str::to_string).filter(|plan| !plan.trim().is_empty()),
            "userMessage" => {
                self.written = true;
                self.name_thread(out);
            }
            "contextCompaction" => out.push(self.system("compact_boundary", json!({ "compact_metadata": { "trigger": if self.compacting { "manual" } else { "auto" } } }))),
            "exitedReviewMode" => {
                if let Some(frame) = said(item, &turn) {
                    out.push(Out::Core(frame));
                }
            }
            _ => {
                if kind == "fileChange" {
                    self.changes.remove(&id);
                }
                // What a search looked for, or the picture's prompt, is known only once it is done.
                if matches!(kind, "webSearch" | "imageGeneration") {
                    out.extend(tool_uses(item, &turn).into_iter().map(Out::Core));
                }
                out.extend(tool_results(item, &turn).into_iter().map(Out::Core));
            }
        }
    }

    fn delta(&mut self, params: &Value, kind: Stream, out: &mut Vec<Out>) {
        let item = params.get("itemId").and_then(Value::as_str).unwrap_or_default();
        let Some(text) = params.get("delta").and_then(Value::as_str) else {
            return;
        };
        if self.streams.get(item).map(|(known, _)| *known) != Some(kind) {
            return;
        }
        let delta = match kind {
            Stream::Text => json!({ "type": "text_delta", "text": text }),
            Stream::Thinking => json!({ "type": "thinking_delta", "thinking": text }),
        };
        out.push(stream(json!({ "type": "content_block_delta", "index": 0, "delta": delta })));
    }
}

/* ---------- frames ---------- */

/// A stream event of the turn's (`--include-partial-messages`).
fn stream(event: Value) -> Out {
    Out::Core(json!({ "type": "stream_event", "event": event, "parent_tool_use_id": null }))
}

/// The echo of a message the turn took: the window takes it out of the queue.
fn replay(message: &Message) -> Out {
    let mut content: Vec<Value> = Vec::new();
    if !message.text.is_empty() {
        content.push(json!({ "type": "text", "text": message.text }));
    }
    for input in &message.input {
        if input.get("type").and_then(Value::as_str) == Some("image") {
            content.push(json!({ "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": null }, "omitted": true }));
        }
    }
    Out::Core(json!({ "type": "user", "uuid": message.uuid, "isReplay": true, "message": { "role": "user", "content": content }, "parent_tool_use_id": null }))
}

/// A tool's call as the window draws one (`assistant`, a `tool_use` block), under the turn's id:
/// a fork from it keeps the turn (`thread/fork`'s `lastTurnId`).
fn tool_use(turn: &Value, id: &str, name: &str, input: Value) -> Value {
    json!({ "type": "assistant", "uuid": turn, "message": { "id": format!("call-{id}"), "role": "assistant", "content": [{ "type": "tool_use", "id": id, "name": name, "input": input }] }, "parent_tool_use_id": null })
}

/// What came of a tool's call (`user`, a `tool_result` block), with the window's own account of it
/// (`tool_use_result`).
fn tool_result(turn: &Value, id: &str, text: &str, error: bool, data: Value) -> Value {
    let mut frame = json!({ "type": "user", "uuid": turn, "message": { "role": "user", "content": [{ "type": "tool_result", "tool_use_id": id, "content": text, "is_error": error }] }, "parent_tool_use_id": null });
    if !data.is_null() {
        frame["tool_use_result"] = data;
    }
    frame
}

/// What a command item ran, or a request asks to run: the line itself, out of the shell Codex runs
/// it through, never Codex's own reading of it, which may leave a part out.
fn command_of(item: &Value) -> String {
    if let Some(line) = item.get("command").and_then(Value::as_str).filter(|line| !line.is_empty()) {
        return unwrapped(line).unwrap_or_else(|| line.to_string());
    }
    let actions: Vec<&str> = item.get("commandActions").and_then(Value::as_array).into_iter().flatten().filter_map(|action| action.get("command").and_then(Value::as_str)).collect();
    actions.join("\n")
}

/// The script of a line that is one of the system's shells given it alone (`/bin/zsh -lc 'npm
/// test'`); none for any other line (a program of the project's by a shell's name is no shell), or
/// one whose quoting leaves anything to the shell.
fn unwrapped(line: &str) -> Option<String> {
    let (shell, rest) = line.split_once(' ')?;
    let (folder, name) = shell.rsplit_once('/')?;
    if !["/bin", "/usr/bin", "/usr/local/bin", "/opt/homebrew/bin"].contains(&folder) || !matches!(Some(name), Some("sh" | "bash" | "zsh" | "dash" | "ksh" | "fish")) {
        return None;
    }
    let mut word = rest.strip_prefix("-lc ").or_else(|| rest.strip_prefix("-c "))?.chars();
    let mut script = String::new();
    while let Some(next) = word.next() {
        match next {
            '\'' => loop {
                match word.next()? {
                    '\'' => break,
                    inner => script.push(inner),
                }
            },
            '"' => loop {
                match word.next()? {
                    '"' => break,
                    '\\' => match word.next()? {
                        escaped @ ('$' | '`' | '"' | '\\') => script.push(escaped),
                        '\n' => {}
                        other => script.extend(['\\', other]),
                    },
                    '$' | '`' => return None,
                    inner => script.push(inner),
                }
            },
            '\\' => script.push(word.next()?),
            plain if plain.is_alphanumeric() || "_-./:@%+=,".contains(plain) => script.push(plain),
            _ => return None,
        }
    }
    (!script.is_empty()).then_some(script)
}

/// The messages at the front of `next` that one request may carry: up to a command, and as many as
/// fit the holder's line (`BATCH_BYTES`), one at least.
fn batch_of(next: &mut VecDeque<Message>) -> Vec<Message> {
    let mut batch = Vec::new();
    let mut weight = 0;
    while let Some(message) = next.front().filter(|message| message.run.is_none()) {
        weight += message.weight();
        if !batch.is_empty() && weight > BATCH_BYTES {
            break;
        }
        batch.extend(next.pop_front());
    }
    batch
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

/// The calls an item stands for: a command is a `Bash`, a file change one `Edit` or `Write` per
/// file, an MCP tool `mcp__server__tool`, a subagent an `Agent`, a search a `WebSearch`, a page it
/// opened or looked through a `WebFetch`, a picture looked at a `Read`, one it drew an
/// `ImageGeneration`.
fn tool_uses(item: &Value, turn: &Value) -> Vec<Value> {
    let id = item.get("id").and_then(Value::as_str).unwrap_or_default();
    let text = |key: &str| item.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    match item.get("type").and_then(Value::as_str).unwrap_or_default() {
        "commandExecution" => vec![tool_use(turn, id, "Bash", json!({ "command": command_of(item) }))],
        "fileChange" => item
            .get("changes")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .enumerate()
            .map(|(n, change)| {
                let add = change.pointer("/kind/type").and_then(Value::as_str) == Some("add");
                let path = change.get("path").and_then(Value::as_str).unwrap_or_default();
                tool_use(turn, &format!("{id}#{n}"), if add { "Write" } else { "Edit" }, json!({ "file_path": path }))
            })
            .collect(),
        "mcpToolCall" => vec![tool_use(turn, id, &format!("mcp__{}__{}", text("server"), text("tool")), item.get("arguments").cloned().unwrap_or_else(|| json!({})))],
        "dynamicToolCall" => vec![tool_use(turn, id, &text("tool"), item.get("arguments").cloned().unwrap_or_else(|| json!({})))],
        "collabAgentToolCall" if item.get("tool").and_then(Value::as_str) == Some("spawnAgent") => {
            let prompt = text("prompt");
            let description: String = prompt.lines().next().unwrap_or_default().chars().take(120).collect();
            vec![tool_use(turn, id, "Agent", json!({ "description": description, "prompt": prompt, "subagent_type": item.get("model") }))]
        }
        "webSearch" => {
            let said = |key: &str| item.pointer(&format!("/action/{key}")).and_then(Value::as_str).filter(|said| !said.is_empty());
            let (name, input) = match (item.pointer("/action/type").and_then(Value::as_str), said("url")) {
                (Some("openPage"), Some(url)) => ("WebFetch", json!({ "url": url })),
                (Some("findInPage"), Some(url)) => ("WebFetch", json!({ "url": url, "pattern": said("pattern") })),
                _ => {
                    let queries: Vec<&str> = item.pointer("/action/queries").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).collect();
                    let query = said("query").map(str::to_string).or_else(|| (!queries.is_empty()).then(|| queries.join(", "))).unwrap_or_else(|| text("query"));
                    ("WebSearch", json!({ "query": query }))
                }
            };
            vec![tool_use(turn, id, name, input)]
        }
        "imageGeneration" => vec![tool_use(turn, id, "ImageGeneration", json!({ "prompt": text("revisedPrompt") }))],
        "imageView" => vec![tool_use(turn, id, "Read", json!({ "file_path": text("path") }))],
        _ => Vec::new(),
    }
}

/// What came of the calls of `tool_uses`.
fn tool_results(item: &Value, turn: &Value) -> Vec<Value> {
    let id = item.get("id").and_then(Value::as_str).unwrap_or_default();
    match item.get("type").and_then(Value::as_str).unwrap_or_default() {
        "commandExecution" => {
            let output = tail(item.get("aggregatedOutput").and_then(Value::as_str).unwrap_or_default(), OUTPUT_MAX).to_string();
            let code = item.get("exitCode").and_then(Value::as_i64);
            let status = item.get("status").and_then(Value::as_str).unwrap_or_default();
            let error = code.is_some_and(|code| code != 0) || matches!(status, "failed" | "declined");
            let text = match code {
                Some(code) if code != 0 => format!("Exit code {code}\n{output}"),
                _ => output.clone(),
            };
            vec![tool_result(turn, id, &text, error, json!({ "stdout": output, "stderr": "", "interrupted": status == "interrupted" }))]
        }
        "fileChange" => {
            let failed = matches!(item.get("status").and_then(Value::as_str), Some("failed" | "declined"));
            item.get("changes")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .enumerate()
                .map(|(n, change)| {
                    let path = change.get("path").and_then(Value::as_str).unwrap_or_default();
                    let kind = change.pointer("/kind/type").and_then(Value::as_str).unwrap_or("update");
                    let hunks = hunks_of(kind, change.get("diff").and_then(Value::as_str).unwrap_or_default());
                    let data = json!({ "filePath": path, "structuredPatch": hunks, "type": if kind == "add" { "create" } else { "update" } });
                    tool_result(turn, &format!("{id}#{n}"), "", failed, if failed { Value::Null } else { data })
                })
                .collect()
        }
        "mcpToolCall" => {
            let error = item.pointer("/error/message").and_then(Value::as_str);
            let content: Vec<Value> = item.pointer("/result/content").and_then(Value::as_array).cloned().unwrap_or_default();
            let text: Vec<&str> = content.iter().filter_map(|block| block.get("text").and_then(Value::as_str)).collect();
            vec![tool_result(turn, id, error.unwrap_or(&text.join("\n")), error.is_some(), Value::Null)]
        }
        "dynamicToolCall" => {
            let text: Vec<&str> = item.get("contentItems").and_then(Value::as_array).into_iter().flatten().filter_map(|block| block.get("text").and_then(Value::as_str)).collect();
            vec![tool_result(turn, id, &text.join("\n"), item.get("success").and_then(Value::as_bool) == Some(false), Value::Null)]
        }
        "collabAgentToolCall" if item.get("tool").and_then(Value::as_str) == Some("spawnAgent") => {
            let failed = item.get("status").and_then(Value::as_str) == Some("failed");
            vec![tool_result(turn, id, "", failed, Value::Null)]
        }
        // The picture itself, and where Codex saved it.
        "imageGeneration" => {
            let failed = item.get("failure").is_some_and(|failure| !failure.is_null()) || item.get("status").and_then(Value::as_str) == Some("failed");
            let mut result = tool_result(turn, id, "", failed, Value::Null);
            let mut content = Vec::new();
            if let Some(path) = item.get("savedPath").and_then(Value::as_str) {
                content.push(json!({ "type": "text", "text": path }));
            }
            if let Some(data) = item.get("result").and_then(Value::as_str).filter(|data| !data.is_empty()) {
                content.push(json!({ "type": "image", "source": { "type": "base64", "media_type": picture_type(data), "data": data } }));
            }
            result["message"]["content"][0]["content"] = Value::Array(content);
            vec![result]
        }
        "webSearch" | "imageView" => vec![tool_result(turn, id, "", false, Value::Null)],
        _ => Vec::new(),
    }
}

/// The kind of the picture `data` holds (base64), by how its bytes begin.
fn picture_type(data: &str) -> &'static str {
    match data {
        data if data.starts_with("/9j/") => "image/jpeg",
        data if data.starts_with("UklGR") => "image/webp",
        _ => "image/png",
    }
}

/// What stands after `/review` in a message that is that command alone.
fn review_asked(frame: &Value) -> Option<String> {
    let own: Vec<&Value> = frame.pointer("/message/content")?.as_array()?.iter().filter(|block| !block.get("text").and_then(Value::as_str).is_some_and(super::wire::is_carry)).collect();
    let [block] = own.as_slice() else {
        return None;
    };
    let rest = block.get("text")?.as_str()?.trim().strip_prefix("/review")?;
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then(|| rest.trim().to_string())
}

/// What `/review` with `rest` after it looks at: what isn't committed yet, a commit of the
/// project's by its id, what the branch at hand changed from another by its name, else what the
/// user's own words say.
fn review_target(cwd: &str, rest: &str) -> Value {
    if rest.is_empty() {
        return json!({ "type": "uncommittedChanges" });
    }
    let git = |args: &[&str]| {
        let output = crate::process::output_within(crate::git::read_command(cwd).args(args), crate::git::LOOKUP_LIMIT).ok()?;
        output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
    };
    if !rest.contains(char::is_whitespace) && !rest.starts_with('-') {
        if (7..=40).contains(&rest.len()) && rest.chars().all(|c| c.is_ascii_hexdigit()) {
            if let Some(sha) = git(&["rev-parse", "--verify", "--quiet", &format!("{rest}^{{commit}}")]).filter(|sha| !sha.is_empty()) {
                return json!({ "type": "commit", "sha": sha, "title": null });
            }
        }
        if ["heads", "remotes"].iter().any(|kind| git(&["show-ref", "--verify", "--quiet", &format!("refs/{kind}/{rest}")]).is_some()) {
            return json!({ "type": "baseBranch", "branch": rest });
        }
    }
    json!({ "type": "custom", "instructions": rest })
}

/// The skills of a `skills/list` answer the chat can offer: those switched on, whose name can be
/// typed as a slash word and is no command's, each name once (Codex lists the nearest first).
fn skills_of(result: &Value) -> Vec<Skill> {
    let mut skills: Vec<Skill> = Vec::new();
    let listed = result.get("data").and_then(Value::as_array).into_iter().flatten().filter_map(|entry| entry.get("skills").and_then(Value::as_array)).flatten();
    for skill in listed.filter(|skill| skill.get("enabled").and_then(Value::as_bool) != Some(false)) {
        let word = |at: &str| skill.pointer(at).and_then(Value::as_str).filter(|word| !word.trim().is_empty());
        let (Some(name), Some(path)) = (word("/name"), word("/path")) else {
            continue;
        };
        if TAKEN.contains(&name) || !name.chars().all(in_name) || skills.iter().any(|known| known.name == name) {
            continue;
        }
        let about = word("/interface/shortDescription").or_else(|| word("/shortDescription")).or_else(|| word("/description")).unwrap_or_default();
        skills.push(Skill { name: name.to_string(), path: path.to_string(), about: super::wire::strip_ansi(about).lines().next().unwrap_or_default().chars().take(300).collect() });
    }
    skills
}

/// A character of a slash word's name (`SLASH_WORD` in `src/lib/chat/composer.ts`).
fn in_name(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | ':')
}

/// The skills `text` names as slash words, each once, as the message's input takes them: what the
/// composer draws as a skill (`skillMarks` in `src/lib/chat/composer.ts`) is what goes. `text` is
/// what the user typed alone (`ChatOutgoing::words`).
fn skill_items(text: &str, skills: &[Skill]) -> Vec<Value> {
    let mut named: Vec<&Skill> = Vec::new();
    for word in names(text) {
        if let Some(skill) = skills.iter().find(|skill| skill.name == word) {
            if !named.contains(&skill) {
                named.push(skill);
            }
        }
    }
    named.iter().map(|skill| json!({ "type": "skill", "name": skill.name, "path": skill.path })).collect()
}

/// The words of `text` that stand as a slash command does.
fn names(text: &str) -> Vec<&str> {
    let mut words = Vec::new();
    for (at, _) in text.match_indices('/') {
        if !text[..at].chars().next_back().is_none_or(|before| before.is_whitespace() || matches!(before, '(' | '[')) {
            continue;
        }
        let rest = &text[at + 1..];
        let word = rest[..rest.find(|c| !in_name(c)).unwrap_or(rest.len())].trim_end_matches(':');
        let after = rest[word.len()..].chars().next();
        if !after.is_none_or(|after| after.is_whitespace() || ".,;:!?)]\"'’”".contains(after)) {
            continue;
        }
        if !word.is_empty() {
            words.push(word);
        }
    }
    words
}

/// The hunks of a file change as the window draws an edit (`structuredPatch`): a new file every
/// line added, a deleted one every line taken out, else the unified diff's own hunks.
fn hunks_of(kind: &str, diff: &str) -> Vec<Value> {
    let whole = |sign: char| {
        let lines: Vec<String> = diff.strip_suffix('\n').unwrap_or(diff).split('\n').filter(|_| !diff.is_empty()).map(|line| format!("{sign}{line}")).collect();
        let count = lines.len();
        if sign == '+' {
            json!({ "oldStart": 0, "oldLines": 0, "newStart": 1, "newLines": count, "lines": lines })
        } else {
            json!({ "oldStart": 1, "oldLines": count, "newStart": 0, "newLines": 0, "lines": lines })
        }
    };
    // Codex gives a new or deleted file as its content (`format_file_change_diff`), whatever it
    // begins with: YAML's or front matter's `---` is a line of it, not a diff's head.
    match kind {
        "add" => return vec![whole('+')],
        "delete" => return vec![whole('-')],
        _ => {}
    }
    let mut hunks: Vec<Value> = Vec::new();
    for line in without_move(diff).lines() {
        if let Some(head) = line.strip_prefix("@@") {
            let numbers = |sign: char| -> (u64, u64) {
                let part = head.split_whitespace().find(|part| part.starts_with(sign)).unwrap_or_default();
                let mut parts = part[part.len().min(1)..].split(',');
                let start = parts.next().and_then(|start| start.parse().ok()).unwrap_or(0);
                let count = parts.next().and_then(|count| count.parse().ok()).unwrap_or(1);
                (start, count)
            };
            let ((old_start, old_lines), (new_start, new_lines)) = (numbers('-'), numbers('+'));
            hunks.push(json!({ "oldStart": old_start, "oldLines": old_lines, "newStart": new_start, "newLines": new_lines, "lines": [] }));
        } else if let Some(lines) = hunks.last_mut().and_then(|hunk| hunk.get_mut("lines")).and_then(Value::as_array_mut) {
            if line.starts_with(['+', '-', ' ']) {
                lines.push(json!(line));
            } else if line.is_empty() {
                lines.push(json!(" "));
            }
        }
    }
    hunks
}

/// A moved file's diff without the line Codex puts after it (`\n\nMoved to: <path>`): no line of
/// a unified diff begins so.
fn without_move(diff: &str) -> &str {
    match diff.rfind("\n\nMoved to: ") {
        Some(at) if !diff[at + 2..].contains('\n') => &diff[..at],
        _ => diff,
    }
}

/// An agent's message or its reasoning, whole, as an `assistant` frame.
fn said(item: &Value, turn: &Value) -> Option<Value> {
    let id = item.get("id").and_then(Value::as_str)?;
    let block = match item.get("type").and_then(Value::as_str)? {
        "agentMessage" => json!({ "type": "text", "text": item.get("text").and_then(Value::as_str).unwrap_or_default() }),
        // A review's result, which Codex gives as no message of its own.
        "exitedReviewMode" => json!({ "type": "text", "text": item.get("review").and_then(Value::as_str).filter(|review| !review.trim().is_empty())? }),
        "reasoning" => {
            let parts = |key: &str| -> Vec<String> { item.get(key).and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect() };
            let summary = parts("summary");
            json!({ "type": "thinking", "thinking": if summary.is_empty() { parts("content") } else { summary }.join("\n\n") })
        }
        _ => return None,
    };
    Some(json!({ "type": "assistant", "uuid": turn, "message": { "id": id, "role": "assistant", "content": [block] }, "parent_tool_use_id": null }))
}

/// A turn of the thread's past as the frames of a log (`history.rs`'s shapes): the user's words
/// (a picture's data with them where Codex gives it), what the agent said and the calls it made, its thinking left
/// out.
/// Where the turns before a page of `thread/turns/list` begin; none once it reached the first.
fn next_cursor(result: &Value) -> Option<String> {
    result.get("nextCursor").and_then(Value::as_str).filter(|cursor| !cursor.is_empty()).map(str::to_string)
}

/// A `history` frame's `older` (`Core::chat_older`): Codex's cursor; how many turns it holds isn't
/// told.
fn older_of(cursor: Option<String>) -> Value {
    cursor.map_or(Value::Null, |cursor| json!({ "cursor": cursor, "turns": null }))
}

fn past_turn(turn: &Value) -> Vec<Value> {
    let id = turn.get("id").cloned().unwrap_or(Value::Null);
    let mut frames = Vec::new();
    // A turn without a message of the user's is their own `/compact`.
    let asked = turn.get("items").and_then(Value::as_array).into_iter().flatten().any(|item| item.get("type").and_then(Value::as_str) == Some("userMessage"));
    for item in turn.get("items").and_then(Value::as_array).into_iter().flatten() {
        match item.get("type").and_then(Value::as_str).unwrap_or_default() {
            "userMessage" => {
                let content: Vec<Value> = item
                    .get("content")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|input| match input.get("type").and_then(Value::as_str) {
                        Some("text") => Some(json!({ "type": "text", "text": input.get("text") })),
                        // Its data goes with it as far as the core, which keeps it apart from the
                        // frames (`keep_pictures`); a picture named by its path is only counted.
                        Some(kind @ ("image" | "localImage")) => {
                            let url = input.get("url").and_then(Value::as_str).filter(|_| kind == "image");
                            Some(match url.and_then(|url| url.strip_prefix("data:")?.split_once(";base64,")) {
                                Some((kind, data)) => json!({ "type": "image", "source": { "type": "base64", "media_type": kind, "data": data } }),
                                None => json!({ "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": null }, "omitted": true }),
                            })
                        }
                        _ => None,
                    })
                    .collect();
                if !content.is_empty() {
                    frames.push(json!({ "type": "user", "uuid": new_uuid(), "message": { "role": "user", "content": content }, "parent_tool_use_id": null }));
                }
            }
            "agentMessage" | "exitedReviewMode" => frames.extend(said(item, &id)),
            // The plan's row, as the turn showed it (`turn_over`).
            "plan" => {
                if let Some(plan) = item.get("text").and_then(Value::as_str).filter(|plan| !plan.trim().is_empty()) {
                    let call = format!("codex-plan-{}", item.get("id").and_then(Value::as_str).unwrap_or_default());
                    frames.push(tool_use(&id, &call, "ExitPlanMode", json!({ "plan": plan })));
                }
            }
            "contextCompaction" => frames.push(json!({ "type": "system", "subtype": "compact_boundary", "compact_metadata": { "trigger": if asked { "auto" } else { "manual" } } })),
            _ => {
                frames.extend(tool_uses(item, &id));
                let mut results = tool_results(item, &id);
                // A picture it drew is shown as it is drawn; the past says where it was saved.
                for content in results.iter_mut().filter_map(|frame| frame.pointer_mut("/message/content")) {
                    super::wire::drop_media(content);
                }
                frames.extend(results);
            }
        }
    }
    frames
}

/// A short, single-line name from the user's text. Bound by characters, not bytes, so names
/// in every language survive intact; shell carries, images and internal messages name none.
/// A message's text without terminal escapes or control characters but its whitespace; none when
/// nothing is left.
fn plain(text: &str) -> Option<String> {
    let text: String = super::wire::strip_ansi(text).chars().filter(|character| !character.is_control() || character.is_whitespace()).collect();
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_string())
}

/// Codex's own words for a title (its terminal's, 0.174.0), with the message after them, the
/// whole no longer than its terminal sends, never cut inside a character.
fn title_prompt(about: &str) -> String {
    let mut prompt = format!(
        "Generate a concise, single-line task title of at most {TITLE_CHARS} characters and under five words where possible. Start with an imperative verb. Capitalize only the first word unless the user's language, proper nouns, acronyms, or code terms require otherwise. Preserve ticket references exactly. Write in the user's language. Do not use quotes, markdown, or trailing punctuation. Do not answer the request.\n\nUser prompt:\n"
    );
    for character in about.trim().chars() {
        if prompt.len() + character.len_utf8() > TITLE_PROMPT_MAX {
            break;
        }
        prompt.push(character);
    }
    prompt
}

/// The answer Codex is held to: one title, nothing else.
fn title_schema() -> Value {
    json!({ "type": "object", "properties": { "title": { "type": "string", "minLength": 1, "maxLength": TITLE_CHARS } }, "required": ["title"], "additionalProperties": false })
}

/// The title in Codex's answer, made one plain line as its terminal makes it: no quotes around
/// it, no stop at its end, `TITLE_CHARS` at most.
fn parse_title(answer: &str) -> Option<String> {
    if !answer.trim_start().starts_with('{') {
        return None;
    }
    let value: Value = serde_json::from_str(answer).ok()?;
    let object = value.as_object().filter(|object| object.len() == 1)?;
    let title = object.get("title")?.as_str()?;
    let title: String = title.chars().filter(|character| !character.is_control() || character.is_whitespace()).collect();
    let title = title.trim().trim_matches(|character| matches!(character, '"' | '\'' | '`' | '“' | '”' | '‘' | '’')).split_whitespace().collect::<Vec<_>>().join(" ");
    let title = title.trim_end_matches(['.', '?', '!']).trim_end();
    (!title.is_empty()).then(|| title.chars().take(TITLE_CHARS).collect())
}

fn message_title(text: &str) -> Option<String> {
    const TITLE_MAX: usize = 60;
    let plain = super::wire::strip_ansi(text);
    let plain: String = plain.chars().filter(|character| !character.is_control() || character.is_whitespace()).collect();
    let plain = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    if plain.is_empty() {
        return None;
    }
    let mut title: String = plain.chars().take(TITLE_MAX).collect();
    if plain.chars().count() > TITLE_MAX {
        title.pop();
        title.push('…');
    }
    Some(title)
}

/// A model of Codex's list as the window's model menu reads one (`ChatModelInfo`).
fn model_info(model: &Value) -> Option<Value> {
    let id = model.get("id").or_else(|| model.get("model")).and_then(Value::as_str)?;
    let efforts: Vec<&str> = model.get("supportedReasoningEfforts").and_then(Value::as_array).into_iter().flatten().filter_map(|effort| effort.get("reasoningEffort").and_then(Value::as_str)).filter(|effort| EFFORTS.contains(effort)).collect();
    Some(json!({
        "value": id,
        "displayName": model.get("displayName").and_then(Value::as_str).unwrap_or(id),
        "description": model.get("description"),
        "supportsEffort": !efforts.is_empty(),
        "supportedEffortLevels": efforts,
    }))
}

/// Codex's workspace-write sandbox as its default has it: the project's folder written, the
/// network shut.
fn workspace_write() -> Value {
    json!({ "type": "workspaceWrite", "writableRoots": [], "networkAccess": false, "excludeTmpdirEnvVar": false, "excludeSlashTmp": false })
}

/// The card a request of Codex's is in the window, by the request's id.
/// As JSON writes the id, so that `7` and `"7"` are two cards.
fn card_of(id: &Value) -> String {
    format!("codex-{id}")
}

/* ---------- a reattach ---------- */

/// Whether the window is given an item once it is done, as it runs and in the thread's past alike
/// (`past_turn`): what the agent said (a review's result too), a compaction, a tool's call. Never
/// the user's words (their echo comes as Codex takes them), the agent's thinking (left out of the
/// past) or a plan (its row comes at the turn's end).
fn drawn(item: &Value) -> bool {
    match item.get("type").and_then(Value::as_str).unwrap_or_default() {
        "agentMessage" | "contextCompaction" | "commandExecution" | "fileChange" | "mcpToolCall" | "dynamicToolCall" | "webSearch" | "imageView" | "imageGeneration" => true,
        "collabAgentToolCall" => item.get("tool").and_then(Value::as_str) == Some("spawnAgent"),
        "exitedReviewMode" => said(item, &Value::Null).is_some(),
        _ => false,
    }
}

/// The turns of the thread's past, oldest first, through where the window was (`Shown`): every
/// turn before its turn and, of that one unless it ended, its user messages and done items as far
/// as the window was shown them. All of them when its turn isn't among them (every turn the
/// thread had, or one Codex didn't list yet).
fn cut(mut turns: Vec<Value>, shown: &Shown) -> Vec<Value> {
    let Some(at) = shown.turn.as_ref().and_then(|turn| turns.iter().position(|listed| listed.get("id").and_then(Value::as_str) == Some(turn))) else {
        return turns;
    };
    turns.truncate(at + 1);
    if shown.whole {
        return turns;
    }
    if let Some(items) = turns[at].get_mut("items").and_then(Value::as_array_mut) {
        // Codex names its done items as it ran them, else they are counted.
        let last = shown.item.as_ref().and_then(|last| items.iter().position(|item| drawn(item) && item.get("id").and_then(Value::as_str) == Some(last)));
        let (mut index, mut users, mut done) = (0, 0, 0);
        items.retain(|item| {
            let at = index;
            index += 1;
            if item.get("type").and_then(Value::as_str) == Some("userMessage") {
                users += 1;
                return users <= shown.users;
            }
            if !drawn(item) {
                return false;
            }
            done += 1;
            match last {
                Some(last) => at <= last,
                None => done <= shown.items,
            }
        });
    }
    turns
}

/// The note a request goes to the holder's log with (CONTRACT.md §11): the call its id is. A
/// message's input is the request's own, so the note keeps how many of its blocks are the
/// message's, never its text or pictures twice, and of its plain words what a title is asked with.
/// None past `NOTE_MAX`.
fn note_of(call: &Call) -> Option<Vec<u8>> {
    let mut call = serde_json::to_value(call).ok()?;
    for message in call.get_mut("messages").and_then(Value::as_array_mut).into_iter().flatten() {
        let Some(message) = message.as_object_mut() else {
            continue;
        };
        let blocks = message.remove("input").and_then(|input| input.as_array().map(Vec::len)).unwrap_or(0);
        message.remove("text");
        message.insert("blocks".into(), json!(blocks));
        if let Some(about) = message.get("about").and_then(Value::as_str).filter(|about| about.len() > TITLE_PROMPT_MAX) {
            let mut end = TITLE_PROMPT_MAX;
            while !about.is_char_boundary(end) {
                end -= 1;
            }
            let about = about[..end].to_string();
            message.insert("about".into(), json!(about));
        }
    }
    let note = serde_json::to_vec(&call).ok()?;
    (note.len() <= NOTE_MAX).then_some(note)
}

/// The call a request's note names (`note_of`), its messages given their input and text back
/// from the request's line.
fn call_of(note: &[u8], line: &Value) -> Option<Call> {
    let mut call: Value = serde_json::from_slice(note).ok()?;
    let mut input = line.pointer("/params/input").and_then(Value::as_array).cloned().unwrap_or_default().into_iter();
    for message in call.get_mut("messages").and_then(Value::as_array_mut).into_iter().flatten() {
        let Some(message) = message.as_object_mut() else {
            continue;
        };
        let blocks = message.remove("blocks").and_then(|blocks| blocks.as_u64()).and_then(|blocks| usize::try_from(blocks).ok()).unwrap_or(0);
        let own: Vec<Value> = input.by_ref().take(blocks).collect();
        let text = own.iter().find(|block| block.get("type").and_then(Value::as_str) == Some("text")).and_then(|block| block.get("text")).and_then(Value::as_str).unwrap_or_default().to_string();
        message.insert("text".into(), json!(text));
        message.insert("input".into(), Value::Array(own));
    }
    serde_json::from_value(call).ok()
}

/// A Codex chat's mode in a snapshot, by its word (`CodexChatMode::word`).
mod mode_word {
    use serde::de::Error;
    use serde::{Deserialize, Deserializer, Serializer};

    use crate::start::CodexChatMode;

    pub fn serialize<S: Serializer>(mode: &CodexChatMode, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(mode.word())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<CodexChatMode, D::Error> {
        let word = String::deserialize(deserializer)?;
        CodexChatMode::parse(&word).ok_or_else(|| D::Error::custom("no such mode"))
    }
}

/// The chat's state in a snapshot: one of those the shim tells (`Shim::set_state`).
mod state_word {
    use serde::de::Error;
    use serde::{Deserialize, Deserializer, Serializer};

    const STATES: [&str; 3] = ["idle", "running", "requires_action"];

    pub fn serialize<S: Serializer>(state: &str, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(state)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<&'static str, D::Error> {
        let state = String::deserialize(deserializer)?;
        STATES.into_iter().find(|known| *known == state).ok_or_else(|| D::Error::custom("no such state"))
    }
}

/* ---------- the process ---------- */

/// The command a Codex chat runs, not started: `codex app-server` in the project's folder, with
/// the terminal's environment, Claude's and Codex's session variables and npm's taken out, never
/// `CLAUDE_CONFIG_DIR`, and `CODEX_HOME` for an account that isn't the main one (whose home is the
/// one Pitwall follows, the app's own `CODEX_HOME` or `~/.codex`, left as it is). The core's
/// holder starts it (`core/hold.rs`), in a session of its own (a job on Windows).
pub fn command(program: &Path, cwd: &str, home: Option<&Path>) -> Command {
    let mut command = crate::process::terminal_command(program, &[]);
    command.arg("app-server").current_dir(cwd);
    prepare(&mut command, home);
    command
}

/// A Codex chat's environment over what `command` would have (`command`'s rules), and its pipes.
pub(super) fn prepare(command: &mut Command, home: Option<&Path>) {
    crate::process::without_session_vars(command);
    let npm = |name: &std::ffi::OsStr| name.to_str().is_some_and(|name| name.starts_with("npm_") || name == "INIT_CWD" || name == "NODE");
    let mut drop: Vec<OsString> = command.get_envs().map(|(name, _)| name.to_os_string()).filter(|name| npm(name)).collect();
    drop.extend(std::env::vars_os().map(|(name, _)| name).filter(|name| npm(name)));
    for name in drop {
        command.env_remove(name);
    }
    command.env_remove(crate::accounts::ENV);
    if let Some(home) = home {
        command.env(CODEX_HOME, home);
    }
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
}

/// A line to Codex and the note the holder keeps beside it in its log (CONTRACT.md §11).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToCodex {
    pub line: String,
    pub note: Option<Vec<u8>>,
}

/// The shim between the core and a Codex chat's app server: the core writes `input` as it writes
/// a `claude`'s stdin and reads `output` as its stdout; what Codex writes is handed in through
/// `codex`, and what goes to Codex goes out on the channel `wire` was given, a line at a time,
/// whose end closes Codex's stdin.
pub struct Wire {
    pub input: mpsc::Sender<String>,
    pub output: mpsc::Receiver<Value>,
    pub codex: Codex,
}

/// Codex's side of the shim: the holder's log of the chat, its entries handed on as they come
/// (or come again, after a reattach), each with its seq.
#[derive(Clone)]
pub struct Codex {
    wired: Arc<Mutex<Wired>>,
}

impl Codex {
    /// A line Codex wrote, read (`reader::line`): the log's entry `seq`, live or replayed.
    pub fn heard(&self, line: Value, seq: u64) {
        let mut wired = lock(&self.wired);
        wired.shim.seq = wired.shim.seq.max(seq);
        let out = wired.shim.heard_codex(line);
        let sent = out.iter().any(|line| matches!(line, Out::Codex(_)));
        wired.send(out);
        // What the shim asked of Codex of itself is never asked again by a replay of this line.
        if sent || wired.due() {
            wired.mark();
        }
        wired.reached();
    }

    /// A line the shim wrote to Codex and its note, the log's entry `seq`: the echo of what it just
    /// sent, or one replayed after a reattach.
    pub fn written(&self, line: &[u8], note: Option<&[u8]>, seq: u64) {
        let mut wired = lock(&self.wired);
        wired.shim.seq = wired.shim.seq.max(seq);
        wired.asked_before(line, note);
        let out = wired.shim.written(line, note);
        wired.send(out);
        if wired.due() {
            wired.mark();
        }
        wired.reached();
    }

    /// The log's entry `seq` was read, whatever it was: a replay ends once it reached the entry the
    /// holder's log ended at as the core attached.
    pub fn seen(&self, seq: u64) {
        let mut wired = lock(&self.wired);
        wired.shim.seq = wired.shim.seq.max(seq);
        wired.reached();
    }

    /// A checkpoint is marked now (a quit that leaves Codex running): nothing once Codex ended.
    pub fn checkpoint(&self) {
        lock(&self.wired).mark();
    }

    /// Codex's stdout ended (`End::Eof`), or what it wrote can't be read: the core is told so,
    /// and both sides close: Codex's stdin, and the core's output.
    pub fn ended(&self, end: End) {
        let mut wired = lock(&self.wired);
        // What waited for the thread's past goes first.
        let mut out = Vec::new();
        wired.shim.let_back(&mut out);
        if end != End::Eof {
            let text = if end == End::TooLong { t!("chatCore.error.lineTooLong") } else { t!("chatCore.error.wire") };
            out.push(Out::Core(json!({ "type": "pitwall", "kind": "error", "reason": "wire", "text": text })));
        }
        wired.send(out);
        wired.core = None;
        wired.codex = None;
        wired.replay = None;
    }
}

/// The shim and where its lines go, under one lock: what one side says is in order with the
/// other's.
struct Wired {
    shim: Shim,
    codex: Option<mpsc::Sender<ToCodex>>,
    core: Option<mpsc::Sender<Value>>,
    /// The seq of the last checkpoint marked.
    marked: u64,
    replay: Option<Replay>,
}

/// A reattach's replay under way, until the shim read the holder's log through `until`, the entry
/// it ended at as the core attached: the lines the shim would write to Codex meanwhile, each with
/// its note, held, since the log may hold them written already (a crash before the checkpoint after
/// them), and the core's lines, read once the replay is over, with what a `/review` among them
/// looks at.
struct Replay {
    until: u64,
    held: Vec<(Value, Option<Vec<u8>>)>,
    core: Vec<(String, Option<Value>)>,
}

impl Wired {
    /// Each request goes to Codex with the note of its call (`note_of`); the frames for the core
    /// wait while the thread's past is awaited after a reattach (`Shim::pass`).
    fn send(&mut self, out: Vec<Out>) {
        for line in self.shim.pass(out) {
            match line {
                Out::Codex(line) => {
                    let request = line.get("method").and(line.get("id")).and_then(Value::as_u64);
                    let note = request.and_then(|id| self.shim.calls.get(&id)).and_then(note_of);
                    if let Some(replay) = self.replay.as_mut() {
                        replay.held.push((line, note));
                    } else if let Some(codex) = &self.codex {
                        let _ = codex.send(ToCodex { line: line.to_string(), note });
                    }
                }
                Out::Core(line) => {
                    if let Some(core) = &self.core {
                        let _ = core.send(line);
                    }
                }
            }
        }
    }

    /// During a replay, a line the log holds: written already, so the one the shim held for it isn't
    /// again. The log's own id for a request stands: another held under it gets a new one, and where
    /// the log's turn took other messages than the held one would, those left over wait on.
    fn asked_before(&mut self, line: &[u8], note: Option<&[u8]>) {
        let (Some(replay), Ok(written)) = (self.replay.as_mut(), serde_json::from_slice::<Value>(line)) else {
            return;
        };
        let request = written.get("method").and(written.get("id")).and_then(Value::as_u64);
        let Some(id) = request else {
            if let Some(at) = replay.held.iter().position(|(held, _)| *held == written) {
                replay.held.remove(at);
            }
            return;
        };
        let shim = &mut self.shim;
        if id >= BACK_ID {
            return;
        }
        let own = replay.held.iter().position(|(held, _)| held.get("method") == written.get("method") && held.get("params") == written.get("params")).map(|at| replay.held.remove(at).0);
        let mut call = own.as_ref().and_then(|own| own.get("id")).and_then(Value::as_u64).and_then(|own| shim.calls.remove(&own));
        if own.is_none() && id < shim.next && replay.held.iter().any(|(held, _)| held.get("id") == written.get("id")) {
            call = note.and_then(|note| call_of(note, &written));
            if let Some(Call::Start { messages, .. } | Call::Steer { messages }) = &call {
                let taken: Vec<String> = messages.iter().map(|message| message.uuid.clone()).collect();
                let calls = &mut shim.calls;
                let mut left = Vec::new();
                replay.held.retain(|(held, _)| {
                    let Some(held) = held.get("method").and(held.get("id")).and_then(Value::as_u64) else {
                        return true;
                    };
                    match calls.remove(&held) {
                        Some(Call::Start { messages, .. } | Call::Steer { messages }) => {
                            left.extend(messages.into_iter().filter(|message| !message.quiet && !taken.contains(&message.uuid)));
                            false
                        }
                        other => {
                            calls.extend(other.map(|other| (held, other)));
                            true
                        }
                    }
                });
                left.into_iter().rev().for_each(|message| shim.later.push_front(message));
            }
            if let Some(call) = &call {
                shim.sent(call);
            }
        }
        // One the shim never made nor holds is `Shim::written`'s: its call comes back from its note.
        if call.is_none() && id >= shim.next {
            return;
        }
        shim.next = shim.next.max(id + 1);
        for (held, _) in &mut replay.held {
            if held.get("method").is_some() && held.get("id").and_then(Value::as_u64) == Some(id) {
                let moved = shim.next;
                shim.next += 1;
                held["id"] = json!(moved);
                if let Some(other) = shim.calls.remove(&id) {
                    shim.calls.insert(moved, other);
                }
            }
        }
        if let Some(call) = call {
            shim.calls.insert(id, call);
        }
    }

    /// The replay reached the entry it runs to: what it held goes to Codex, in order, the window is
    /// told of the messages that still wait, then the core's lines that came meanwhile are read, and
    /// a checkpoint says so.
    fn reached(&mut self) {
        let Some(replay) = self.replay.take_if(|replay| self.shim.seq >= replay.until) else {
            return;
        };
        if let Some(codex) = &self.codex {
            for (line, note) in replay.held {
                let _ = codex.send(ToCodex { line: line.to_string(), note });
            }
        }
        let mut out = Vec::new();
        self.shim.unanswered(&mut out);
        self.send(out);
        for (line, review) in replay.core {
            if !self.core_line(line, review) {
                break;
            }
        }
        self.mark();
    }

    /// A line the core wrote: what the shim makes of it, then a checkpoint, since what the user did
    /// is no line of the log. False once what it wrote can't be read: nothing more of it is.
    fn core_line(&mut self, line: String, review: Option<Value>) -> bool {
        // Through to the writer after what the lines before it made.
        if line == super::FENCE {
            if let Some(codex) = &self.codex {
                let _ = codex.send(ToCodex { line, note: None });
            }
            return true;
        }
        match reader::line(line.as_bytes(), false) {
            Ok(Some(frame)) => {
                self.shim.review = review;
                let out = self.shim.heard_core(frame);
                self.send(out);
                self.mark();
                true
            }
            Ok(None) => true,
            Err(_) => {
                self.codex = None;
                false
            }
        }
    }

    /// The log ran `CHECKPOINT_EVERY` past the last checkpoint.
    fn due(&self) -> bool {
        self.shim.seq >= self.marked + CHECKPOINT_EVERY
    }

    /// Tells the core, after every frame made of the log's entries through the latest it was
    /// given, the shim as it is: what the core keeps as the holder's checkpoint covering that
    /// entry (`{"type":"pitwall","kind":"checkpoint","seq":…,"shim":…}`): never while a replay goes.
    fn mark(&mut self) {
        if self.core.is_none() || self.replay.is_some() {
            return;
        }
        self.marked = self.shim.seq;
        let snapshot = self.shim.snapshot();
        // One bigger would end the holder's connection: the last one stands.
        if super::acp::sent_size(&snapshot) > super::acp::SNAPSHOT_BYTES {
            return;
        }
        self.send(vec![Out::Core(json!({ "type": "pitwall", "kind": "checkpoint", "seq": self.shim.seq, "shim": snapshot }))]);
    }
}

fn lock(wired: &Mutex<Wired>) -> std::sync::MutexGuard<'_, Wired> {
    wired.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// Sets the shim up with `to_codex`, where its lines to Codex go: a thread that reads the core's
/// lines, and one that tells the shim the time (`Shim::tick`) until Codex's side is closed. The
/// core closing its side closes Codex's stdin (Codex ends at its end); Codex's stdout ending
/// (`Codex::ended`) closes the core's.
pub fn wire(setup: Setup, to_codex: mpsc::Sender<ToCodex>) -> Wire {
    wire_shim(Shim::new(setup), Vec::new(), None, to_codex)
}

/// A shim brought back from a checkpoint's snapshot (`Shim::snapshot`), for a Codex chat whose
/// holder outlived the Pitwall that started it, its log ending at its entry `until` as the core
/// attached: what comes of the entries after the checkpoint through it is a replay. None when the
/// snapshot isn't one this version reads.
pub fn wire_back(setup: Setup, shim: Value, until: u64, to_codex: mpsc::Sender<ToCodex>) -> Option<Wire> {
    let mut shim = Shim::restore(setup, shim)?;
    let mut asked = shim.ask_back();
    asked.extend(shim.ask_skills_back());
    let replay = (until > shim.seq).then(|| Replay { until, held: Vec::new(), core: Vec::new() });
    if replay.is_none() {
        shim.unanswered(&mut asked);
    }
    Some(wire_shim(shim, asked, replay, to_codex))
}

/// `wire` for `shim`, which says `first` before anything else.
fn wire_shim(shim: Shim, first: Vec<Out>, replay: Option<Replay>, to_codex: mpsc::Sender<ToCodex>) -> Wire {
    let (input, core_lines) = mpsc::channel::<String>();
    let (to_core, output) = mpsc::channel();
    let marked = shim.seq;
    let cwd = shim.setup.cwd.clone();
    let wired = Arc::new(Mutex::new(Wired { shim, codex: Some(to_codex), core: Some(to_core), marked, replay: None }));
    {
        // What it says first goes at once: no line of the log's to be told from.
        let mut wired = lock(&wired);
        wired.send(first);
        wired.replay = replay;
    }
    {
        let wired = Arc::clone(&wired);
        thread::spawn(move || loop {
            thread::sleep(TICK);
            let mut wired = lock(&wired);
            if wired.codex.is_none() {
                break;
            }
            let out = wired.shim.tick();
            let sent = out.iter().any(|line| matches!(line, Out::Codex(_)));
            wired.send(out);
            if sent {
                wired.mark();
            }
        });
    }
    {
        let wired = Arc::clone(&wired);
        thread::spawn(move || {
            for line in core_lines {
                // Git is asked before the lock is taken: what Codex says meanwhile goes on.
                let review = line.contains("/review").then(|| reader::line(line.as_bytes(), false).ok().flatten()).flatten().and_then(|frame| review_asked(&frame)).map(|rest| review_target(&cwd, &rest));
                let mut wired = lock(&wired);
                // While a replay goes, what the core writes waits for its end.
                if let Some(replay) = wired.replay.as_mut() {
                    replay.core.push((line, review));
                    continue;
                }
                if !wired.core_line(line, review) {
                    break;
                }
            }
            lock(&wired).codex = None;
        });
    }
    Wire { input, output, codex: Codex { wired } }
}

/// The `codex` a chat runs, on the terminal's `PATH`.
pub fn program() -> Option<PathBuf> {
    crate::process::terminal_program("codex")
}

#[cfg(test)]
mod tests;
