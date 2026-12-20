//! Chat tabs (docs/SOHBET.md, chatbuild/CONTRACT.md): the user's `claude` run with no terminal,
//! over stream-json both ways (`crate::chat`), drawn by the window instead of xterm. A chat is a
//! `TerminalView` of kind `chat` among the project's tabs, with a terminal id from the same
//! counter, so panes, layout, rename and close treat it as any tab; its Claude's pid stands where
//! a terminal's shell does (`terminal_shells`, `record_pids`, `terminal_pids`,
//! `agent_may_run_in`), so its session is followed, named, counted and told of as any Pitwall
//! Claude session, its own state given to the watch over what the hook and the log say
//! (`chat_truths`).
//!
//! What the process says is held for its tab in memory only (`Shared::frames`, bounded) and sent
//! to the main window as `chat` events batched per 16 ms: never written down, logged, in a
//! snapshot, a record or a backup. The quit's and the update's records name a chat by its session
//! id, its name and its account (`kind: chat`), no frame of it.
//!
//! A chat nothing has happened in for `REST_AFTER` sleeps (`Rest`): its process is ended and the
//! tab stays as it was, idle, with everything it held. Whatever needs the process starts it again
//! on the chat's session (`chat_wake`), and nothing tells of either: no `chat-exit`, no state, and
//! to the rest of the core its session runs on, idle (`chats_asleep`, `chat_truths`).

use std::io::Read;
use std::sync::mpsc;
use std::sync::Condvar;
use std::sync::OnceLock;

use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};

use super::board::tab_name;
use super::hold;
use super::reveal::{Liveness, Opened};
use super::terminal::Launch;
use super::*;
use crate::chat::control::{self, ChatAnswer, ChatControl, Known};
use crate::chat::reader::{self, End};
use crate::chat::wire::{self, ChatInfo, ChatOutgoing, ShellCarry};
use crate::chat::{history, meta, process as cli, ChatExitReason, ChatState, ChatView};
use crate::claude::TurnKind;
use crate::start::{chat_args, is_uuid, new_uuid, worktree_name, ChatMode, ChatSession, ChatStart, CodexChatMode, CodexChatStart, CodexMode, CodexStart, Mode, Start};

/// A chat tab's kind (`TerminalView::kind`).
pub(super) const CHAT: &str = "chat";
/// What `open_chat` fails with when the project's first chat wasn't allowed yet: the window asks
/// (`chat_trust`) and opens again.
pub(super) const UNTRUSTED: &str = "untrusted";
/// What it fails with when the session runs elsewhere (a terminal, VS Code): one writer per log.
pub(super) const ELSEWHERE: &str = "elsewhere";

/// The most a tab holds of what its process said, for a window that comes back (`chat_buffer`):
/// in bytes of the frames' JSON text, which is what they take there (`Held::frame`).
const BUFFER_BYTES: usize = 16 * 1024 * 1024;
const BUFFER_FRAMES: usize = 5_000;
/// How long frames gather before they go to the window as one event.
const BATCH: Duration = Duration::from_millis(16);
/// How long a request of the core's waits for its reply; a later one is ignored.
const REPLY_WAIT: Duration = Duration::from_secs(60);
/// How long a chat's start waits for the radio's skills to load (`chat_skills`) before its
/// messages go without them.
const PLUGIN_WAIT: Duration = Duration::from_secs(5);
/// Each step of the close ladder: after the end of stdin, after SIGTERM.
const EXIT_WAIT: Duration = Duration::from_secs(5);
/// What the holder's `Kill` takes besides its grace: the hang-up's moment before `SIGTERM`, and
/// the wait after `SIGKILL`.
const KILL_SLACK: Duration = Duration::from_secs(3);
/// How long what still runs at a quit's end is given between `SIGTERM` and `SIGKILL`.
const QUIT_GRACE: Duration = Duration::from_millis(600);
/// How long the end of a chat's process waits for what it wrote last to be read.
const READ_WAIT: Duration = Duration::from_secs(2);
/// After how many lines read a checkpoint is written (`Core::chat_checkpoint`): the holder then
/// drops its log of them.
const CHECKPOINT_EVERY: u64 = 256;
/// The messages queued behind a turn a checkpoint keeps at most (`Shared::queued`).
const QUEUED_KEEP: usize = 16;
/// How long a quit waits for a Codex chat's checkpoint, which the shim makes.
const CHECKPOINT_WAIT: Duration = Duration::from_secs(1);
/// How long a quit waits for its chats to end by themselves before they are stopped.
const QUIT_WAIT: Duration = Duration::from_secs(2);
/// The end of stderr kept in memory, and the part of it the window is told of an error with.
const STDERR_KEEP: usize = 64 * 1024;
const STDERR_TOLD: usize = 4 * 1024;
/// What a `!` line's output carries to Claude: its last lines, in bytes at most.
const SHELL_LINES: usize = 200;
const SHELL_BYTES: usize = 16 * 1024;
/// The most `!` runs waiting to go with the next message.
const CARRY_MAX: usize = 10;
/// The longest `!` line.
const SHELL_LINE_MAX: usize = 10_000;
/// How long nothing happens in a chat before its process is let go (`Rest`), and how often that
/// is looked at.
const REST_AFTER: Duration = Duration::from_secs(15 * 60);
const REST_CHECK: Duration = Duration::from_secs(60);
/// The tools that have the CLI start a turn by itself later (a `/loop`, a schedule) or tie it to
/// another session that may write to it (`SendMessage`, `ListAgents`): a chat that called one
/// never sleeps, since only its process knows when, and a message to a process let go is lost.
const WAKERS: [&str; 4] = ["ScheduleWakeup", "CronCreate", "SendMessage", "ListAgents"];
/// What the core answers a request of the CLI's it serves nothing for.
const UNSERVED: &str = "Pitwall serves no such request";
/// The most of a message the CLI is given to name its session from: Claude Code reads no more
/// of one.
const TITLE_FROM: usize = 2_000;

/// A chat tab's process and what it said.
pub(super) struct ChatTab {
    id: u64,
    path: String,
    /// The account it runs with, its id and folder; none: the main one. Another one takes its
    /// place when the session moves (`chat_move`).
    account: Mutex<Option<(String, PathBuf)>>,
    /// The agent it talks to: Claude Code's CLI, or Codex's app server through
    /// `crate::chat::codex::Shim`, which speaks the CLI's frames to the core.
    agent: Agent,
    start: ChatStart,
    /// A Codex chat's model, mode and effort as it was opened (`agent` Codex).
    codex: CodexChatStart,
    /// The session it was opened on: a fork's stays one until its copy has a log.
    origin: ChatSession,
    /// The worktree Pitwall named for it (O12).
    worktree: Option<String>,
    program: PathBuf,
    /// When it may sleep.
    nap: Nap,
    shared: Mutex<Shared>,
    /// Told whenever its process ends.
    changed: Condvar,
    /// To the thread that sends its frames to the window.
    out: mpsc::Sender<Out>,
    /// Where the earlier turns of a Claude chat's session are in its log, before those it was
    /// given first: the window asks for them a page at a time (`chat_older`).
    older: OnceLock<history::Older>,
    /// Delta's own chat (`core/assistant.rs`): started with its instructions, its own line to the
    /// radio (`--mcp --pilot`) and its skills, and held apart from the terminal panel.
    pilot: bool,
}

/// How long a chat is left alone before it sleeps, and how often it is looked at.
#[derive(Debug, Clone, Copy)]
struct Nap {
    after: Duration,
    check: Duration,
}

/// `REST_AFTER` and `REST_CHECK`; in a test, what it set.
fn nap() -> Nap {
    #[cfg(test)]
    if let Some(nap) = tests::NAP.with(|nap| *nap.borrow()) {
        return Nap { after: nap.0, check: nap.1 };
    }
    Nap { after: REST_AFTER, check: REST_CHECK }
}

/// Whether a chat's process is let go while nothing needs it. The tab shows none of it: asleep it
/// stands idle, as it did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rest {
    /// Its process is its own business: running, starting or exited.
    Awake,
    /// Its process is being ended for a sleep; what is sent meanwhile is held.
    Falling,
    /// It has no process, and starts one when something needs it.
    Asleep,
    /// Its process is starting again, the messages held until it is ready.
    Waking,
}

/// How a chat stands as its session moves to another account (`chat_move`): asleep, it only takes
/// the account; exited, it starts again with it; at rest with a process, it falls asleep and wakes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Moving {
    Asleep,
    Exited,
    Running,
}

/// What stands for the process of chat tab `id` while it sleeps, falls asleep or wakes, where a
/// pid is asked for (`chat_shells`, `chats_asleep`): no process's pid, and never signalled.
pub(super) fn resting_pid(id: u64) -> u32 {
    u32::MAX - (id & 0x3fff_ffff) as u32
}

/// What goes to the window, in order.
enum Out {
    Frame(u64, Value),
    /// The tab is shown now (`set_tabs_shown`): the frames held for it go at once.
    Shown,
    Exit { code: Option<i32>, reason: ChatExitReason, stderr: Option<String> },
}

/// A frame held for `chat_buffer`.
struct Held {
    n: u64,
    /// As JSON text: what it weighs is what it takes. Held as a `Value` it took two to four times
    /// its text (a node, a key and a map entry for every field), and five chats a long day held
    /// about 180 MB that way.
    frame: Box<RawValue>,
    weight: usize,
    /// A tool's output: the first to go when the buffer is full.
    tool: bool,
    /// A partial message's, by its thread and message (`stream_of`): they go once its stream
    /// ended, as its `assistant` frames hold it whole.
    stream: Option<String>,
    /// The session's earlier turns: the last to go.
    history: bool,
}

/// A request of the CLI's a card answers, and when it came.
struct Pending {
    id: String,
    request: Value,
    at: u64,
}

/// A message of the user's held until the process answered `initialize`: its line, and what is
/// handed back should it never go (its text, the `!` runs it carried).
struct Waiting {
    uuid: String,
    line: String,
    text: String,
    carry: Vec<ShellCarry>,
}

struct Shared {
    seq: u64,
    frames: VecDeque<Held>,
    weight: usize,
    state: ChatState,
    /// When `state` began.
    since: u64,
    /// When the turn under way began.
    turn_began: u64,
    /// When the last turn ended by itself; none while one runs or after an interrupt.
    finished: Option<u64>,
    /// The user stopped the turn (`chat_interrupt`): its end is no finished turn.
    interrupted: bool,
    info: Option<ChatInfo>,
    pending: Vec<Pending>,
    /// The core's own requests waiting for their replies.
    replies: HashMap<String, mpsc::Sender<Result<Value, String>>>,
    /// The lines to the process's stdin; none: its stdin is closed.
    writer: Option<mpsc::Sender<String>>,
    pid: Option<u32>,
    /// The process it fell asleep from, whose entry Claude Code may still list a moment after it
    /// ended (`chats_asleep`).
    slept_pid: Option<u32>,
    /// The holder that runs the process (`core/hold.rs`): its end goes through it.
    hold: Option<Arc<hold::Held>>,
    /// Which process of the tab it is (`chat_restart` starts another).
    generation: u64,
    /// A process runs and wasn't reaped yet.
    running: bool,
    /// It answered `initialize`: messages go to it, not into `held`.
    ready: bool,
    held: Vec<Waiting>,
    /// It is being ended: its end is no failure.
    closing: bool,
    /// What it wrote couldn't be read.
    wire_lost: bool,
    /// The tab was closed: it goes once its process has.
    gone: bool,
    session: String,
    /// A message went to the process (not only held): its session has a log, or will have once
    /// the process read it, and a record names it.
    sent: bool,
    /// The conversation was reset (`/clear`): the next session id the process names is the
    /// tab's.
    reset: bool,
    /// The message each thread streams now (`stream_of`).
    streams: HashMap<String, String>,
    title: Option<String>,
    /// The text of the last message sent, until its turn began: what an untitled session is
    /// named from (`chat_name`).
    title_from: Option<String>,
    /// The CLI was asked for a title and hasn't answered.
    naming: bool,
    /// The messages a dry run of `rewind_files` was asked for.
    dry_runs: HashSet<String>,
    /// A Claude chat's messages sent while a turn was under way that the CLI hasn't taken in yet
    /// (no echo of it, no `command_lifecycle` past `queued`), by uuid, as the buffer holds each
    /// (`echoed`): a chat taken back shows them queued again (`Kept::queued`), as the window did.
    /// A Codex chat's shim gives back its own.
    queued: Vec<(String, Value)>,
    /// The `!` runs going, by run id: their process groups.
    shells: HashMap<String, u32>,
    carry: Vec<ShellCarry>,
    rest: Rest,
    /// While it falls asleep: something asked for its process, which starts again at once.
    roused: bool,
    /// Its process was started by a wake (`start_chat`), not by the user's word.
    woken: bool,
    /// When anything last happened in it: a frame, a request of the core's.
    active: Instant,
    /// The tasks the CLI says run in the background (`background_tasks_changed`).
    background: HashSet<String>,
    /// Its process holds what no start brings back (a rule allowed for the session, a folder
    /// added, an MCP server switched, a wakeup it set itself): it never sleeps.
    pinned: bool,
    /// Kept awake at a session's word over the radio (`tab_keep_awake`): it doesn't sleep until
    /// it is let sleep again the same way, or closed. In memory only.
    awake: bool,
    /// The lasting controls the process took, the latest of each kind: a process that wakes is
    /// asked them again.
    kept: Vec<ChatControl>,
    /// Remote Control, while it is on (`ChatControl::RemoteControl`): the session's address on
    /// claude.ai as the CLI gave it, in memory only (never written down or logged, given to the
    /// window alone). A chat with it on never sleeps: its sleep would end the link.
    remote: Option<String>,
    /// How the bridge last stood (`system/bridge_state`, `bridge_word`), while one runs.
    bridge: Option<&'static str>,
    /// The last line of the holder's log whose frames the tab took (`Kept`): a checkpoint covers
    /// it.
    covered: u64,
    /// The checkpoints written, and what the last one covered.
    checkpoints: u64,
    checked: u64,
    /// The last of the process's own messages the tab took, by the uuid the session's log keeps it
    /// under: where a chat taken back from its holder reads its earlier turns up to.
    last: Option<String>,
    /// A Codex chat's shim, which makes its checkpoints (`Codex::checkpoint`).
    codex: Option<crate::chat::codex::Codex>,
    /// The fences its writer passed (`Flushed`).
    flushed: Option<Arc<Flushed>>,
}

impl Shared {
    fn new(session: String, sent: bool) -> Self {
        Self {
            seq: 0,
            frames: VecDeque::new(),
            weight: 0,
            state: ChatState::Starting,
            since: now_ms(),
            turn_began: 0,
            finished: None,
            interrupted: false,
            info: None,
            pending: Vec::new(),
            replies: HashMap::new(),
            writer: None,
            pid: None,
            hold: None,
            generation: 0,
            running: false,
            ready: false,
            held: Vec::new(),
            closing: false,
            wire_lost: false,
            gone: false,
            session,
            sent,
            reset: false,
            streams: HashMap::new(),
            title: None,
            title_from: None,
            naming: false,
            dry_runs: HashSet::new(),
            queued: Vec::new(),
            shells: HashMap::new(),
            carry: Vec::new(),
            rest: Rest::Awake,
            roused: false,
            woken: false,
            slept_pid: None,
            active: Instant::now(),
            background: HashSet::new(),
            pinned: false,
            awake: false,
            kept: Vec::new(),
            remote: None,
            bridge: None,
            covered: 0,
            checkpoints: 0,
            checked: 0,
            last: None,
            codex: None,
            flushed: None,
        }
    }

    /// Remote Control as the window shows it: on (its address), and whether the bridge is up.
    fn remote_view(&self) -> Option<ChatRemote> {
        self.remote.as_ref().map(|url| ChatRemote { url: url.clone(), connected: self.bridge == Some("connected") })
    }

    /// Remote Control goes off with the process that held it (`reason`: `ended` when Pitwall ended
    /// it, `exited` when it ended by itself), the bridge that failed (`failed`) or the
    /// organisation that refuses it (`policy`): the window is told why.
    /// Whether it was on.
    fn remote_off(&mut self, tab: &ChatTab, reason: &str) -> bool {
        self.bridge = None;
        if self.remote.take().is_none() {
            return false;
        }
        tab.push(self, own("remote", json!({ "remote": null, "reason": reason })));
        true
    }

    /// It sleeps, or wakes with no process started yet: the tab stands idle with none.
    fn resting(&self) -> bool {
        !self.running && matches!(self.rest, Rest::Asleep | Rest::Waking)
    }

    /// Its session is stood for among the running ones (`chats_asleep`): from the moment it
    /// starts to fall asleep, through its sleep and its wake, and for as long as the process it
    /// woke with runs, which Claude Code lists a moment after it started. So no reading in between
    /// finds the session ended.
    fn stood_for(&self) -> bool {
        !self.gone && (self.rest != Rest::Awake || (self.running && self.woken))
    }

    /// Nothing of it runs, waits or is owed, and nothing happened for `after`: its process may be
    /// let go.
    fn may_rest(&self, after: Duration) -> bool {
        self.rest == Rest::Awake
            && self.running
            && self.ready
            && !self.gone
            && !self.closing
            && !self.wire_lost
            && !self.reset
            && !self.pinned
            && !self.awake
            && self.remote.is_none()
            && self.state == ChatState::Idle
            && self.pending.is_empty()
            && self.replies.is_empty()
            && self.held.is_empty()
            && self.shells.is_empty()
            && self.background.is_empty()
            && self.streams.is_empty()
            && self.active.elapsed() >= after
    }

    /// Writes the user's `message` to the process, or holds it until the process answered
    /// `initialize`; a chat asleep holds it for the process it wakes with. Whether the caller is
    /// to wake it (`chat_rouse`).
    fn send(&mut self, message: Waiting) -> Result<bool, String> {
        match self.rest {
            Rest::Asleep => {
                self.held.push(message);
                self.rest = Rest::Waking;
                return Ok(true);
            }
            Rest::Falling | Rest::Waking => {
                self.held.push(message);
                return Ok(false);
            }
            Rest::Awake => {}
        }
        if !self.running {
            return Err(not_running());
        }
        if !self.ready {
            self.held.push(message);
            return Ok(false);
        }
        self.writer.as_ref().ok_or_else(not_running)?.send(message.line).map_err(|_| not_running())?;
        self.sent = true;
        Ok(false)
    }

    /// Stops the tab's `!` runs: their groups get SIGKILL (their threads tell their ends).
    fn stop_shells(&self) {
        for pid in self.shells.values() {
            process::kill_tree(*pid, true);
        }
    }
}

impl ChatTab {
    /// The account it runs with now (`account`).
    fn account(&self) -> Option<(String, PathBuf)> {
        self.account.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }

    fn lock(&self) -> MutexGuard<'_, Shared> {
        self.shared.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Hands `frame` to the window and holds it for `chat_buffer`, the buffer kept in bounds.
    fn push(&self, shared: &mut Shared, frame: Value) {
        self.push_as(shared, frame, None);
    }

    /// `push`, the window given `live` now and the buffer holding `lighter`, a lighter copy of it,
    /// when there is one. Once a message's stream ended, its partial frames go: its `assistant`
    /// frames hold it whole, and a window that comes in while it streams still gets every word so
    /// far.
    fn push_as(&self, shared: &mut Shared, live: Value, lighter: Option<Value>) {
        shared.seq += 1;
        shared.active = Instant::now();
        let held = lighter.as_ref().unwrap_or(&live);
        let kind = held.get("type").and_then(Value::as_str).unwrap_or_default();
        let tool = kind == "user" && tool_output(held);
        let (stream, ended) = if kind == "stream_event" { stream_of(shared, held) } else { (None, false) };
        let history = kind == "pitwall" && held.get("kind").and_then(Value::as_str) == Some("history");
        // Copied into a block of its own size: the text grows by doubling, and the shrink that ends
        // `to_raw_value` leaves the block as large as it grew (half as much again, measured).
        let frame = serde_json::value::to_raw_value(held).map(|text| RawValue::to_owned(&text));
        let _ = self.out.send(Out::Frame(shared.seq, live));
        let Ok(frame) = frame else {
            return;
        };
        let weight = frame.get().len();
        shared.weight += weight;
        shared.frames.push_back(Held { n: shared.seq, frame, weight, tool, stream: stream.clone(), history });
        if let Some(key) = stream.filter(|_| ended) {
            let mut freed = 0;
            shared.frames.retain(|held| {
                let ours = held.stream.as_ref() == Some(&key);
                if ours {
                    freed += held.weight;
                }
                !ours
            });
            shared.weight -= freed;
        }
        while shared.frames.len() > BUFFER_FRAMES || (shared.weight > BUFFER_BYTES && shared.frames.len() > 1) {
            let at = shared.frames.iter().position(|held| held.tool).or_else(|| shared.frames.iter().position(|held| !held.history)).unwrap_or(0);
            if let Some(held) = shared.frames.remove(at) {
                shared.weight -= held.weight;
            }
        }
    }

    /// The cards still open close: at the end of a turn those of the turn, a background
    /// subagent's (`agent_id`) staying owed; at the process's end (`all`) every one. Whether any
    /// closed.
    fn close_pending(&self, shared: &mut Shared, all: bool) -> bool {
        let (closed, owed): (Vec<Pending>, Vec<Pending>) = shared.pending.drain(..).partition(|pending| all || !of_subagent(&pending.request));
        shared.pending = owed;
        for pending in &closed {
            self.push(shared, own("answered", json!({ "requestId": pending.id })));
        }
        !closed.is_empty()
    }

    /// What was held for a process that never took it: the tab says so and hands it back
    /// (`unsent`: the drawn messages' uuids, their text for the composer), the `!` runs it
    /// carried left for the next message.
    fn give_back(&self, shared: &mut Shared) {
        let unsent = std::mem::take(&mut shared.held);
        if unsent.is_empty() {
            return;
        }
        let uuids: Vec<&str> = unsent.iter().map(|message| message.uuid.as_str()).collect();
        let text = unsent.iter().map(|message| message.text.as_str()).filter(|text| !text.is_empty()).collect::<Vec<_>>().join("\n\n");
        self.push(shared, own("error", json!({ "reason": "unsent", "text": t!("chatCore.error.unsent") })));
        self.push(shared, own("unsent", json!({ "uuids": uuids, "text": text })));
        let mut carry: Vec<ShellCarry> = unsent.into_iter().flat_map(|message| message.carry).collect();
        carry.append(&mut shared.carry);
        let over = carry.len().saturating_sub(CARRY_MAX);
        carry.drain(..over);
        shared.carry = carry;
    }

    /// Messages the CLI gave back out of its queue (`cancel_async_message`, an interrupt's
    /// `cancelled`): out of what a chat taken back shows queued, and said in the buffer
    /// (`withdrawn`), where the `sent` that queued each stays. Every window, and one that reads the
    /// chat again from the buffer, takes them out of its queue then, not only the window that asked:
    /// an edited message stood queued twice there, as it was and as it went again.
    fn withdraw(&self, shared: &mut Shared, uuids: &[String]) {
        if uuids.is_empty() {
            return;
        }
        shared.queued.retain(|(uuid, _)| !uuids.contains(uuid));
        self.push(shared, own("withdrawn", json!({ "uuids": uuids })));
        // A chat taken back after a crash shows what its last checkpoint held queued (a Codex
        // chat's shim keeps its own).
        if shared.codex.is_none() {
            write_checkpoint(self, shared, None);
        }
    }

