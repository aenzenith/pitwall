//! A Codex chat: Codex's own `codex app-server` over stdio, its JSON-RPC turned into the frames a
//! chat's `claude` writes and what the core writes to a chat turned into Codex's requests, so the
//! core's chat (`core/chat.rs`) and the window's store (`src/lib/chat/store.ts`) run a Codex chat
//! as they run a Claude one. `Shim` is that translation, a state machine with no I/O of its own,
//! tested here on lines as Codex wrote them; `spawn` sets it between the process and the core with
//! two pipes and four threads.
//!
//! What goes through is held in the shim's memory only for as long as a turn needs it (a file
//! change's diff until its card is answered, the plan a turn proposed), never written down or
//! logged, as the core's buffer holds the frames. A thread's earlier turns are asked of Codex
//! itself (`thread/turns/list`) when the tab first opens, for the tab's memory alone. A new
//! thread's title is asked of Codex as its own terminal asks it, in a thread of its own that
//! writes nothing and reaches nothing of the chat (`Asking`).

use std::collections::{HashMap, HashSet, VecDeque};
use std::ffi::OsString;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{json, Map, Value};

use super::reader::{self, End};
use crate::i18n::t;
use crate::start::{new_uuid, CodexChatMode};

/// The variable a Codex account's home is given in.
const CODEX_HOME: &str = "CODEX_HOME";
/// The most turns of a thread's past the window is given, the latest.
const HISTORY_TURNS: u32 = 40;
/// The most of a command's output a tool row is given.
const OUTPUT_MAX: usize = 64 * 1024;
/// What a plan the user approved is carried on with: Codex's own words for it.
const IMPLEMENT: &str = "Implement the plan.";
/// The efforts the window knows (`ChatEffort` in `src/lib/chat/wire.ts`) of Codex's own.
const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];
/// The slash commands a Codex chat runs itself, beside the window's own.
const COMMANDS: [(&str, &str); 2] = [("compact", "Summarize the conversation to free context"), ("review", "Review the changes not committed yet")];

/// A thread's title as Codex's own terminal asks for it (`tui/src/app/thread_title.rs` and
/// `temporary_structured_request.rs`, 0.174.0): the model it asks when Codex lists it, the longest
/// title, prompt and answer, and how long it is waited for.
const TITLE_MODEL: &str = "gpt-5.6-luna";
const TITLE_CHARS: usize = 36;
const TITLE_PROMPT_MAX: usize = 960;
const TITLE_ANSWER_MAX: usize = 8 * 1024;
const TITLE_WAIT: Duration = Duration::from_secs(30);
/// How often the shim looks at what waits on time (a title asked for).
const TICK: Duration = Duration::from_secs(5);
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
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Opening {
    /// A new thread: the core takes its id as the tab's session.
    New,
    Resume(String),
    /// A copy of `from` through its turn `at` (all of it with none).
    Fork { from: String, at: Option<String> },
}

/// What the shim starts with.
#[derive(Debug, Clone)]
pub struct Setup {
    pub opening: Opening,
    pub cwd: String,
    /// One of `start::CodexModel`, or Codex's own.
    pub model: Option<String>,
    pub mode: CodexChatMode,
    pub effort: Option<String>,
    /// The thread's earlier turns go to the window: the tab's first process only.
    pub history: bool,
    /// Pitwall's version, for `clientInfo`.
    pub version: String,
}

/// One line out of the shim: to Codex, or to the core as a chat's frame.
#[derive(Debug, Clone, PartialEq)]
pub enum Out {
    Codex(Value),
    Core(Value),
}

/// What one of the shim's requests to Codex was for.
#[derive(Debug)]
enum Call {
    Initialize,
    Models,
    Thread,
    Turns,
    /// A turn started with these messages.
    Start { messages: Vec<Message> },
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
    TitleThread { version: u64 },
    TitleTurn { version: u64, thread: String },
    Ignore,
    /// Nothing waits for it: its answer and its failure are let go.
    Quiet,
}