    /// The process is gone for good, as far as the tab goes: what was held is handed back, the
    /// tab is `exited` and the window told why (`chat-exit`).
    fn exited(&self, shared: &mut Shared, code: Option<i32>, reason: ChatExitReason, stderr: Option<String>) {
        shared.rest = Rest::Awake;
        shared.roused = false;
        self.give_back(shared);
        shared.state = ChatState::Exited;
        shared.since = now_ms();
        self.push(shared, own("state", json!({ "state": ChatState::Exited })));
        let _ = self.out.send(Out::Exit { code, reason, stderr });
        self.changed.notify_all();
    }
}

/// What a frame tells of work the process still holds once its turn is over: the tasks in its
/// background as it lists them, one that starts or ends there, and a wakeup it sets itself
/// (`WAKERS`), of which only the tool's name is looked at.
fn note_work(shared: &mut Shared, kind: &str, subtype: &str, frame: &Value) {
    let task = || frame.get("task_id").and_then(Value::as_str).map(str::to_string);
    match (kind, subtype) {
        ("system", "background_tasks_changed") => {
            let listed = frame.get("tasks").and_then(Value::as_array).map(|tasks| tasks.iter().filter_map(|task| task.get("task_id").and_then(Value::as_str)).map(str::to_string).collect());
            shared.background = listed.unwrap_or_default();
        }
        ("system", "task_started") if frame.get("is_backgrounded").and_then(Value::as_bool) == Some(true) => {
            shared.background.extend(task());
        }
        ("system", "task_notification") => {
            if let Some(task) = task() {
                shared.background.remove(&task);
            }
        }
        ("system", "task_updated") => {
            if let (Some(task), Some("completed" | "failed" | "killed" | "stopped")) = (task(), frame.pointer("/patch/status").and_then(Value::as_str)) {
                shared.background.remove(&task);
            }
        }
        ("assistant", _) => {
            let blocks = frame.pointer("/message/content").and_then(Value::as_array);
            let wakes = |block: &Value| block.get("type").and_then(Value::as_str) == Some("tool_use") && block.get("name").and_then(Value::as_str).is_some_and(|name| WAKERS.contains(&name));
            if blocks.is_some_and(|blocks| blocks.iter().any(wakes)) {
                shared.pinned = true;
            }
        }
        _ => {}
    }
}

/// A frame of a sleep or a wake, which the tab is told nothing of. A process that wakes
/// (`Rest::Waking`, until it is ready) is sent no message yet, so nothing it says is a turn's: only
/// its replies and requests are taken, and what it says of itself at its start (its `init` in the
/// mode of its start, a state, a notice) neither reaches the window nor touches what the tab
/// knows. Of a process that falls asleep the hooks' frames are dropped (`--include-hook-events`:
/// its `SessionEnd` hooks run as it ends): the session didn't end.
fn unsaid(shared: &Shared, kind: &str, subtype: &str) -> bool {
    let wire = matches!(kind, "control_response" | "control_request" | "control_cancel_request" | "keep_alive");
    match shared.rest {
        Rest::Awake | Rest::Asleep => false,
        Rest::Waking => !wire,
        Rest::Falling => kind == "system" && subtype.starts_with("hook_"),
    }
}

/// A control of the window's as a Codex chat's shim takes it: its mode one of Codex's words
/// (`CodexChatMode`), the model, the effort, a rename, a queued message taken back, the file
/// suggestions, the MCP servers' state and the settings as `request_body` builds them; anything
/// else is no Codex chat's.
fn codex_body(control: &ChatControl, known: &Known) -> Result<Value, String> {
    match control {
        ChatControl::SetMode { mode } => CodexChatMode::parse(mode).map(|mode| json!({ "subtype": "set_permission_mode", "mode": mode.word() })).ok_or_else(refused),
        ChatControl::SetModel { .. } | ChatControl::SetEffort { .. } | ChatControl::Rename { .. } | ChatControl::CancelQueued { .. } | ChatControl::FileSuggestions { .. } | ChatControl::McpStatus | ChatControl::Settings => {
            control::request_body(control, known, &HashSet::new())
        }
        _ => Err(t!("chatCore.codex.unserved")),
    }
}

/// Whether Delta's chat takes `control`: nothing that would let it do more than it was started
/// with (its mode, its MCP servers, its plugins, its style or agent) or be reached from elsewhere.
fn pilot_takes(control: &ChatControl) -> bool {
    !matches!(
        control,
        ChatControl::SetMode { .. }
            | ChatControl::SetAgent { .. }
            | ChatControl::SetStyle { .. }
            | ChatControl::SetUltracode { .. }
            | ChatControl::McpReconnect { .. }
            | ChatControl::McpToggle { .. }
            | ChatControl::McpAuthenticate { .. }
            | ChatControl::RewindFiles { .. }
            | ChatControl::ReloadPlugins { .. }
            | ChatControl::ReloadSkills
            | ChatControl::ReloadStyles
            | ChatControl::RemoteControl { .. }
    )
}

/// A control whose word lasts for the process it was said to: one that wakes is asked it again.
fn lasting(control: &ChatControl) -> bool {
    matches!(
        control,
        ChatControl::SetModel { .. }
            | ChatControl::SetThinking { .. }
            | ChatControl::SetEffort { .. }
            | ChatControl::SetFast { .. }
            | ChatControl::SetUltracode { .. }
            | ChatControl::SetAgent { .. }
            | ChatControl::SetStyle { .. }
            | ChatControl::SuggestionsPaused { .. }
    )
}

/// A request a subagent asks (its `agent_id`): a background one's outlives its turn.
fn of_subagent(request: &Value) -> bool {
    request.get("agent_id").and_then(Value::as_str).is_some_and(|id| !id.is_empty())
}

/// The message a stream frame is part of, by its thread (`parent_tool_use_id`) and the id its
/// `message_start` gave, and whether it ends that message's stream (`message_stop`).
fn stream_of(shared: &mut Shared, frame: &Value) -> (Option<String>, bool) {
    let thread = frame.get("parent_tool_use_id").and_then(Value::as_str).unwrap_or_default().to_string();
    let event = frame.pointer("/event/type").and_then(Value::as_str);
    if event == Some("message_start") {
        let id = frame.pointer("/event/message/id").and_then(Value::as_str).map_or_else(|| format!("#{}", shared.seq), str::to_string);
        shared.streams.insert(thread.clone(), id);
    }
    let key = shared.streams.get(&thread).map(|id| format!("{thread}/{id}"));
    if event == Some("message_stop") {
        shared.streams.remove(&thread);
        return (key, true);
    }
    (key, false)
}

/// A frame the core makes itself.
fn own(kind: &str, fields: Value) -> Value {
    let mut frame = json!({ "type": "pitwall", "kind": kind });
    if let (Some(frame), Value::Object(fields)) = (frame.as_object_mut(), fields) {
        frame.extend(fields);
    }
    frame
}

/// The `sent` frame that echoes message `uuid`: what goes to the window now, all of it but its
/// documents' data (a PDF may be larger than the whole buffer; their names and kinds stay), and
/// what the buffer holds of it, its images' data out too (`"data": null, "omitted": true`, as a
/// log's are), so that one message's pictures can't push the conversation out of the buffer.
/// The window's first frame of a chat opened on a session with a past: its latest turns (moved
/// in, not copied by `json!`: a long session's turns are many MB of values), and what is still
/// before them, asked for a page at a time (`Core::chat_older`).
fn history_frame(frames: Vec<Value>, older: Option<&history::Older>) -> Value {
    let mut frame = own("history", json!({}));
    frame["frames"] = Value::Array(frames);
    if let Some(older) = older {
        frame["older"] = json!({ "cursor": older.cursor(), "turns": older.turns() });
    }
    frame
}

fn echoed(uuid: &str, message: &ChatOutgoing) -> (Value, Value) {
    let mut echo = message.clone();
    for document in &mut echo.documents {
        document.data.clear();
    }
    let at = now_iso();
    let images = std::mem::take(&mut echo.images);
    let mut held = own("sent", json!({ "uuid": uuid, "message": &echo, "timestamp": at }));
    held["message"]["images"] = images.iter().map(|image| json!({ "mediaType": image.media_type, "data": null, "omitted": true })).collect();
    echo.images = images;
    (own("sent", json!({ "uuid": uuid, "message": echo, "timestamp": at })), held)
}

/// A session's title as a tab may be named from it: no control characters, trimmed, cut to a tab
/// name's length.
fn clean_title(text: &str) -> String {
    let title: String = text.chars().filter(|c| !c.is_control()).take(super::terminal::TAB_NAME_MAX).collect();
    title.trim().to_string()
}

/// What a session is named from of a message's `text`: none when it says nothing, else its first
/// `TITLE_FROM` characters.
fn title_source(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty()).then(|| text.chars().take(TITLE_FROM).collect())
}

/// Now, as the CLI writes a frame's `timestamp`.
fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
}

/// A user or assistant frame the CLI wrote without its time gets the moment the core read it:
/// the window measures a turn from these.
fn stamp(frame: &mut Value) {
    if let Some(fields) = frame.as_object_mut() {
        if !fields.get("timestamp").is_some_and(Value::is_string) {
            fields.insert("timestamp".into(), Value::String(now_iso()));
        }
    }
}

/// A user frame that carries a tool's result.
fn tool_output(frame: &Value) -> bool {
    frame.pointer("/message/content").and_then(Value::as_array).is_some_and(|blocks| blocks.iter().any(|block| block.get("type").and_then(Value::as_str) == Some("tool_result")))
}

fn not_running() -> String {
    t!("chatCore.error.notRunning")
}

/// How many ready prompts the empty chat keeps (`EXAMPLES_MOST` in `src/lib/chat/examples.ts`).
const CHAT_EXAMPLES_MOST: usize = 30;
/// How long a ready prompt may be, in characters.
const CHAT_EXAMPLE_CHARS: usize = 1_000;

fn refused() -> String {
    t!("chatCore.error.refused")
}

fn gone() -> String {
    t!("chatCore.error.gone")
}

/// What a card waits with, for the watch: a question or a plan (`AskUserQuestion`,
/// `ExitPlanMode`, a form, a dialog) asks; any other tool waits for its permission, named.
fn card_kind(request: &Value) -> (TurnKind, Option<String>) {
    match request.get("subtype").and_then(Value::as_str) {
        Some("can_use_tool") => match request.get("tool_name").and_then(Value::as_str) {
            Some("AskUserQuestion" | "ExitPlanMode") => (TurnKind::Asking, None),
            tool => (TurnKind::Permission, tool.map(|tool| tool.chars().filter(|c| !c.is_control()).take(100).collect())),
        },
        _ => (TurnKind::Asking, None),
    }
}

/// The state the CLI says, its turn's start and end kept: the moment it ran from idle, the moment
/// it went idle from a turn of its own. Whether it changed.
fn set_state(shared: &mut Shared, state: ChatState) -> bool {
    let was = shared.state;
    if was == state {
        return false;
    }
    let now = now_ms();
    match state {
        ChatState::Running if was != ChatState::RequiresAction => {
            shared.turn_began = now;
            shared.interrupted = false;
            shared.finished = None;
            // A turn may change the files a dry run of a rewind listed: it is asked again.
            shared.dry_runs.clear();
        }
        ChatState::Idle if matches!(was, ChatState::Running | ChatState::RequiresAction) && !shared.interrupted => shared.finished = Some(now),
        _ => {}
    }
    shared.state = state;
    shared.since = now;
    true
}

/// A reply of the process to one of the core's requests, to whoever waits for it; a reply nobody
/// waits for any more (too late, or never asked) is dropped.
fn take_reply(shared: &mut Shared, frame: &Value) {
    let Some(response) = frame.get("response") else {
        return;
    };
    let Some(waiting) = response.get("request_id").and_then(Value::as_str).and_then(|id| shared.replies.remove(id)) else {
        return;
    };
    let result = match response.get("subtype").and_then(Value::as_str) {
        Some("success") => Ok(response.get("response").cloned().unwrap_or(Value::Null)),
        _ => Err(response.get("error").and_then(Value::as_str).map(wire::short_error).unwrap_or_else(|| t!("chatCore.error.refusedByCli"))),
    };
    let _ = waiting.send(result);
}

/// A frame a window that doesn't show its tab can wait for (`send_chat_events`): what a turn
/// streams, which only the chat's own view draws. Every other frame goes as it always did: the
/// tab row tells the chat's state and its cards from them.
fn waits(frame: &Value) -> bool {
    matches!(frame.get("type").and_then(Value::as_str), Some("stream_event" | "assistant" | "user" | "tool_progress"))
}

/// The last `max` bytes of `text`, on a character's edge.
fn last_bytes(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut start = text.len() - max;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    &text[start..]
}

/// The last `lines` lines of `text`, `bytes` at most.
fn last_lines(text: &str, lines: usize, bytes: usize) -> String {
    let all: Vec<&str> = text.lines().collect();
    let kept = all[all.len().saturating_sub(lines)..].join("\n");
    last_bytes(&kept, bytes).to_string()
}

/// The `claude` a chat runs: the one on the terminal's `PATH`; in a test, the stand-in it set.
pub(super) fn chat_program() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(program) = tests::PROGRAM.with(|program| program.borrow().clone()) {
        return Some(program);
    }
    cli::program()
}

/// The program a chat of `agent` runs: `claude` (`chat_program`), or `codex` on the terminal's
/// `PATH` for its app server (`codex_program`).
pub(super) fn chat_program_of(agent: Agent) -> Result<PathBuf, String> {
    match agent {
        Agent::Claude => chat_program().ok_or_else(|| t!("chatCore.error.noClaude")),
        Agent::Codex => codex_program().ok_or_else(|| t!("chatCore.error.noClaude.codex")),
    }
}

/// `codex` on the terminal's `PATH`, whose app server a Codex chat runs.
fn codex_program() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(program) = tests::CODEX_PROGRAM.with(|program| program.borrow().clone()) {
        return Some(program);
    }
    crate::chat::codex::program()
}

/// What a sentence about `agent` being off says (`terminal.claudeOff`, its `.codex` twin).
fn agent_off(agent: Agent) -> String {
    match agent {
        Agent::Claude => t!("terminal.claudeOff"),
        Agent::Codex => t!("terminal.codexOff"),
    }
}

/// The mode Settings › Claude › Sohbet starts a chat in: `auto`, else Claude Code's own default.
/// Nothing but these two is ever read from the settings for it.
fn chat_start_mode(word: &str) -> ChatMode {
    if word == "auto" {
        ChatMode::Auto
    } else {
        ChatMode::Default
    }
}

/// `start`, its mode the settings' where it names none (`default`: a project's or a card's
/// Normal, a start with no choice); a mode it names (plan, edits, auto) stays.
fn with_mode(start: ChatStart, mode: ChatMode) -> ChatStart {
    if start.mode == ChatMode::Default {
        ChatStart { mode, ..start }
    } else {
        start
    }
}

/// The mode a Codex chat starts in where nothing names one (`ChatSettings::codex_mode`): the one
/// last picked in a Codex chat, but Plan, which no word of the settings starts; else Codex's
/// default, which asks first.
fn codex_start_mode(word: &str) -> CodexChatMode {
    CodexChatMode::parse(word).filter(|mode| *mode != CodexChatMode::Plan).unwrap_or_default()
}

/// A Codex chat's `start`, its mode the one last picked where it names none (`default`: a
/// project's or a card's Normal, a start with no choice); Read-only, Auto and Plan stay.
fn codex_with_mode(start: CodexChatStart, mode: CodexChatMode) -> CodexChatStart {
    if start.mode == CodexChatMode::Default {
        CodexChatStart { mode, ..start }
    } else {
        start
    }
}

/// What the window asks a chat to open with (`open_chat`).
#[derive(Debug, Clone, Default)]
pub struct ChatOpen {
    /// The agent: Claude, or Codex.
    pub agent: Agent,
    /// The model, the mode and the effort; none: the project's own model and mode.
    pub start: Option<ChatStart>,
    /// A Codex chat's model, mode and effort; none: the project's own Codex model and mode. Its
    /// Normal (`default`) is the mode last picked in a Codex chat unless `exact`.
    pub codex: Option<CodexChatStart>,
    /// The Claude account by id (`accounts::MAIN` for the main one); none: the one in use.
    pub account: Option<String>,
    /// A session to go on with.
    pub session: Option<String>,
    /// A session to fork, and the entry it is cut after.
    pub fork: Option<(String, Option<String>)>,
    /// The first message, sent once the process is ready.
    pub prompt: Option<ChatOutgoing>,
    /// In a git worktree of Pitwall's naming.
    pub worktree: bool,
    /// `start`'s (or `codex`'s) mode is the one picked (the empty panel's chat box, the radio's
    /// `mode`): Normal stays Normal, the settings' mode for a new chat (`with_mode`,
    /// `codex_with_mode`) taking no part.
    pub exact: bool,
    /// Delta's chat, which only the core opens (`Core::assistant_open`): never the window's.
    pub pilot: bool,
}

/// A tab about to be made: everything checked.
struct Made<'a> {
    path: &'a str,
    agent: Agent,
    program: PathBuf,
    account: Option<(String, PathBuf)>,
    start: ChatStart,
    codex: CodexChatStart,
    worktree: Option<String>,
    prompt: Option<ChatOutgoing>,
    name: Option<String>,
    renamed: bool,
    unasked: bool,
    pilot: bool,
}

/// What `chat_buffer` gives a window that comes back (`wire.ts` `ChatBuffer`).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatBuffer {
    pub seq: u64,
    pub frames: Vec<Box<RawValue>>,
    pub state: ChatState,
    pub info: Option<ChatInfo>,
    pub pending: Vec<ChatPending>,
    /// Remote Control, while it is on: what the frames may no longer hold.
    pub remote: Option<ChatRemote>,
    /// When the turn under way began (ms), 0 when none runs: the phone's status line.
    pub turn_began: u64,
}

/// A page of a chat's earlier turns (`wire.ts` `ChatOlder`): its frames, oldest first, and what
/// is still before them (`cursor`, and `turns` when it is known), none once they begin the
/// conversation.
#[derive(Debug, Clone, Serialize)]
pub struct ChatOlder {
    pub frames: Vec<Value>,
    pub older: Option<Value>,
}

/// One page of what a chat holds, for a phone (`core/phone/verbs.rs`), whose messages are bounded
/// (`pitwall_link::wire::MAX_MESSAGE`): the buffer as `chat_buffer` gives it, its frames the
/// page's alone.
pub struct ChatPage {
    pub buffer: ChatBuffer,
    /// The number of the frame the next page goes back from, while older frames are held still.
    pub rest: Option<u64>,
    /// Where the session's log goes on before the turns the chat holds: its history frame's cursor.
    pub log: Option<Value>,
}

/// Of frames weighing `weights` (oldest first), the newest that go on one page: their places,
/// oldest first, and the place the next page goes back from while older ones are left. They weigh
/// `budget` together at most, but for a frame heavier than that, which goes on a page of its own up
/// to `alone`; a frame heavier still is passed over (it would never reach a phone).
pub(crate) fn newest_fitting(weights: &[usize], budget: usize, alone: usize) -> (Vec<usize>, Option<usize>) {
    let mut kept = Vec::new();
    let mut total = 0;
    for (at, &weight) in weights.iter().enumerate().rev() {
        if weight > alone {
            continue;
        }
        if !kept.is_empty() && total + weight > budget {
            kept.reverse();
            return (kept, Some(at + 1));
        }
        kept.push(at);
        total += weight;
    }
    kept.reverse();
    (kept, None)
}

/// The longest cursor a Codex chat's window gives back: Codex's own, as its `history` frame had it.
const CURSOR_MAX: usize = 4096;

/// Remote Control of a chat, while it is on (`wire.ts` `ChatRemote`): the session's address on
/// claude.ai, for the composer's chip and its QR code, and whether the bridge is up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChatRemote {
    pub url: String,
    pub connected: bool,
}

/// The bridge's state (`system/bridge_state`) in the window's words: up, gone, or on its way
/// (`ready` is up as far as the user goes: the session is reachable).
fn bridge_word(state: &str) -> &'static str {
    match state {
        "ready" | "connected" => "connected",
        "failed" | "policy_disabled" => "off",
        _ => "connecting",
    }
}