#[derive(Debug)]
enum Reply {
    Rename { title: String, version: u64 },
    Files,
}

/// A message of the user's, as Codex takes it.
#[derive(Debug, Clone)]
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
}

impl Message {
    fn text(uuid: String, text: &str, quiet: bool) -> Self {
        let about = (!quiet).then(|| plain(text)).flatten();
        Self { uuid, input: vec![json!({ "type": "text", "text": text, "text_elements": [] })], text: text.to_string(), title: about.as_deref().and_then(message_title), about, quiet }
    }
}

/// A card open in the window, by what answers it.
#[derive(Debug)]
enum Card {
    Command { rpc: Value, amendment: Option<Value>, session: bool },
    Patch { rpc: Value, session: bool },
    Question { rpc: Value, ids: Vec<(String, String)> },
    Elicitation { rpc: Value },
    Permissions { rpc: Value, permissions: Value },
    /// The plan a turn in plan mode proposed: nothing of Codex's waits, a turn starts on a yes.
    /// Its row (an `ExitPlanMode` call) is under that turn's id.
    Plan { turn: Value },
}

/// A thread's title asked of Codex in a thread of its own that no one sees (ephemeral: no rollout,
/// read-only, never asking), as Codex's terminal asks it.
#[derive(Debug)]
struct Asking {
    /// A reply to an ask that was given up is let go.
    version: u64,
    since: Instant,
    prompt: String,
    /// Codex's own small model, asked with low effort; else the chat's model as it is.
    light: bool,
    thread: Option<String>,
    turn: Option<String>,
    said: Option<String>,
}

/// What a turn runs with, as Codex last took it.
#[derive(Debug, Default, Clone, PartialEq)]
struct Applied {
    model: Option<String>,
    effort: Option<String>,
    approval: Option<String>,
    writes: Option<bool>,
    plan: bool,
}

/// What a streaming item is drawn as.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stream {
    Text,
    Thinking,
}

pub struct Shim {
    setup: Setup,
    next: u64,
    calls: HashMap<u64, Call>,
    /// The core's `initialize`, until the thread is ready.
    init: Option<String>,
    models: Option<Vec<Value>>,
    ready: bool,
    turns_due: bool,
    history: Vec<Value>,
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
    /// A file change's changes, by item, for its card.
    changes: HashMap<String, Value>,
    streams: HashMap<String, (Stream, usize)>,
    plan: Option<String>,
    window: Option<u64>,
    /// Each MCP server's name, state and, for one that failed to start, Codex's reason.
    servers: Vec<(String, String, Option<String>)>,
    todos: u64,
    state: &'static str,
}

impl Shim {
    pub fn new(setup: Setup) -> Self {
        let mode = setup.mode;
        let (model, effort) = (setup.model.clone(), setup.effort.clone());
        Self {
            setup,
            next: 1,
            calls: HashMap::new(),
            init: None,
            models: None,
            ready: false,
            turns_due: false,
            history: Vec::new(),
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
            changes: HashMap::new(),
            streams: HashMap::new(),
            plan: None,
            window: None,
            servers: Vec::new(),
            todos: 0,
            state: "idle",
        }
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
                vec![Self::reply_core(&request, json!({ "cancelled": cancelled }))]
            }
            "file_suggestions" => {
                let query = body.get("query").and_then(Value::as_str).unwrap_or_default().to_string();
                let params = json!({ "query": query, "roots": [self.setup.cwd], "cancellationToken": null });
                vec![self.rpc("fuzzyFileSearch", params, Call::Answer { request, how: Reply::Files })]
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
        let text = texts.join("\n");
        if !text.is_empty() {
            input.insert(0, json!({ "type": "text", "text": text, "text_elements": [] }));
        }
        let about = plain(&texts.iter().filter(|text| !text.starts_with("<bash-input>") && !text.starts_with("<bash-stdout>")).cloned().collect::<Vec<_>>().join("\n"));
        let message = Message { uuid, input, text, title: about.as_deref().and_then(message_title), about, quiet: false };
        let priority = frame.get("priority").and_then(Value::as_str).unwrap_or("next");
        let mut out = Vec::new();
        if self.turn.is_some() || self.starting {
            if priority == "later" {
                self.later.push_back(message);
            } else if let (Some(thread), Some(turn), false) = (self.thread.clone(), self.turn.clone(), self.starting) {
                let params = json!({ "threadId": thread, "expectedTurnId": turn, "input": message.input });
                out.push(self.rpc("turn/steer", params, Call::Steer { messages: vec![message] }));
            } else {
                self.waiting.push(message);
            }
            return out;
        }
        if blocks.len() == 1 && message.input.len() == 1 {
            if let Some(command) = self.command(&message) {
                return command;
            }
        }
        self.start(vec![message], &mut out);
        out
    }