/// An address Remote Control may be shown at: a page of claude.ai, plain.
fn remote_url(url: &str) -> bool {
    url.starts_with("https://claude.ai/") && url.len() <= 512 && !url.chars().any(|c| c.is_whitespace() || c.is_control())
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatPending {
    pub request_id: String,
    pub request: Value,
}

/// What an interrupt left (`wire.ts` `ChatInterruptReceipt`).
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatInterruptReceipt {
    pub still_queued: Vec<String>,
    pub cancelled: Vec<String>,
}

/// Where a chat's session stands by the chat itself, for the watch (`apply_chats`).
pub(super) struct ChatTruth {
    pub(super) session: String,
    pub(super) agent: Agent,
    pub(super) path: String,
    pub(super) phase: TruthPhase,
    pub(super) title: Option<String>,
    pub(super) interrupted: bool,
    /// Its turn is over and tasks it left run on in its background: how many, since when.
    pub(super) background: Option<(u32, u64)>,
}

pub(super) enum TruthPhase {
    Idle,
    Working { since: u64 },
    /// A card is open: a permission (its tool), a question, a plan.
    Waiting { turn: Turn, tool: Option<String> },
    /// The last turn ended then by itself.
    Finished { at: u64 },
}

impl Core {
    pub(super) fn chats(&self) -> MutexGuard<'_, HashMap<u64, Arc<ChatTab>>> {
        self.chat_tabs.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Chat tab `id`, while it is open.
    fn chat(&self, id: u64) -> Option<Arc<ChatTab>> {
        self.chats().get(&id).filter(|tab| !tab.lock().gone).cloned()
    }

    /// Whether tab `id` is a chat, and if so whether its process runs (a closed one's too, until
    /// it has ended): its Claude may still write its log (`agent_may_run_in`).
    /// Where chat tab `id` runs, for its Plugins dialog (`core/plugins.rs`): its project's folder
    /// and its account's folder (none: the main one).
    pub(super) fn chat_place(&self, id: u64) -> Option<(PathBuf, Option<PathBuf>)> {
        let tab = self.chat(id)?;
        Some((PathBuf::from(&tab.path), tab.account().map(|(_, dir)| dir)))
    }

    pub(super) fn chat_alive(&self, id: u64) -> Option<bool> {
        self.chats().get(&id).map(|tab| {
            let shared = tab.lock();
            // Asleep, its Claude starts here again whenever it is needed: the session is the tab's.
            shared.running || (shared.resting() && !shared.gone)
        })
    }

    /// Whether chat `id` waits on the user with a card open (a permission, a question, a plan);
    /// none when it is no open chat. A message from the send box never goes to one that does
    /// (`send_to_tabs`).
    pub(super) fn chat_asks(&self, id: u64) -> Option<bool> {
        let tab = self.chat(id)?;
        let shared = tab.lock();
        Some(shared.state == ChatState::RequiresAction || !shared.pending.is_empty())
    }

    /// A tab is open: a terminal's shell or a chat (the board's cards).
    pub(super) fn tab_open(&self, id: u64) -> bool {
        self.terminal_sessions().contains_key(&id) || self.chat(id).is_some()
    }

    /// Every open chat's running Claude, as `terminal_shells` gives a shell: its pid, the tab and
    /// its project; and what stands for it (`resting_pid`) while its session is stood for.
    pub(super) fn chat_shells(&self) -> Vec<(u32, u64, String)> {
        let tabs: Vec<Arc<ChatTab>> = self.chats().values().cloned().collect();
        tabs.iter()
            .flat_map(|tab| {
                let shared = tab.lock();
                // What stands for its process (`chats_asleep`) ties its session to the tab, beside
                // the process itself: a reading from before a sleep or a wake still finds the tab.
                let stand_in = shared.stood_for().then(|| resting_pid(tab.id));
                let pid = shared.pid.filter(|_| shared.running && !shared.gone);
                pid.into_iter().chain(stand_in).map(|pid| (pid, tab.id, tab.path.clone())).collect::<Vec<_>>()
            })
            .collect()
    }

    /// The sessions of the chats asleep, falling asleep or woken (`stood_for`), laid among the
    /// running ones as they were read: each stands as its process did, idle in its tab, unless
    /// Claude Code lists a process that runs it (the chat's own, or one elsewhere), which stands
    /// as read. So whatever asks whether a session runs (a card, the Sessions page, a click on it,
    /// an account's count) is told what it was told while the chat's process idled, at every
    /// moment: also while the process ends (its entry gone before its end is taken in) and while
    /// the next one starts (its entry not written yet).
    pub(super) fn chats_asleep(&self, running: &mut HashMap<String, super::sessions::Running>) {
        let tabs: Vec<Arc<ChatTab>> = self.chats().values().filter(|tab| tab.agent == Agent::Claude).cloned().collect();
        for tab in tabs {
            let shared = tab.lock();
            if !shared.stood_for() {
                continue;
            }
            let stand_in = resting_pid(tab.id);
            if let Some(listed) = running.get_mut(&shared.session) {
                // The tab's own process, listed as it is: the one it fell asleep from, still listed
                // as it ends, or, while it wakes, the one just started, listed before its number
                // was kept: a child of Pitwall itself (a chat's runs under its holder, on Pitwall's
                // threads), as no agent in a terminal is (it runs under the tab's shell).
                let own = Some(listed.pid) == shared.pid.filter(|_| shared.running)
                    || Some(listed.pid) == shared.slept_pid
                    || (shared.rest == Rest::Waking && !shared.running && listed.lineage.get(1) == Some(&std::process::id()));
                if own && !listed.lineage.contains(&stand_in) {
                    listed.lineage.push(stand_in);
                }
                continue;
            }
            let pid = shared.pid.filter(|_| shared.running).unwrap_or(stand_in);
            let lineage = if pid == stand_in { vec![pid] } else { vec![pid, stand_in] };
            running.entry(shared.session.clone()).or_insert_with(|| super::sessions::Running {
                pid,
                entrypoint: Some("sdk-cli".into()),
                cwd: Some(tab.path.clone()),
                started_at: None,
                status: Some("idle".into()),
                status_at: None,
                lineage,
                app: None,
            });
        }
    }

    /// Each Codex chat's thread laid among Codex's running sessions (`codex_running`), as
    /// `chats_asleep` lays Claude's: its app server (what stands for it while it sleeps, falls
    /// asleep or wakes), idle in its tab, unless the hook tied a process to it. So its app server
    /// is never a process of Codex's that may hold any session unseen (`untied_codex`), and a
    /// thread that sleeps still runs here. A new thread Codex hasn't named yet stands for none.
    pub(super) fn codex_chats(&self, running: &mut HashMap<String, super::sessions::Running>) {
        let tabs: Vec<Arc<ChatTab>> = self.chats().values().filter(|tab| tab.agent == Agent::Codex).cloned().collect();
        for tab in tabs {
            let shared = tab.lock();
            if shared.gone || shared.reset {
                continue;
            }
            let pid = shared.pid.filter(|_| shared.running);
            let stand_in = shared.stood_for().then(|| resting_pid(tab.id));
            let lineage: Vec<u32> = pid.into_iter().chain(stand_in).collect();
            let Some(&first) = lineage.first() else {
                continue;
            };
            running.entry(shared.session.clone()).or_insert_with(|| super::sessions::Running {
                pid: first,
                entrypoint: Some("sdk-cli".into()),
                cwd: Some(tab.path.clone()),
                started_at: None,
                status: None,
                status_at: None,
                lineage,
                app: None,
            });
        }
    }

    /// Whether a session of `agent` runs (`liveness`, `codex_liveness`).
    fn liveness_of(&self, agent: Agent, session: &str) -> Liveness {
        match agent {
            Agent::Claude => self.liveness(session),
            Agent::Codex => self.codex_liveness(session),
        }
    }

    /// Every process group a chat started that may still run: its Claude (a closed tab's too,
    /// until it has ended) and its `!` runs; for the pids file and the quit.
    pub(super) fn chat_groups(&self) -> Vec<PidEntry> {
        let tabs: Vec<Arc<ChatTab>> = self.chats().values().cloned().collect();
        let mut entries = Vec::new();
        for tab in tabs {
            let shared = tab.lock();
            // One in a holder of its own lives by its holder, as a terminal does.
            if let Some(pid) = shared.pid.filter(|_| shared.running && !shared.hold.as_ref().is_some_and(|hold| hold.detached)) {
                entries.push(PidEntry { path: tab.path.clone(), pid });
            }
            entries.extend(shared.shells.values().map(|&pid| PidEntry { path: tab.path.clone(), pid }));
        }
        entries
    }

    /// The view of chat tab `id`, while it is open.
    fn chat_view(&self, id: u64) -> Option<TerminalView> {
        self.lock().terminal_list.iter().find(|view| view.id == id && view.kind == CHAT).cloned()
    }

    /// The open chat that holds `session`, running or not: a session is never in two chats.
    fn chat_holding(&self, session: &str) -> Option<TerminalView> {
        let id = self.chats().values().find(|tab| {
            let shared = tab.lock();
            !shared.gone && shared.session == session
        })?.id;
        self.chat_view(id)
    }

    /// Open chat `id`, which holds the session asked for, when it is Delta's as the one asking is
    /// (`pilot`) or neither is: Delta never takes over a chat of the user's, which may write, and
    /// no chat of the user's is Delta's. Else the session runs elsewhere.
    fn chat_there(&self, id: u64, pilot: bool) -> Result<TerminalView, String> {
        self.chat(id).filter(|tab| tab.pilot == pilot).and_then(|_| self.chat_view(id)).ok_or_else(|| ELSEWHERE.to_string())
    }

    /// The window's `open_chat`: a chat in the project at `path`, a new session or one going on
    /// (`session`) or forked (`fork`), as `open` says.
    pub fn open_chat(self: &Arc<Self>, path: &str, open: ChatOpen) -> Result<TerminalView, String> {
        let program = chat_program_of(open.agent)?;
        self.open_chat_as(path, open, program, None, false, false)
    }

    /// `open_chat` with the tab's name (`renamed`: the user gave it) and whether the core opens it
    /// for a board card's moment (`unasked`). A session another process runs is never opened: a
    /// chat that holds it comes up instead, anything else fails with `ELSEWHERE`; one Claude
    /// Code can't tell of fails too. Opened again once only, whoever asks (`open_once`).
    pub(super) fn open_chat_as(self: &Arc<Self>, path: &str, open: ChatOpen, program: PathBuf, name: Option<String>, renamed: bool, unasked: bool) -> Result<TerminalView, String> {
        let ChatOpen { agent, start, codex, account, session, fork, prompt, worktree, exact, pilot } = open;
        if agent == Agent::Codex {
            // A Codex session goes on with the account whose home holds its rollout, unless one is
            // named.
            let of = fork.as_ref().map(|(from, _)| from).or(session.as_ref()).filter(|id| is_uuid(id));
            let account = account.or_else(|| of.and_then(|id| self.codex_rollout(id)).map(|(account, _, _)| account));
            let made = self.chat_made(path, Agent::Codex, None, codex.map(|start| (start, exact)), account.as_deref(), program, prompt, false, name, renamed, unasked, pilot)?;
            return self.open_codex_chat(made, session, fork);
        }
        let made = self.chat_made(path, Agent::Claude, start.map(|start| (start, exact)), None, account.as_deref(), program, prompt, worktree, name, renamed, unasked, pilot)?;

        match (session, fork) {
            (_, Some((from, at))) => {
                if !is_uuid(&from) || at.as_deref().is_some_and(|at| !is_uuid(at)) {
                    return Err(refused());
                }
                let (log, _) = self.session_log(&from).ok_or_else(|| t!("chatCore.error.noLog"))?;
                let past = history::read_to(&log, at.as_deref());
                self.make_chat(made, ChatSession::Fork { from, at, id: new_uuid() }, past)
            }
            (Some(session), None) => {
                if !is_uuid(&session) {
                    return Err(refused());
                }
                if let Some(view) = self.chat_holding(&session) {
                    return self.chat_there(view.id, made.pilot);
                }
                // Delta's under the account it runs with, which may keep its logs apart from the
                // other accounts'; any other where the sessions are.
                let log = if made.pilot { self.assistant_claude_log(account.as_deref(), path, &session) } else { self.session_log(&session) };
                match self.liveness_with(&session, || log.as_ref().map(|(_, modified)| *modified)) {
                    Liveness::Running { lineage, .. } => self.pitwall_terminal(&lineage).ok_or_else(|| ELSEWHERE.to_string()).and_then(|(tab, _)| self.chat_there(tab, made.pilot)),
                    Liveness::Unknown if log.is_some() => Err(t!("chatCore.error.unsure")),
                    Liveness::Unknown => Err(t!("chatCore.error.noLog")),
                    Liveness::Ended | Liveness::Stopped => {
                        let (log, _) = log.ok_or_else(|| t!("chatCore.error.noLog"))?;
                        let past = history::read(&log);
                        let (resumed, pilot) = (session.clone(), made.pilot);
                        match self.open_once(&session, || self.make_chat(made, ChatSession::Resume(resumed), past)) {
                            Opened::New(view) => Ok(view),
                            Opened::Held(tab) => self.chat_there(tab, pilot),
                            Opened::Opening => Err(ELSEWHERE.to_string()),
                            Opened::Failed(error) => Err(error),
                        }
                    }
                }
            }
            (None, None) => self.make_chat(made, ChatSession::New(new_uuid()), history::Past::default()),
        }
    }

    /// `open_chat_as` for a Codex chat (`made`): a new thread, one going on (`session`) or forked
    /// (`fork`, its cut a turn's id). Its earlier turns come from Codex itself as the chat starts
    /// (`thread/turns/list`), held in the tab's memory alone: nothing of the rollout is read here
    /// but whether it is there (`codex_rollout`). A thread another process runs is never opened, as
    /// for Claude.
    fn open_codex_chat(self: &Arc<Self>, made: Made, session: Option<String>, fork: Option<(String, Option<String>)>) -> Result<TerminalView, String> {
        match (session, fork) {
            (_, Some((from, at))) => {
                if !is_uuid(&from) || at.as_deref().is_some_and(|at| !is_uuid(at)) {
                    return Err(refused());
                }
                self.codex_rollout(&from).ok_or_else(|| t!("chatCore.error.noLog"))?;
                self.make_chat(made, ChatSession::Fork { from, at, id: new_uuid() }, history::Past::default())
            }
            (Some(session), None) => {
                if !is_uuid(&session) {
                    return Err(refused());
                }
                if let Some(view) = self.chat_holding(&session) {
                    return self.chat_there(view.id, made.pilot);
                }
                match self.codex_liveness(&session) {
                    Liveness::Running { lineage, .. } => self.pitwall_terminal(&lineage).ok_or_else(|| ELSEWHERE.to_string()).and_then(|(tab, _)| self.chat_there(tab, made.pilot)),
                    Liveness::Unknown if self.codex_rollout(&session).is_some() => Err(t!("chatCore.error.unsure")),
                    Liveness::Unknown => Err(t!("chatCore.error.noLog")),
                    Liveness::Ended | Liveness::Stopped => {
                        let (resumed, pilot) = (session.clone(), made.pilot);
                        match self.open_once(&session, || self.make_chat(made, ChatSession::Resume(resumed), history::Past::default())) {
                            Opened::New(view) => Ok(view),
                            Opened::Held(tab) => self.chat_there(tab, pilot),
                            Opened::Opening => Err(ELSEWHERE.to_string()),
                            Opened::Failed(error) => Err(error),
                        }
                    }
                }
            }
            (None, None) => self.make_chat(made, ChatSession::New(new_uuid()), history::Past::default()),
        }
    }

    /// Whether `path` is a listed project's or the projects folder (`root.rs`): a chat runs in no
    /// other folder.
    fn is_listed(&self, path: &str) -> bool {
        self.terminal_places().iter().any(|listed| same_path(listed, path))
    }

    /// Everything a chat in `path` needs checked before it opens: the folder, a listed project's,
    /// Claude on, the project's chats allowed (`UNTRUSTED`), the account, the first message.
    /// `start` and `codex`, each with whether its mode stands as it is (`ChatOpen::exact`).
    #[allow(clippy::too_many_arguments)]
    fn chat_made<'a>(
        &self,
        path: &'a str,
        agent: Agent,
        start: Option<(ChatStart, bool)>,
        codex: Option<(CodexChatStart, bool)>,
        account: Option<&str>,
        program: PathBuf,
        prompt: Option<ChatOutgoing>,
        worktree: bool,
        name: Option<String>,
        renamed: bool,
        unasked: bool,
        pilot: bool,
    ) -> Result<Made<'a>, String> {
        if !Path::new(path).is_dir() {
            return Err(t!("core.error.notFolder", path = path));
        }
        if !self.is_listed(path) {
            return Err(t!("core.error.depsNotListed", path = path));
        }
        if !self.agent_on(agent) {
            return Err(agent_off(agent));
        }
        // A Codex account's home, as a Codex terminal takes it.
        let codex_account = match agent {
            Agent::Codex => self.codex_start_with(account)?,
            Agent::Claude => None,
        };
        let (trusted, account, own, codex_own, mode, codex_mode) = {
            let inner = self.lock();
            let project = inner.settings.project(path);
            let account = match agent {
                Agent::Claude => crate::accounts::start_with(&inner.settings.accounts, account)?.map(|account| (account.id.clone(), PathBuf::from(&account.dir))),
                Agent::Codex => codex_account,
            };
            let chat = &inner.settings.chat;
            (project.chat_trusted, account, project.start_with(Agent::Claude), project.start_with(Agent::Codex), chat_start_mode(&chat.mode), codex_start_mode(&chat.codex_mode))
        };
        // Delta's chat reads none of the folder's own settings, hooks or MCP servers
        // (`assistant_args`): nothing of the folder runs in it to be allowed.
        if !trusted && !pilot {
            return Err(UNTRUSTED.into());
        }
        if let Some(prompt) = &prompt {
            prompt.checked(false)?;
        }
        Ok(Made {
            path,
            agent,
            program,
            account,
            codex: match codex {
                Some((start, true)) => start,
                Some((start, false)) => codex_with_mode(start, codex_mode),
                None => codex_with_mode(CodexChatStart::from_start(codex_own.codex), codex_mode),
            },
            start: match start {
                Some((start, true)) => start,
                Some((start, false)) => with_mode(start, mode),
                None => with_mode(ChatStart::from_start(own), mode),
            },
            worktree: worktree.then(worktree_name),
            prompt,
            name,
            renamed,
            unasked,
            pilot,
        })
    }

    /// Makes the tab and starts its process on `session`, the earlier turns (`past`) its first
    /// frame and the first message held until the process is ready. Nothing stays of a tab whose
    /// process didn't start.
    fn make_chat(self: &Arc<Self>, made: Made, session: ChatSession, past: history::Past) -> Result<TerminalView, String> {
        let session_id = session.id().to_string();
        let view = {
            let mut inner = self.lock();
            inner.next_run += 1;
            let id = inner.next_run;
            let same = inner.terminal_list.iter().filter(|view| view.path == made.path && view.kind == CHAT && !view.apart).count();
            let base = t!("chatCore.tabName");
            let name = made.name.clone().unwrap_or_else(|| if same == 0 { base.clone() } else { format!("{base} {}", same + 1) });
            let view = TerminalView {
                id,
                path: made.path.to_string(),
                name,
                kind: CHAT.into(),
                chat: Some(ChatView { session: Some(session_id.clone()), state: ChatState::Starting, title: None, remote: false, agent: made.agent }),
                shell: None,
                elevated: false,
                renamed: made.renamed,
                unasked: made.unasked,
                account: made.account.as_ref().map(|(id, _)| id.clone()),
                // Delta's chat is no tab of the panel's (`core/assistant.rs`).
                apart: made.pilot,
                pinned: false,
                by: None,
                rest: None,
            };
            inner.terminal_list.push(view.clone());
            view
        };

        let (out, events) = mpsc::channel();
        let sent = matches!(session, ChatSession::Resume(_));
        let tab = Arc::new(ChatTab {
            id: view.id,
            path: made.path.to_string(),
            account: Mutex::new(made.account),
            agent: made.agent,
            start: made.start,
            codex: made.codex,
            origin: session.clone(),
            worktree: made.worktree,
            program: made.program,
            nap: nap(),
            shared: Mutex::new(Shared::new(session_id.clone(), sent)),
            changed: Condvar::new(),
            out,
            older: OnceLock::new(),
            pilot: made.pilot,
        });
        self.send_chat_events(view.id, events);
        {
            let mut shared = tab.lock();
            shared.last = last_said(&past.frames);
            if !past.frames.is_empty() {
                let frame = history_frame(past.frames, past.older.as_ref());
                tab.push(&mut shared, frame);
            }
            if let Some(older) = past.older {
                let _ = tab.older.set(older);
            }
            if let Some(prompt) = &made.prompt {
                let uuid = new_uuid();
                let line = wire::user_message(prompt, &uuid, &[]).to_string();
                let (live, held) = echoed(&uuid, prompt);
                shared.held.push(Waiting { uuid, line, text: prompt.text.clone(), carry: Vec::new() });
                shared.title_from = title_source(&prompt.text);
                tab.push_as(&mut shared, live, Some(held));
            }
        }
        self.chats().insert(view.id, Arc::clone(&tab));

        if let Err(error) = self.start_chat(&tab, session, false) {
            self.chats().remove(&view.id);
            self.lock().terminal_list.retain(|known| known.id != view.id);
            self.notify();
            return Err(error);
        }
        // Its session is this tab's: nothing opens it again while its Claude may run here.
        self.sessions_cache().reopened.insert(session_id, view.id);
        watch_rest(&tab);
        self.notify();
        Ok(view)
    }

    /// Starts the tab's process on `session` in a holder of its own (`core/hold.rs`): its writer,
    /// the holder's reader, the frames' reader, and the `initialize` request. `wake`: for a chat
    /// asleep, whose tab is told nothing of the start (it stays idle) and whose last turn, over
    /// long ago, is never gone on with; a tab closed or taken out of its sleep meanwhile starts
    /// none.
    fn start_chat(self: &Arc<Self>, tab: &Arc<ChatTab>, session: ChatSession, wake: bool) -> Result<(), String> {
        let (suggestions, hook_events, continued) = {
            let inner = self.lock();
            let chat = &inner.settings.chat;
            (chat.suggestions, chat.hook_rows, chat.continue_interrupted)
        };
        let (command, setup) = match tab.agent {
            Agent::Claude => {
                let mut args = chat_args(tab.start, &session, suggestions, hook_events, tab.worktree.as_deref()).ok_or_else(refused)?;
                if tab.pilot {
                    args.extend(self.assistant_args()?);
                }
                let spawn = cli::Spawn { program: tab.program.clone(), args, cwd: PathBuf::from(&tab.path), account: tab.account().map(|(_, dir)| dir), continue_interrupted: continued && !wake };
                (cli::command(&spawn), None)
            }
            // Codex's app server, behind the shim that speaks the CLI's frames to the core.
            Agent::Codex => {
                let mut setup = codex_setup(tab, &session);
                if tab.pilot {
                    let (instructions, server) = self.assistant_codex()?;
                    setup.pilot = Some(crate::chat::codex::Pilot { instructions, server });
                }
                let home = tab.account().map(|(_, dir)| dir);
                (crate::chat::codex::command(&tab.program, &setup.cwd, home.as_deref()), Some(setup))
            }
        };
        // A holder of its own where this system has one (CONTRACT.md §11): the process runs on
        // through a quit that keeps the sessions, and the next Pitwall takes it back
        // (`chat_back_held`); but Delta's, which is never taken back (`ChatMeta::apart`) and ends
        // with Pitwall. The laps never run a chat.
        let meta = self.chat_meta(tab, session.id());
        let (held, events) = self.holds.open(hold::Kind::Pipe, hold::spawn_of_command(&command), meta, !tab.pilot).map_err(|error| t!("chatCore.error.start", error = error))?;
        let held = Arc::new(held);
        let Some(Pipes { writer, stdout, frames, codex, flushed }) = pipes(&held, setup.map(CodexPipe::New)) else {
            held.end(Duration::ZERO);
            return Err(t!("chatCore.error.start", error = "shim"));
        };

        let generation = {
            let mut shared = tab.lock();
            if wake && (shared.gone || shared.rest != Rest::Waking || shared.running) {
                drop(shared);
                held.end(Duration::ZERO);
                return Ok(());
            }
            shared.generation += 1;
            // The last process's Remote Control went with it (one a restart or a move ended).
            shared.remote_off(tab, "ended");
            // So did its queue: what waited in it reaches no new process.
            shared.queued.clear();
            shared.pid = held.child;
            shared.hold = Some(Arc::clone(&held));
            shared.writer = Some(writer);
            shared.codex = codex;
            shared.flushed = Some(flushed);
            shared.covered = 0;
            shared.checked = 0;
            shared.running = true;
            shared.woken = wake;
            shared.ready = false;
            shared.closing = false;
            shared.wire_lost = false;
            // A new Codex thread's id is Codex's to give: the first the shim names is the tab's
            // (`chat_frame`), as after a `/clear`.
            shared.reset = tab.agent == Agent::Codex && matches!(session, ChatSession::New(_) | ChatSession::Fork { .. });
            shared.streams.clear();
            shared.background.clear();
            shared.active = Instant::now();
            // A new process: a dry run of the last one is no check for this one, and a title the
            // last was asked for is not waited for.
            shared.dry_runs.clear();
            shared.naming = false;
            if !wake {
                // Started by the user's word: it runs as its start says, and holds nothing yet.
                shared.rest = Rest::Awake;
                shared.roused = false;
                shared.pinned = false;
                shared.kept.clear();
                shared.state = ChatState::Starting;
                shared.since = now_ms();
                tab.push(&mut shared, own("state", json!({ "state": ChatState::Starting })));
            }
            shared.generation
        };

        self.chat_threads(tab, generation, held, events, stdout, frames, 1);
        {
            let core = Arc::clone(self);
            let tab = Arc::clone(tab);
            thread::spawn(move || core.chat_initialize(&tab, generation, suggestions));
        }

        self.record_pids();
        self.chat_changed(tab, false);
        Ok(())
    }

    /// The threads of a chat's process: the frames' reader, and the holder's reader, which reads
    /// the holder's log from `from` on (a chat taken back from its holder reads what came after its
    /// checkpoint).
    #[allow(clippy::too_many_arguments)]
    fn chat_threads(self: &Arc<Self>, tab: &Arc<ChatTab>, generation: u64, held: Arc<hold::Held>, events: mpsc::Receiver<hold::Event>, stdout: Stdout, frames: Frames, from: u64) {
        let (read, how) = mpsc::channel::<End>();
        {
            let core = Arc::clone(self);
            let tab = Arc::clone(tab);
            thread::spawn(move || {
                let mut end = End::Eof;
                for frame in frames {
                    match frame {
                        Ok((frame, seq)) => {
                            core.chat_frame(&tab, generation, frame, seq);
                        }
                        Err(lost) => {
                            end = lost;
                            break;
                        }
                    }
                }
                if end != End::Eof {
                    core.chat_wire_lost(&tab, generation, end);
                }
                let _ = read.send(end);
            });
        }
        {
            let core = Arc::clone(self);
            let tab = Arc::clone(tab);
            thread::spawn(move || core.chat_held(&tab, generation, &held, &events, stdout, &how, from));
        }
    }

    /// Reads what the holder of a chat's process sends: its stdout's lines handed on (`Stdout`),
    /// the end of its stderr kept in memory (`STDERR_KEEP`), its own lines as written skipped; at
    /// the process's end, what it wrote last read before the end is told (`chat_ended`), and the
    /// holder let go, which takes down what the process left running in its session (a server, a
    /// background command, an MCP server), whether it ended by itself or was closed. A holder
    /// that went without telling the end ended its process.
    #[allow(clippy::too_many_arguments)]
    fn chat_held(self: &Arc<Self>, tab: &Arc<ChatTab>, generation: u64, held: &hold::Held, events: &mpsc::Receiver<hold::Event>, stdout: Stdout, how: &mpsc::Receiver<End>, from: u64) {
        let mut stdout = Some(stdout);
        let mut tail: VecDeque<u8> = VecDeque::new();
        // Each line of the holder's log comes once, in order: one that skips some lost them.
        let mut next = from;
        let mut code = None;
        let mut exited = false;
        while let Ok(event) = events.recv() {
            match event {
                hold::Event::Line(line) => {
                    if line.seq > next {
                        if let Some(stdout) = stdout.take() {
                            stdout.end(End::Failed);
                        }
                    }
                    next = next.max(line.seq + 1);
                    match line.dir {
                        hold::Dir::Stdout => {
                            let Some(to) = stdout.as_ref() else {
                                continue;
                            };
                            match reader::line(&line.bytes, line.flags & hold::LINE_CUT != 0) {
                                Ok(Some(frame)) => to.frame(frame, line.seq),
                                Ok(None) => {}
                                // Nothing after a line that can't be read is read.
                                Err(end) => {
                                    if let Some(stdout) = stdout.take() {
                                        stdout.end(end);
                                    }
                                }
                            }
                        }
                        hold::Dir::Stderr => {
                            tail.extend(&line.bytes);
                            if line.flags & hold::LINE_EOF == 0 {
                                tail.push_back(b'\n');
                            }
                            let over = tail.len().saturating_sub(STDERR_KEEP);
                            tail.drain(..over);
                        }
                        // What the core wrote: as it went, or, for a chat taken back, what the last
                        // Pitwall wrote after its checkpoint (an answer to a card, a Codex call).
                        hold::Dir::Written => match stdout.as_ref() {
                            Some(Stdout::Codex(codex)) => codex.written(&line.bytes, line.note.as_deref(), line.seq),
                            // In the frames' order: a card replayed comes before its answer.
                            Some(Stdout::Frames(reader)) => {
                                if let Some(request) = answered_in(&line.bytes) {
                                    let _ = reader.send(Ok((json!({ "type": "pitwall", "kind": "answered", "requestId": request }), line.seq)));
                                }
                            }
                            None => {}
                        },
                    }
                }
                // The holder's log was cut past its bounds: what the tab holds no longer follows
                // the process. It goes on as one whose output can't be read.
                hold::Event::Ctl(hold::Ctl::LogLost { .. }) => {
                    if let Some(stdout) = stdout.take() {
                        stdout.end(End::Failed);
                    }
                }
                hold::Event::Ctl(hold::Ctl::Exited { code: at_end, .. }) => {
                    code = at_end;
                    exited = true;
                    break;
                }
                hold::Event::Closed => break,
                _ => {}
            }
        }
        if let Some(stdout) = stdout.take() {
            stdout.end(if exited { End::Eof } else { End::Failed });
        }
        // What it wrote last is read before its end is told, a moment at most.
        let end = how.recv_timeout(READ_WAIT).unwrap_or(End::Eof);
        let stderr = String::from_utf8_lossy(tail.make_contiguous()).into_owned();
        self.chat_ended(tab, generation, code, end, &stderr);
        if exited {
            held.release();
        }
    }

    /// Sends `initialize` and waits for its reply: then the tab knows the process (`info`), and
    /// the messages held go to it. One that doesn't answer is ended.
    fn chat_initialize(&self, tab: &Arc<ChatTab>, generation: u64, suggestions: bool) {
        // Of the account only its kind and provider are read (`of_initialize`).
        let known = self.chat_request(tab, generation, control::initialize(suggestions)).and_then(|reply| {
            let mut info = ChatInfo::of_initialize(&reply);
            // The radio's skills, before any message goes: refused or unanswered, the chat goes
            // on without them.
            let skills = match tab.pilot {
                true => self.assistant_skills(),
                false => self.chat_skills(),
            };
            if let Some(root) = skills.filter(|_| tab.agent == Agent::Claude) {
                if let Ok(reply) = self.chat_ask(tab, generation, control::add_plugin(&root), PLUGIN_WAIT) {
                    info.take_commands(&reply);
                }
            }
            self.chat_woken(tab, generation, &mut info)?;
            Ok(info)
        });
        match known {
            Ok(info) => {
                {
                    let mut shared = tab.lock();
                    if shared.generation != generation || !shared.running {
                        return;
                    }
                    shared.ready = true;
                    if shared.rest == Rest::Waking {
                        shared.rest = Rest::Awake;
                    }
                    // A first checkpoint, so that a crash finds one however little was said
                    // (a Codex chat's shim makes its own).
                    if shared.codex.is_none() {
                        write_checkpoint(tab, &mut shared, None);
                    }
                    tab.changed.notify_all();
                    shared.info = Some(info.clone());
                    tab.push(&mut shared, own("info", json!({ "info": info })));
                    if shared.state == ChatState::Starting {
                        shared.state = ChatState::Idle;
                        shared.since = now_ms();
                        tab.push(&mut shared, own("state", json!({ "state": ChatState::Idle })));
                    }
                    let held = std::mem::take(&mut shared.held);
                    match &shared.writer {
                        Some(writer) => {
                            let mut went = false;
                            for message in held {
                                went |= writer.send(message.line).is_ok();
                            }
                            shared.sent |= went;
                        }
                        // It is being closed: what was held is told of at its end.
                        None => shared.held = held,
                    }
                }
                self.chat_changed(tab, true);
            }
            Err(error) => {
                {
                    let mut shared = tab.lock();
                    if shared.generation != generation || !shared.running {
                        return;
                    }
                    tab.push(&mut shared, own("error", json!({ "reason": "initialize", "text": error })));
                }
                // No close: its end says it never started (`StartFailed`).
                end_process(tab, false);
            }
        }
    }

    /// A process that wakes is brought to where the one before it stood, before any message goes
    /// to it: the mode the chat was in and the lasting controls it had taken are asked of it again
    /// (each checked against what this process lists, one it refuses left out), and `info` keeps
    /// what only a turn tells of (the model, the tools, the servers), so the window's chips and
    /// lists stay as they were. Nothing for any other start.
    ///
    /// The mode is the one thing a message must not go without (held for a chat in plan mode, it
    /// would run in the mode of the start, which may be auto): a process that doesn't take it
    /// fails its wake with the CLI's error, as one that never answered `initialize` does. A mode
    /// no control of Pitwall's sets is one the start gave, and this process stands in it too.
    fn chat_woken(&self, tab: &ChatTab, generation: u64, info: &mut ChatInfo) -> Result<(), String> {
        let (was, kept) = {
            let shared = tab.lock();
            if shared.generation != generation || shared.rest != Rest::Waking {
                return Ok(());
            }
            (shared.info.clone().unwrap_or_default(), shared.kept.clone())
        };
        let (models, agents, styles) = (info.model_values(), info.agents.iter().map(|agent| agent.name.clone()).collect::<Vec<_>>(), info.output_styles.clone());
        let known = Known { models: &models, agents: &agents, styles: &styles };
        let ask = |control: &ChatControl| control::request_body(control, &known, &HashSet::new()).and_then(|body| self.chat_request(tab, generation, body)).is_ok();
        // A Codex chat's process opens in the mode, model and effort it stood in (`codex_setup`).
        let kept = if tab.agent == Agent::Codex { Vec::new() } else { kept };
        if let Some(mode) = was.permission_mode.clone().filter(|mode| tab.agent == Agent::Claude && info.permission_mode.as_ref() != Some(mode)) {
            if let Ok(body) = control::request_body(&ChatControl::SetMode { mode: mode.clone() }, &known, &HashSet::new()) {
                match self.chat_request(tab, generation, body) {
                    Ok(_) => info.permission_mode = Some(mode),
                    // The mode its start gave it is the one it stands in, asked or not.
                    Err(_) if mode == tab.start.mode.word() => {}
                    Err(error) => return Err(error),
                }
            }
        }
        for control in &kept {
            ask(control);
        }
        info.version = info.version.take().or(was.version);
        info.model = info.model.take().or(was.model);
        info.output_style = info.output_style.take().or(was.output_style);
        info.fast_mode_state = info.fast_mode_state.take().or(was.fast_mode_state);
        info.skills = info.skills.take().or(was.skills);
        info.tools = info.tools.take().or(was.tools);
        info.mcp_servers = info.mcp_servers.take().or(was.mcp_servers);
        info.plugins = info.plugins.take().or(was.plugins);
        info.terminal_commands = info.terminal_commands.take().or(was.terminal_commands);
        info.cwd = info.cwd.take().or(was.cwd);
        info.session_id = info.session_id.take().or(was.session_id);
        Ok(())
    }

    /// A request of the core's to the process (`body`), its reply waited for `REPLY_WAIT`: the
    /// CLI's `response`, or its error. A reply that comes later is dropped.
    fn chat_request(&self, tab: &ChatTab, generation: u64, body: Value) -> Result<Value, String> {
        self.chat_ask(tab, generation, body, REPLY_WAIT)
    }

    /// The radio's skills for a Claude chat: the plugin they are in (`mcp::chat_plugin`, beside
    /// the settings), written as the radio's switches stand, while Claude's radio is on and some
    /// skill's tools are all switched on; else none.
    fn chat_skills(&self) -> Option<PathBuf> {
        let on: Vec<String> = {
            let inner = self.lock();
            if !(inner.settings.radio.on && super::agents::agent_on(&inner, Agent::Claude)) {
                return None;
            }
            crate::mcp::TOOLS.iter().filter(|tool| inner.settings.radio.allows(tool.name)).map(|tool| tool.name.to_string()).collect()
        };
        let root = self.cfg.settings_file.with_file_name(crate::mcp::CHAT_PLUGIN_DIR);
        match crate::mcp::chat_plugin(&root, &on) {
            Ok(any) => (any && root.is_absolute()).then_some(root),
            Err(error) => {
                eprintln!("[pitwall] chat skills: {error}");
                None
            }
        }
    }

    /// `chat_request` with its own wait.
    fn chat_ask(&self, tab: &ChatTab, generation: u64, body: Value, wait: Duration) -> Result<Value, String> {
        let id = control::request_id();
        let (reply, replied) = mpsc::channel();
        {
            let mut shared = tab.lock();
            if shared.generation != generation || !shared.running {
                return Err(not_running());
            }
            let line = control::request_line(&id, body).to_string();
            shared.writer.as_ref().ok_or_else(not_running)?.send(line).map_err(|_| not_running())?;
            shared.replies.insert(id.clone(), reply);
            shared.active = Instant::now();
        }
        match replied.recv_timeout(wait) {
            Ok(result) => result,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                tab.lock().replies.remove(&id);
                Err(t!("chatCore.error.noAnswer"))
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(not_running()),
        }
    }

    /// One frame of the process, read: replies to the core's requests taken, cards held,
    /// `keep_alive` dropped, the state, the title and what it tells of itself kept, the rest
    /// passed on as it came, made fit for the window (`wire::sanitize`); an untitled session named
    /// once a message's turn began (`chat_name`). Always reads on.
    fn chat_frame(self: &Arc<Self>, tab: &Arc<ChatTab>, generation: u64, mut frame: Value, seq: u64) -> bool {
        let (mut state, mut title, mut adopted, mut name, mut remote) = (false, false, None, None, false);
        // Delta's conversation reset in place (`/clear`): what belonged to the one before goes.
        let mut cleared = false;
        // What a Claude chat's CLI said of the account's limits, for the Fuel page (`usage::hear`).
        let mut heard = None;
        {
            let mut shared = tab.lock();
            if shared.generation != generation || !shared.running {
                return true;
            }
            // An answer the core wrote, as the holder logged it (`answered_in`): the card it
            // answered is closed, if it still stands (a chat taken back whose last Pitwall answered
            // it after its checkpoint).
            if frame.get("type").and_then(Value::as_str) == Some("pitwall") && frame.get("kind").and_then(Value::as_str) == Some("answered") {
                shared.covered = shared.covered.max(seq);
                let request = frame.get("requestId").and_then(Value::as_str).unwrap_or_default();
                let Some(at) = shared.pending.iter().position(|pending| pending.id == request) else {
                    return true;
                };
                shared.pending.remove(at);
                tab.push(&mut shared, own("answered", json!({ "requestId": request })));
                drop(shared);
                self.chat_changed(tab, true);
                return true;
            }
            // A Codex chat's checkpoint, which its shim makes: the tab took every frame of the
            // holder's log up to its seq.
            if frame.get("type").and_then(Value::as_str) == Some("pitwall") && frame.get("kind").and_then(Value::as_str) == Some("checkpoint") {
                shared.covered = shared.covered.max(frame.get("seq").and_then(Value::as_u64).unwrap_or(0));
                let shim = frame.get_mut("shim").map(Value::take);
                write_checkpoint(tab, &mut shared, shim);
                return true;
            }
            // A Claude chat's, every `CHECKPOINT_EVERY` lines, where the last frame left it.
            if seq > 0 {
                if shared.codex.is_none() && shared.covered >= shared.checked + CHECKPOINT_EVERY {
                    write_checkpoint(tab, &mut shared, None);
                }
                shared.covered = seq;
            }
            // After a reset the process goes on under a new session: the tab's from then on, with
            // no log until a message goes to it, and no dry run or name of the last.
            if shared.reset {
                let next = frame.get("session_id").and_then(Value::as_str).filter(|id| is_uuid(id) && *id != shared.session.as_str()).map(str::to_string);
                if let Some(next) = next {
                    adopted = Some((std::mem::replace(&mut shared.session, next.clone()), next));
                    shared.reset = false;
                    shared.sent = false;
                    shared.dry_runs.clear();
                    shared.title = None;
                    shared.naming = false;
                    state = true;
                }
            }
            let kind = frame.get("type").and_then(Value::as_str).unwrap_or_default().to_string();
            let subtype = frame.get("subtype").and_then(Value::as_str).unwrap_or_default().to_string();
            if matches!(kind.as_str(), "user" | "assistant") {
                stamp(&mut frame);
                // The conversation's own (not a subagent's): where the session's log stands.
                if frame.get("parent_tool_use_id").is_none_or(Value::is_null) {
                    if let Some(uuid) = frame.get("uuid").and_then(Value::as_str).filter(|uuid| is_uuid(uuid)) {
                        shared.last = Some(uuid.to_string());
                    }
                }
            }
            // The CLI took a queued message in (its echo, its lifecycle past `queued`); a turn over,
            // what still waits starts the next one with its echo, which a chat taken back replays.
            if !shared.queued.is_empty() {
                let took = match kind.as_str() {
                    "user" if frame.get("isReplay").and_then(Value::as_bool) == Some(true) => frame.get("uuid").and_then(Value::as_str),
                    "command_lifecycle" if frame.get("state").and_then(Value::as_str) != Some("queued") => frame.get("command_uuid").and_then(Value::as_str),
                    _ => None,
                };
                if let Some(took) = took.map(str::to_string) {
                    shared.queued.retain(|(uuid, _)| *uuid != took);
                }
                if kind == "result" {
                    shared.queued.clear();
                }
            }
            note_work(&mut shared, &kind, &subtype, &frame);
            if unsaid(&shared, &kind, &subtype) {
                return true;
            }
            match (kind.as_str(), subtype.as_str()) {
                ("control_response", _) => {
                    take_reply(&mut shared, &frame);
                    return true;
                }
                ("control_request", _) => {
                    let Some(id) = frame.get("request_id").and_then(Value::as_str).map(str::to_string) else {
                        return true;
                    };
                    let asked = frame.pointer("/request/subtype").and_then(Value::as_str).unwrap_or_default();
                    // `hook_callback`, `mcp_message` and whatever else: Pitwall registered none.
                    if !control::is_card(asked) {
                        if let Some(writer) = &shared.writer {
                            let _ = writer.send(control::error_line(&id, UNSERVED).to_string());
                        }
                        return true;
                    }
                    wire::sanitize(&mut frame);
                    let request = frame.get("request").cloned().unwrap_or(Value::Null);
                    shared.pending.push(Pending { id, request, at: now_ms() });
                    tab.push(&mut shared, frame);
                    state = true;
                }
                ("control_cancel_request", _) => {
                    let id = frame.get("request_id").and_then(Value::as_str).unwrap_or_default().to_string();
                    let before = shared.pending.len();
                    shared.pending.retain(|pending| pending.id != id);
                    state = shared.pending.len() != before;
                    tab.push(&mut shared, frame);
                }
                ("keep_alive", _) => return true,
                ("system", "session_state_changed") => {
                    if let Some(now) = frame.get("state").and_then(Value::as_str).and_then(ChatState::parse) {
                        state = set_state(&mut shared, now);
                        if state {
                            tab.push(&mut shared, own("state", json!({ "state": now })));
                        }
                        // The message's turn began: the session has it, and a log to keep a title.
                        if now == ChatState::Running {
                            let from = shared.title_from.take();
                            // The Codex shim saves a first-message name through `thread/name/set`.
                            if let Some(from) = from.filter(|_| tab.agent == Agent::Claude && shared.title.is_none() && !shared.naming) {
                                shared.naming = true;
                                name = Some((shared.session.clone(), from));
                            }
                        }
                    }
                }
                // Remote Control's bridge: the window is told whether it is up or why it went, never
                // the CLI's `detail`.
                ("system", "bridge_state") => {
                    let said = frame.get("state").and_then(Value::as_str).unwrap_or_default();
                    match bridge_word(said) {
                        "off" => remote = shared.remote_off(tab, if said == "policy_disabled" { "policy" } else { "failed" }),
                        word => {
                            let was = shared.remote_view();
                            shared.bridge = Some(word);
                            let now = shared.remote_view();
                            if now.is_some() && now != was {
                                tab.push(&mut shared, own("remote", json!({ "remote": now })));
                            }
                        }
                    }
                }
                ("system", "session_title_changed") => {
                    let named = frame.get("title").and_then(Value::as_str).map(clean_title);
                    if let Some(named) = named.filter(|named| !named.is_empty()) {
                        title = shared.title.as_deref() != Some(named.as_str());
                        shared.title = Some(named);
                    }
                    tab.push(&mut shared, frame);
                }
                ("system", "init" | "status" | "commands_changed") => {
                    let changed = shared.info.as_mut().is_some_and(|info| info.take(&frame));
                    tab.push(&mut shared, frame);
                    if changed {
                        let info = shared.info.clone();
                        tab.push(&mut shared, own("info", json!({ "info": info })));
                    }
                }
                ("conversation_reset", _) => {
                    shared.reset = true;
                    cleared = tab.pilot;
                    tab.push(&mut shared, frame);
                    if let Some(info) = shared.info.clone() {
                        tab.push(&mut shared, own("info", json!({ "info": info })));
                    }
                }
                ("result", _) => {
                    wire::sanitize(&mut frame);
                    tab.push(&mut shared, frame);
                    // The turn is over: no card of it is still open, but a background subagent's.
                    state |= tab.close_pending(&mut shared, false);
                }
                // The CLI read the account's limits off its own answer: no request is made for them.
                ("rate_limit_event", _) => {
                    if tab.agent == Agent::Claude {
                        heard = crate::usage::heard_of(&frame, now_ms() as i64);
                    }
                    wire::sanitize(&mut frame);
                    tab.push(&mut shared, frame);
                }
                _ => {
                    wire::sanitize(&mut frame);
                    tab.push(&mut shared, frame);
                }
            }
        }
        if cleared {
            self.assistant_reset(tab.id);
        }
        if let Some((was, now)) = adopted {
            // Nothing opens the new session again while its Claude runs here; the last is free.
            {
                let mut cache = self.sessions_cache();
                if cache.reopened.get(&was) == Some(&tab.id) {
                    cache.reopened.remove(&was);
                }
                cache.reopened.insert(now, tab.id);
            }
            self.chat_meta_sent(tab);
            // Delta's Codex thread takes its id from Codex: its record follows (`assistant.json`).
            if tab.pilot {
                self.assistant_adopted(tab.id, &was);
            }
        }
        if state || title || remote {
            self.chat_changed(tab, state);
        }
        if let Some((session, from)) = name {
            self.chat_name(tab, generation, session, from);
        }
        if let Some(heard) = heard {
            let account = tab.account().map_or_else(|| crate::accounts::MAIN.to_string(), |(id, _)| id);
            self.emit(CoreEvent::FuelHeard { account, heard });
        }
        true
    }

    /// Names `session`, which has no title, from `from`, the message its turn began with, as
    /// Claude Code names a session in its terminal: it names none itself in a `-p` run that no
    /// SDK started (`CLAUDE_CODE_ENTRYPOINT` `sdk-cli`, a chat's). The CLI writes the title into
    /// the session's log as its `ai-title`, and it becomes the tab's name unless the user named
    /// the tab. A session whose log has a title already (one opened again) is not asked about;
    /// one the CLI finds nothing to name from waits for the next message.
    fn chat_name(self: &Arc<Self>, tab: &Arc<ChatTab>, generation: u64, session: String, from: String) {
        let core = Arc::clone(self);
        let tab = Arc::clone(tab);
        thread::spawn(move || {
            let titled = match core.claude.lock() {
                Ok(mut watch) => watch.peek(&session, &tab.path).is_some_and(|known| known.title.is_some()),
                Err(_) => true,
            };
            let named = if titled {
                None
            } else {
                core.chat_request(&tab, generation, control::generate_title(&from)).ok().and_then(|reply| reply.get("title").and_then(Value::as_str).map(clean_title)).filter(|title| !title.is_empty())
            };
            let changed = {
                let mut shared = tab.lock();
                if shared.generation != generation {
                    return;
                }
                shared.naming = false;
                match named {
                    Some(named) if shared.session == session && shared.title.is_none() => {
                        shared.title = Some(named);
                        true
                    }
                    _ => false,
                }
            };
            if changed {
                core.chat_changed(&tab, false);
            }
        });
    }

    /// The process wrote what can't be read (`End`): the tab says so, and the process is ended.
    fn chat_wire_lost(&self, tab: &Arc<ChatTab>, generation: u64, end: End) {
        {
            let mut shared = tab.lock();
            if shared.generation != generation || !shared.running {
                return;
            }
            shared.wire_lost = true;
            let text = if end == End::TooLong { t!("chatCore.error.lineTooLong") } else { t!("chatCore.error.wire") };
            tab.push(&mut shared, own("error", json!({ "reason": "wire", "text": text })));
        }
        let tab = Arc::clone(tab);
        thread::spawn(move || end_process(&tab, false));
    }

    /// The process ended (reaped): why, as the window is told (`chat-exit`), every card closed,
    /// the tab `exited` until it is closed or started again; a closed tab goes now.
    ///
    /// The process of a chat that falls asleep (`Rest::Falling`) ends unsaid: the tab stays idle
    /// with what it holds, tells the window nothing, and wakes at once when something was sent or
    /// asked meanwhile.
    fn chat_ended(self: &Arc<Self>, tab: &Arc<ChatTab>, generation: u64, code: Option<i32>, end: End, stderr: &str) {
        let (pid, gone, wake) = {
            let mut shared = tab.lock();
            if shared.generation != generation {
                return;
            }
            // Pitwall ended it (a restart, an account move), or it ended by itself.
            let why = if shared.closing { "ended" } else { "exited" };
            shared.remote_off(tab, why);
            // Its holder is let go by its reader (`chat_held`).
            shared.hold = None;
            if shared.rest == Rest::Falling {
                shared.running = false;
                shared.ready = false;
                shared.writer = None;
                shared.closing = false;
                shared.replies.clear();
                shared.background.clear();
                shared.streams.clear();
                tab.close_pending(&mut shared, true);
                // Whatever it said last: asleep, the tab stands idle.
                if shared.state != ChatState::Idle {
                    shared.state = ChatState::Idle;
                    shared.since = now_ms();
                    tab.push(&mut shared, own("state", json!({ "state": ChatState::Idle })));
                }
                let wake = !shared.gone && (shared.roused || !shared.held.is_empty());
                shared.roused = false;
                shared.rest = if wake { Rest::Waking } else { Rest::Asleep };
                tab.changed.notify_all();
                shared.slept_pid = shared.pid;
                (shared.pid.take(), shared.gone, wake)
            } else {
                let reason = if end != End::Eof || shared.wire_lost {
                    ChatExitReason::Error
                } else if shared.closing {
                    ChatExitReason::Closed
                } else if stderr.contains("No conversation found") {
                    ChatExitReason::NotFound
                } else if !shared.ready {
                    ChatExitReason::StartFailed
                } else if code == Some(0) {
                    ChatExitReason::Closed
                } else {
                    ChatExitReason::Error
                };
                shared.running = false;
                shared.ready = false;
                shared.writer = None;
                shared.replies.clear();
                shared.background.clear();
                tab.close_pending(&mut shared, true);
                // What was held for it never went: handed back (`give_back`).
                let told = (reason != ChatExitReason::Closed).then(|| last_bytes(stderr, STDERR_TOLD).to_string()).filter(|text| !text.trim().is_empty());
                tab.exited(&mut shared, code, reason, told);
                (shared.pid.take(), shared.gone, false)
            }
        };
        if gone {
            let mut chats = self.chats();
            if chats.get(&tab.id).is_some_and(|known| Arc::ptr_eq(known, tab)) {
                chats.remove(&tab.id);
            }
        }
        self.tab_gone(pid);
        self.record_pids();
        if gone {
            self.refresh_claude();
        } else {
            self.chat_changed(tab, true);
        }
        if wake {
            self.chat_rouse(tab);
        }
    }

    /// Starts the process of a chat asleep again, off the caller's thread (`Rest::Waking` is set
    /// by whoever asks, so it is asked once).
    fn chat_rouse(self: &Arc<Self>, tab: &Arc<ChatTab>) {
        let (core, tab) = (Arc::clone(self), Arc::clone(tab));
        thread::spawn(move || core.chat_wake(&tab));
    }

    /// The process of a chat asleep starts again on the session it holds (`session_now`, as a
    /// restart's does), with the account and the start it had; the tab is told nothing of it. It
    /// needs no `open_once`: asleep, the tab held its session all along (`chat_alive`). Only a
    /// wake that can't be (its project no longer listed, Claude turned off, the session running
    /// elsewhere since, a start that failed) leaves the tab `exited` with its reason, what was
    /// held for it handed back.
    fn chat_wake(self: &Arc<Self>, tab: &Arc<ChatTab>) {
        let (session, mine) = {
            let shared = tab.lock();
            (shared.session.clone(), shared.pid.filter(|_| shared.running))
        };
        // What stands for it, or its own process: neither is another's.
        let own = |lineage: &[u32]| lineage.contains(&resting_pid(tab.id)) || mine.is_some_and(|pid| lineage.contains(&pid));
        let failed = if !self.is_listed(&tab.path) {
            // As for every other start (`chat_made`): a chat runs in a listed project's folder only.
            Some((ChatExitReason::StartFailed, Some(t!("core.error.depsNotListed", path = tab.path.as_str()))))
        } else if !self.agent_on(tab.agent) {
            Some((ChatExitReason::StartFailed, Some(agent_off(tab.agent))))
        } else if matches!(self.liveness_of(tab.agent, &session), Liveness::Running { lineage, .. } if !own(&lineage)) {
            Some((ChatExitReason::Elsewhere, None))
        } else {
            self.start_chat(tab, self.session_now(tab, &session), true).err().map(|error| (ChatExitReason::StartFailed, Some(error)))
        };
        let Some((reason, why)) = failed else {
            return;
        };
        {
            let mut shared = tab.lock();
            if shared.gone || shared.rest != Rest::Waking || shared.running {
                return;
            }
            tab.exited(&mut shared, None, reason, why);
        }
        // The running sessions are read again: this one no longer stands among them.
        self.tab_gone(None);
        self.chat_changed(tab, true);
    }

    /// Before something needs the chat's process: one asleep is woken, and its process waited
    /// for until it is ready (or gone). An agent that is off is started for nothing: the chat
    /// stays asleep.
    fn chat_awake(self: &Arc<Self>, tab: &Arc<ChatTab>) -> Result<(), String> {
        if tab.lock().rest == Rest::Awake {
            return Ok(());
        }
        let on = self.agent_on(tab.agent);
        let rouse = {
            let mut shared = tab.lock();
            match shared.rest {
                Rest::Asleep if !on => return Err(agent_off(tab.agent)),
                Rest::Asleep => {
                    shared.rest = Rest::Waking;
                    true
                }
                Rest::Falling => {
                    shared.roused = true;
                    false
                }
                Rest::Waking | Rest::Awake => false,
            }
        };
        if rouse {
            self.chat_rouse(tab);
        }
        let deadline = Instant::now() + REPLY_WAIT;
        let mut shared = tab.lock();
        loop {
            if shared.rest == Rest::Awake {
                return if shared.running && shared.ready { Ok(()) } else { Err(not_running()) };
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(t!("chatCore.error.noAnswer"));
            }
            shared = tab.changed.wait_timeout(shared, left).map(|(shared, _)| shared).unwrap_or_else(|poisoned| poisoned.into_inner().0);
        }
    }

    /// Chat tab `id` kept awake, or let sleep again (`awake` false), at a session's word over the
    /// radio (`tab_keep_awake`): one asleep, or falling asleep, is woken and waited for. Whether it
    /// was asleep; none when the tab is no chat.
    pub(super) fn chat_keep_awake(self: &Arc<Self>, id: u64, awake: bool) -> Option<Result<bool, String>> {
        let tab = self.chat(id)?;
        let asleep = {
            let mut shared = tab.lock();
            shared.awake = awake;
            shared.rest != Rest::Awake
        };
        if awake && asleep {
            return Some(self.chat_awake(&tab).map(|_| true));
        }
        Some(Ok(asleep))
    }

    /// Where chat tab `id` stands for the radio's list (`tab_list`): its state, whether it sleeps
    /// (it wakes as soon as anything needs it) and whether a session keeps it awake.
    pub(super) fn chat_rest_of(&self, id: u64) -> Option<(ChatState, bool, bool)> {
        let tab = self.chat(id)?;
        let shared = tab.lock();
        Some((shared.state, shared.rest != Rest::Awake, shared.awake))
    }

    /// A chat asleep, or falling asleep, is taken out of it before its tab ends its chat
    /// (`chat_to_terminal`): one with no process stands as one whose process was closed, one
    /// whose process is still ending ends as closed.
    fn chat_unrest(&self, tab: &ChatTab) {
        let mut shared = tab.lock();
        match shared.rest {
            Rest::Falling => {
                shared.rest = Rest::Awake;
                shared.roused = false;
            }
            Rest::Asleep | Rest::Waking if !shared.running => tab.exited(&mut shared, None, ChatExitReason::Closed, None),
            _ => {}
        }
    }

    /// The tab's view brought level with its chat (its state and title, its name from the title
    /// unless the user named it); the watch told when its state changed (`refresh`).
    fn chat_changed(&self, tab: &ChatTab, refresh: bool) {
        let (state, title, session, remote) = {
            let shared = tab.lock();
            if shared.gone {
                return;
            }
            (shared.state, shared.title.clone(), shared.session.clone(), shared.remote.is_some())
        };
        let changed = {
            let mut inner = self.lock();
            match inner.terminal_list.iter_mut().find(|view| view.id == tab.id) {
                Some(view) => {
                    let chat = ChatView { session: Some(session), state, title: title.clone(), remote, agent: tab.agent };
                    let mut changed = view.chat.as_ref() != Some(&chat);
                    view.chat = Some(chat);
                    if let Some(name) = title.filter(|_| !view.renamed).map(|title| tab_name(&title)).filter(|name| !name.is_empty() && *name != view.name) {
                        view.name = name;
                        changed = true;
                    }
                    changed
                }
                None => false,
            }
        };
        if changed {
            self.notify();
        }
        if refresh {
            self.refresh_claude();
        }
    }

    /// The thread that sends tab `id`'s frames to the window: gathered for `BATCH` after the first,
    /// as one event, and the process's end after them. It ends with the tab. While the panel
    /// doesn't show the tab (`Shown`), what a turn streams (`waits`) gathers for `Shown::hold`
    /// instead; any other frame, the tab shown (`Out::Shown`) or the process's end sends what is
    /// held, as a tab shown would have.
    fn send_chat_events(&self, id: u64, events: mpsc::Receiver<Out>) {
        let sink = Arc::clone(&self.sink);
        let shown = Arc::clone(&self.shown);
        thread::spawn(move || {
            while let Ok(first) = events.recv() {
                let mut deadline = Instant::now() + if shown.has(id) { BATCH } else { shown.hold() };
                let (mut frames, mut seq, mut exit) = (Vec::new(), 0, None);
                let mut next = Some(first);
                while let Some(out) = next.take() {
                    match out {
                        Out::Frame(n, frame) => {
                            if !waits(&frame) {
                                deadline = deadline.min(Instant::now() + BATCH);
                            }
                            seq = n;
                            frames.push(frame);
                        }
                        // With whatever came before the word did, and no later.
                        Out::Shown => deadline = Instant::now(),
                        Out::Exit { code, reason, stderr } => {
                            exit = Some(CoreEvent::ChatExit { id, code, reason, stderr });
                            break;
                        }
                    }
                    next = events.recv_timeout(deadline.saturating_duration_since(Instant::now())).ok();
                }
                if !frames.is_empty() {
                    sink(CoreEvent::Chat { id, seq, frames });
                }
                if let Some(exit) = exit {
                    sink(exit);
                }
            }
        });
    }

    /// The chats among `ids` are shown now: what their threads hold goes to the window at once.
    pub(super) fn chats_shown(&self, ids: &[u64]) {
        let chats = self.chats();
        for tab in ids.iter().filter_map(|id| chats.get(id)) {
            let _ = tab.out.send(Out::Shown);
        }
    }

    /* ---------- the window's commands ---------- */

    /// Sends the user's message: the uuid the core mints for it (the window's to rewind to), with
    /// the `!` runs since the last message before its text.
    ///
    /// A chat asleep holds it and wakes: it goes to the process once that is ready, in the order
    /// sent, and comes back (`unsent`) should the process not start. While Claude is off nothing
    /// is started, and a chat asleep takes no message.
    pub fn chat_send(self: &Arc<Self>, id: u64, message: ChatOutgoing) -> Result<String, String> {
        let tab = self.chat(id).ok_or_else(gone)?;
        let asleep = tab.lock().rest == Rest::Asleep;
        if asleep && !self.agent_on(tab.agent) {
            return Err(agent_off(tab.agent));
        }
        // Codex reads no document a message carries.
        if tab.agent == Agent::Codex && !message.documents.is_empty() {
            return Err(t!("chatCore.codex.documents"));
        }
        let mut shared = tab.lock();
        if !shared.running && shared.rest == Rest::Awake {
            return Err(not_running());
        }
        message.checked(!shared.carry.is_empty())?;
        let uuid = new_uuid();
        let line = wire::user_message(&message, &uuid, &shared.carry).to_string();
        // The holder takes a line of at most `LINE_CAP` with its newline; a longer one would never
        // reach the agent, so it is refused here rather than shown as sent.
        if line.len() >= hold::LINE_CAP {
            return Err(t!("chatCore.error.tooLarge"));
        }
        let carry = shared.carry.clone();
        let wake = shared.send(Waiting { uuid: uuid.clone(), line, text: message.text.clone(), carry })?;
        shared.title_from = title_source(&message.text);
        shared.carry.clear();
        // The turn it starts may change the files a dry run listed: it is asked again.
        shared.dry_runs.clear();
        let (live, held) = echoed(&uuid, &message);
        // Behind a turn under way it waits in the CLI's queue: kept for a chat taken back, with a
        // checkpoint now, so that a crash before the next one finds it too.
        if tab.agent == Agent::Claude && matches!(shared.state, ChatState::Running | ChatState::RequiresAction) {
            shared.queued.push((uuid.clone(), held.clone()));
            let over = shared.queued.len().saturating_sub(QUEUED_KEEP);
            shared.queued.drain(..over);
            write_checkpoint(&tab, &mut shared, None);
        }
        tab.push_as(&mut shared, live, Some(held));
        drop(shared);
        if wake {
            self.chat_rouse(&tab);
        }
        Ok(uuid)
    }

    /// The user's answer to card `request`: only a card the CLI asked and still holds open, and
    /// only as `answer_body` builds it on that card's own request.
    pub fn chat_answer(&self, id: u64, request: &str, answer: &ChatAnswer) -> Result<(), String> {
        let tab = self.chat(id).ok_or_else(gone)?;
        {
            let mut shared = tab.lock();
            let at = shared.pending.iter().position(|pending| pending.id == request).ok_or_else(|| t!("chatCore.error.notPending"))?;
            let body = control::answer_body(&shared.pending[at].request, answer)?;
            let writer = shared.writer.as_ref().ok_or_else(not_running)?;
            writer.send(control::answer_line(request, body).to_string()).map_err(|_| not_running())?;
            // A rule allowed for the session lives in its process alone.
            if matches!(answer, ChatAnswer::Allow { always: Some(always), .. } if always.destination == "session") {
                shared.pinned = true;
            }
            shared.pending.remove(at);
            tab.push(&mut shared, own("answered", json!({ "requestId": request })));
        }
        self.chat_changed(&tab, true);
        Ok(())
    }

    /// Stops the turn under way (`cancel_queued`: and the messages queued behind it).
    pub fn chat_interrupt(&self, id: u64, cancel_queued: bool) -> Result<ChatInterruptReceipt, String> {
        let tab = self.chat(id).ok_or_else(gone)?;
        let generation = {
            let mut shared = tab.lock();
            // Asleep, or falling asleep: no turn is under way.
            if shared.resting() || shared.rest == Rest::Falling {
                return Ok(ChatInterruptReceipt::default());
            }
            if !shared.running {
                return Err(not_running());
            }
            shared.interrupted = true;
            shared.generation
        };
        let mut body = json!({ "subtype": "interrupt" });
        if cancel_queued {
            body["cancel_queued"] = Value::Bool(true);
        }
        let reply = self.chat_request(&tab, generation, body)?;
        let ids = |key: &str| -> Vec<String> { reply.get(key).and_then(Value::as_array).map(|ids| ids.iter().filter_map(Value::as_str).filter(|id| is_uuid(id)).map(str::to_string).collect()).unwrap_or_default() };
        let receipt = ChatInterruptReceipt { still_queued: ids("still_queued"), cancelled: ids("cancelled") };
        tab.withdraw(&mut tab.lock(), &receipt.cancelled);
        Ok(receipt)
    }

    /// One of the window's controls (`ChatControl`), checked against what the process said of
    /// itself, and the CLI's reply with what names the account taken out (`scrub_answer`).
    /// A chat asleep is woken for it first (`chat_awake`).
    pub fn chat_control(self: &Arc<Self>, id: u64, control: &ChatControl) -> Result<Value, String> {
        let tab = self.chat(id).ok_or_else(gone)?;
        if tab.pilot && !pilot_takes(control) {
            return Err(refused());
        }
        self.chat_needing(&tab, || self.chat_control_now(&tab, control))
    }

    /// Does what needs the chat's process (`ask`), one asleep woken for it first (`chat_awake`).
    /// A chat that started to fall asleep just as it was asked has no process for it: it is
    /// woken and asked again, once.
    fn chat_needing<T>(self: &Arc<Self>, tab: &Arc<ChatTab>, ask: impl Fn() -> Result<T, String>) -> Result<T, String> {
        self.chat_awake(tab)?;
        match ask() {
            Err(error) if error == not_running() && tab.lock().rest != Rest::Awake => {
                self.chat_awake(tab)?;
                ask()
            }
            result => result,
        }
    }

    /// `chat_control`, of the process the chat has now.
    fn chat_control_now(&self, tab: &ChatTab, control: &ChatControl) -> Result<Value, String> {
        let (generation, models, agents, styles, dry_runs) = {
            let shared = tab.lock();
            if !shared.running || !shared.ready {
                return Err(not_running());
            }
            let info = shared.info.clone().unwrap_or_default();
            (shared.generation, info.model_values(), info.agents.iter().map(|agent| agent.name.clone()).collect::<Vec<_>>(), info.output_styles.clone(), shared.dry_runs.clone())
        };
        let known = Known { models: &models, agents: &agents, styles: &styles };
        let body = match tab.agent {
            Agent::Claude => control::request_body(control, &known, &dry_runs)?,
            Agent::Codex => codex_body(control, &known)?,
        };
        let mut reply = self.chat_request(tab, generation, body)?;
        // Taken back from the CLI's queue: no longer queued. One it couldn't take back (begun
        // already, or not there yet) stays until its echo takes it out, as it takes out any other.
        if let ChatControl::CancelQueued { message } = control {
            if reply.get("cancelled").and_then(Value::as_bool) == Some(true) {
                tab.withdraw(&mut tab.lock(), std::slice::from_ref(message));
            }
        }
        if let ChatControl::RemoteControl { on } = control {
            return self.chat_remote(tab, generation, *on, &reply);
        }
        if let ChatControl::RewindFiles { message, dry_run } = control {
            let mut shared = tab.lock();
            if !dry_run {
                shared.dry_runs.remove(message);
            } else if reply.get("canRewind").and_then(Value::as_bool) == Some(true) {
                shared.dry_runs.insert(message.clone());
            }
        }
        // What the process took and a later one must be told again (`chat_woken`), or can't be.
        {
            let mut shared = tab.lock();
            if shared.generation == generation {
                match control {
                    ChatControl::SetMode { mode } => {
                        let word = match tab.agent {
                            Agent::Claude => ChatMode::parse(mode).map(|mode| mode.word().to_string()),
                            Agent::Codex => CodexChatMode::parse(mode).map(|mode| mode.word().to_string()),
                        };
                        if let (Some(info), Some(word)) = (shared.info.as_mut(), word) {
                            info.permission_mode = Some(word);
                        }
                    }
                    ChatControl::McpToggle { .. } => shared.pinned = true,
                    control if lasting(control) => {
                        shared.kept.retain(|kept| std::mem::discriminant(kept) != std::mem::discriminant(control));
                        shared.kept.push(control.clone());
                    }
                    _ => {}
                }
            }
        }
        // The mode the user picked in a Codex chat is the next new one's (`ChatSettings::codex_mode`).
        if let (Agent::Codex, ChatControl::SetMode { mode }) = (tab.agent, control) {
            self.note_codex_mode(mode);
        }
        wire::scrub_answer(&mut reply);
        if !control.carries_content() {
            wire::scrub_emails(&mut reply);
        }
        Ok(reply)
    }

    /// Remote Control turned on or off (`ChatControl::RemoteControl`): of the CLI's answer only the
    /// session's address is kept (`connect_url` and the bridge's ids are dropped), and only one on
    /// claude.ai; the window is given that address alone.
    fn chat_remote(&self, tab: &ChatTab, generation: u64, on: bool, reply: &Value) -> Result<Value, String> {
        let url = reply.get("session_url").and_then(Value::as_str).filter(|url| remote_url(url)).map(str::to_string);
        {
            let mut shared = tab.lock();
            if shared.generation != generation {
                return Err(not_running());
            }
            if !on {
                shared.remote_off(tab, "off");
            } else {
                let Some(url) = url.clone() else {
                    return Err(t!("chatCore.error.remoteNoAddress"));
                };
                let was = shared.remote_view();
                shared.remote = Some(url);
                let now = shared.remote_view();
                if now != was {
                    tab.push(&mut shared, own("remote", json!({ "remote": now })));
                }
            }
        }
        self.chat_changed(tab, false);
        Ok(json!({ "url": if on { url } else { None } }))
    }

    /// The page of a chat's earlier turns before `cursor` (the `older` of its `history` frame, or
    /// of the last page): a Claude chat's read again from its session's log where the first read
    /// found them (`history::Older`), a Codex chat's asked of Codex from the cursor it gave
    /// (`thread/turns/list`, the shim's `pitwall_older`; one asleep is woken for it). Kept nowhere:
    /// the window holds what it shows.
    pub fn chat_older(self: &Arc<Self>, id: u64, cursor: &Value) -> Result<ChatOlder, String> {
        let tab = self.chat(id).ok_or_else(gone)?;
        match tab.agent {
            Agent::Claude => {
                let before = cursor.as_u64().and_then(|before| usize::try_from(before).ok()).ok_or_else(refused)?;
                let page = tab.older.get().ok_or_else(refused)?.page(before).ok_or_else(|| t!("chatCore.error.noLog"))?;
                let older = (page.before > 0).then(|| json!({ "cursor": page.before, "turns": page.turns }));
                Ok(ChatOlder { frames: page.frames, older })
            }
            Agent::Codex => {
                let cursor = cursor.as_str().filter(|cursor| !cursor.is_empty() && cursor.len() <= CURSOR_MAX).ok_or_else(refused)?;
                let reply = self.chat_needing(&tab, || {
                    let generation = {
                        let shared = tab.lock();
                        if !shared.running || !shared.ready {
                            return Err(not_running());
                        }
                        shared.generation
                    };
                    self.chat_request(&tab, generation, json!({ "subtype": "pitwall_older", "cursor": cursor }))
                })?;
                let frames = reply.get("frames").and_then(Value::as_array).cloned().unwrap_or_default();
                let older = reply.get("older").filter(|older| !older.is_null()).cloned();
                Ok(ChatOlder { frames, older })
            }
        }
    }

    /// Whether chat `id`'s process runs now (none: no such chat): a phone's look at its past never
    /// wakes one asleep.
    pub(super) fn chat_is_up(&self, id: u64) -> Option<bool> {
        let tab = self.chat(id)?;
        let shared = tab.lock();
        Some(shared.running && shared.ready)
    }

    /// What the tab holds after frame `since`, its state, what it knows of the process and the
    /// cards still open: for a window that draws it again.
    pub fn chat_buffer(&self, id: u64, since: u64) -> Result<ChatBuffer, String> {
        let tab = self.chat(id).ok_or_else(gone)?;
        let shared = tab.lock();
        Ok(ChatBuffer {
            seq: shared.seq,
            frames: shared.frames.iter().filter(|held| held.n > since).map(|held| held.frame.clone()).collect(),
            state: shared.state,
            info: shared.info.clone(),
            pending: shared.pending.iter().map(|pending| ChatPending { request_id: pending.id.clone(), request: pending.request.clone() }).collect(),
            remote: shared.remote_view(),
            turn_began: if matches!(shared.state, ChatState::Running | ChatState::RequiresAction) { shared.turn_began } else { 0 },
        })
    }

    /// A page of what tab `id` holds for a phone: the newest frames before frame `before` (all of
    /// them without one) that fit on a page (`newest_fitting`), read under the same lock as the
    /// buffer's sequence, so that what follows it comes as its events.
    pub fn chat_page(&self, id: u64, before: Option<u64>, budget: usize, alone: usize) -> Result<ChatPage, String> {
        #[derive(serde::Deserialize)]
        struct Head {
            older: Option<Value>,
        }
        let tab = self.chat(id).ok_or_else(gone)?;
        let shared = tab.lock();
        let held: Vec<&Held> = shared.frames.iter().filter(|held| before.is_none_or(|before| held.n < before)).collect();
        let weights: Vec<usize> = held.iter().map(|held| held.weight).collect();
        let (kept, next) = newest_fitting(&weights, budget, alone);
        let log = shared
            .frames
            .iter()
            .filter(|held| held.history)
            .find_map(|held| serde_json::from_str::<Head>(held.frame.get()).ok()?.older?.get("cursor").cloned());
        Ok(ChatPage {
            buffer: ChatBuffer {
                seq: shared.seq,
                frames: kept.iter().map(|&at| held[at].frame.clone()).collect(),
                state: shared.state,
                info: shared.info.clone(),
                pending: shared.pending.iter().map(|pending| ChatPending { request_id: pending.id.clone(), request: pending.request.clone() }).collect(),
                remote: shared.remote_view(),
                turn_began: if matches!(shared.state, ChatState::Running | ChatState::RequiresAction) { shared.turn_began } else { 0 },
            },
            rest: next.map(|at| held[at].n),
            log,
        })
    }

    /// A folder the user picked for Claude to work in too (`/add-dir`): `register_repo_root`.
    pub fn chat_add_dir(self: &Arc<Self>, id: u64, folder: &Path) -> Result<(), String> {
        let tab = self.chat(id).ok_or_else(gone)?;
        if !folder.is_dir() || tab.agent == Agent::Codex {
            return Err(refused());
        }
        self.chat_needing(&tab, || {
            let generation = {
                let shared = tab.lock();
                if !shared.ready {
                    return Err(not_running());
                }
                shared.generation
            };
            self.chat_request(&tab, generation, json!({ "subtype": "register_repo_root", "directory": folder.to_string_lossy() }))?;
            // Its process alone knows the folder.
            let mut shared = tab.lock();
            if shared.generation == generation {
                shared.pinned = true;
            }
            Ok(())
        })
    }

    /// The chat that exited starts again on its session (`session_now`). Never while it runs
    /// elsewhere, nor while another tab Claude may run it in holds it: it goes through
    /// `open_once`, as every opening of a session does.
    pub fn chat_restart(self: &Arc<Self>, id: u64) -> Result<(), String> {
        let tab = self.chat(id).ok_or_else(gone)?;
        let (running, session) = {
            let shared = tab.lock();
            // Asleep, it starts by itself when it is needed.
            (shared.running || shared.rest != Rest::Awake, shared.session.clone())
        };
        if running {
            return Ok(());
        }
        if !self.agent_on(tab.agent) {
            return Err(agent_off(tab.agent));
        }
        let elsewhere = || {
            let _ = tab.out.send(Out::Exit { code: None, reason: ChatExitReason::Elsewhere, stderr: None });
            Err(ELSEWHERE.to_string())
        };
        if let Liveness::Running { .. } = self.liveness_of(tab.agent, &session) {
            return elsewhere();
        }
        let start = || {
            self.start_chat(&tab, self.session_now(&tab, &session), false)?;
            self.chat_view(id).ok_or_else(gone)
        };
        match self.open_once(&session, start) {
            Opened::New(_) => Ok(()),
            // Its own process, started since by another restart.
            Opened::Held(held) if held == id => Ok(()),
            Opened::Held(_) | Opened::Opening => elsewhere(),
            Opened::Failed(error) => Err(error),
        }
    }

    /// The session a chat's next process runs on: going on with it once it has a log (a message
    /// that was only held left none), else the fork the tab was opened as (its copy is made with
    /// its first message), else a new one under its id.
    fn session_now(&self, tab: &ChatTab, session: &str) -> ChatSession {
        let kept = match tab.agent {
            // Delta's under its own account, which may keep its logs apart (`open_chat_as`).
            Agent::Claude if tab.pilot => self.assistant_claude_log(tab.account().map(|(id, _)| id).as_deref(), &tab.path, session).is_some(),
            Agent::Claude => self.session_log(session).is_some(),
            // A Codex thread is written down from its first turn on.
            Agent::Codex => self.codex_rollout(session).is_some(),
        };
        if kept {
            return ChatSession::Resume(session.to_string());
        }
        match &tab.origin {
            ChatSession::Fork { from, at, id } if id == session => ChatSession::Fork { from: from.clone(), at: at.clone(), id: id.clone() },
            _ => ChatSession::New(session.to_string()),
        }
    }

    /// Ends the chat and opens its session in the Claude Code terminal instead, in the tab's place,
    /// with its account: going on with it once it has turns, else a new session under its id. The
    /// chat's process has ended before the terminal's starts.
    pub fn chat_to_terminal(self: &Arc<Self>, id: u64) -> Result<TerminalView, String> {
        let tab = self.chat(id).ok_or_else(gone)?;
        // A fork no message went to has no session yet that the terminal could open from a log
        // (its cut is print mode's alone): it stays a chat, its process untouched.
        let (session, sent) = {
            let shared = tab.lock();
            (shared.session.clone(), shared.sent)
        };
        if !sent && matches!(self.session_now(&tab, &session), ChatSession::Fork { .. }) {
            return Err(t!("chatCore.error.noLog"));
        }
        self.chat_unrest(&tab);
        end_process(&tab, true);
        let (session, running, writes) = {
            let shared = tab.lock();
            (shared.session.clone(), shared.running, codex_mode_now(&tab, &shared).writes())
        };
        if running {
            return Err(t!("chatCore.error.stillRunning"));
        }
        let (name, renamed) = self.chat_view(id).map(|view| (view.name, view.renamed)).unwrap_or_default();
        let account = tab.account().map_or_else(|| crate::accounts::MAIN.to_string(), |(id, _)| id);
        // A chat that writes nothing as it stands (Read-only, Plan) goes on read-only there.
        let launch = match (tab.agent, self.session_now(&tab, &session)) {
            (agent, ChatSession::Resume(session)) => Launch::resume(agent, session, !writes),
            // A Codex thread with no turn yet has nothing the terminal could go on with.
            (Agent::Codex, ChatSession::New(_)) => {
                let mode = if writes { CodexMode::Normal } else { CodexMode::ReadOnly };
                Launch::Agent { prompt: None, start: Start { agent: Agent::Codex, codex: CodexStart { model: tab.codex.model, mode }, ..Start::default() }, images: None, session: None }
            }
            (_, ChatSession::New(session)) => {
                let mode = match tab.start.mode {
                    ChatMode::Plan => Mode::Plan,
                    ChatMode::AcceptEdits => Mode::AcceptEdits,
                    _ => Mode::Normal,
                };
                Launch::Agent { prompt: None, start: Start { model: tab.start.model, mode, ..Start::default() }, images: None, session: Some(session) }
            }
            // Its message went but left no log: a restart makes the fork again.
            (_, ChatSession::Fork { .. }) => return Err(t!("chatCore.error.noLog")),
        };
        let open = || self.open_terminal_with(&tab.path, &launch, Some(name.clone()), renamed, None, false, Some(&account));
        let view = match self.open_once(&session, open) {
            Opened::New(view) => view,
            Opened::Held(_) | Opened::Opening => return Err(ELSEWHERE.into()),
            Opened::Failed(error) => return Err(error),
        };

        // The terminal takes the chat's place: in the tabs' order, in the panes, on its cards. Its
        // `!` runs end with the chat.
        {
            let mut shared = tab.lock();
            shared.gone = true;
            shared.stop_shells();
        }
        self.chats().remove(&id);
        {
            let mut inner = self.lock();
            if let (Some(at), Some(new)) = (inner.terminal_list.iter().position(|known| known.id == id), inner.terminal_list.iter().position(|known| known.id == view.id)) {
                let moved = inner.terminal_list.remove(new);
                let at = if new < at { at - 1 } else { at };
                inner.terminal_list[at] = moved;
            }
            if let Some(layout) = inner.terminal_layouts.get_mut(&tab.path) {
                layout.swap(id, view.id, now_ms());
            }
        }
        self.board_terminal_moved(id, view.id);
        self.board_resumed(&session, view.id);
        self.emit(CoreEvent::TerminalExit { id });
        self.notify();
        Ok(view)
    }

    /// Chat tab `id`'s session goes on with Claude's account `account` (`accounts::MAIN` for the
    /// main one), the tab in its place with everything it shows (`account_move.rs`). A chat at rest
    /// with a process falls asleep as a rest lets it (`Rest::Falling`), takes the account and wakes
    /// on the same session (`chat_awake`): a wake brings the mode, the model and the other lasting
    /// controls it had (`chat_woken`), and the tab stands idle throughout. One asleep only takes the
    /// account, which its next wake starts with; one that exited starts again with it, as its
    /// Restart does. Refused while a turn runs or anything of it waits (a card, a request, a
    /// message held, a stream, a task in its background), while its session runs elsewhere, and for
    /// an account its log can't be found from. A process that doesn't come up with the new account
    /// leaves the chat with the one it had, started again. Either way the tab is told by an
    /// `account` frame, held in memory alone as every frame is. Whether the session moved.
    pub fn chat_move(self: &Arc<Self>, id: u64, account: &str) -> Result<bool, String> {
        let tab = self.chat(id).ok_or_else(gone)?;
        // Claude's accounts share one folder of logs; Codex's homes keep their threads apart.
        if tab.agent == Agent::Codex {
            return Err(refused());
        }
        if !self.agent_on(Agent::Claude) {
            return Err(t!("terminal.claudeOff"));
        }
        let to = self.move_target(account)?;
        let from = tab.account();
        if super::account_move::account_word(&from) == super::account_move::account_word(&to) {
            return Ok(true);
        }
        self.move_source(&from)?;
        let (session, mine) = {
            let shared = tab.lock();
            (shared.session.clone(), shared.pid.filter(|_| shared.running))
        };
        let ours = |lineage: &[u32]| lineage.contains(&resting_pid(id)) || mine.is_some_and(|pid| lineage.contains(&pid));
        if matches!(self.liveness(&session), Liveness::Running { lineage, .. } if !ours(&lineage)) {
            return Err(t!("core.move.elsewhere"));
        }
        let moving = {
            let mut shared = tab.lock();
            if shared.gone {
                return Err(gone());
            }
            let waits = !shared.pending.is_empty() || !shared.replies.is_empty() || !shared.held.is_empty() || !shared.background.is_empty() || !shared.streams.is_empty();
            let moving = match shared.rest {
                Rest::Asleep if !waits => Moving::Asleep,
                Rest::Awake if !shared.running && !waits => Moving::Exited,
                Rest::Awake if shared.ready && shared.state == ChatState::Idle && !shared.closing && !waits => Moving::Running,
                _ => return Err(t!("core.move.busy")),
            };
            if moving == Moving::Running {
                shared.rest = Rest::Falling;
            }
            // Taken now, under the tab's lock: whatever starts its process from here on (a wake
            // that a message asks for meanwhile too) starts it with the new account.
            *tab.account.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = to.clone();
            moving
        };
        self.show_tab_account(id, &to);
        let came = match moving {
            Moving::Asleep => Ok(()),
            Moving::Exited => self.chat_restart(id),
            Moving::Running => {
                end_process(&tab, true);
                self.chat_awake(&tab)
            }
        };
        let came = came.map_err(|error| if error == ELSEWHERE { t!("core.move.elsewhere") } else { error });
        let moved = came.is_ok();
        if !moved {
            // Back with the account it had: its process ended without coming up, so it starts
            // again as its Restart would start it.
            *tab.account.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = from.clone();
            self.show_tab_account(id, &from);
            let _ = self.chat_restart(id);
        }
        {
            let mut shared = tab.lock();
            let word = super::account_move::account_word;
            let mut frame = json!({ "from": word(&from), "to": word(&to), "ok": moved, "at": now_ms() });
            if let Err(error) = &came {
                frame["text"] = json!(error);
            }
            tab.push(&mut shared, own("account", frame));
        }
        self.record_pids();
        self.chat_changed(&tab, true);
        Ok(moved)
    }

    /// Closes chat tab `id`: the tab goes now, its `!` runs are stopped and its process runs the
    /// close ladder (`end_process`) off the caller's thread; one asleep has none, and its session
    /// runs no more from here on. False when `id` is no chat.
    pub(super) fn close_chat(&self, id: u64) -> bool {
        let Some(tab) = self.chat(id) else {
            return false;
        };
        let (running, stood) = {
            let mut shared = tab.lock();
            let stood = shared.stood_for();
            shared.gone = true;
            shared.stop_shells();
            (shared.running, stood)
        };
        if !running {
            self.chats().remove(&id);
            // Asleep, its session stood among the running ones: they are read again.
            if stood {
                self.tab_gone(None);
            }
        } else {
            let tab = Arc::clone(&tab);
            thread::spawn(move || end_process(&tab, true));
        }
        let removed = {
            let mut inner = self.lock();
            let before = inner.terminal_list.len();
            inner.terminal_list.retain(|view| view.id != id);
            before != inner.terminal_list.len()
        };
        if removed {
            self.emit(CoreEvent::TerminalExit { id });
            self.notify();
        }
        self.board_terminal_gone(id);
        // And the watch is told now, as a running chat's process tells it at its end (`chat_ended`).
        if stood && !running {
            self.refresh_claude();
        }
        true
    }

    /// Quit: every chat's turn under way is stopped and its stdin closed at once, its `!` runs
    /// stopped, and the chats get `QUIT_WAIT` together to end by themselves (the CLI writes its
    /// transcript after the end of stdin); what still runs is ended by its holder, and stopped
    /// with the rest besides (`chat_groups`).
    pub(super) fn quit_chats(&self) {
        let leave = self.leaving();
        let tabs: Vec<Arc<ChatTab>> = self.chats().values().cloned().collect();
        let mut ending = Vec::new();
        for tab in tabs {
            // Kept by this quit: its process runs on in its holder.
            if leave != hold::Leave::End && self.chat_let_go(&tab, leave) {
                continue;
            }
            let mut shared = tab.lock();
            shared.stop_shells();
            if let Some(generation) = close_input(&tab, &mut shared) {
                drop(shared);
                ending.push((tab, generation));
            }
        }
        let deadline = Instant::now() + QUIT_WAIT;
        for (tab, generation) in &ending {
            if !wait_gone(tab, *generation, deadline.saturating_duration_since(Instant::now())) {
                let shared = tab.lock();
                if let Some(hold) = shared.hold.as_ref().filter(|_| shared.generation == *generation) {
                    hold.end(QUIT_GRACE);
                }
            }
        }
    }

    /// Runs `line` as the `!` mode does, as a saved command runs (the user's shell in the project's
    /// folder, a process group of its own): its output comes as `shell` frames, and its last lines
    /// go to Claude with the next message. The run's id.
    pub fn chat_shell(self: &Arc<Self>, id: u64, line: &str) -> Result<String, String> {
        let tab = self.chat(id).ok_or_else(gone)?;
        // Delta's chat runs nothing of its own, in a folder the user never allowed chats in.
        if tab.pilot {
            return Err(refused());
        }
        let line = line.trim().to_string();
        if line.is_empty() || line.chars().count() > SHELL_LINE_MAX || line.contains('\0') {
            return Err(refused());
        }
        let mut child = process::spawn_shell(&line, &tab.path).map_err(|error| t!("chatCore.error.shell", error = error))?;
        let pid = child.id();
        let run = format!("sh_{}", &new_uuid()[..8]);
        {
            let mut shared = tab.lock();
            shared.shells.insert(run.clone(), pid);
            tab.push(&mut shared, own("shell", json!({ "run": run, "line": line })));
        }
        self.record_pids();

        let readers: Vec<thread::JoinHandle<String>> = [child.stdout.take().map(|out| Box::new(out) as Box<dyn Read + Send>), child.stderr.take().map(|err| Box::new(err) as Box<dyn Read + Send>)]
            .into_iter()
            .flatten()
            .map(|source| {
                let tab = Arc::clone(&tab);
                let run = run.clone();
                thread::spawn(move || shell_output(&tab, &run, source))
            })
            .collect();
        let core = Arc::clone(self);
        let ran = run.clone();
        thread::spawn(move || {
            let mut tails = readers.into_iter().map(|reader| reader.join().unwrap_or_default());
            let (stdout, stderr) = (tails.next().unwrap_or_default(), tails.next().unwrap_or_default());
            let code = child.wait().ok().and_then(|status| status.code());
            {
                let mut shared = tab.lock();
                shared.shells.remove(&ran);
                let stderr = last_lines(&stderr, SHELL_LINES / 4, SHELL_BYTES / 4);
                let stdout = last_lines(&stdout, SHELL_LINES - stderr.lines().count(), SHELL_BYTES - stderr.len());
                shared.carry.push(ShellCarry { line, stdout, stderr });
                let over = shared.carry.len().saturating_sub(CARRY_MAX);
                shared.carry.drain(..over);
                tab.push(&mut shared, own("shell", json!({ "run": ran, "done": true, "code": code })));
            }
            core.record_pids();
        });
        Ok(run)
    }

    /// Stops `!` run `run` of the tab: its group gets SIGTERM, then SIGKILL.
    pub fn chat_shell_stop(&self, id: u64, run: &str) -> Result<(), String> {
        let tab = self.chat(id).ok_or_else(gone)?;
        let Some(pid) = tab.lock().shells.get(run).copied() else {
            return Ok(());
        };
        process::kill_tree(pid, false);
        let run = run.to_string();
        thread::spawn(move || {
            thread::sleep(Duration::from_millis(600));
            if tab.lock().shells.get(&run) == Some(&pid) {
                process::kill_tree(pid, true);
            }
        });
        Ok(())
    }

    /// The project's chats are allowed (O6): its hooks and MCP servers run in them. This Mac's own;
    /// a listed project's only.
    pub fn chat_trust(&self, path: &str) -> Result<(), String> {
        if !self.is_listed(path) {
            return Err(t!("core.error.depsNotListed", path = path));
        }
        {
            let mut inner = self.lock();
            let mut project = inner.settings.project(path);
            if project.chat_trusted {
                return Ok(());
            }
            project.chat_trusted = true;
            inner.settings.projects.insert(path.to_string(), project);
        }
        self.save_settings();
        self.notify();
        Ok(())
    }

    /// The chat's preferences changed (`patch`: some of `ChatSettings`, in its JSON names): a value
    /// of the wrong kind, or a word not of its list, changes nothing.
    pub fn set_chat_settings(&self, patch: &serde_json::Map<String, Value>) -> Result<(), String> {
        {
            let mut inner = self.lock();
            let mut merged = serde_json::to_value(&inner.settings.chat).map_err(|error| error.to_string())?;
            if let Some(fields) = merged.as_object_mut() {
                // The ready prompts have a way of their own (`set_chat_examples`), which trims and
                // bounds them; the Codex chat's start mode is what the user last picked in one
                // (`note_codex_mode`), never the window's word.
                for (key, value) in patch.iter().filter(|(key, _)| !matches!(key.as_str(), "examples" | "codexMode")) {
                    if fields.get(key).is_some_and(|known| std::mem::discriminant(known) == std::mem::discriminant(value)) {
                        fields.insert(key.clone(), value.clone());
                    }
                }
            }
            let next: crate::settings::ChatSettings = serde_json::from_value(merged).map_err(|_| refused())?;
            if !matches!(next.open.as_str(), "terminal" | "chat")
                || !matches!(next.codex_open.as_str(), "terminal" | "chat")
                || !matches!(next.send_key.as_str(), "enter" | "mod-enter")
                || !matches!(next.mode.as_str(), "default" | "auto")
                || crate::voice::models::Model::parse(&next.voice_model).is_none()
                || !crate::settings::VOICE_DELAYS.contains(&next.voice_delay)
                || (next.voice_language != "app" && !crate::voice::engine::LANGUAGES.contains(&next.voice_language.as_str()))
            {
                return Err(refused());
            }
            if inner.settings.chat == next {
                return Ok(());
            }
            inner.settings.chat = next;
        }
        self.save_settings();
        self.notify();
        Ok(())
    }

    /// A mode the user picked in a Codex chat (`mode`, a word of `CodexChatMode`'s): a new Codex
    /// chat starts in it from then on where nothing else names one (`codex_with_mode`). Plan is
    /// one job's and stays out, as does any word not of the list.
    fn note_codex_mode(&self, mode: &str) {
        let Some(mode) = CodexChatMode::parse(mode).filter(|mode| *mode != CodexChatMode::Plan) else {
            return;
        };
        {
            let mut inner = self.lock();
            if inner.settings.chat.codex_mode == mode.word() {
                return;
            }
            inner.settings.chat.codex_mode = mode.word().to_string();
        }
        self.save_settings();
        self.notify();
    }

    /// The empty chat's ready prompts, written whole as the window left them: each one trimmed, an
    /// empty one dropped, a control character made a space, at most `CHAT_EXAMPLES_MOST` of them
    /// and `CHAT_EXAMPLE_CHARS` characters each.
    pub fn set_chat_examples(&self, examples: Vec<String>) {
        let examples: Vec<String> = examples
            .iter()
            .map(|text| text.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>())
            .map(|text| text.trim().chars().take(CHAT_EXAMPLE_CHARS).collect::<String>())
            .filter(|text| !text.is_empty())
            .take(CHAT_EXAMPLES_MOST)
            .collect();
        {
            let mut inner = self.lock();
            if inner.settings.chat.examples.as_ref() == Some(&examples) {
                return;
            }
            inner.settings.chat.examples = Some(examples);
        }
        self.save_settings();
        self.notify();
    }

    /// A board card is given to a chat in `path` rather than to the terminal: Settings › Claude
    /// says chats, and the project's chats were allowed (else it opens in the terminal, as before).
    pub(super) fn cards_go_to_chats(&self, path: &str, agent: Agent) -> bool {
        let inner = self.lock();
        let opens = match agent {
            Agent::Claude => inner.settings.chat.opens_chat(),
            Agent::Codex => inner.settings.chat.opens_codex_chat(),
        };
        opens && inner.settings.project(path).chat_trusted
    }

    /// A board card as a chat's first message: its text, its images as images (those that can't
    /// be sent so named by their files, as a terminal's prompt names them), and the line that
    /// asks for a summary.
    pub(super) fn card_message(&self, card: &super::board::Card) -> ChatOutgoing {
        let mut text = if card.note.is_empty() { card.title.clone() } else { format!("{}\n\n{}", card.title, card.note) };
        let mut message = ChatOutgoing::text(String::new());
        let mut named: Vec<(u32, PathBuf)> = Vec::new();
        for (n, file) in self.card_images(card).map(|(_, files)| files).unwrap_or_default() {
            let kind = match file.extension().and_then(|ext| ext.to_str()).map(str::to_ascii_lowercase).as_deref() {
                Some("png") => Some("image/png"),
                Some("jpg" | "jpeg") => Some("image/jpeg"),
                Some("gif") => Some("image/gif"),
                Some("webp") => Some("image/webp"),
                _ => None,
            };
            let data = kind.and_then(|_| fs::read(&file).ok()).map(|bytes| {
                use base64::Engine as _;
                base64::engine::general_purpose::STANDARD.encode(bytes)
            });
            match (kind, data) {
                (Some(kind), Some(data)) if data.len() <= wire::IMAGE_BASE64_MAX && message.images.len() < 20 => message.images.push(wire::OutImage { media_type: kind.into(), data }),
                _ => named.push((n, file)),
            }
        }
        if !named.is_empty() {
            text.push_str(&format!("\n\n{}", t!("board.imagesPrompt")));
            for (n, file) in named {
                text.push_str(&format!("\n[Image #{n}] {}", file.display()));
            }
        }
        message.text = format!("{text}\n\n{}", t!("board.summaryPrompt")).chars().take(wire::TEXT_MAX).collect();
        message
    }

    /// A board card given to a chat (`cards_go_to_chats`): a new session with the card's start
    /// and its text as the first message, the tab named after it.
    pub(super) fn card_chat(self: &Arc<Self>, card: &super::board::Card, start: Start, unasked: bool) -> Result<TerminalView, String> {
        let program = chat_program_of(start.agent)?;
        let open = match start.agent {
            Agent::Claude => ChatOpen { start: Some(ChatStart::from_start(start)), prompt: Some(self.card_message(card)), ..ChatOpen::default() },
            Agent::Codex => ChatOpen { agent: Agent::Codex, codex: Some(CodexChatStart::from_start(start.codex)), prompt: Some(self.card_message(card)), ..ChatOpen::default() },
        };
        self.open_chat_as(&card.path, open, program, Some(tab_name(&card.title)), false, unasked)
    }

    /// What a chat's holder keeps of its tab for the Pitwall that takes it back (`ChatMeta`): its
    /// place, name and account, the session it runs and how it was started.
    pub(super) fn chat_meta(&self, tab: &ChatTab, session: &str) -> Value {
        let (name, renamed, pinned) = {
            let inner = self.lock();
            inner.terminal_list.iter().find(|view| view.id == tab.id).map_or((String::new(), false, false), |view| (view.name.clone(), view.renamed, view.pinned))
        };
        let meta = ChatMeta {
            kind: CHAT.into(),
            path: tab.path.clone(),
            agent: tab.agent,
            name,
            renamed,
            pinned,
            account: tab.account().map(|(id, _)| id),
            session: session.to_string(),
            model: tab.start.model.map(|model| model.alias().to_string()),
            mode: Some(tab.start.mode.word().to_string()),
            effort: tab.start.effort.map(|effort| effort.word().to_string()),
            codex_model: tab.codex.model.map(|model| model.id().to_string()),
            codex_mode: Some(tab.codex.mode.word().to_string()),
            codex_effort: tab.codex.effort.map(|effort| effort.word().to_string()),
            worktree: tab.worktree.clone(),
            apart: tab.pilot,
        };
        serde_json::to_value(meta).unwrap_or(Value::Null)
    }

    /// The holder of chat `tab` is told what the tab is now (`SetMeta`): its name, its pin, its
    /// session.
    pub(super) fn chat_meta_sent(&self, tab: &ChatTab) {
        let (hold, session) = {
            let shared = tab.lock();
            (shared.hold.clone(), shared.session.clone())
        };
        let Some(hold) = hold.filter(|hold| hold.detached) else {
            return;
        };
        let _sending = hold.meta_lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        hold.set_meta(self.chat_meta(tab, &session));
    }

    /// At a quit that keeps the sessions (`leave` not `End`): a chat whose holder is a process of
    /// its own is let go with a checkpoint where it stands, and its process runs on for the next
    /// Pitwall (`chat_back_held`). False: it isn't such a chat, and ends with Pitwall.
    fn chat_let_go(&self, tab: &Arc<ChatTab>, leave: hold::Leave) -> bool {
        let (hold, codex, before, remote, writer) = {
            let mut shared = tab.lock();
            let hold = shared.hold.clone().filter(|hold| hold.detached);
            // One whose `initialize` wasn't answered yet holds messages no checkpoint keeps.
            if !shared.running || !shared.ready || shared.gone || hold.is_none() {
                return false;
            }
            // Its `!` runs are Pitwall's own: they end with it.
            shared.stop_shells();
            if shared.codex.is_none() {
                write_checkpoint(tab, &mut shared, None);
            }
            let writer = shared.writer.clone().zip(shared.flushed.clone());
            (hold, shared.codex.clone(), shared.checkpoints, shared.remote.take().is_some(), writer)
        };
        let Some(hold) = hold else {
            return false;
        };
        // Remote Control goes off with this Pitwall: the address isn't kept for the next one, which
        // shows the chat without it, so its bridge mustn't stay up unseen.
        if remote {
            hold.write_line(control::request_line(&control::request_id(), json!({ "subtype": "remote_control", "enabled": false })).to_string().as_bytes());
        }
        if let Some(codex) = codex {
            // The shim makes a Codex chat's checkpoint, which reaches the tab after the frames
            // before it.
            codex.checkpoint();
            let deadline = Instant::now() + CHECKPOINT_WAIT;
            let mut shared = tab.lock();
            while shared.checkpoints == before {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                shared = tab.changed.wait_timeout(shared, left).map(|(guard, _)| guard).unwrap_or_else(|poisoned| poisoned.into_inner().0);
            }
        }
        // What was sent to it (a message, an answer to a card the checkpoint has closed) reaches the
        // holder before it is let go, so that the next Pitwall finds it in the log.
        if let Some((writer, flushed)) = writer {
            flushed.fence(&writer, CHECKPOINT_WAIT);
        }
        // Nothing of this process reaches the tab any more: its connection's end is no end of the
        // process's. Its writer stays as it is, so that its stdin isn't closed before the holder
        // was let go.
        tab.lock().generation += 1;
        if !hold.leave(leave) {
            // A holder that didn't take the intent ends with the rest.
            hold.end(QUIT_GRACE);
        }
        true
    }

    /// A chat whose holder outlived the Pitwall that started it (a quit that kept the sessions, an
    /// update's restart, a crash), taken back at a start (`reattach_holders`): its tab made again
    /// from the holder's meta (`ChatMeta`) and its last checkpoint (`Kept`), its earlier turns read
    /// from the session's log up to where the checkpoint stands (a Codex chat's asked of Codex by
    /// the shim brought back), then what the holder's log holds after the checkpoint read as it
    /// comes: what the process did while no Pitwall was there. Nothing is sent to the process for
    /// it. The tab's id; else, when the chat can't be made again (no checkpoint, one of another
    /// schema, its agent off), the holder is ended, and whether it surely ended: only then may the
    /// record that names the chat open its session again.
    pub(super) fn chat_back_held(self: &Arc<Self>, held: hold::Held, events: mpsc::Receiver<hold::Event>, meta: &Value) -> Result<u64, bool> {
        let ended = |held: &hold::Held| Err(held.end_now());
        let Ok(meta) = serde_json::from_value::<ChatMeta>(meta.clone()) else {
            return ended(&held);
        };
        if !self.agent_on(meta.agent) || !is_uuid(&meta.session) {
            return ended(&held);
        }
        // The holder sends the checkpoint before any line of its log (CONTRACT.md §11).
        let (covers, blob) = match events.recv_timeout(Duration::from_secs(2)) {
            Ok(hold::Event::Ctl(hold::Ctl::Checkpoint { schema, covers, blob, .. })) if schema == hold::CHAT_SCHEMA => (covers, blob),
            _ => return ended(&held),
        };
        let Ok(mut blob) = serde_json::from_str::<Value>(&blob) else {
            return ended(&held);
        };
        if blob.get("v").and_then(Value::as_u64) != Some(KEPT_V) {
            return ended(&held);
        }
        let shim = blob.get_mut("shim").map(Value::take).filter(|shim| !shim.is_null());
        let Ok(kept) = serde_json::from_value::<Kept>(blob.get_mut("core").map(Value::take).unwrap_or(Value::Null)) else {
            return ended(&held);
        };
        if (meta.agent == Agent::Codex) != shim.is_some() {
            return ended(&held);
        }
        let account = {
            let inner = self.lock();
            match meta.agent {
                Agent::Claude => crate::accounts::start_with(&inner.settings.accounts, meta.account.as_deref()).ok().flatten().map(|account| (account.id.clone(), PathBuf::from(&account.dir))),
                Agent::Codex => None,
            }
        };
        let account = match meta.agent {
            Agent::Codex => self.codex_start_with(meta.account.as_deref()).ok().flatten(),
            Agent::Claude => account,
        };
        let program = match meta.agent {
            Agent::Claude => chat_program().unwrap_or_else(|| PathBuf::from("claude")),
            Agent::Codex => codex_program().unwrap_or_else(|| PathBuf::from("codex")),
        };
        let session = kept.session.clone();
        let state = kept.state.filter(|state| matches!(state, ChatState::Idle | ChatState::Running | ChatState::RequiresAction)).unwrap_or(ChatState::Idle);
        let view = {
            let mut inner = self.lock();
            inner.next_run += 1;
            let view = TerminalView {
                id: inner.next_run,
                path: meta.path.clone(),
                name: if meta.name.is_empty() { t!("chatCore.tabName") } else { meta.name.clone() },
                kind: CHAT.into(),
                chat: Some(ChatView { session: Some(session.clone()), state, title: kept.title.clone(), remote: false, agent: meta.agent }),
                shell: None,
                elevated: false,
                renamed: meta.renamed,
                unasked: true,
                account: account.as_ref().map(|(id, _)| id.clone()),
                apart: false,
                pinned: meta.pinned,
                by: None,
                rest: None,
            };
            inner.terminal_list.push(view.clone());
            view
        };
        let (out, frames_out) = mpsc::channel();
        let tab = Arc::new(ChatTab {
            id: view.id,
            path: meta.path.clone(),
            account: Mutex::new(account),
            agent: meta.agent,
            start: ChatStart::of(meta.model.as_deref(), meta.mode.as_deref(), meta.effort.as_deref()),
            codex: CodexChatStart::of(meta.codex_model.as_deref(), meta.codex_mode.as_deref(), meta.codex_effort.as_deref()),
            origin: ChatSession::Resume(session.clone()),
            worktree: meta.worktree.clone(),
            program,
            nap: nap(),
            shared: Mutex::new(Shared::new(session.clone(), kept.sent)),
            changed: Condvar::new(),
            out,
            older: OnceLock::new(),
            pilot: false,
        });
        self.send_chat_events(view.id, frames_out);
        let held = Arc::new(held);
        let setup = (meta.agent == Agent::Codex).then(|| {
            let mut setup = codex_setup(&tab, &ChatSession::Resume(session.clone()));
            setup.history = true;
            setup
        });
        let Some(Pipes { writer, stdout, frames, codex, flushed }) = pipes(&held, setup.zip(shim).map(|(setup, shim)| CodexPipe::Back(setup, shim))) else {
            self.lock().terminal_list.retain(|known| known.id != view.id);
            return ended(&held);
        };
        // A Claude chat's earlier turns: the session's log up to the last of its messages the
        // checkpoint covers; all of it when the log doesn't hold that one.
        let past = match (meta.agent, &kept.last, self.session_log(&session)) {
            (Agent::Claude, Some(last), Some((log, _))) => {
                let cut = history::read_to(&log, Some(last));
                if cut.frames.is_empty() {
                    history::read(&log)
                } else {
                    cut
                }
            }
            _ => history::Past::default(),
        };
        {
            let mut shared = tab.lock();
            kept.restore(&mut shared, state);
            shared.generation = 1;
            shared.pid = held.child;
            shared.hold = Some(Arc::clone(&held));
            shared.writer = Some(writer);
            shared.codex = codex;
            shared.flushed = Some(flushed);
            shared.running = true;
            shared.ready = true;
            shared.covered = covers;
            shared.checked = covers;
            if !past.frames.is_empty() {
                let frame = history_frame(past.frames, past.older.as_ref());
                tab.push(&mut shared, frame);
            }
            if let Some(older) = past.older {
                let _ = tab.older.set(older);
            }
            if let Some(info) = shared.info.clone() {
                tab.push(&mut shared, own("info", json!({ "info": info })));
            }
            tab.push(&mut shared, own("state", json!({ "state": state })));
            // The messages still in the CLI's queue, queued again in the window (a `sent` behind a
            // turn under way) until the CLI takes them in; none once no turn is.
            if matches!(state, ChatState::Running | ChatState::RequiresAction) {
                let queued: Vec<Value> = shared.queued.iter().map(|(_, frame)| frame.clone()).collect();
                for frame in queued {
                    tab.push(&mut shared, frame);
                }
            } else {
                shared.queued.clear();
            }
            // The cards still open: the window draws them from their requests.
            let cards: Vec<Value> = shared.pending.iter().map(|pending| json!({ "type": "control_request", "request_id": pending.id, "request": pending.request })).collect();
            for card in cards {
                tab.push(&mut shared, card);
            }
        }
        self.chats().insert(view.id, Arc::clone(&tab));
        // Its session is this tab's: nothing opens it again while its process runs here.
        self.sessions_cache().reopened.insert(session, view.id);
        self.chat_threads(&tab, 1, held, events, stdout, frames, covers + 1);
        watch_rest(&tab);
        self.record_pids();
        self.chat_changed(&tab, true);
        self.notify();
        Ok(view.id)
    }

    /// A chat a record put back (a quit's, an update's): its session going on in a chat, with the
    /// name and the account it had; in the terminal instead while the project's chats aren't
    /// allowed, `claude` isn't found or the session has no log. The caller has made sure nothing
    /// runs it (`open_once`). `launch` is how a terminal would open it again (a Codex chat's with
    /// its mode); any other launch opens in the terminal.
    pub(super) fn chat_back(self: &Arc<Self>, path: &str, launch: &Launch, name: Option<String>, renamed: bool, account: &str) -> Result<TerminalView, String> {
        let session = match launch {
            Launch::Resume { agent: Agent::Claude, session, .. } => session.as_str(),
            Launch::Resume { agent: Agent::Codex, session, start } => return self.codex_chat_back(path, session, start.is_some_and(|start| start.codex.mode.read_only()), name, renamed, account),
            _ => return self.open_terminal_with(path, launch, name, renamed, None, false, Some(account)),
        };
        let in_terminal = || self.open_terminal_with(path, launch, name.clone(), renamed, None, false, Some(account));
        let trusted = self.lock().settings.project(path).chat_trusted;
        let (Some(program), Some((log, _)), true) = (chat_program(), self.session_log(session), trusted) else {
            return in_terminal();
        };
        let made = self.chat_made(path, Agent::Claude, None, None, Some(account), program, None, false, name.clone(), renamed, false, false)?;
        self.make_chat(made, ChatSession::Resume(session.to_string()), history::read(&log))
    }

    /// `chat_back` for a Codex chat: its thread going on in a chat, its earlier turns read from
    /// Codex as it starts; in Codex's terminal instead while the project's chats aren't allowed,
    /// `codex` isn't found or the thread has no rollout. One that wrote nothing (`read_only`)
    /// comes back read-only either way.
    fn codex_chat_back(self: &Arc<Self>, path: &str, session: &str, read_only: bool, name: Option<String>, renamed: bool, account: &str) -> Result<TerminalView, String> {
        let in_terminal = || self.open_terminal_with(path, &Launch::resume(Agent::Codex, session.to_string(), read_only), name.clone(), renamed, None, false, Some(account));
        let trusted = self.lock().settings.project(path).chat_trusted;
        let (Some(program), Some(_), true) = (codex_program(), self.codex_rollout(session), trusted) else {
            return in_terminal();
        };
        let mut made = self.chat_made(path, Agent::Codex, None, None, Some(account), program, None, false, name.clone(), renamed, false, false)?;
        if read_only {
            made.codex.mode = CodexChatMode::ReadOnly;
        }
        self.make_chat(made, ChatSession::Resume(session.to_string()), history::Past::default())
    }

    /// The chats a record names: by tab, the session, whether a turn of it is at work and whether
    /// it is a Codex chat that writes nothing (Read-only, Plan) as it stands now, which comes back
    /// read-only. One whose session has no log, and was sent nothing that will write one, isn't
    /// named.
    pub(super) fn chat_records(&self) -> HashMap<u64, ChatRecord> {
        let tabs: Vec<Arc<ChatTab>> = self.chats().values().cloned().collect();
        let chats: Vec<(u64, bool, ChatRecord)> = tabs
            .iter()
            .filter_map(|tab| {
                let shared = tab.lock();
                (!shared.gone && !shared.reset).then(|| {
                    let read_only = tab.agent == Agent::Codex && !codex_mode_now(tab, &shared).writes();
                    let working = matches!(shared.state, ChatState::Running | ChatState::RequiresAction);
                    let hold = shared.hold.as_ref().filter(|hold| hold.detached && shared.running).map(|hold| hold.id.clone());
                    (tab.id, shared.sent, ChatRecord { agent: tab.agent, session: shared.session.clone(), working, read_only, hold })
                })
            })
            .collect();
        let kept = |agent: Agent, session: &str| match agent {
            Agent::Claude => self.session_log(session).is_some(),
            Agent::Codex => self.codex_rollout(session).is_some(),
        };
        chats.into_iter().filter(|(_, sent, chat)| *sent || kept(chat.agent, &chat.session)).map(|(id, _, chat)| (id, chat)).collect()
    }

    /// Whether chat `id` is Codex's and writes nothing as it stands now (Read-only, Plan), for what
    /// opens its session again; none when `id` is no chat.
    pub(super) fn chat_read_only(&self, id: u64) -> Option<bool> {
        let tab = self.chat(id)?;
        let shared = tab.lock();
        Some(tab.agent == Agent::Codex && !codex_mode_now(&tab, &shared).writes())
    }

    /// Where each running chat's session stands by the chat itself (its cards, its state), for the
    /// watch to take over its own reading (`apply_chats`).
    pub(super) fn chat_truths(&self) -> Vec<ChatTruth> {
        let tabs: Vec<Arc<ChatTab>> = self.chats().values().cloned().collect();
        tabs.iter()
            .filter_map(|tab| {
                let shared = tab.lock();
                // Asleep, it stands where it stood: idle, or with a finished turn not looked at.
                if (!shared.running && !shared.resting()) || shared.gone {
                    return None;
                }
                let phase = match shared.pending.first() {
                    Some(card) => {
                        let (kind, tool) = card_kind(&card.request);
                        TruthPhase::Waiting { turn: Turn { kind, at: card.at }, tool }
                    }
                    None => match (shared.state, shared.finished) {
                        (ChatState::Running | ChatState::RequiresAction, _) => TruthPhase::Working { since: shared.turn_began.max(1) },
                        (_, Some(at)) => TruthPhase::Finished { at },
                        _ => TruthPhase::Idle,
                    },
                };
                // A new Codex thread Codex hasn't named yet is no session of the watch's.
                if shared.reset && tab.agent == Agent::Codex {
                    return None;
                }
                // Between turns, with no card open: what its CLI still runs in its background.
                let background = (shared.pending.is_empty() && shared.state == ChatState::Idle && !shared.background.is_empty())
                    .then(|| (shared.background.len() as u32, shared.finished.unwrap_or(shared.since)));
                Some(ChatTruth { session: shared.session.clone(), agent: tab.agent, path: tab.path.clone(), phase, title: shared.title.clone(), interrupted: shared.interrupted, background })
            })
            .collect()
    }

    /// Each chat tab the user didn't name takes its session's name: the one the chat was told,
    /// else the log's (`/rename`), as `name_terminals` names a Claude tab.
    pub(super) fn name_chats(&self) {
        let open: Vec<(u64, String, String)> = self
            .lock()
            .terminal_list
            .iter()
            .filter(|view| view.kind == CHAT && !view.renamed)
            .filter_map(|view| Some((view.id, view.path.clone(), view.chat.as_ref()?.session.clone()?)))
            .collect();
        if open.is_empty() {
            return;
        }
        let told: HashMap<u64, Option<String>> = self.chats().iter().map(|(id, tab)| (*id, tab.lock().title.clone())).collect();
        let codex_ids: HashSet<u64> = self.chats().iter().filter(|(_, tab)| tab.agent == Agent::Codex).map(|(id, _)| *id).collect();
        let names: Vec<(u64, String)> = match self.claude.lock() {
            Ok(mut watch) => open
                .into_iter()
                .filter_map(|(id, path, session)| {
                    // The Codex shim reports both saved names and `thread/name/updated`.
                    let codex = codex_ids.contains(&id);
                    let title = told.get(&id).cloned().flatten().or_else(|| if codex { None } else { watch.peek(&session, &path)?.title })?;
                    Some((id, tab_name(&title)))
                })
                .filter(|(_, name)| !name.is_empty())
                .collect(),
            Err(_) => return,
        };
        self.give_names(names);
    }

    /// The last lines of terminal tab `id` (not a chat's), escapes taken out: for a chat to take as
    /// context.
    pub fn chat_terminal_text(&self, id: u64) -> String {
        let text = wire::strip_ansi(&self.terminal_buffer(id).data);
        last_lines(&text, SHELL_LINES, 256 * 1024)
    }

    fn bookmarks_file(&self) -> PathBuf {
        self.cfg.settings_file.with_file_name(meta::BOOKMARKS)
    }

    pub(super) fn sessions_meta_file(&self) -> PathBuf {
        self.cfg.settings_file.with_file_name(meta::SESSIONS_META)
    }

    pub fn chat_bookmarks(&self, session: &str) -> Vec<String> {
        meta::bookmarks(&self.bookmarks_file(), session)
    }

    pub fn chat_bookmark(&self, session: &str, message: &str, on: bool) -> Result<(), String> {
        meta::set_bookmark(&self.bookmarks_file(), session, message, on)
    }

    pub fn sessions_meta(&self) -> meta::SessionsMeta {
        meta::sessions_meta(&self.sessions_meta_file())
    }

    pub fn set_sessions_meta(&self, patch: meta::SessionsMetaPatch) -> Result<meta::SessionsMeta, String> {
        meta::change_sessions_meta(&self.sessions_meta_file(), patch)
    }

    /// Delta's chat `id` as it stands (`core/assistant.rs`); none when it is no chat.
    pub(super) fn chat_pilot_state(&self, id: u64) -> Option<PilotState> {
        let tab = self.chat(id)?;
        let shared = tab.lock();
        Some(PilotState {
            session: shared.session.clone(),
            pid: shared.pid,
            ended: shared.gone || (shared.state == ChatState::Exited && !shared.resting()),
            busy: matches!(shared.state, ChatState::Running | ChatState::RequiresAction) || !shared.pending.is_empty(),
            path: tab.path.clone(),
        })
    }

    /// Whether chat tab `id` exists, open: the window's export names one.
    pub fn chat_exists(&self, id: u64) -> bool {
        self.chat(id).is_some()
    }
}

/// Delta's chat as it stands (`Core::chat_pilot_state`): its session; its process's pid while one
/// runs (none while it sleeps or after its end: no call is believed of a process that isn't
/// its own now); whether it ended for good (its process gone and not asleep); whether a turn of
/// it goes or a card of it waits; and the folder it runs in.
pub(super) struct PilotState {
    pub(super) session: String,
    pub(super) pid: Option<u32>,
    pub(super) ended: bool,
    pub(super) busy: bool,
    pub(super) path: String,
}

/// Looks at the chat every `Nap::check` for as long as its tab is open, and lets its process go
/// (the close ladder, `Rest::Falling`) once nothing of it runs, waits or is owed and nothing has
/// happened in it for `Nap::after` (`may_rest`); whether the tab is on screen makes no
/// difference. Its end is `chat_ended`'s to take in.
/// The mode a Codex chat stands in now: what its last process took, else its start.
fn codex_mode_now(tab: &ChatTab, shared: &Shared) -> CodexChatMode {
    shared.info.as_ref().and_then(|info| info.permission_mode.as_deref()).and_then(CodexChatMode::parse).unwrap_or(tab.codex.mode)
}

/// A chat as a record names it (`Core::chat_records`).
#[derive(Debug, Clone)]
pub(super) struct ChatRecord {
    pub agent: Agent,
    pub session: String,
    /// A turn of it is at work.
    pub working: bool,
    /// A Codex chat that writes nothing (Read-only, Plan): it comes back read-only.
    pub read_only: bool,
    /// Its holder's id, while its process runs in a holder of its own (`Tab::hold`).
    pub hold: Option<String>,
}