    /// `/compact` and `/review [what]`, typed alone: Codex runs them itself.
    fn command(&mut self, message: &Message) -> Option<Vec<Out>> {
        let thread = self.thread.clone()?;
        let line = message.text.trim();
        let (name, rest) = line.strip_prefix('/')?.split_once(char::is_whitespace).map_or((line.trim_start_matches('/'), ""), |(name, rest)| (name, rest.trim()));
        let request = match name {
            "compact" if rest.is_empty() => self.rpc("thread/compact/start", json!({ "threadId": thread }), Call::Ignore),
            "review" => {
                let target = if rest.is_empty() { json!({ "type": "uncommittedChanges" }) } else { json!({ "type": "custom", "instructions": rest }) };
                self.rpc("review/start", json!({ "threadId": thread, "target": target, "delivery": "inline" }), Call::Ignore)
            }
            _ => return None,
        };
        self.starting = true;
        Some(vec![request, replay(message)])
    }

    /// A turn with `messages`, and what it runs with as it changed since the last.
    fn start(&mut self, messages: Vec<Message>, out: &mut Vec<Out>) {
        let Some(thread) = self.thread.clone() else {
            return;
        };
        let input: Vec<Value> = messages.iter().flat_map(|message| message.input.clone()).collect();
        let mut params = json!({ "threadId": thread, "input": input });
        let mut now = self.applied.clone();
        let model = self.model.clone().or_else(|| self.applied.model.clone());
        if self.model.is_some() && self.model != self.applied.model {
            params["model"] = json!(self.model);
            now.model = self.model.clone();
        }
        if self.effort != self.applied.effort && (self.effort.is_some() || self.applied.effort.is_some()) {
            params["effort"] = json!(self.effort);
            now.effort = self.effort.clone();
        }
        let approval = self.mode.approval().to_string();
        if self.applied.approval.as_deref() != Some(approval.as_str()) {
            params["approvalPolicy"] = json!(approval);
            now.approval = Some(approval);
        }
        let writes = self.mode.writes();
        if self.applied.writes != Some(writes) {
            params["sandboxPolicy"] = if writes { self.workspace.clone().unwrap_or_else(workspace_write) } else { json!({ "type": "readOnly", "networkAccess": false }) };
            now.writes = Some(writes);
        }
        let plan = self.mode == CodexChatMode::Plan;
        if plan != self.applied.plan || (plan && (now.model != self.applied.model || now.effort != self.applied.effort)) {
            if let Some(model) = model {
                params["collaborationMode"] = json!({ "mode": if plan { "plan" } else { "default" }, "settings": { "model": model, "reasoning_effort": self.effort, "developer_instructions": null } });
                now.plan = plan;
            }
        }
        self.applied = now;
        self.starting = true;
        self.plan = None;
        out.push(self.rpc("turn/start", params, Call::Start { messages }));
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
            Card::Question { rpc, ids } => {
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
            Card::Elicitation { rpc } => {
                let action = body.get("action").and_then(Value::as_str).filter(|_| ok).unwrap_or("cancel");
                let content = body.get("content").cloned().filter(|_| action == "accept").unwrap_or(Value::Null);
                out.push(Out::Codex(json!({ "id": rpc, "result": { "action": action, "content": content, "_meta": null } })));
            }
            Card::Permissions { rpc, permissions } => {
                let granted = if allow { permissions } else { json!({}) };
                out.push(Out::Codex(json!({ "id": rpc, "result": { "permissions": granted, "scope": "turn" } })));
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
                } else if let Some(words) = body.get("message").and_then(Value::as_str).map(str::trim).filter(|words| !words.is_empty() && !stop) {
                    let message = Message::text(new_uuid(), words, false);
                    out.push(replay(&message));
                    self.start(vec![message], &mut out);
                } else {
                    self.set_state("idle", &mut out);
                }
                return out;
            }
        }
        self.cards_settled(&mut out);
        out
    }

    /// No card left open: the turn under way runs on, and with none (an MCP server's form that
    /// came between turns) nothing waits any more.
    fn cards_settled(&mut self, out: &mut Vec<Out>) {
        if !self.cards.is_empty() {
            return;
        }
        if self.turn.is_some() {
            self.set_state("running", out);
        } else if !self.starting {
            self.set_state("idle", out);
        }
    }

    /* ---------- from Codex ---------- */

    /// A line Codex wrote: a reply to one of the shim's requests, a request of its own, or what it
    /// tells.
    pub fn heard_codex(&mut self, line: Value) -> Vec<Out> {
        let method = line.get("method").and_then(Value::as_str).map(str::to_string);
        let params = line.get("params").cloned().unwrap_or(Value::Null);
        // The title's thread is no part of the chat: its turn, items and words go nowhere.
        let apart = params.get("threadId").and_then(Value::as_str).is_some_and(|thread| self.apart.contains(thread));
        match (method, line.get("id").cloned()) {
            (Some(_), Some(id)) if apart => vec![Out::Codex(json!({ "id": id, "error": { "code": -32601, "message": "Pitwall serves no such request" } }))],
            (Some(method), None) if apart => self.title_heard(&method, &params),
            (Some(method), Some(id)) => self.request(&method, id, params),
            (Some(method), None) => self.notification(&method, params),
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

    fn replied(&mut self, call: Call, result: Value) -> Vec<Out> {
        let mut out = Vec::new();
        match call {
            Call::Initialize => {
                // `pitwall/0.174.0 (Mac OS …)`: the version Codex runs as.
                self.version = result.get("userAgent").and_then(Value::as_str).and_then(|agent| agent.split_whitespace().next()).and_then(|first| first.split_once('/')).map(|(_, version)| version.to_string());
                out.push(Out::Codex(json!({ "method": "initialized" })));
                out.push(self.rpc("model/list", json!({ "includeHidden": false }), Call::Models));
                let opening = self.setup.opening.clone();
                let mut params = json!({ "cwd": self.setup.cwd, "approvalPolicy": self.mode.approval(), "sandbox": if self.mode.writes() { "workspace-write" } else { "read-only" } });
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
                out.push(self.rpc(method, params, Call::Thread));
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
                self.turns_due = false;
                self.finish(&mut out);
            }
            Call::Start { messages } => {
                self.starting = false;
                if let Some(turn) = result.pointer("/turn/id").and_then(Value::as_str) {
                    self.turn = Some(turn.to_string());
                }
                out.extend(messages.iter().filter(|message| !message.quiet).map(replay));
                self.note_title(&messages, &mut out);
                if !self.stop_due(&mut out) {
                    self.flush(&mut out);
                }
            }
            Call::Steer { messages } => {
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
            Call::Ignore | Call::Quiet => {}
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

    /// What waits on time: a title asked for longer than Codex's terminal waits for one.
    pub fn tick(&mut self) -> Vec<Out> {
        let mut out = Vec::new();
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
            Call::Initialize | Call::Thread => {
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
            Call::Start { messages } => {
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
            Call::Quiet => {}
            Call::Ignore => {
                self.starting = false;
                self.stop_answered(&mut out);
                out.push(Out::Core(json!({ "type": "pitwall", "kind": "error", "reason": "codex", "text": text })));
                // What was sent behind the command goes on without it.
                self.flush(&mut out);
            }
        }
        out
    }

    /// The core's `initialize` is answered once the thread and the models are known: with what
    /// the window reads of a Claude process's (`ChatInfo::of_initialize`), the thread's past
    /// before it and its `init` after.
    fn finish(&mut self, out: &mut Vec<Out>) {
        if !self.ready || self.models.is_none() || self.turns_due {
            return;
        }
        let Some(request) = self.init.take() else {
            return;
        };
        if !self.history.is_empty() {
            out.push(Out::Core(json!({ "type": "pitwall", "kind": "history", "frames": std::mem::take(&mut self.history) })));
        }
        let models: Vec<Value> = self.models.iter().flatten().filter(|model| model.get("hidden").and_then(Value::as_bool) != Some(true)).filter_map(model_info).collect();
        let commands: Vec<Value> = COMMANDS.iter().map(|(name, description)| json!({ "name": name, "description": description, "builtin": true })).collect();
        out.push(Self::reply_core(
            &request,
            json!({ "claude_code_version": self.version, "commands": commands, "agents": [], "models": models, "current_permission_mode": self.mode.word(), "capabilities": ["codex"] }),
        ));
        let model = self.model.clone().or_else(|| self.applied.model.clone());
        out.push(self.system("init", json!({ "model": model, "permissionMode": self.mode.word(), "cwd": self.setup.cwd, "tools": [], "mcp_servers": [] })));
        if let Some(title) = self.title.clone() {
            out.push(self.system("session_title_changed", json!({ "title": title })));
        }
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
    /// goes into a turn being stopped: it waits for that turn's end.
    fn flush(&mut self, out: &mut Vec<Out>) {
        if self.starting || (self.stopping && self.turn.is_some()) {
            return;
        }
        let waiting = std::mem::take(&mut self.waiting);
        match (self.thread.clone(), self.turn.clone()) {
            (Some(thread), Some(turn)) if !waiting.is_empty() => {
                let input: Vec<Value> = waiting.iter().flat_map(|message| message.input.clone()).collect();
                out.push(self.rpc("turn/steer", json!({ "threadId": thread, "expectedTurnId": turn, "input": input }), Call::Steer { messages: waiting }));
            }
            (_, None) => {
                let mut next = waiting;
                next.extend(self.later.drain(..));
                if !next.is_empty() {
                    self.start(next, out);
                }
            }
            _ => {}
        }
    }

    fn request(&mut self, method: &str, id: Value, params: Value) -> Vec<Out> {
        let card = format!("codex-{}", match &id {
            Value::String(id) => id.clone(),
            other => other.to_string(),
        });
        let mut out = Vec::new();
        let request = match method {
            "item/commandExecution/requestApproval" => {
                let decisions = params.get("availableDecisions").and_then(Value::as_array).cloned().unwrap_or_default();
                let amendment = decisions.iter().find_map(|decision| decision.pointer("/acceptWithExecpolicyAmendment/execpolicy_amendment").cloned()).or_else(|| params.get("proposedExecpolicyAmendment").cloned().filter(|_| decisions.is_empty()));
                let session = decisions.is_empty() || decisions.iter().any(|decision| decision.as_str() == Some("acceptForSession"));
                let mut request = json!({ "subtype": "can_use_tool", "tool_name": "Bash", "input": { "command": command_of(&params) }, "tool_use_id": params.get("itemId") });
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
                let changes = self.changes.get(item).cloned().unwrap_or_else(|| json!([]));
                let mut request = json!({ "subtype": "can_use_tool", "tool_name": "ApplyPatch", "input": { "changes": changes }, "tool_use_id": item, "permission_suggestions": [{ "type": "addRules", "behavior": "allow", "rules": [{ "toolName": "Edit" }], "destination": "session" }], "places": ["session"] });
                if let Some(reason) = params.get("reason").and_then(Value::as_str) {
                    request["decision_reason"] = json!(reason);
                }
                self.cards.insert(card.clone(), Card::Patch { rpc: id, session: true });
                request
            }
            "item/tool/requestUserInput" => {
                let mut ids = Vec::new();
                let questions: Vec<Value> = params
                    .get("questions")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .map(|question| {
                        let text = question.get("question").and_then(Value::as_str).unwrap_or_default().to_string();
                        ids.push((text.clone(), question.get("id").and_then(Value::as_str).unwrap_or_default().to_string()));
                        let options: Vec<Value> = question.get("options").and_then(Value::as_array).into_iter().flatten().map(|option| json!({ "label": option.get("label"), "description": option.get("description") })).collect();
                        json!({ "question": text, "header": question.get("header"), "options": options, "multiSelect": false })
                    })
                    .collect();
                self.cards.insert(card.clone(), Card::Question { rpc: id, ids });
                json!({ "subtype": "can_use_tool", "tool_name": "AskUserQuestion", "input": { "questions": questions }, "tool_use_id": params.get("itemId") })
            }
            "mcpServer/elicitation/request" => {
                let server = params.get("serverName").cloned().unwrap_or(Value::Null);
                let message = params.get("message").cloned().unwrap_or(Value::Null);
                let request = match params.get("mode").and_then(Value::as_str) {
                    Some("url") => json!({ "subtype": "elicitation", "mcp_server_name": server, "message": message, "mode": "url", "url": params.get("url") }),
                    Some("form" | "openai/form" | "openaiForm") => json!({ "subtype": "elicitation", "mcp_server_name": server, "message": message, "mode": "form", "requested_schema": params.get("requestedSchema") }),
                    _ => return vec![Out::Codex(json!({ "id": id, "result": { "action": "decline", "content": null, "_meta": null } }))],
                };
                self.cards.insert(card.clone(), Card::Elicitation { rpc: id });
                request
            }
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
        out.push(Out::Core(json!({ "type": "control_request", "request_id": card, "request": request })));
        self.set_state("requires_action", &mut out);
        out
    }

    fn notification(&mut self, method: &str, params: Value) -> Vec<Out> {
        let mut out = Vec::new();
        match method {
            "turn/started" => {
                self.starting = false;
                self.turn = params.pointer("/turn/id").and_then(Value::as_str).map(str::to_string);
                self.set_state("running", &mut out);
                if !self.stop_due(&mut out) {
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
                let id = params.get("requestId").map(|id| match id {
                    Value::String(id) => id.clone(),
                    other => other.to_string(),
                });
                if let Some(card) = id.map(|id| format!("codex-{id}")).filter(|card| self.cards.contains_key(card)) {
                    self.cards.remove(&card);
                    out.push(Out::Core(json!({ "type": "control_cancel_request", "request_id": card })));
                    self.cards_settled(&mut out);
                }
            }
            _ => {}
        }
        out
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
        for (card, was) in std::mem::take(&mut self.cards) {
            out.push(Out::Core(json!({ "type": "control_cancel_request", "request_id": card })));
            // A plan set aside for another turn: its row no longer waits, nor says it was approved.
            if let Card::Plan { turn } = was {
                out.push(Out::Core(tool_result(&turn, &card, "", true, Value::Null)));
            }
        }
        self.changes.clear();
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
        self.set_state("idle", out);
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
            "fileChange" => {
                if let Some(changes) = item.get("changes") {
                    self.changes.insert(id.clone(), changes.clone());
                }
                out.extend(tool_uses(item, &turn).into_iter().map(Out::Core));
            }
            _ => out.extend(tool_uses(item, &turn).into_iter().map(Out::Core)),
        }
    }

    fn item_completed(&mut self, item: &Value, turn: &str, out: &mut Vec<Out>) {
        let id = item.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
        let kind = item.get("type").and_then(Value::as_str).unwrap_or_default();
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
            "contextCompaction" => out.push(self.system("compact_boundary", json!({ "compact_metadata": { "trigger": "manual" } }))),
            "exitedReviewMode" => {
                if let Some(review) = item.get("review").and_then(Value::as_str).filter(|review| !review.trim().is_empty()) {
                    out.push(Out::Core(json!({ "type": "assistant", "uuid": turn, "message": { "id": id, "role": "assistant", "content": [{ "type": "text", "text": review }] }, "parent_tool_use_id": null })));
                }
            }
            _ => {
                if kind == "fileChange" {
                    self.changes.remove(&id);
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

/// What a command item ran, as it reads: Codex's own words for it when it parsed one command,
/// else the line it ran.
fn command_of(item: &Value) -> String {
    let actions = item.get("commandActions").and_then(Value::as_array);
    match actions.map(Vec::as_slice) {
        Some([one]) => one.get("command").and_then(Value::as_str).map(str::to_string),
        _ => None,
    }
    .or_else(|| item.get("command").and_then(Value::as_str).map(str::to_string))
    .unwrap_or_default()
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
/// file, an MCP tool `mcp__server__tool`, a subagent an `Agent`, a search a `WebSearch`, a picture
/// looked at a `Read`.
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
        "webSearch" => vec![tool_use(turn, id, "WebSearch", json!({ "query": text("query") }))],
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
        "webSearch" | "imageView" => vec![tool_result(turn, id, "", false, Value::Null)],
        _ => Vec::new(),
    }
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
/// (pictures counted, not carried), what the agent said and the calls it made, its thinking left
/// out.
fn past_turn(turn: &Value) -> Vec<Value> {
    let id = turn.get("id").cloned().unwrap_or(Value::Null);
    let mut frames = Vec::new();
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
                        Some("image" | "localImage") => Some(json!({ "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": null }, "omitted": true })),
                        _ => None,
                    })
                    .collect();
                if !content.is_empty() {
                    frames.push(json!({ "type": "user", "uuid": new_uuid(), "message": { "role": "user", "content": content }, "parent_tool_use_id": null }));
                }
            }
            "agentMessage" => frames.extend(said(item, &id)),
            // The plan's row, as the turn showed it (`turn_over`).
            "plan" => {
                if let Some(plan) = item.get("text").and_then(Value::as_str).filter(|plan| !plan.trim().is_empty()) {
                    let call = format!("codex-plan-{}", item.get("id").and_then(Value::as_str).unwrap_or_default());
                    frames.push(tool_use(&id, &call, "ExitPlanMode", json!({ "plan": plan })));
                }
            }
            "contextCompaction" => frames.push(json!({ "type": "system", "subtype": "compact_boundary", "compact_metadata": { "trigger": "auto" } })),
            _ => {
                frames.extend(tool_uses(item, &id));
                frames.extend(tool_results(item, &id));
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

/* ---------- the process ---------- */

/// What a Codex chat's process is started with.
pub struct Spawn {
    /// The `codex` program (`process::terminal_program`).
    pub program: PathBuf,
    /// A Codex account's home (`CODEX_HOME`); none: the main one, given no variable.
    pub home: Option<PathBuf>,
    pub setup: Setup,
}

/// A Codex chat's process with the shim between it and the core: the core writes to `input` and
/// reads `output` as it does a `claude`'s pipes.
pub struct Spawned {
    pub child: Child,
    pub input: Box<dyn Write + Send>,
    pub output: Box<dyn Read + Send>,
    pub stderr: Box<dyn Read + Send>,
}

/// The command a Codex chat runs, not started: `codex app-server` in the project's folder, with
/// the terminal's environment, Claude's and Codex's session variables and npm's taken out, never
/// `CLAUDE_CONFIG_DIR`, and `CODEX_HOME` for an account that isn't the main one (whose home is the
/// one Pitwall follows, the app's own `CODEX_HOME` or `~/.codex`, left as it is).
pub fn command(program: &Path, cwd: &str, home: Option<&Path>) -> Command {
    let mut command = crate::process::terminal_command(program, &[]);
    command.arg("app-server").current_dir(cwd);
    prepare(&mut command, home);
    command
}

/// A Codex chat's environment over what `command` would have (`command`'s rules), and its pipes.
fn prepare(command: &mut Command, home: Option<&Path>) {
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

/// Starts `codex app-server` (a process group of its own; a job on Windows) and the shim between
/// it and the core.
pub fn spawn(spawn: Spawn) -> std::io::Result<Spawned> {
    let mut child = crate::process::spawn_contained(&mut command(&spawn.program, &spawn.setup.cwd, spawn.home.as_deref()))?;
    let (Some(stdin), Some(stdout), Some(stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take()) else {
        crate::process::kill_tree(child.id(), true);
        let _ = child.wait();
        return Err(std::io::Error::other("no pipes"));
    };
    let (core_reads, shim_writes) = std::io::pipe()?;
    let (shim_reads, core_writes) = std::io::pipe()?;
    run(Shim::new(spawn.setup), stdin, stdout, shim_reads, shim_writes);
    Ok(Spawned { child, input: Box::new(core_writes), output: Box::new(core_reads), stderr: Box::new(stderr) })
}

/// The shim and where its lines go, under one lock: what one side says is in order with the
/// other's.
struct Wired {
    shim: Shim,
    codex: Option<mpsc::Sender<Value>>,
    core: Option<mpsc::Sender<Value>>,
}

impl Wired {
    fn send(&mut self, out: Vec<Out>) {
        for line in out {
            match line {
                Out::Codex(line) => {
                    if let Some(codex) = &self.codex {
                        let _ = codex.send(line);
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
}

/// One writer of NDJSON: each line and its break, in the order sent; the pipe closes with the
/// channel.
fn writer(mut sink: impl Write + Send + 'static, lines: mpsc::Receiver<Value>) {
    thread::spawn(move || {
        for line in lines {
            let mut text = line.to_string();
            text.push('\n');
            if sink.write_all(text.as_bytes()).and_then(|()| sink.flush()).is_err() {
                break;
            }
        }
    });
}

fn lock(wired: &Mutex<Wired>) -> std::sync::MutexGuard<'_, Wired> {
    wired.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The four threads: Codex's writer and the core's, and a reader each way, and a fifth that tells
/// the shim the time (`Shim::tick`) until Codex's side is closed. The core closing its side closes
/// Codex's stdin (Codex ends at its end); Codex's stdout ending closes the core's.
fn run(shim: Shim, codex_in: impl Write + Send + 'static, codex_out: impl Read + Send + 'static, core_in: impl Read + Send + 'static, core_out: impl Write + Send + 'static) {
    let (to_codex, codex_lines) = mpsc::channel();
    let (to_core, core_lines) = mpsc::channel();
    writer(codex_in, codex_lines);
    writer(core_out, core_lines);
    let wired = Arc::new(Mutex::new(Wired { shim, codex: Some(to_codex), core: Some(to_core) }));
    {
        let wired = Arc::clone(&wired);
        thread::spawn(move || loop {
            thread::sleep(TICK);
            let mut wired = lock(&wired);
            if wired.codex.is_none() {
                break;
            }
            let out = wired.shim.tick();
            wired.send(out);
        });
    }
    {
        let wired = Arc::clone(&wired);
        thread::spawn(move || {
            reader::read(core_in, reader::LINE_CAP, |frame| {
                let mut wired = lock(&wired);
                let out = wired.shim.heard_core(frame);
                wired.send(out);
                true
            });
            lock(&wired).codex = None;
        });
    }
    thread::spawn(move || {
        let end = reader::read(codex_out, reader::LINE_CAP, |line| {
            let mut wired = lock(&wired);
            let out = wired.shim.heard_codex(line);
            wired.send(out);
            true
        });
        let mut wired = lock(&wired);
        if end != End::Eof {
            let text = if end == End::TooLong { t!("chatCore.error.lineTooLong") } else { t!("chatCore.error.wire") };
            wired.send(vec![Out::Core(json!({ "type": "pitwall", "kind": "error", "reason": "wire", "text": text }))]);
        }
        wired.core = None;
        wired.codex = None;
    });
}

/// The `codex` a chat runs, on the terminal's `PATH`.
pub fn program() -> Option<PathBuf> {
    crate::process::terminal_program("codex")
}

#[cfg(test)]
mod tests;