/// What a Codex chat's next process opens with: its thread (`session`), and the mode, model and
/// effort the chat stands in now (what its last process took, else its start); the thread's
/// earlier turns go to the window with the tab's first process only.
fn codex_setup(tab: &ChatTab, session: &ChatSession) -> crate::chat::codex::Setup {
    use crate::chat::codex::{Opening, Setup};
    let shared = tab.lock();
    let opening = match session {
        ChatSession::New(_) => Opening::New,
        ChatSession::Resume(id) => Opening::Resume(id.clone()),
        ChatSession::Fork { from, at, .. } => Opening::Fork { from: from.clone(), at: at.clone() },
    };
    let mode = codex_mode_now(tab, &shared);
    let model = shared.kept.iter().find_map(|kept| match kept {
        ChatControl::SetModel { model } => Some(model.clone()),
        _ => None,
    });
    let effort = shared.kept.iter().find_map(|kept| match kept {
        ChatControl::SetEffort { level } => Some(level.clone()),
        _ => None,
    });
    Setup {
        opening,
        cwd: tab.path.clone(),
        model: model.or_else(|| tab.codex.model.map(|model| model.id().to_string())),
        mode,
        effort: effort.or_else(|| tab.codex.effort.map(|effort| effort.word().to_string())),
        history: shared.generation == 0,
        version: env!("CARGO_PKG_VERSION").to_string(),
        pilot: None,
    }
}

fn watch_rest(tab: &Arc<ChatTab>) {
    let (tab, nap) = (Arc::downgrade(tab), tab.nap);
    thread::spawn(move || loop {
        thread::sleep(nap.check);
        let Some(tab) = tab.upgrade() else {
            return;
        };
        {
            let mut shared = tab.lock();
            if shared.gone {
                return;
            }
            if !shared.may_rest(nap.after) {
                continue;
            }
            shared.rest = Rest::Falling;
        }
        end_process(&tab, true);
    });
}

/// Reads a `!` run's output to its end as `shell` frames, escapes taken out; what it printed last
/// (`SHELL_BYTES` a few times over) for the carry.
fn shell_output(tab: &ChatTab, run: &str, mut source: Box<dyn Read + Send>) -> String {
    let mut tail = String::new();
    let mut pending: Vec<u8> = Vec::new();
    let mut buffer = [0u8; 8 * 1024];
    loop {
        let read = match source.read(&mut buffer) {
            Ok(0) | Err(_) => 0,
            Ok(read) => read,
        };
        if read == 0 && pending.is_empty() {
            break;
        }
        pending.extend_from_slice(&buffer[..read]);
        // A character cut at the chunk's end waits for the rest of it.
        let whole = match std::str::from_utf8(&pending) {
            Ok(_) => pending.len(),
            Err(error) if read > 0 && error.error_len().is_none() => error.valid_up_to(),
            Err(_) => pending.len(),
        };
        let text = wire::strip_ansi(&String::from_utf8_lossy(&pending[..whole]));
        pending.drain(..whole);
        if !text.is_empty() {
            tail.push_str(&text);
            if tail.len() > SHELL_BYTES * 4 {
                tail = last_bytes(&tail, SHELL_BYTES * 2).to_string();
            }
            let mut shared = tab.lock();
            tab.push(&mut shared, own("shell", json!({ "run": run, "text": text })));
        }
        if read == 0 {
            break;
        }
    }
    tail
}

/// What a chat's reader reads: frames, until the process's stdout ends or what it wrote can't be
/// read (`End`).
type Frames = Box<dyn Iterator<Item = Result<(Value, u64), End>> + Send>;

/// Where a chat's stdout goes as its holder hands it on: to the frames' reader (Claude's CLI
/// writes the frames itself), or to the shim (Codex's app server, whose lines it makes frames of).
enum Stdout {
    Frames(mpsc::Sender<Result<(Value, u64), End>>),
    Codex(crate::chat::codex::Codex),
}

impl Stdout {
    /// A frame of the process's, and the seq of the holder's log line it was.
    fn frame(&self, frame: Value, seq: u64) {
        match self {
            Stdout::Frames(reader) => {
                let _ = reader.send(Ok((frame, seq)));
            }
            Stdout::Codex(codex) => codex.heard(frame, seq),
        }
    }

    /// Nothing more is read: the process's stdout ended (`End::Eof`), or what it wrote can't be.
    fn end(self, end: End) {
        match self {
            Stdout::Frames(reader) => {
                if end != End::Eof {
                    let _ = reader.send(Err(end));
                }
            }
            Stdout::Codex(codex) => codex.ended(end),
        }
    }
}

/// What a chat's holder keeps of its tab (`Core::chat_meta`), in its meta: the place, the name and
/// the account it shows, the session it runs and how it was started, words of `start.rs`'s lists
/// alone; nothing the chat said.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct ChatMeta {
    /// `chat`, as `TabMeta::kind` reads it.
    pub kind: String,
    pub path: String,
    pub agent: Agent,
    pub name: String,
    pub renamed: bool,
    pub pinned: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    pub session: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codex_model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codex_mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codex_effort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub worktree: Option<String>,
    /// Delta's chat (`ChatTab::pilot`), as `TabMeta::apart` reads it: never taken back.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub apart: bool,
}

/// The version of a checkpoint's blob (`Kept`) this Pitwall writes and reads.
const KEPT_V: u64 = 1;
/// What marks a line the core wrote as a possible answer to a card (`Core::chat_written`).
const ANSWER_MARK: &[u8] = b"control_response";

/// The last of the conversation's own messages in `frames` (a session's log), by its uuid: where
/// a chat taken back from its holder reads its log up to (`Shared::last`).
fn last_said(frames: &[Value]) -> Option<String> {
    frames
        .iter()
        .rev()
        .filter(|frame| matches!(frame.get("type").and_then(Value::as_str), Some("user" | "assistant")) && frame.get("parent_tool_use_id").is_none_or(Value::is_null))
        .find_map(|frame| frame.get("uuid").and_then(Value::as_str).filter(|uuid| is_uuid(uuid)).map(str::to_string))
}

/// The card a line the core wrote to a Claude chat's process answers: the request id of a
/// `control_response`, read only of lines that hold one.
fn answered_in(bytes: &[u8]) -> Option<String> {
    if !bytes.windows(ANSWER_MARK.len()).any(|window| window == ANSWER_MARK) {
        return None;
    }
    let frame = serde_json::from_slice::<Value>(bytes).ok()?;
    if frame.get("type").and_then(Value::as_str) != Some("control_response") {
        return None;
    }
    frame.pointer("/response/request_id").and_then(Value::as_str).map(str::to_string)
}

/// What a chat's checkpoint keeps of its tab (`write_checkpoint`): what the holder's log can't
/// give back once the lines it covers are dropped. It lives in the holder's memory alone, handed
/// to the Pitwall that takes the chat back, never written down. Not the chat's frames: the tab
/// taken back reads its earlier turns from the session's log up to `last` (a Codex chat's, the
/// shim asks Codex for them), and its cards from `pending`.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    last: Option<String>,
    pending: Vec<KeptRequest>,
    info: Option<ChatInfo>,
    state: Option<ChatState>,
    since: u64,
    turn_began: u64,
    finished: Option<u64>,
    interrupted: bool,
    session: String,
    sent: bool,
    reset: bool,
    title: Option<String>,
    title_from: Option<String>,
    background: Vec<String>,
    pinned: bool,
    awake: bool,
    streams: HashMap<String, String>,
    /// What the buffer holds of each message still in the CLI's queue (`Shared::queued`).
    queued: Vec<Value>,
}

/// A card's request, as the CLI asked it (`Pending`).
#[derive(Debug, Default, Serialize, Deserialize)]
struct KeptRequest {
    id: String,
    request: Value,
    at: u64,
}

impl Kept {
    fn of(shared: &Shared) -> Self {
        Self {
            last: shared.last.clone(),
            pending: shared.pending.iter().map(|pending| KeptRequest { id: pending.id.clone(), request: pending.request.clone(), at: pending.at }).collect(),
            info: shared.info.clone(),
            state: Some(shared.state),
            since: shared.since,
            turn_began: shared.turn_began,
            finished: shared.finished,
            interrupted: shared.interrupted,
            session: shared.session.clone(),
            sent: shared.sent,
            reset: shared.reset,
            title: shared.title.clone(),
            title_from: shared.title_from.clone(),
            background: shared.background.iter().cloned().collect(),
            pinned: shared.pinned,
            awake: shared.awake,
            streams: shared.streams.clone(),
            queued: shared.queued.iter().map(|(_, frame)| frame.clone()).collect(),
        }
    }

    /// Into the tab taken back, standing as `state`.
    fn restore(self, shared: &mut Shared, state: ChatState) {
        shared.last = self.last;
        shared.pending = self.pending.into_iter().map(|pending| Pending { id: pending.id, request: pending.request, at: pending.at }).collect();
        shared.info = self.info;
        shared.state = state;
        shared.since = self.since;
        shared.turn_began = self.turn_began;
        shared.finished = self.finished;
        shared.interrupted = self.interrupted;
        shared.reset = self.reset;
        shared.title = self.title;
        shared.title_from = self.title_from;
        shared.background = self.background.into_iter().collect();
        shared.pinned = self.pinned;
        shared.awake = self.awake;
        shared.streams = self.streams;
        shared.queued = self.queued.into_iter().filter_map(|frame| Some((frame.get("uuid")?.as_str()?.to_string(), frame))).collect();
    }
}

/// Writes chat `tab`'s checkpoint where it stands (`Shared::covered`), the shim's snapshot with
/// it for a Codex chat (`shim`).
fn write_checkpoint(tab: &ChatTab, shared: &mut Shared, shim: Option<Value>) {
    let Some(hold) = shared.hold.clone() else {
        return;
    };
    let blob = json!({ "v": KEPT_V, "core": Kept::of(shared), "shim": shim });
    hold.checkpoint(shared.covered, blob.to_string());
    shared.checked = shared.covered;
    shared.checkpoints += 1;
    tab.changed.notify_all();
}

/// What a chat's Codex shim starts from: a new start, or a checkpoint's snapshot
/// (`chat_back_held`).
enum CodexPipe {
    New(crate::chat::codex::Setup),
    Back(crate::chat::codex::Setup, Value),
}

/// A chat process's pipes through its holder (`pipes`).
struct Pipes {
    writer: mpsc::Sender<String>,
    stdout: Stdout,
    frames: Frames,
    codex: Option<crate::chat::codex::Codex>,
    flushed: Arc<Flushed>,
}

/// How many fences (`crate::chat::FENCE`) a chat's writer passed: what was sent before each had
/// reached the holder.
#[derive(Default)]
struct Flushed {
    count: Mutex<u64>,
    changed: Condvar,
}

impl Flushed {
    fn passed(&self) -> u64 {
        *self.count.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn pass(&self) {
        *self.count.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) += 1;
        self.changed.notify_all();
    }

    /// Sends a fence down `writer` and waits until it passed, `wait` at most: false when it didn't.
    fn fence(&self, writer: &mpsc::Sender<String>, wait: Duration) -> bool {
        let before = self.passed();
        if writer.send(crate::chat::FENCE.to_string()).is_err() {
            return false;
        }
        let deadline = Instant::now() + wait;
        let mut count = self.count.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        while *count == before {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            count = self.changed.wait_timeout(count, left).map(|(guard, _)| guard).unwrap_or_else(|poisoned| poisoned.into_inner().0);
        }
        true
    }
}

/// The core's lines go to the process through its holder, a Codex chat's through the shim, whose
/// own lines to Codex go so with their notes; the frames come back to the reader as the holder's
/// lines of its stdout, or as the shim makes them of Codex's. None: the shim couldn't be brought
/// back from its snapshot.
fn pipes(held: &Arc<hold::Held>, codex: Option<CodexPipe>) -> Option<Pipes> {
    let flushed = Arc::new(Flushed::default());
    match codex {
        None => {
            let (writer, lines) = mpsc::channel();
            write_held(held, lines, Arc::clone(&flushed));
            let (to_reader, frames) = mpsc::channel();
            Some(Pipes { writer, stdout: Stdout::Frames(to_reader), frames: Box::new(frames.into_iter()), codex: None, flushed })
        }
        Some(pipe) => {
            let (to_codex, codex_lines) = mpsc::channel();
            let wire = match pipe {
                CodexPipe::New(setup) => crate::chat::codex::wire(setup, to_codex),
                CodexPipe::Back(setup, shim) => crate::chat::codex::wire_back(setup, shim, to_codex)?,
            };
            write_codex(held, codex_lines, Arc::clone(&flushed));
            let codex = wire.codex.clone();
            Some(Pipes { writer: wire.input, stdout: Stdout::Codex(wire.codex), frames: Box::new(wire.output.into_iter().map(|frame| Ok((frame, 0)))), codex: Some(codex), flushed })
        }
    }
}

/// `write_held` for a Codex chat's shim: each line with its note (`ToCodex`).
fn write_codex(held: &Arc<hold::Held>, lines: mpsc::Receiver<crate::chat::codex::ToCodex>, flushed: Arc<Flushed>) {
    let held = Arc::clone(held);
    thread::spawn(move || {
        for line in lines {
            if line.line == crate::chat::FENCE {
                flushed.pass();
                continue;
            }
            if !held.write_noted(line.line.as_bytes(), line.note.as_deref()) {
                return;
            }
        }
        held.close_input();
    });
}

/// One writer: each line to the process through its holder, in the order sent, each taken before
/// the next; its stdin ends with the channel, once what was sent before went.
fn write_held(held: &Arc<hold::Held>, lines: mpsc::Receiver<String>, flushed: Arc<Flushed>) {
    let held = Arc::clone(held);
    thread::spawn(move || {
        for line in lines {
            if line == crate::chat::FENCE {
                flushed.pass();
                continue;
            }
            if !held.write_line(line.as_bytes()) {
                return;
            }
        }
        held.close_input();
    });
}

/// Stops the turn under way and closes the process's stdin: what a close begins with. The
/// process's generation, or none when none runs.
fn close_input(tab: &ChatTab, shared: &mut Shared) -> Option<u64> {
    if !shared.running {
        return None;
    }
    shared.closing = true;
    if matches!(shared.state, ChatState::Running | ChatState::RequiresAction) {
        if let Some(writer) = &shared.writer {
            let _ = writer.send(control::request_line(&control::request_id(), json!({ "subtype": "interrupt" })).to_string());
        }
    }
    // The writer's thread writes what it has, then stdin ends.
    shared.writer = None;
    tab.changed.notify_all();
    Some(shared.generation)
}

/// The close ladder: the turn under way interrupted, stdin closed, `EXIT_WAIT` for the process to
/// end (it writes its transcript after the end of its input), then its holder's `Kill`: a hang-up
/// and SIGTERM to its session, `EXIT_WAIT`, SIGKILL. `closing`: its end is a close, no failure.
/// Returns once it ended or the ladder ran out.
fn end_process(tab: &ChatTab, closing: bool) {
    let generation = {
        let mut shared = tab.lock();
        let wire_lost = shared.wire_lost;
        let Some(generation) = close_input(tab, &mut shared) else {
            return;
        };
        shared.closing = closing && !wire_lost;
        generation
    };
    if wait_gone(tab, generation, EXIT_WAIT) {
        return;
    }
    {
        let shared = tab.lock();
        if shared.generation != generation || !shared.running {
            return;
        }
        if let Some(hold) = &shared.hold {
            hold.end(EXIT_WAIT);
        }
    }
    wait_gone(tab, generation, EXIT_WAIT + KILL_SLACK);
}

/// Waits up to `wait` for the process of `generation` to have ended. Whether it has.
fn wait_gone(tab: &ChatTab, generation: u64, wait: Duration) -> bool {
    let deadline = Instant::now() + wait;
    let mut shared = tab.lock();
    loop {
        if shared.generation != generation || !shared.running {
            return true;
        }
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return false;
        }
        shared = tab.changed.wait_timeout(shared, left).map(|(shared, _)| shared).unwrap_or_else(|poisoned| poisoned.into_inner().0);
    }
}

/// The chats' truths laid over the watch's scan (`ClaudeWatch::evaluate`): each running chat's
/// session stands where the chat says, in its listed project, whatever the hook or the log said
/// of it, and the projects it touched wait and work by their sessions again (`reckon`). A turn
/// that finished counts as waiting only after the project's last look (`baseline`).
pub(super) fn apply_chats(scan: &mut crate::claude::ScanResult, truths: Vec<ChatTruth>, listed: &[String], baseline: impl Fn(&str) -> u64, reckon: impl Fn(&mut crate::claude::ScanResult, &str)) {
    let mut touched: HashSet<String> = HashSet::new();
    for truth in truths {
        let Some(path) = listed.iter().find(|listed| same_path(listed, &truth.path)).cloned() else {
            continue;
        };
        let old = match scan.sessions.iter().position(|state| state.id == truth.session) {
            Some(at) => Some(scan.sessions.remove(at)),
            None => scan.others.iter().position(|state| state.id == truth.session).map(|at| scan.others.remove(at)),
        };
        if let Some(old) = &old {
            touched.insert(old.path.clone());
        }
        let (phase, turn, since, tool) = match truth.phase {
            TruthPhase::Idle => (SessionPhase::Idle, None, None, None),
            TruthPhase::Working { since } => (SessionPhase::Working, None, Some(since), None),
            TruthPhase::Waiting { turn, tool } => (SessionPhase::Waiting, Some(turn), Some(turn.at), tool),
            TruthPhase::Finished { at } if at > baseline(&path) => (SessionPhase::Waiting, Some(Turn { kind: TurnKind::Finished, at }), Some(at), None),
            TruthPhase::Finished { .. } => (SessionPhase::Idle, None, None, None),
        };
        scan.sessions.push(SessionState {
            id: truth.session,
            agent: truth.agent,
            path: path.clone(),
            folder: old.as_ref().and_then(|old| old.folder.clone()).or_else(|| Some(path.clone())),
            title: old.as_ref().and_then(|old| old.title.clone()).or(truth.title),
            phase,
            turn,
            since,
            hooked: true,
            ended: false,
            tool,
            subagents: old.as_ref().map_or(0, |old| old.subagents),
            helping: old.as_ref().map_or(0, |old| old.helping),
            interrupted: phase == SessionPhase::Idle && truth.interrupted,
            background: truth.background.filter(|_| phase != SessionPhase::Working).map(|(count, since)| crate::claude::Background::Tasks { since, count }),
            turn_open: false,
        });
        touched.insert(path);
    }
    for path in touched.iter().filter(|path| !path.is_empty()) {
        reckon(scan, path);
    }
}

#[cfg(all(test, unix))]
mod tests;

#[cfg(all(test, not(unix)))]
mod tests {
    thread_local! {
        pub(super) static PROGRAM: std::cell::RefCell<Option<std::path::PathBuf>> = const { std::cell::RefCell::new(None) };
        pub(super) static CODEX_PROGRAM: std::cell::RefCell<Option<std::path::PathBuf>> = const { std::cell::RefCell::new(None) };
        pub(super) static NAP: std::cell::RefCell<Option<(std::time::Duration, std::time::Duration)>> = const { std::cell::RefCell::new(None) };
    }
}
