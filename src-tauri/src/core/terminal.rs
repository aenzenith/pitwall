//! Project terminals: one login shell per tab, in a pseudo-terminal, started in the project's
//! folder. The UI only draws them (xterm.js) and sends keys; the process, its output and its end
//! live here. Terminals outlive their view: switching projects or hiding the panel keeps them, and
//! the last part of their output is kept to draw them again.

use std::sync::atomic::Ordering;
use std::sync::mpsc;

use pitwall_hold::proto::Owner;
use portable_pty::CommandBuilder;
use serde::Deserialize;

use super::hold::{self, Held};

use super::board::tab_name;
use super::reveal::is_session_id;
use super::shells::{self, Shell};
use super::*;
use crate::agent::Agent;
use crate::start::{CodexMode, Start};

/// Output kept per terminal to redraw it when its view comes back.
const SCROLLBACK_BYTES: usize = 512 * 1024;
/// The longest name a tab keeps, as long as a card's title may be; the tab cuts what doesn't fit.
pub(super) const TAB_NAME_MAX: usize = 200;
/// How long output gathers before it goes to the window once some has just gone. A flood (`cat`
/// of a big log, a verbose build) then goes as a few events a frame instead of one per read of
/// the terminal (about 1 KB on macOS), which kept the window's one thread busy for every pane and
/// page. Output after a pause, like the echo of a key, goes at once.
const GATHER: Duration = Duration::from_millis(8);
/// The most output one event to the window carries.
const EVENT_BYTES: usize = 64 * 1024;
/// How long the output of a tab the panel doesn't show (`Shown`) gathers before it goes to the
/// window: a tab at work behind another then costs the window's one thread a few events a second
/// instead of one a frame. Only the event waits; the scrollback takes the output as it comes.
const HOLD: Duration = Duration::from_millis(250);
/// The most output held back for a tab not shown; more goes at once.
const HOLD_BYTES: usize = 4 * EVENT_BYTES;
/// How long a tab just opened counts as one its agent may be starting in, before its processes
/// can tell (`agent_may_run_in`).
pub(super) const STARTING: Duration = Duration::from_secs(1);
/// An administrator's tab whose sudo ends with a failure this soon after it was opened is one
/// Windows wasn't given the permission for (`refused_exit`), whatever its code.
const REFUSED_WITHIN: Duration = Duration::from_secs(10);
/// How long a program's word that a turn ended waits before the window is told (`program_said`).
const PROGRAM_SETTLE: Duration = Duration::from_millis(1500);
/// What sudo ends with when its elevation was cancelled, the permission refused however long
/// Windows' dialog was read: `ERROR_CANCELLED`, or the same as an `HRESULT`.
const CANCELLED: [u32; 2] = [1223, 0x8007_04C7];

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TerminalView {
    pub id: u64,
    pub path: String,
    /// The tab's title; the user can rename it.
    pub name: String,
    /// `shell` | `claude` | `codex`: a session of that agent started from its own button
    /// (`Agent::tab_kind`); `chat`: a Claude chat drawn by the window (`chat.rs`).
    pub kind: String,
    /// A chat tab's session, state and title; none for every other tab.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub chat: Option<crate::chat::ChatView>,
    /// The shell of the list a shell tab runs (`shells.rs`); none for the user's own and for a
    /// Claude tab.
    pub shell: Option<Shell>,
    /// An administrator's shell, through sudo (Windows): never put back by a record.
    pub elevated: bool,
    /// The user gave it its name: it no longer takes its session's (`name_terminals`).
    #[serde(skip)]
    pub renamed: bool,
    /// Opened by the core for a board card at its moment (`board_due`: its time, or its turn in
    /// the refill's line), not by the user: it doesn't take the keyboard. Set as the tab is made,
    /// so the first snapshot it is in says so.
    pub unasked: bool,
    /// The account of its agent it runs with, by id; none: the main one. A Claude tab's, a Claude
    /// chat's and a shell tab's is a Claude account (`accounts/`), a Codex tab's and a Codex chat's
    /// a Codex account (`core/codex_accounts.rs`): `account_agent`.
    pub account: Option<String>,
    /// The laps' own (a run's tab, or one a run's dialog opened its session again in): a layer of
    /// its own, as their sessions are. In no snapshot (no project's tabs), in no record of a quit
    /// or an update's restart, never brought up in the panel (`reveal_terminal`): it shows in its
    /// run's dialog alone (`Core::lap_terminal`). Set as the tab is made, so no snapshot ever has
    /// it.
    #[serde(skip)]
    pub apart: bool,
    /// Pinned by the user (`pin_terminal`): the panel keeps it at the start of its tab row, as its
    /// mark alone, and closes it from its menu only. The records of a quit and of an update's
    /// restart keep it (`resume.rs`, `restore.rs`). A laps' tab is never pinned.
    pub pinned: bool,
    /// Opened over the radio, by this agent's session (`tab_open`, `radio/tab_tools.rs`): for the
    /// radio's list and its bound on such tabs, and for the window, whose tab shows the radio's
    /// mark. In memory only, in no record (`resume.rs` and `restore.rs` write their own).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<Agent>,
    /// Its agent's session rests (`rest.rs`): its process was ended while it idled unseen, and the
    /// first key starts it again; `waking` while it does. None for every other tab. In no record:
    /// the records name its session, which comes back as any other.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rest: Option<super::RestState>,
    /// What the program in it last said of itself over OSC 7501, through its holder (`Ctl::Program`,
    /// `program_said`). In memory only, in no record, for the window alone: no session's state, so
    /// nothing rests, closes, is sent, is told or moves for it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub program: Option<Box<ProgramView>>,
    /// Its agent's first job, typed into it rather than given on its command line (Windows,
    /// `first_job.rs`): held, or in the agent's input for the user's Return. In no record.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first: Option<super::first_job::FirstStand>,
}

impl TerminalView {
    /// The agent the tab is one of: the one its own terminal was opened for, or the one its chat
    /// talks to. None for a shell.
    pub(super) fn agent(&self) -> Option<Agent> {
        if self.kind == super::chat::CHAT {
            return Some(self.chat.as_ref().map(|chat| chat.agent).unwrap_or_default());
        }
        Agent::of_tab(&self.kind)
    }

    /// Whose account the tab runs with (`account`): its agent's, a shell's Claude's.
    pub(super) fn account_agent(&self) -> Agent {
        self.agent().unwrap_or_default()
    }
}

/// Where the program in a tab said it stands (OSC 7501): `state` `idle`, `working`, `blocked` or
/// `done`, `kind` with `blocked` alone (`permission`, `question`), the agent whose name it gave
/// itself (`Profile::status_app`), and when Pitwall heard it (ms since the epoch).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProgramView {
    pub state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<&'static str>,
    pub agent: Agent,
    pub at: u64,
}

impl ProgramView {
    /// What a holder's `Program` says, for a known agent that is on (`on`); none for a clear.
    fn of(state: &str, kind: Option<&str>, app: Option<&str>, on: impl Fn(Agent) -> bool) -> Option<ProgramView> {
        let agent = Agent::ALL.into_iter().find(|agent| app.is_some() && agent.profile().status_app == app)?;
        let state = ["idle", "working", "blocked", "done"].into_iter().find(|word| *word == state)?;
        let kind = kind.filter(|_| state == "blocked").and_then(|kind| ["permission", "question"].into_iter().find(|word| *word == kind));
        on(agent).then(|| ProgramView { state, kind, agent, at: crate::registry::now_ms() })
    }

    fn same(&self, other: &ProgramView) -> bool {
        (self.state, self.kind, self.agent) == (other.state, other.kind, other.agent)
    }
}

/// A terminal's recent output and the number of its last chunk, so a view can draw the history
/// and then take only the chunks that came after it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct TerminalBuffer {
    pub data: String,
    pub seq: u64,
    /// The tab's holder answers the terminal's queries (where the cursor is, what the terminal
    /// is): the window's terminal must answer none of them, or the program hears two answers.
    pub answers: bool,
}

/// What a terminal starts with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Launch {
    /// The shell of the list picked, or none: the user's own (on Windows Command Prompt);
    /// `elevated`, an administrator's, through sudo.
    Shell { shell: Option<Shell>, elevated: bool },
    /// A new session of `start`'s agent, then the shell: with a first prompt (a board card's
    /// text), with the model and in the mode of `start`, and with the folder of that card's images
    /// for the agent to read. `pages`: that text asks for the project's pages (`page_shots`), which
    /// the agent may then take unasked (`AgentModule::pages_words`). `session`: the id the new
    /// session takes where the agent can be given one (Claude's `--session-id`), one Pitwall made
    /// for a lap's run (`start::new_uuid`), so the run knows its session before it starts.
    Agent { prompt: Option<String>, start: Start, images: Option<PathBuf>, pages: bool, session: Option<String> },
    /// `agent`'s session that has ended opened again (`claude --resume`, `codex resume`), then the
    /// shell. `start`: what it is given of a start, nothing for most (`Launch::resume`); the whole
    /// of one for a session moved to another account in a tab of its own (`terminal_move`), started
    /// as its old tab's Claude was.
    Resume { agent: Agent, session: String, start: Option<Start> },
}

impl Launch {
    /// `agent`'s session `session` opened again as it was. `read_only`: it was started so that it
    /// writes nothing, where Pitwall knows it (`Core::codex_mode_of`, a record, a card's start),
    /// which an agent that needs it is told again each time (`AgentModule::again`).
    pub(super) fn resume(agent: Agent, session: String, read_only: bool) -> Self {
        Self::Resume { agent, session, start: agent.module().again(read_only) }
    }

    /// The agent the tab starts; none for a shell.
    pub(super) fn agent(&self) -> Option<Agent> {
        match self {
            Self::Shell { .. } => None,
            Self::Agent { start, .. } => Some(start.agent),
            Self::Resume { agent, .. } => Some(*agent),
        }
    }

    /// What the tab keeps of the start it was given (`Session::start`, `Session::codex`): Claude's
    /// model and mode, for a move to start it so again, and the mode of a Codex that is told it
    /// whenever its session is opened again.
    fn kept(&self) -> (Option<Start>, CodexMode) {
        let given = match self {
            Self::Shell { .. } => None,
            Self::Agent { start, .. } => Some(*start),
            Self::Resume { start, .. } => *start,
        };
        let Some(start) = given else {
            return (None, CodexMode::Normal);
        };
        let mode = start.agent.module().again(start.codex.mode.read_only()).map_or(CodexMode::Normal, |again| again.codex.mode);
        (Some(start).filter(|start| start.agent.profile().moves), mode)
    }
}

/// The panel's tabs (terminals and chats) whose content is on screen now, as each window whose
/// page hosts a panel last said (`Core::set_tabs_shown`, by the window's label): a tab is shown
/// while any of them shows it. Until one has said so once, every tab counts as shown. What a tab
/// that isn't shown says reaches the window whole and in order, only later (`HOLD`), and at once
/// when the tab is shown.
pub(super) struct Shown {
    ids: Mutex<Option<HashMap<String, HashSet<u64>>>>,
    /// `HOLD`, in milliseconds; a test sets its own.
    hold: std::sync::atomic::AtomicU64,
}

impl Default for Shown {
    fn default() -> Self {
        Self { ids: Mutex::new(None), hold: std::sync::atomic::AtomicU64::new(HOLD.as_millis() as u64) }
    }
}

impl Shown {
    fn ids(&self) -> MutexGuard<'_, Option<HashMap<String, HashSet<u64>>>> {
        self.ids.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Whether tab `id` is on screen, as far as the core was told.
    pub(super) fn has(&self, id: u64) -> bool {
        self.ids().as_ref().is_none_or(|windows| windows.values().any(|ids| ids.contains(&id)))
    }

    /// How long what a tab not shown says is held.
    pub(super) fn hold(&self) -> Duration {
        Duration::from_millis(self.hold.load(std::sync::atomic::Ordering::Relaxed))
    }

    #[cfg(all(test, unix))]
    pub(super) fn set_hold(&self, hold: Duration) {
        self.hold.store(hold.as_millis() as u64, std::sync::atomic::Ordering::Relaxed);
    }
}

/// What a terminal's reader hands on to the thread that sends its output to the window.
enum Pty {
    Output(Vec<u8>),
    /// The tab is shown now (`set_tabs_shown`): what was held for it goes at once.
    Shown,
    /// The holder's model is gone (`Degraded`): what came before goes to the window as the
    /// holder's answered output, and the window's terminal answers what comes after.
    Degraded,
    /// The shell ended, `failed` with a code other than 0 (`code`; none when it couldn't be read):
    /// what was read before goes first, then the tab.
    Exited { failed: bool, code: Option<u32> },
    /// What the program in the terminal said of itself (OSC 7501, the holder's `Program`).
    Program { state: String, kind: Option<String>, app: Option<String> },
}

/// What a move to another account takes from the tab it leaves (`Core::terminal_facts`): its
/// shell's pid, its size and the start its Claude had.
pub(super) struct TabFacts {
    pub shell: Option<u32>,
    pub size: Option<(u16, u16)>,
    pub start: Option<Start>,
}

/// Where a tab's terminal is: its holder's (`core/hold.rs`), a process of its own where it can
/// outlive Pitwall, else on Pitwall's threads. An administrator's tab keeps one there for good:
/// Windows' sudo asks in it, and nothing of it may outlive the app; so does a tab of the laps'.
pub(super) struct Pane {
    held: Arc<Held>,
    size: (u16, u16),
}

impl Pane {

    fn size(&self) -> Option<(u16, u16)> {
        Some(self.size)
    }

    /// The terminal's foreground process group, told from its shell's entry in the process
    /// table.
    #[cfg(unix)]
    fn group(&self, shell: Option<u32>) -> Option<u32> {
        process::terminal_group(shell?)
    }

    /// The holder ends the shell's whole session: a hang-up, then the rest of its tree.
    fn kill(&mut self) {
        self.held.kill();
    }

    /// Its holder answers the terminal's queries.
    fn answers(&self) -> bool {
        self.held.answers.load(Ordering::SeqCst)
    }

    /// Its holder's id, when the holder is a process of its own that can outlive Pitwall.
    pub(super) fn held_id(&self) -> Option<&str> {
        self.held.detached.then_some(self.held.id.as_str())
    }
}

pub(super) struct Session {
    pane: Pane,
    /// What the user types, for the tab's own writer thread: a write to the terminal blocks
    /// while its input queue is full (a long paste, a command that reads nothing), and must never
    /// do so under the terminals' lock, which the thread reading its output waits for, or on the
    /// caller's thread (the main one).
    input: Input,
    pid: Option<u32>,
    path: String,
    scrollback: String,
    /// Number of the last chunk sent to the window.
    seq: u64,
    /// How much of the end of `scrollback` the window wasn't sent yet (a tab not shown).
    held: usize,
    /// To the thread that sends its output to the window (`Pty::Shown`).
    wake: mpsc::Sender<Pty>,
    /// When the tab was opened (`agent_may_run_in`, `refused`).
    opened: Instant,
    /// When Pitwall last typed its agent's line at its prompt (`wake_terminal`), ms: on Windows
    /// what tells an agent it started there from one started by hand (`phone/mod.rs`).
    #[cfg_attr(not(windows), allow(dead_code))]
    woken: Option<u64>,
    /// Where in `scrollback` that line went in: what is before it may be its shell's.
    woken_from: usize,
    /// An administrator's shell, through sudo.
    elevated: bool,
    /// The model and the mode its Claude was started with (`Launch::kept`); none for a session
    /// opened again as it was, or no Claude's tab.
    start: Option<Start>,
    /// The mode its Codex was started with (`Launch::kept`), given again
    /// whenever a session wakes in it (`wake_terminal`) or the tab comes back from a record;
    /// `Normal` for every other tab.
    codex: CodexMode,
    /// The token its shell was given for Codex's reports (`codex_report.rs`, `OSC7577_TOKEN`);
    /// none on Windows, where Codex sends none.
    report_token: Option<String>,
    /// The kind its holder's meta gave it when that is a newer Pitwall's agent's
    /// (`agent::foreign`), with the session id the meta named: the tab runs here as a shell, and
    /// its meta keeps both.
    kept: Option<(String, Option<String>)>,
    /// An Antigravity tab's start when its mode isn't `agy`'s own, written down for its
    /// conversation once it is known (`antigravity_note_mode`): `agy` keeps none.
    agy: Option<Start>,
    /// ⇧⇥ was typed into it (Antigravity's own mode switch): the mode Pitwall wrote down may be
    /// another now, so it never rests (S1).
    shifted: bool,
}

impl Session {
    /// The mode its Codex was started with (`Session::codex`).
    pub(super) fn codex_mode(&self) -> CodexMode {
        self.codex
    }

    /// The token its shell was given for Codex's reports (`Session::report_token`).
    pub(super) fn report_token(&self) -> Option<&str> {
        self.report_token.as_deref()
    }

    /// Its shell's pid.
    pub(super) fn shell(&self) -> Option<u32> {
        self.pid
    }

    /// Its shell for the pids file (`record_pids`), whose groups the next start ends: none for a
    /// tab whose holder is a process of its own, which a quit may keep and a start takes back
    /// (`Core::reattach_holders`); after a crash it ends its child itself, ten minutes on. What
    /// looks for the programs a tab runs takes its shell from `Core::terminal_shells` instead.
    pub(super) fn pid_entry(&self) -> Option<PidEntry> {
        if self.pane.held_id().is_some() {
            return None;
        }
        self.pid.map(|pid| PidEntry { path: self.path.clone(), pid })
    }

    /// Something other than the shell holds the terminal: a command it started is running.
    #[cfg(unix)]
    fn foreground(&self) -> bool {
        match (self.pane.group(self.pid), self.pid) {
            (Some(group), Some(shell)) => group > 0 && group != shell,
            _ => false,
        }
    }

    /// Windows has no foreground group; `restore.rs` looks at the shell's children instead.
    #[cfg(not(unix))]
    fn foreground(&self) -> bool {
        false
    }
}

/// A tab as a restart finds it (`restore.rs`).
pub(super) struct TabState {
    pub(super) id: u64,
    pub(super) pid: Option<u32>,
    pub(super) cols: u16,
    pub(super) rows: u16,
    /// A command runs in it, as far as its terminal tells.
    pub(super) foreground: bool,
    pub(super) scrollback: String,
    /// The mode its Codex was started with (`Session::codex`), for the records.
    pub(super) codex: CodexMode,
    /// Its holder's id when the holder is a process of its own (`Pane::held_id`): a quit that keeps
    /// the sessions lets it run on, and the records name it rather than open it again.
    pub(super) hold: Option<String>,
}

/// What a holder of its own keeps of its tab (`SetMeta`, CONTRACT.md §5), for the Pitwall that
/// takes it back (`Core::terminal_back`): what the tab's view and its records hold, never a
/// command line, an environment (but the token Pitwall made for Codex's reports), a prompt or
/// anything the terminal showed. Readable by the user
/// alone, in the holder's meta, gone with the holder.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct TabMeta {
    pub path: String,
    /// `shell` | `claude` | `codex` (`TerminalView::kind`).
    pub kind: String,
    pub name: String,
    pub renamed: bool,
    /// The account it runs with, by id (`TerminalView::account`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub pinned: bool,
    /// The laps' own: never taken back.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub apart: bool,
    /// The model and the mode its Claude was started with (`Session::start`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start: Option<Start>,
    /// Its Codex was started read-only (`Session::codex`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub read_only: bool,
    /// The agent's session last seen running under it (`Inner::tab_seen`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    /// Its session rested (`rest.rs`), its agent's process ended: it rests on where it comes back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rest: Option<HeldRest>,
    /// The permission request its Codex has open (`HeldWait`): the hook told the Pitwall that
    /// wrote this, and no event of it comes again for the one that takes the tab back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait: Option<HeldWait>,
    /// The token its shell was given for Codex's reports (`Session::report_token`), so that the
    /// Pitwall that takes the tab back still reads them: Pitwall's own, made for the tab.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report_token: Option<String>,
    /// The shell of the list it runs (`TerminalView::shell`).
    #[serde(default, deserialize_with = "shells::shell_or_none", skip_serializing_if = "Option::is_none")]
    pub shell: Option<Shell>,
}

/// A Codex tab's open permission request as its holder's meta keeps it (`TabMeta::wait`,
/// `CodexWatch::permission_of`): the thread that asked (empty: the session's own), the tool's
/// name, never its input, and since when.
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct HeldWait {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub thread: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    #[serde(default)]
    pub since: u64,
}

/// A tab's rest as its holder's meta keeps it (`TabMeta::rest`).
#[derive(Serialize, Deserialize, Default, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(super) struct HeldRest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<u64>,
    #[serde(default)]
    pub since: u64,
}

impl Core {
    pub(super) fn terminal_sessions(&self) -> MutexGuard<'_, HashMap<u64, Session>> {
        self.terminals.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Opens a terminal in the project's folder: the user's shell, as a login shell. With
    /// `claude`, the shell starts Claude Code first and stays when Claude ends.
    /// `size` (cols, rows) is the view's: a shell that starts at another width draws its first
    /// prompt for that width, and zsh leaves its partial-line mark behind.
    pub fn open_terminal(self: &Arc<Self>, path: &str, claude: bool, size: Option<(u16, u16)>) -> Result<TerminalView, String> {
        if claude {
            return self.open_claude_terminal(path, None, size);
        }
        self.open_terminal_as(path, &Launch::Shell { shell: None, elevated: false }, None, false, size, false)
    }

    /// A Claude Code tab in the project's folder ("New Claude"): with the model and in the mode
    /// of `start`, or, without one, as the project's own settings say.
    pub fn open_claude_terminal(self: &Arc<Self>, path: &str, start: Option<Start>, size: Option<(u16, u16)>) -> Result<TerminalView, String> {
        self.open_claude_terminal_with(path, start, size, None, None, &[])
    }

    /// `open_claude_terminal` with the account `account` names ("Start with account ›";
    /// `accounts::MAIN` for the main one); none: the one in use. `prompt`, the text typed into the
    /// empty panel's box, is Claude's first job (`first_prompt`), as a board card's text is, and
    /// `images`, those pasted into it (`data:` URLs), are named under it as a card's are
    /// (`Core::with_images`).
    pub fn open_claude_terminal_with(self: &Arc<Self>, path: &str, start: Option<Start>, size: Option<(u16, u16)>, account: Option<&str>, prompt: Option<String>, images: &[String]) -> Result<TerminalView, String> {
        self.open_agent_terminal_with(path, Agent::Claude, start, size, account, prompt, images)
    }

    /// A Codex tab in the project's folder ("New Codex"), as `open_claude_terminal_with` is
    /// Claude's: with the Codex account `account` names (`accounts::MAIN` for the main one), else
    /// the one in use.
    pub fn open_codex_terminal_with(self: &Arc<Self>, path: &str, start: Option<Start>, size: Option<(u16, u16)>, account: Option<&str>, prompt: Option<String>, images: &[String]) -> Result<TerminalView, String> {
        self.open_agent_terminal_with(path, Agent::Codex, start, size, account, prompt, images)
    }

    /// A tab of `agent` in the project's folder: with the model and in the mode `start` has for it,
    /// or, without one, as the project's own settings say; the rest as `open_claude_terminal_with`
    /// takes it.
    #[allow(clippy::too_many_arguments)]
    pub fn open_agent_terminal_with(
        self: &Arc<Self>,
        path: &str,
        agent: Agent,
        start: Option<Start>,
        size: Option<(u16, u16)>,
        account: Option<&str>,
        prompt: Option<String>,
        images: &[String],
    ) -> Result<TerminalView, String> {
        let start = start.map(|start| Start { agent, ..start }).unwrap_or_else(|| self.lock().settings.project(path).start_with(agent));
        let (prompt, images) = self.with_images(first_prompt(prompt), images)?;
        self.open_terminal_with(path, &Launch::Agent { prompt, start, images, pages: false, session: None }, None, false, size, false, account)
    }



    /// `open_terminal`, starting with `launch`; `name` is the tab's title instead of the
    /// numbered `claude` / shell name, and `renamed` says the user chose it (a tab put back
    /// after a restart). `unasked`: the core opens it for a board card at its moment, not the
    /// user (`TerminalView::unasked`).
    pub(super) fn open_terminal_as(
        self: &Arc<Self>,
        path: &str,
        launch: &Launch,
        name: Option<String>,
        renamed: bool,
        size: Option<(u16, u16)>,
        unasked: bool,
    ) -> Result<TerminalView, String> {
        self.open_terminal_with(path, launch, name, renamed, size, unasked, None)
    }

    /// `open_terminal_as` with the account the tab runs with: the one `account` names
    /// (`accounts::MAIN` for the main one), else the one in use. Another account than the main
    /// one is given to the tab's shell, and so to Claude in it, as `CLAUDE_CONFIG_DIR`: only the
    /// folder of an account listed, as the settings hold it; the main one gets nothing of it.
    /// A Codex tab's account is a Codex account, given as `CODEX_HOME` in the same way, and its
    /// Claude is the main one (`accounts::env_of`). An agent starts in no tab while it is off.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn open_terminal_with(
        self: &Arc<Self>,
        path: &str,
        launch: &Launch,
        name: Option<String>,
        renamed: bool,
        size: Option<(u16, u16)>,
        unasked: bool,
        account: Option<&str>,
    ) -> Result<TerminalView, String> {
        self.open_tab(path, launch, name, renamed, size, unasked, account, false)
    }

    /// A tab of the laps' (`TerminalView::apart`), named `name`: a run's agent, or a run's session
    /// opened again for its dialog; with the account `account` names, as `open_terminal_with`
    /// takes it.
    pub(super) fn open_terminal_apart(self: &Arc<Self>, path: &str, launch: &Launch, name: String, size: Option<(u16, u16)>, account: Option<&str>) -> Result<TerminalView, String> {
        self.open_tab(path, launch, Some(name), false, size, false, account, true)
    }

    #[allow(clippy::too_many_arguments)]
    fn open_tab(
        self: &Arc<Self>,
        path: &str,
        launch: &Launch,
        name: Option<String>,
        renamed: bool,
        size: Option<(u16, u16)>,
        unasked: bool,
        account: Option<&str>,
        apart: bool,
    ) -> Result<TerminalView, String> {
        // A folder that is gone would start the shell in the home folder instead, unasked.
        if !Path::new(path).is_dir() {
            return Err(t!("core.error.notFolder", path = path));
        }
        let agent = launch.agent();
        if let Some(agent) = agent.filter(|agent| !self.agent_on(*agent)) {
            return Err(Self::off_in_tab(agent));
        }
        // A session is opened again only by an agent Pitwall can open one again with, whoever asks
        // (a click, a record, a card going on, a lap).
        if matches!(launch, Launch::Resume { agent, .. } if !agent.caps().resume) {
            return Err(t!("core.terminal.error.agentNoResume"));
        }
        // A shell's tab has an account of Claude's, for the Claude typed into it.
        let account_of = agent.unwrap_or(Agent::Claude);
        let account = crate::accounts::start_of(&self.lock().settings, account_of, account)?;
        let (shell, elevated) = match launch {
            Launch::Shell { shell, elevated } => (shells::on_this_system(*shell), *elevated),
            _ => (None, false),
        };
        let (cols, rows) = size.filter(|&(cols, rows)| cols > 0 && rows > 0).unwrap_or((80, 24));

        // An Antigravity conversation is opened once: `agy` lets two write it. Its mode is given
        // again, as `agy` keeps none.
        let mut agy = match launch {
            Launch::Agent { start, .. } if start.agent == Agent::Antigravity && !start.agent_starts.is_default() => Some(*start),
            _ => None,
        };
        // A model `agy` doesn't list would run its default unasked (FACTS §9): looked up first.
        if let Some(model) = agy.and_then(|start| start.agent_starts.antigravity.model) {
            let models = self.antigravity_models().map_err(|_| t!("core.terminal.error.agyModels"))?;
            if !models.iter().any(|(slug, _)| slug == model.as_str()) {
                return Err(t!("core.terminal.error.agyModel"));
            }
        }
        if let Launch::Resume { agent: Agent::Antigravity, session, start } = launch {
            // `agy` lets two processes write one conversation: one it can't be asked of isn't opened.
            let Some(listed) = self.antigravity_conversations() else {
                return Err(t!("core.terminal.error.agyConversations"));
            };
            // Nor one an Antigravity chat of Pitwall's holds, which its list calls idle.
            if self.antigravity_running().is_some_and(|running| running.contains_key(session)) || listed.get(session) == Some(&true) || self.chat_writing(session) {
                return Err(t!("core.terminal.error.openElsewhere.antigravity"));
            }
            agy = start.or_else(|| self.antigravity_mode_of(session));
        }
        let shell_path = CommandBuilder::new_default_prog().get_shell();
        // Where a command line can't hold it, the agent's first job is typed once it is up.
        let typed = self.types_first();
        let mut command = match launch {
            Launch::Agent { prompt, start, images, pages, session } => start_command(&shell_path, prompt.as_deref().filter(|_| !typed), self.start_listed(*start, account.as_ref().map(|(_, dir)| dir.as_path())), images.as_deref(), *pages, session.as_deref()),
            Launch::Resume { agent: Agent::Antigravity, session, .. } => resume_command(&shell_path, Agent::Antigravity, session, agy)?,
            Launch::Resume { agent, session, start } => resume_command(&shell_path, *agent, session, *start)?,
            Launch::Shell { .. } => shells::command(shell, elevated)?,
        };
        command.cwd(path);
        // Started under npm (dev runs), the app carries npm's variables; nvm in the shell
        // complains about them. A terminal starts from the user's own environment.
        for (key, _) in std::env::vars_os() {
            let key = key.to_string_lossy();
            if key.starts_with("npm_") || key == "INIT_CWD" || key == "NODE" {
                command.env_remove(key.as_ref());
            }
        }
        // The account's, told by the tab's shell to every Claude or Codex it starts. A Codex tab's
        // main one is the home Pitwall follows as the main (`Agent::home_in`: the app's own
        // `CODEX_HOME`, else `~/.codex`), so that variable is left as it is.
        for (name, value) in crate::accounts::env_of(account_of, account.as_ref().map(|(_, dir)| dir.as_path())) {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            }
        }
        if matches!(launch, Launch::Resume { agent: Agent::Claude, .. }) {
            command.env(crate::accounts::ASKED.0, crate::accounts::ASKED.1);
        }
        command.env("TERM", "xterm-256color");
        command.env("COLORTERM", "truecolor");
        command.env("TERM_PROGRAM", "Pitwall");
        // Codex's reports of the chat it shows (`codex_report.rs`), the tab's token alone: never
        // one the app was started with, whose reports would go to no terminal.
        let report_token = cfg!(unix).then(super::codex_report::token);
        match &report_token {
            Some(token) => command.env(super::codex_report::TOKEN_ENV, token),
            None => command.env_remove(super::codex_report::TOKEN_ENV),
        }
        // Opened from Finder the app has no locale; without one the shell mangles UTF-8.
        if std::env::var_os("LANG").is_none() {
            command.env("LANG", "en_US.UTF-8");
        }
        let base = match (agent, shell) {
            (Some(agent), _) => agent.tab_kind().to_string(),
            (None, Some(shell)) => shell.name(),
            (None, None) => Path::new(&shell_path).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| "shell".into()),
        };
        let kind = agent.map_or("shell", Agent::tab_kind);

        let (output, read) = mpsc::channel::<Pty>();
        // A tab of its own outlives Pitwall; an administrator's and the laps' end with it.
        let detach = !elevated && !apart;
        let tab = serde_json::json!({ "path": path, "kind": kind, "apart": apart });
        let opened = Instant::now();
        let (pane, pid, input) = self.held_pane(command, tab, (cols, rows), output.clone(), detach, elevated.then_some(opened))?;

        let view = {
            let mut inner = self.lock();
            inner.next_run += 1;
            let id = inner.next_run;
            // The laps' own tabs aren't in the panel to tell apart from.
            let same = inner.terminal_list.iter().filter(|t| t.path == path && t.kind == kind && !t.apart).count();
            let name = match name {
                Some(name) => name,
                // A shell of the list goes by its own name; two of one are told apart where they
                // show (`distinctNames` in the window).
                None if same == 0 || shell.is_some() => base,
                None => format!("{base} {}", same + 1),
            };
            let account = account.map(|(id, _)| id);
            let view = TerminalView { id, path: path.to_string(), name, kind: kind.into(), chat: None, shell, elevated, renamed, unasked, account, apart, pinned: false, by: None, rest: None, program: None, first: None };
            inner.terminal_list.push(view.clone());
            view
        };

        let (start, codex) = launch.kept();
        let session = Session { pane, input, pid, path: path.to_string(), scrollback: String::new(), seq: 0, held: 0, wake: output, opened, woken: None, woken_from: 0, elevated, start, codex, report_token, kept: None, agy, shifted: false };
        self.terminal_sessions().insert(view.id, session);
        self.held_meta(view.id);
        self.record_pids();
        self.notify();

        let core = Arc::clone(self);
        let id = view.id;
        thread::spawn(move || core.stream_terminal(id, apart, read));
        if let Launch::Agent { prompt: Some(prompt), .. } = launch {
            if typed {
                self.first_hold(id, prompt, apart);
            }
        }

        Ok(view)
    }

    /// `command` run by a holder (`core/hold.rs`), one of its own with `detach`: what it sends is
    /// handed on to `output`, its child's end last, and the holder is let go once that end was
    /// taken.
    fn held_pane(self: &Arc<Self>, command: CommandBuilder, tab: serde_json::Value, (cols, rows): (u16, u16), output: mpsc::Sender<Pty>, detach: bool, refusal: Option<Instant>) -> Result<(Pane, Option<u32>, Input), String> {
        let spawn = hold::spawn_of(&command, cols, rows);
        let (held, events) = self.holds.open(hold::Kind::Pty, spawn, tab, detach)?;
        let held = Arc::new(held);
        let pid = held.child;
        let input = held_io(&held, events, output, 0, refusal);
        Ok((Pane { held, size: (cols, rows) }, pid, input))
    }

    /// A tab whose holder a start found running (`Core::reattach_holders`): it comes back as it
    /// was, its screen and the history above it drawn from the holder's own (`Held::screen`), and
    /// joins whatever follows tabs as one just opened does (its agent's session is found under
    /// its shell, its card follows it). Its id.
    pub(super) fn terminal_back(self: &Arc<Self>, held: Held, events: mpsc::Receiver<hold::Event>, tab: TabMeta) -> Option<u64> {
        let cols = held.client.welcome.cols;
        let rows = held.client.welcome.rows;
        let shown = held.screen().unwrap_or_default();
        let (scrollback, from) = (shown.text, shown.seq);
        let held = Arc::new(held);
        let pid = held.child;
        let (output, read) = mpsc::channel::<Pty>();
        if !shown.pending.is_empty() {
            // Read with the output after it, by the same decoder: never a half character alone.
            let _ = output.send(Pty::Output(shown.pending));
        }
        let input = held_io(&held, events, output.clone(), from, None);

        let kind = match Agent::of_tab(&tab.kind) {
            Some(agent) => agent.tab_kind().to_string(),
            None => "shell".to_string(),
        };
        let kept = crate::agent::foreign(&serde_json::Value::String(tab.kind.clone())).map(|word| (word.to_string(), tab.session.clone()));
        let view = {
            let mut inner = self.lock();
            inner.next_run += 1;
            let id = inner.next_run;
            let name: String = tab.name.trim().chars().take(TAB_NAME_MAX).collect();
            let name = if name.is_empty() { kind.clone() } else { name };
            let view = TerminalView {
                id,
                path: tab.path.clone(),
                name,
                kind: kind.clone(),
                chat: None,
                shell: tab.shell,
                elevated: false,
                renamed: tab.renamed,
                unasked: false,
                account: tab.account.clone(),
                apart: false,
                pinned: tab.pinned,
                by: None,
                rest: None,
                program: None,
                first: None,
            };
            if let (Some(agent), Some(session)) = (Agent::of_tab(&kind), tab.session.clone().filter(|session| is_session_id(session))) {
                inner.tab_seen.insert(id, (agent, session));
                // Kept on for the next Pitwall until the hook says it was answered.
                if let (None, Some(wait)) = (&tab.rest, tab.wait.clone()) {
                    inner.tab_waits.insert(id, wait);
                }
            }
            inner.terminal_list.push(view.clone());
            view
        };
        let codex = super::restore::codex_mode(tab.read_only);
        let report_token = tab.report_token.clone().filter(|token| super::codex_report::is_token(token));
        let session = Session { pane: Pane { held, size: (cols, rows) }, input, pid, path: tab.path.clone(), scrollback, seq: 0, held: 0, wake: output, opened: Instant::now(), woken: None, woken_from: 0, elevated: false, start: tab.start, codex, report_token, kept, agy: None, shifted: false };
        self.terminal_sessions().insert(view.id, session);
        self.held_meta(view.id);
        let session = tab.session.filter(|session| is_session_id(session));
        match (tab.rest, Agent::of_tab(&kind), &session, pid) {
            (Some(rest), Some(agent), Some(session), Some(shell)) if self.agent_on(agent) => self.rest_back(view.id, agent, session.clone(), shell, rest),
            (rest, agent, _, _) => {
                if let Some(session) = &session {
                    // Its agent runs on in it.
                    if let (None, Some(agent), Some(shell)) = (rest, agent, pid) {
                        agent.module().taken_back(self, session, shell, &tab.path, tab.wait.clone());
                    }
                    self.board_resumed(session, view.id);
                }
            }
        }
        let core = Arc::clone(self);
        let id = view.id;
        thread::spawn(move || core.stream_terminal(id, false, read));
        Some(view.id)
    }

    /// What tab `id` is, for its holder's meta (`TabMeta`), when its holder is one of its own:
    /// written as it opens and whenever its name, pin or session changes.
    pub(super) fn held_meta(&self, id: u64) {
        if let Some(tab) = self.chats().get(&id).cloned() {
            self.chat_meta_sent(&tab);
            return;
        }
        let (held, start, codex, report_token, kept) = {
            let sessions = self.terminal_sessions();
            let Some(session) = sessions.get(&id).filter(|session| session.pane.held_id().is_some()) else {
                return;
            };
            (Arc::clone(&session.pane.held), session.start, session.codex, session.report_token.clone(), session.kept.clone())
        };
        let _sending = held.meta_lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let tab = {
            let inner = self.lock();
            let Some(view) = inner.terminal_list.iter().find(|view| view.id == id) else {
                return;
            };
            let (kind, session) = match kept {
                Some((word, session)) => (word, session),
                None => (view.kind.clone(), inner.tab_seen.get(&id).map(|(_, session)| session.clone())),
            };
            TabMeta {
                path: view.path.clone(),
                kind,
                name: view.name.clone(),
                renamed: view.renamed,
                account: view.account.clone(),
                pinned: view.pinned,
                apart: view.apart,
                start,
                read_only: codex == CodexMode::ReadOnly,
                session,
                rest: None,
                wait: inner.tab_waits.get(&id).cloned(),
                report_token,
                shell: view.shell,
            }
        };
        let tab = TabMeta { rest: self.held_rest(id), ..tab };
        if let Ok(tab) = serde_json::to_value(tab) {
            held.set_meta(tab);
        }
    }

    /// Sends a terminal's output on to the window: output after a pause at once, the rest
    /// gathered for `GATHER` after the last. The scrollback takes it then, whatever the tab; the
    /// window is sent it then too while the tab is shown (`Shown`; the laps' own, `apart`,
    /// always), else once it has been held for `Shown::hold`, is `HOLD_BYTES` long, the tab is
    /// shown (`Pty::Shown`) or its shell ended. The tab goes once its shell has ended, after the
    /// output read before that, unless Windows refused it its permission (`refused`).
    fn stream_terminal(self: &Arc<Self>, id: u64, apart: bool, read: mpsc::Receiver<Pty>) {
        let mut pending: Vec<u8> = Vec::new();
        // Codex's reports, cut out before the scrollback or the window take anything; only in a
        // tab whose shell was given a token (`codex_report.rs`).
        let mut reports = self.terminal_sessions().get(&id).is_some_and(|session| session.report_token.is_some()).then(super::codex_report::Cutter::default);
        let mut reported = 0;
        let mut sent: Option<Instant> = None;
        let mut exited: Option<(bool, Option<u32>)> = None;
        // What the scrollback took and the window wasn't sent yet, and since when.
        let mut held = String::new();
        let mut since: Option<Instant> = None;

        while exited.is_none() {
            let first = match since {
                None => match read.recv() {
                    Ok(first) => first,
                    Err(_) => break,
                },
                Some(since) => match read.recv_timeout((since + self.shown.hold()).saturating_duration_since(Instant::now())) {
                    Ok(first) => first,
                    Err(mpsc::RecvTimeoutError::Timeout) => Pty::Shown,
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                },
            };
            let mut now = matches!(first, Pty::Shown);
            let mut degraded = false;
            let mut said = None;
            if !now {
                if let Some(wait) = sent.and_then(|sent| GATHER.checked_sub(sent.elapsed())) {
                    thread::sleep(wait);
                }
            }
            for message in std::iter::once(first).chain(read.try_iter()) {
                match message {
                    Pty::Output(bytes) => pending.extend_from_slice(&bytes),
                    Pty::Shown => now = true,
                    // What comes after it waits in the channel for the next round.
                    Pty::Degraded => {
                        degraded = true;
                        break;
                    }
                    Pty::Exited { failed, code } => {
                        exited = Some((failed, code));
                        break;
                    }
                    Pty::Program { state, kind, app } => said = Some((state, kind, app)),
                }
            }
            if let Some((state, kind, app)) = said.filter(|_| !apart) {
                self.program_said(id, &state, kind.as_deref(), app.as_deref());
            }
            if exited.is_some() {
                self.program_said(id, "clear", None, None);
            }

            let mut data = take_text(&mut pending);
            if let Some(cutter) = reports.as_mut() {
                let (shown, found) = cutter.cut(data);
                data = shown;
                if exited.is_some() {
                    data.push_str(&cutter.rest());
                }
                for report in found {
                    self.codex_reported(id, &report, &mut reported);
                }
            }
            if !data.is_empty() {
                self.keep_terminal(id, &data);
                held.push_str(&data);
                sent = Some(Instant::now());
                since = since.or(sent);
            }
            if now || degraded || exited.is_some() || apart || held.len() >= HOLD_BYTES || self.shown.has(id) {
                self.emit_terminal(id, &std::mem::take(&mut held));
                since = None;
            }
            if degraded {
                // Only now, the output before it sent as answered by the holder: no query of it
                // is answered a second time.
                if let Some(session) = self.terminal_sessions().get(&id) {
                    session.pane.held.answers.store(false, Ordering::SeqCst);
                }
            }
        }

        if let Some(tail) = reports.as_mut().map(super::codex_report::Cutter::rest).filter(|tail| !tail.is_empty()) {
            self.keep_terminal(id, &tail);
            held.push_str(&tail);
        }
        self.emit_terminal(id, &held);
        if let Some((failed, code)) = exited {
            if !self.refused(id, failed, code) {
                self.forget_terminal(id);
            }
        }
    }

    /// What the program in tab `id` said of itself (OSC 7501), as the window shows it. A turn's end
    /// (a `done`, or an `idle` of an agent that says no `done`, `Profile::status_done`) after
    /// `PROGRAM_SETTLE`, unless more came meanwhile: the hook's word of that end (a turn finished) is
    /// in by then, so a light at work never goes out for a moment before it shows the turn
    /// finished. A turn stopped with Esc shows at once.
    fn program_said(self: &Arc<Self>, id: u64, state: &str, kind: Option<&str>, app: Option<&str>) {
        let program = ProgramView::of(state, kind, app, |agent| self.agent_on(agent));
        if let Some(said) = program.as_ref().filter(|said| said.agent == Agent::Antigravity) {
            self.antigravity_said(id, said.state, said.kind);
        }
        let ends = program.as_ref().is_some_and(|said| said.state == "done" || (said.state == "idle" && !said.agent.profile().status_done));
        // What was heard is counted and, but for a turn's end, shown under one lock, so a timer of
        // an earlier word never shows over it.
        let heard = {
            let mut inner = self.lock();
            let heard = inner.program_heard.entry(id).or_default();
            *heard += 1;
            let heard = *heard;
            if !ends {
                let changed = show_program(&mut inner, id, program);
                drop(inner);
                if changed {
                    self.notify();
                }
                return;
            }
            heard
        };
        let core = Arc::clone(self);
        thread::spawn(move || {
            thread::sleep(PROGRAM_SETTLE);
            let changed = {
                let mut inner = core.lock();
                inner.program_heard.get(&id) == Some(&heard) && show_program(&mut inner, id, program)
            };
            if changed {
                core.notify();
            }
        });
    }

    /// An administrator's tab whose sudo ended as one Windows refused the permission ends
    /// (`refused_exit`): no shell opened. The tab stays with the core's own line saying so (put in
    /// by its reader, `read_held`), its process forgotten, until it is closed.
    fn refused(&self, id: u64, failed: bool, code: Option<u32>) -> bool {
        let refused = match self.terminal_sessions().get_mut(&id) {
            Some(session) if session.elevated && refused_exit(failed, code, session.opened.elapsed()) => {
                session.pid = None;
                true
            }
            _ => false,
        };
        if refused {
            self.record_pids();
        }
        refused
    }

    /// Puts `data` into tab `id`'s output after what its terminal said so far, as if it had said
    /// it: the modes an agent ended by force left on, put off (`rest.rs`). Its own thread sends it
    /// on, in order.
    pub(super) fn say_in_terminal(&self, id: u64, data: &str) {
        let target = self.terminal_sessions().get(&id).map(|session| (Arc::clone(&session.pane.held), session.wake.clone()));
        if let Some((held, output)) = target {
            // Through the holder (`Feed`), its screen and a later reattach show it too; an older
            // holder's terminal alone is told.
            if !held.feed(data.as_bytes()) {
                let _ = output.send(Pty::Output(data.as_bytes().to_vec()));
            }
        }
    }

    /// Where what is typed into tab `id` goes, for a writer of its own (`rest.rs`).
    pub(super) fn terminal_input(&self, id: u64) -> Option<Input> {
        self.terminal_sessions().get(&id).map(|session| session.input.clone())
    }

    /// Output into the terminal's scrollback, the window still to be sent it (`emit_terminal`).
    fn keep_terminal(&self, id: u64, data: &str) {
        if let Some(session) = self.terminal_sessions().get_mut(&id) {
            session.scrollback.push_str(data);
            session.woken_from = session.woken_from.saturating_sub(trim_scrollback(&mut session.scrollback));
            // What the trim cut is the window's all the same: it is sent the whole of it.
            session.held = (session.held + data.len()).min(session.scrollback.len());
        }
    }

    /// Everything the scrollback took since the last time (`data`) on to the window, in events of
    /// at most `EVENT_BYTES`, each numbered after the last. Only the terminal's own thread calls
    /// it, so the events go in their order.
    fn emit_terminal(&self, id: u64, data: &str) {
        if data.is_empty() {
            return;
        }
        let mut chunks = Vec::new();
        let mut rest = data;
        while !rest.is_empty() {
            let mut end = rest.len().min(EVENT_BYTES);
            while !rest.is_char_boundary(end) {
                end -= 1;
            }
            let (chunk, after) = rest.split_at(end);
            chunks.push(chunk);
            rest = after;
        }

        let (first, answers) = match self.terminal_sessions().get_mut(&id) {
            Some(session) => {
                session.held = 0;
                let first = session.seq + 1;
                session.seq += chunks.len() as u64;
                (first, session.pane.answers())
            }
            None => return,
        };

        for (seq, chunk) in (first..).zip(chunks) {
            self.emit(CoreEvent::Terminal { id, seq, data: chunk.to_string(), answers });
        }
    }

    /// The panel's tabs whose content is on screen now in `window` (its label), from its page,
    /// which hosts a panel: the whole of them, in the place of what that window said before;
    /// what another window shows stays shown. What is held for a tab no window showed goes to
    /// the window at once (its own thread sends it, woken here).
    pub fn set_tabs_shown(self: &Arc<Self>, window: &str, ids: Vec<u64>) {
        self.chats_seen(&ids);
        let ids: HashSet<u64> = ids.into_iter().collect();
        let new: Vec<u64> = {
            let mut shown = self.shown.ids();
            // Before anyone said anything every tab was shown: none is new.
            let new = shown.as_ref().map(|windows| ids.iter().filter(|id| !windows.values().any(|were| were.contains(id))).copied().collect()).unwrap_or_default();
            shown.get_or_insert_with(HashMap::new).insert(window.to_string(), ids);
            new
        };
        if new.is_empty() {
            return;
        }
        {
            let sessions = self.terminal_sessions();
            for session in new.iter().filter_map(|id| sessions.get(id)) {
                let _ = session.wake.send(Pty::Shown);
            }
        }
        self.chats_shown(&new);
    }

    /// The panel went to another window's page (to the terminals' own window, or back from it):
    /// the page it left says nothing more (`showTabs` in `lib/terminals.ts`), so what any window
    /// said is forgotten, and the page that has the panel now says what it shows as it mounts.
    /// Until then no tab counts as shown; what is held for one goes when that page names it.
    pub(super) fn tabs_host_changed(&self) {
        if let Some(windows) = self.shown.ids().as_mut() {
            windows.clear();
        }
    }

    /// `window` is gone (destroyed): what it showed is shown no more, unless another window
    /// shows it.
    pub fn tabs_window_gone(&self, window: &str) {
        if let Some(windows) = self.shown.ids().as_mut() {
            windows.remove(window);
        }
    }

    /// A new title for a tab, from the user; an empty one keeps the old, and so does the one it
    /// has. The tab keeps that title from here on, whatever its session is called.
    pub fn rename_terminal(&self, id: u64, name: &str) {
        let name: String = name.trim().chars().take(TAB_NAME_MAX).collect();
        if name.is_empty() {
            return;
        }

        let renamed = {
            let mut inner = self.lock();
            match inner.terminal_list.iter_mut().find(|t| t.id == id && t.name != name) {
                Some(view) => {
                    view.name = name;
                    view.renamed = true;
                    true
                }
                None => false,
            }
        };

        if renamed {
            self.held_meta(id);
            self.notify();
        }
    }

    /// The user pinned a tab, or took its pin off. A laps' tab (`apart`) shows in no panel: it is
    /// never pinned.
    pub fn pin_terminal(&self, id: u64, pinned: bool) {
        let changed = {
            let mut inner = self.lock();
            match inner.terminal_list.iter_mut().find(|t| t.id == id && !t.apart && t.pinned != pinned) {
                Some(view) => {
                    view.pinned = pinned;
                    true
                }
                None => false,
            }
        };

        if changed {
            self.held_meta(id);
            self.notify();
        }
    }

    /// Gives each agent's tab the name of the session that runs in it (`AgentCore::titles`: as
    /// Claude Code shows it in `/resume`, Codex in its own list): once the session has one, and
    /// again when it changes (`/rename`, or another session in the tab). A tab the user renamed
    /// keeps their title, and a session without a name leaves the tab's as it is, and so do the
    /// laps' own tabs (`apart`), which show in no panel. Runs after every refresh of the agents'
    /// state (`refresh_claude`) and costs nothing while no tab is left to name.
    pub(super) fn name_terminals(&self) {
        self.remember_tab_sessions();
        self.note_apart_agy_modes();
        for agent in Agent::ALL {
            self.name_tabs_of(agent);
        }
        self.name_chats();
    }

    /// `name_terminals` for `agent`'s tabs; nothing while it is off.
    fn name_tabs_of(&self, agent: Agent) {
        let open: Vec<u64> = self.lock().terminal_list.iter().filter(|t| t.kind == agent.tab_kind() && !t.renamed && !t.apart).map(|t| t.id).collect();
        if open.is_empty() {
            return;
        }
        // Before its watch is locked: it may read the process table.
        let Some(running) = self.running_of(agent) else {
            return;
        };
        let shells = self.terminal_shells();
        let sessions: Vec<(u64, &str, &str)> = tab_sessions(&running, &shells, &open).into_iter().map(|(tab, (session, folder))| (tab, session.as_str(), folder)).collect();
        if sessions.is_empty() {
            return;
        }
        let names = agent.module().titles(self, &sessions).into_iter().map(|(tab, title)| (tab, tab_name(&title))).filter(|(_, name)| !name.is_empty()).collect();
        self.give_names(names);
    }

    /// Notes the session that runs under each agent's tab, of the tab's own agent, as the tabs'
    /// names find it (`tab_sessions`): what the radio's `tab_wake` starts again in that tab once its
    /// agent has ended there (`Inner::tab_seen`). An agent that is off is read for nothing, and
    /// none of the laps' tabs is looked at.
    fn remember_tab_sessions(&self) {
        let open: Vec<(u64, Agent)> = self.lock().terminal_list.iter().filter(|t| !t.apart).filter_map(|t| Some((t.id, Agent::of_tab(&t.kind)?))).collect();
        if open.is_empty() {
            return;
        }
        let shells = self.terminal_shells();
        let mut seen = Vec::new();
        // The permission request each tab's session has open, as its agent's hook told it, of the
        // agents whose next Pitwall hears no event of it: its holder keeps it for the Pitwall that
        // takes the tab back. One with no session open has no request open either.
        let mut waits: HashMap<u64, Option<HeldWait>> = HashMap::new();
        for agent in Agent::ALL {
            let ids: Vec<u64> = open.iter().filter(|(_, of)| *of == agent).map(|(id, _)| *id).collect();
            if ids.is_empty() || !self.agent_on(agent) {
                continue;
            }
            let Some(running) = self.running_of(agent) else {
                continue;
            };
            let sessions: Vec<(u64, String)> = tab_sessions(&running, &shells, &ids).into_iter().map(|(tab, (session, _))| (tab, session.clone())).collect();
            if let Some(mut open) = agent.module().requests(self, &sessions) {
                waits.extend(ids.iter().map(|tab| (*tab, open.remove(tab))));
            }
            seen.extend(sessions.into_iter().map(|(tab, session)| (tab, agent, session)));
        }
        if seen.is_empty() && waits.is_empty() {
            return;
        }
        let mut noted: Vec<(u64, String)> = Vec::new();
        let changed: Vec<u64> = {
            let mut inner = self.lock();
            let mut changed = Vec::new();
            for (tab, agent, session) in seen {
                if inner.terminal_list.iter().any(|t| t.id == tab) && inner.tab_seen.get(&tab).is_none_or(|(_, was)| *was != session) {
                    if agent == Agent::Antigravity {
                        noted.push((tab, session.clone()));
                    }
                    inner.tab_seen.insert(tab, (agent, session));
                    changed.push(tab);
                }
            }
            for (tab, wait) in waits {
                if inner.tab_waits.get(&tab) != wait.as_ref() {
                    match wait {
                        Some(wait) => inner.tab_waits.insert(tab, wait),
                        None => inner.tab_waits.remove(&tab),
                    };
                    if !changed.contains(&tab) {
                        changed.push(tab);
                    }
                }
            }
            changed
        };
        // A holder of its own keeps the session for the Pitwall that takes it back.
        for tab in changed {
            self.held_meta(tab);
        }
        // An Antigravity conversation's mode, now that its id is known (S1).
        for (tab, session) in noted {
            let start = self.terminal_sessions().get(&tab).and_then(|kept| kept.agy);
            if let Some(start) = start {
                self.antigravity_note_mode(&session, &start);
            }
        }
    }

    /// The mode of an Antigravity run in a tab of the laps', written down as a panel tab's is
    /// (S1), so that its session opened again for the run's dialog (`lap_terminal`) goes on in
    /// it. Only a tab started in a mode of Pitwall's choosing is looked at.
    fn note_apart_agy_modes(&self) {
        let apart: Vec<u64> = self.lock().terminal_list.iter().filter(|t| t.apart && Agent::of_tab(&t.kind) == Some(Agent::Antigravity)).map(|t| t.id).collect();
        if apart.is_empty() || !self.agent_on(Agent::Antigravity) {
            return;
        }
        let starts: Vec<(u64, Start)> = {
            let sessions = self.terminal_sessions();
            apart.iter().filter_map(|id| Some((*id, sessions.get(id)?.agy?))).collect()
        };
        if starts.is_empty() {
            return;
        }
        let Some(running) = self.running_of(Agent::Antigravity) else {
            return;
        };
        let shells = self.terminal_shells();
        let ids: Vec<u64> = starts.iter().map(|(id, _)| *id).collect();
        for (tab, (session, _)) in tab_sessions(&running, &shells, &ids) {
            if let Some((_, start)) = starts.iter().find(|(id, _)| *id == tab) {
                self.antigravity_note_mode(session, start);
            }
        }
    }

    /// Tabs into which ⇧⇥ was typed in an Antigravity (`Session::shifted`): they never rest.
    pub(super) fn shifted_tabs(&self) -> HashSet<u64> {
        self.terminal_sessions().iter().filter(|(_, session)| session.shifted).map(|(id, _)| *id).collect()
    }

    /// The session last seen under tab `id`, of the tab's own agent (`remember_tab_sessions`).
    pub(super) fn tab_seen(&self, id: u64) -> Option<(Agent, String)> {
        self.lock().tab_seen.get(&id).cloned()
    }

    /// Starts `agent`'s session `session` again in tab `id`, whose agent ended there and whose
    /// shell is at its prompt: the line `resume_command` runs, typed at
    /// that prompt after what was typed there is cleared, and the tab counts as just opened
    /// (`STARTING`) while the agent comes up. Only a session id gets into the line, and for
    /// Codex the mode the tab's Codex was started with (`Session::codex`).
    pub(super) fn wake_terminal(&self, id: u64, agent: Agent, session: &str) -> bool {
        if !is_session_id(session) {
            return false;
        }
        // An Antigravity conversation another process holds now, or that `agy` can't be asked of,
        // isn't started again (`agy` lets two write it). Its own list alone: a resting session's
        // stand-in runs on in the hook's.
        if agent == Agent::Antigravity && (self.chat_writing(session) || self.antigravity_conversations().is_none_or(|list| list.get(session) == Some(&true))) {
            return false;
        }
        let agy = (agent == Agent::Antigravity).then(|| self.antigravity_mode_of(session)).flatten();
        // What was typed at the prompt goes first: Ctrl+U on Unix, Esc in Command Prompt.
        let clear = if cfg!(windows) { "\x1b" } else { "\x15" };
        let mut sessions = self.terminal_sessions();
        let Some(tab) = sessions.get_mut(&id) else {
            return false;
        };
        let line = match agent {
            Agent::Antigravity => agent.module().resume_words(session, agy).join(" "),
            _ => wake_line(agent, session, tab.codex),
        };
        tab.opened = Instant::now();
        tab.woken = Some(crate::registry::now_ms());
        tab.woken_from = tab.scrollback.len();
        tab.input.send(format!("{clear}{line}\r")).is_ok()
    }

    /// Each tab of `names` takes its new title, unless the user renamed it meanwhile.
    pub(super) fn give_names(&self, names: Vec<(u64, String)>) {
        if names.is_empty() {
            return;
        }
        let named: Vec<u64> = {
            let mut inner = self.lock();
            let mut named = Vec::new();
            for (terminal, name) in names {
                // Renamed by the user meanwhile: theirs stays.
                if let Some(view) = inner.terminal_list.iter_mut().find(|t| t.id == terminal && !t.renamed && t.name != name) {
                    view.name = name;
                    named.push(terminal);
                }
            }
            named
        };

        if !named.is_empty() {
            for id in named {
                self.held_meta(id);
            }
            self.notify();
        }
    }

    pub fn write_terminal(&self, id: u64, data: &str) {
        self.write_terminal_for(id, data, None);
    }

    /// `write_terminal`, for `owner` alone when there is one: once its agent no longer holds the
    /// terminal, what still waits is dropped, never its shell's.
    pub(super) fn write_terminal_for(&self, id: u64, data: &str, owner: Option<Owner>) {
        // A tab whose session rests holds what is typed for it, and wakes it (`rest.rs`).
        if self.rest_typed(id, data) {
            return;
        }
        self.first_keys(id, data);
        self.tab_input_for(id, data, owner);
    }

    /// `data` into tab `id`'s input as it stands, resting or not (`write_terminal` looks first).
    pub(super) fn tab_input(&self, id: u64, data: &str) {
        self.tab_input_for(id, data, None);
    }

    pub(super) fn tab_input_for(&self, id: u64, data: &str, owner: Option<Owner>) {
        let shifts = data.contains("\x1b[Z") && self.lock().terminal_list.iter().any(|view| view.id == id && Agent::of_tab(&view.kind) == Some(Agent::Antigravity));
        if let Some(session) = self.terminal_sessions().get_mut(&id) {
            session.shifted |= shifts;
            let _ = session.input.send_for(data.to_string(), owner);
        }
    }

    pub fn resize_terminal(&self, id: u64, cols: u16, rows: u16) {
        if cols == 0 || rows == 0 {
            return;
        }
        let held = self.terminal_sessions().get_mut(&id).map(|session| {
            session.pane.size = (cols, rows);
            Arc::clone(&session.pane.held)
        });
        // Told the holder off the tabs' lock: a holder slow to read holds no other tab.
        if let Some(held) = held {
            held.resize(cols, rows);
        }
    }

    /// What the terminal has shown lately, to draw it again: up to the last chunk sent to the
    /// window, what is held after it (a tab not shown) coming as chunks of its own.
    pub fn terminal_buffer(&self, id: u64) -> TerminalBuffer {
        self.terminal_sessions()
            .get(&id)
            .map(|session| TerminalBuffer {
                data: session.scrollback[..session.scrollback.len() - session.held].to_string(),
                seq: session.seq,
                answers: session.pane.answers(),
            })
            .unwrap_or(TerminalBuffer { data: String::new(), seq: 0, answers: false })
    }

    /// `terminal_buffer`, for a phone that may see no shell: from where the tab's agent was last
    /// started again at its prompt, since its shell may have been used before that.
    pub(super) fn terminal_agent_buffer(&self, id: u64) -> TerminalBuffer {
        let sessions = self.terminal_sessions();
        let Some(session) = sessions.get(&id) else {
            return TerminalBuffer { data: String::new(), seq: 0, answers: false };
        };
        let end = session.scrollback.len() - session.held;
        TerminalBuffer { data: session.scrollback[session.woken_from.min(end)..end].to_string(), seq: session.seq, answers: session.pane.answers() }
    }

    /// How far tab `id` has drawn, for telling when it goes quiet; none once it is gone.
    pub(super) fn terminal_drew(&self, id: u64) -> Option<(u64, usize)> {
        self.terminal_sessions().get(&id).map(|session| (session.seq, session.held))
    }

    /// Tab `id`'s screen as rows of plain text.
    pub(super) fn terminal_rows(&self, id: u64) -> Option<Vec<String>> {
        let (drawn, (cols, rows)) = self.terminal_sessions().get(&id).map(|session| (session.scrollback.clone(), session.pane.size))?;
        Some(super::phone::rows_of(&drawn, cols, rows))
    }

    /// All a tab drew lately, what is held for a window not showing it too.
    pub(super) fn terminal_drawn(&self, id: u64) -> Option<String> {
        self.terminal_sessions().get(&id).map(|session| session.scrollback.clone())
    }

    /// Closes a tab: its holder hangs up the shell and its jobs, then ends what is left of its
    /// session for good.
    pub fn close_terminal(&self, id: u64) {
        if self.close_chat(id) {
            return;
        }
        let Some(mut session) = self.terminal_sessions().remove(&id) else {
            return;
        };

        let pid = session.pid;
        session.pane.kill();
        drop(session);
        self.tab_gone(pid);
        self.forget_terminal(id);
    }

    /// The shell ended (`exit`, or closed): the tab goes away.
    fn forget_terminal(&self, id: u64) {
        if let Some(session) = self.terminal_sessions().remove(&id) {
            self.tab_gone(session.pid);
        }

        let removed = {
            let mut inner = self.lock();
            let before = inner.terminal_list.len();
            inner.terminal_list.retain(|t| t.id != id);
            inner.tab_seen.remove(&id);
            inner.tab_waits.remove(&id);
            inner.program_heard.remove(&id);
            before != inner.terminal_list.len()
        };
        self.rest_gone(id);

        if removed {
            self.record_pids();
            self.emit(CoreEvent::TerminalExit { id });
            self.notify();
        }
        // A board card's Claude ran in it: the card goes to review, or back when it was never given
        // its text.
        if self.first_let_go(id) {
            self.board_first_lost(id);
        }
        self.board_terminal_gone(id);
    }

    /// Every terminal's shell: its pid, the terminal's id and its project.
    /// A chat's Claude stands where a tab's shell does (`chat_shells`): it is its tab's process.
    pub(super) fn terminal_shells(&self) -> Vec<(u32, u64, String)> {
        let mut shells: Vec<(u32, u64, String)> = self.terminal_sessions().iter().filter_map(|(id, session)| Some((session.pid?, *id, session.path.clone()))).collect();
        shells.extend(self.chat_shells());
        shells
    }

    /// Whether its agent may still run in terminal `id`, one a session was opened again in: a
    /// process under its shell names the tab's agent (`claude`, or `codex` in a Codex tab), or on
    /// Unix the shell itself still does until the agent ends there and it becomes the plain login
    /// shell (`resume_command`; `cmd.exe` keeps `/K claude` in its line for
    /// good). A tab just opened, or one whose processes can't be told, may be such a tab too.
    /// Command lines are only tested, as `read_running` tests them. The process table is read
    /// afresh; a pass that asks of several tabs gives them one (`agent_may_run_with`).
    pub(super) fn agent_may_run_in(&self, id: u64) -> bool {
        self.agent_may_run_with(id, &mut None)
    }

    /// `agent_may_run_in` with the pass's process table, read here if the pass hasn't yet; a tab
    /// just opened or without a shell needs none.
    pub(super) fn agent_may_run_with(&self, id: u64, pass: &mut process::PassTable) -> bool {
        // A chat's Claude runs in it until its process has ended, the tab closed or not.
        if let Some(running) = self.chat_alive(id) {
            return running;
        }
        let agent = self.lock().terminal_list.iter().find(|t| t.id == id).and_then(|t| Agent::of_tab(&t.kind)).unwrap_or_default();
        let Some((shell, opened)) = self.terminal_sessions().get(&id).map(|session| (session.pid, session.opened)) else {
            return false;
        };
        if opened.elapsed() < STARTING {
            return true;
        }
        let Some(shell) = shell else {
            return true;
        };
        let Some(table) = process::pass_table(pass) else {
            return true;
        };

        let word = agent.profile().program;
        table.iter().any(|(&pid, process)| {
            let under = || if pid == shell { cfg!(unix) } else { super::sessions::lineage(table, pid).contains(&shell) };
            process.line.to_lowercase().contains(word) && under()
        })
    }

    /// The process group of what runs in tab `id`'s foreground, when that isn't its shell: the
    /// agent a lap's run started there, which its timeout stops while the shell stays
    /// (`laps/run.rs`). Read from the terminal itself, as `Session::foreground` is.
    #[cfg(unix)]
    pub(super) fn terminal_foreground(&self, id: u64) -> Option<u32> {
        let sessions = self.terminal_sessions();
        let session = sessions.get(&id)?;
        let group = session.pane.group(session.pid)?;
        (group > 1 && Some(group) != session.pid).then_some(group)
    }

    /// Something other than its shell runs in tab `id`: on Unix what holds its foreground
    /// (`terminal_foreground`); on Windows, which has no foreground group, a process its shell
    /// started, told from the pass's process table (read here if the pass hasn't yet; Unix needs
    /// none). A tab whose shell or processes can't be told holds something.
    pub(super) fn terminal_busy(&self, id: u64, pass: &mut process::PassTable) -> bool {
        #[cfg(unix)]
        {
            let _ = pass;
            self.terminal_foreground(id).is_some() || !self.terminal_sessions().get(&id).is_some_and(|session| session.pid.is_some())
        }
        #[cfg(not(unix))]
        {
            let Some(shell) = self.terminal_sessions().get(&id).and_then(|session| session.pid) else {
                return true;
            };
            process::pass_table(pass).is_none_or(|table| table.values().any(|process| process.parent == shell))
        }
    }

    /// What tab `id`'s shell started and still runs, on Windows, which has no foreground group.
    #[cfg(windows)]
    pub(super) fn terminal_children(&self, id: u64) -> Vec<u32> {
        let Some(shell) = self.terminal_sessions().get(&id).and_then(|session| session.pid) else {
            return Vec::new();
        };
        process::process_table().unwrap_or_default().iter().filter(|(_, process)| process.parent == shell).map(|(pid, _)| *pid).collect()
    }

    /// Of tab `id`: its shell, its size and the model and the mode its Claude was started with
    /// (`Session::start`), for a session that moves to another account (`terminal_move`).
    pub(super) fn terminal_facts(&self, id: u64) -> Option<TabFacts> {
        let sessions = self.terminal_sessions();
        let session = sessions.get(&id)?;
        Some(TabFacts { shell: session.pid, size: session.pane.size(), start: session.start })
    }

    /// When tab `id` was opened, or its agent last started again in it (a phone's watch of an
    /// agent's tab waits so long for its agent).
    pub(super) fn terminal_opened(&self, id: u64) -> Option<Instant> {
        self.terminal_sessions().get(&id).map(|session| session.opened)
    }

    /// When Pitwall last started tab `id`'s agent again at its prompt (ms), if it did.
    #[cfg(windows)]
    pub(super) fn terminal_woken(&self, id: u64) -> Option<u64> {
        self.terminal_sessions().get(&id).and_then(|session| session.woken)
    }

    /// For a test: tab `id` as if it was opened `by` earlier.
    #[cfg(all(test, unix))]
    pub(super) fn age_terminal(&self, id: u64, by: Duration) {
        if let Some(session) = self.terminal_sessions().get_mut(&id) {
            session.opened -= by;
        }
    }

    /// Tab `id` is one of the laps' own (`TerminalView::apart`).
    pub(super) fn terminal_apart(&self, id: u64) -> bool {
        self.lock().terminal_list.iter().any(|view| view.id == id && view.apart)
    }

    /// Brings tab `id` of the project at `path` up in the window's terminal panel; never one of the
    /// laps' own (`apart`), which shows in its run's dialog alone: whatever finds a session running
    /// in one leaves it there. Whether it was brought up.
    pub(super) fn reveal_terminal(&self, path: String, id: u64) -> bool {
        if self.terminal_apart(id) {
            return false;
        }
        self.emit(CoreEvent::RevealTerminal { path, id });
        true
    }

    /// Every terminal's shell whose holder runs on Pitwall's threads, for shutdown: a holder of its
    /// own ends its child itself, or keeps it (`let_go_terminals`).
    pub(super) fn terminal_pids(&self) -> Vec<u32> {
        self.terminal_sessions().values().filter(|session| session.pane.held_id().is_none()).filter_map(|session| session.pid).collect()
    }

    /// Quit: every tab whose holder is a process of its own is kept or ended as `leave` says, and
    /// every other tab's session ended, a hang-up first as a closed tab's (`close_terminal`): its
    /// shell, its jobs and what they left behind. Each holder is asked at once and waited for
    /// (`Held::leave`), so that a kept one is let go before Pitwall's end and an ended one's child
    /// is gone.
    pub(super) fn let_go_terminals(&self, leave: hold::Leave) {
        let held: Vec<(u64, Arc<Held>)> = self.terminal_sessions().iter().map(|(id, session)| (*id, Arc::clone(&session.pane.held))).collect();
        let waits: Vec<_> = held
            .into_iter()
            .map(|(id, held)| {
                // A first job not given yet is in Pitwall's memory alone: its agent, left at an
                // empty prompt for good, isn't kept. One the user typed in is.
                let leave = if self.first_untouched(id) { hold::Leave::End } else { leave };
                thread::spawn(move || {
                    // One to end that didn't answer is ended by its process (`end_unreached`).
                    let unreached = !held.leave(leave) && leave == hold::Leave::End && held.detached;
                    unreached.then(|| held.id.clone())
                })
            })
            .collect();
        let unreached: Vec<String> = waits.into_iter().filter_map(|wait| wait.join().ok().flatten()).collect();
        // All at once, each given its few seconds to go.
        thread::scope(|scope| {
            for id in &unreached {
                scope.spawn(move || self.end_unreached(id));
            }
        });
    }

    /// Every open tab's process, size and last output, for a restart (`restore.rs`).
    pub(super) fn terminal_tabs(&self) -> Vec<TabState> {
        self.terminal_sessions()
            .iter()
            .map(|(id, session)| {
                let (cols, rows) = session.pane.size().unwrap_or((0, 0));
                TabState {
                    id: *id,
                    pid: session.pid,
                    cols,
                    rows,
                    foreground: session.foreground(),
                    scrollback: session.scrollback.clone(),
                    codex: session.codex,
                    hold: session.pane.held_id().map(str::to_string),
                }
            })
            .collect()
    }

    /// Makes tab `id` an administrator's, as sudo would have opened it on Windows: the records'
    /// rules for one are tried on any system.
    #[cfg(all(test, unix))]
    pub(super) fn mark_elevated(&self, id: u64) {
        if let Some(view) = self.lock().terminal_list.iter_mut().find(|view| view.id == id) {
            view.elevated = true;
        }
        if let Some(session) = self.terminal_sessions().get_mut(&id) {
            session.elevated = true;
        }
    }

    /// Puts `text` before whatever a new tab has shown so far: the output of the tab it stands
    /// in for after a restart.
    pub(super) fn seed_terminal(&self, id: u64, text: &str) {
        if let Some(session) = self.terminal_sessions().get_mut(&id) {
            session.scrollback.insert_str(0, text);
            session.woken_from = (session.woken_from + text.len()).saturating_sub(trim_scrollback(&mut session.scrollback));
            session.held = session.held.min(session.scrollback.len());
        }
    }
}

/// The most of a prompt typed into the empty panel's box that reaches the agent: it travels to
/// the agent's process twice (in `PITWALL_PROMPT` and as its argument), and the system bounds the
/// two together (1 MB on macOS).
const FIRST_PROMPT_BYTES: usize = 100_000;

/// A prompt typed into the empty terminal panel's box as the agent is given it: without NUL
/// characters (no environment variable can hold one), trimmed and cut to `FIRST_PROMPT_BYTES` on
/// a character's boundary; none when nothing is left. A lone word gets a line break after it:
/// Claude reads a prompt that is one of its subcommands' names (`update`, `doctor`…) as that
/// subcommand even after `--` (see the board's), and only one that is the name whole.
pub(super) fn first_prompt(text: Option<String>) -> Option<String> {
    let text: String = text?.chars().filter(|&c| c != '\0').collect();
    let mut text = text.trim().to_string();
    if text.is_empty() {
        return None;
    }
    if text.len() > FIRST_PROMPT_BYTES {
        let mut end = FIRST_PROMPT_BYTES;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    if !text.contains(char::is_whitespace) {
        text.push('\n');
    }
    Some(text)
}

/// The environment variable a first prompt travels in, from Pitwall to Claude's command line.
#[cfg(unix)]
const PROMPT_VAR: &str = "PITWALL_PROMPT";

/// The environment variable the folder of a card's images travels in, the same way.
#[cfg(unix)]
const IMAGES_VAR: &str = "PITWALL_IMAGES";

/// The user's shell, interactive and login (so PATH and version managers load), running a new
/// session of `start`'s agent and then becoming an ordinary shell when the agent ends. What the
/// agent is started with is its own module's words (`AgentModule::start_words`: its program, the
/// model and the mode of `start`), which are the only thing but the fixed script that is written
/// into the command line.
///
/// A first prompt (a board card's text) is never put into the command line: it goes in
/// `PITWALL_PROMPT`, and the fixed script hands it to the agent as one quoted argument after `--`,
/// so no shell syntax in it runs and nothing in it reads as one of the agent's options. The shell
/// that stays after the agent is started without it.
///
/// `images`, the folder of the images that prompt names, is one the agent may read for that start
/// alone (`AgentModule::images_flag`; an agent that needs no option for it gets none). The folder
/// goes in `PITWALL_IMAGES`, never into the command line either.
///
/// `session`, the id a lap's run gives its new session, is written into the line of an agent that
/// takes one: only a session id (a UUID, `is_session_id`) gets there, anything else is left out.
#[cfg(unix)]
pub(super) fn start_command(shell: &str, prompt: Option<&str>, start: Start, images: Option<&Path>, pages: bool, session: Option<&str>) -> CommandBuilder {
    let module = start.agent.module();
    let quoted = shell.replace('\'', "'\\''");
    let mut words = module.start_words(start, session.filter(|session| is_session_id(session)));
    words.extend(module.pages_words().iter().filter(|_| pages).map(|word| word.to_string()));
    let line = words.join(" ");
    let images = images.filter(|_| prompt.is_some()).and_then(|folder| Some((folder, module.images_flag(folder, IMAGES_VAR)?)));
    let script = match (prompt, &images) {
        (Some(_), Some((_, flag))) => format!("{line} {flag} {} \"${PROMPT_VAR}\"; exec env -u {PROMPT_VAR} -u {IMAGES_VAR} '{quoted}' -l", module.prompt_flag()),
        (Some(_), None) => format!("{line} {} \"${PROMPT_VAR}\"; exec env -u {PROMPT_VAR} '{quoted}' -l", module.prompt_flag()),
        (None, _) => format!("{line}; exec '{quoted}' -l"),
    };

    let mut command = CommandBuilder::new(shell);
    command.args(["-l", "-i", "-c", &script]);
    if let Some(prompt) = prompt {
        command.env(PROMPT_VAR, prompt);
    }
    if let Some((folder, _)) = images {
        command.env(IMAGES_VAR, folder);
    }
    command
}

/// `cmd.exe /K` can't take arbitrary text safely: `%VAR%` expands before quoting is parsed, so
/// quotes, `&` or `|` in a card would end the argument and run as commands. The agent starts
/// without it, and it is typed into its input once it is up (`first_job.rs`).
#[cfg(windows)]
pub(super) fn start_command(_shell: &str, _prompt: Option<&str>, start: Start, images: Option<&Path>, pages: bool, session: Option<&str>) -> CommandBuilder {
    let module = start.agent.module();
    let mut words = module.start_words(start, session.filter(|session| is_session_id(session)));
    words.extend(module.pages_words().iter().filter(|_| pages).map(|word| word.to_string()));
    words.extend(images.and_then(Path::to_str).map(|folder| module.images_words(folder)).unwrap_or_default());
    let mut command = CommandBuilder::new("cmd.exe");
    command.args(windows_args(words));
    command
}

/// What `cmd.exe` is given on Windows to run an agent: `/K`, then the agent's words, each an
/// argument of its own and a constant, but a session id and the folder of its images
/// (`AgentModule::images_words`).
#[cfg(any(windows, test))]
fn windows_args(words: Vec<String>) -> Vec<String> {
    std::iter::once("/K".to_string()).chain(words).collect()
}

/// The same shell, opening `agent`'s session again (`AgentModule::resume_words`) and then becoming
/// an ordinary shell. The id is written into the command line, so only a session id gets there (a
/// UUID: hex digits and dashes), never a session's name, which `codex resume` would take too.
#[cfg(unix)]
pub(super) fn resume_command(shell: &str, agent: Agent, session: &str, start: Option<Start>) -> Result<CommandBuilder, String> {
    if !is_session_id(session) {
        return Err(format!("not a session id: {session}"));
    }
    let quoted = shell.replace('\'', "'\\''");
    let script = format!("{}; exec '{quoted}' -l", agent.module().resume_words(session, start).join(" "));

    let mut command = CommandBuilder::new(shell);
    command.args(["-l", "-i", "-c", &script]);
    Ok(command)
}

#[cfg(windows)]
pub(super) fn resume_command(_shell: &str, agent: Agent, session: &str, start: Option<Start>) -> Result<CommandBuilder, String> {
    if !is_session_id(session) {
        return Err(format!("not a session id: {session}"));
    }
    let mut command = CommandBuilder::new("cmd.exe");
    command.args(windows_args(agent.module().resume_words(session, start)));
    Ok(command)
}

/// The line `wake_terminal` types at a tab's prompt: the one `resume_command` runs for a session
/// opened again as it was, with the tab's Codex mode (`AgentModule::again`). `session` is a session
/// id already (`is_session_id`).
fn wake_line(agent: Agent, session: &str, mode: CodexMode) -> String {
    let module = agent.module();
    module.resume_words(session, module.again(mode.read_only())).join(" ")
}

/// Each tab of `open`'s session among `running`: the one nearest its shell (one that the agent
/// started itself runs further down), the one started last of two as near; with the session's
/// folder, else the tab's project.
pub(super) fn tab_sessions<'a>(running: &'a HashMap<String, super::sessions::Running>, shells: &'a [(u32, u64, String)], open: &[u64]) -> HashMap<u64, (&'a String, &'a str)> {
    let mut sessions: HashMap<u64, (usize, u64, &String, &str)> = HashMap::new();
    for (session, run) in running {
        let Some((depth, terminal, path)) =
            shells.iter().find_map(|(shell, terminal, path)| Some((run.lineage.iter().position(|pid| pid == shell)?, *terminal, path.as_str())))
        else {
            continue;
        };
        if !open.contains(&terminal) {
            continue;
        }
        let started = run.started_at.unwrap_or(0);
        let nearer = sessions.get(&terminal).is_none_or(|&(near, last, id, _)| (depth, std::cmp::Reverse(started), session) < (near, std::cmp::Reverse(last), id));
        if nearer {
            sessions.insert(terminal, (depth, started, session, run.cwd.as_deref().unwrap_or(path)));
        }
    }
    sessions.into_iter().map(|(terminal, (_, _, session, folder))| (terminal, (session, folder))).collect()
}

/// Puts what tab `id`'s program said on its view; whether that changed it.
fn show_program(inner: &mut Inner, id: u64, program: Option<ProgramView>) -> bool {
    match inner.terminal_list.iter_mut().find(|view| view.id == id) {
        Some(view) if !matches!((&view.program, &program), (None, None)) && !view.program.as_deref().zip(program.as_ref()).is_some_and(|(was, now)| was.same(now)) => {
            view.program = program.map(Box::new);
            true
        }
        _ => false,
    }
}

/// Whether an administrator's tab whose sudo ended so, `age` after it was opened, was refused the
/// permission: sudo's code for a cancelled elevation at any age, or any failure within
/// `REFUSED_WITHIN` (another code, or one that couldn't be read).
fn refused_exit(failed: bool, code: Option<u32>, age: Duration) -> bool {
    code.is_some_and(|code| CANCELLED.contains(&code)) || (failed && age < REFUSED_WITHIN)
}

/// Where what is typed into a held terminal goes: its writer thread, in order. What was handed
/// over and not yet taken by the holder is counted on the holder (`Held::queued`), so that a quit
/// that lets the holder run on first waits for it (`Held::leave`).
#[derive(Clone)]
pub(super) struct Input {
    tx: mpsc::Sender<(String, Option<Owner>)>,
    held: Arc<Held>,
}

impl Input {
    pub(super) fn send(&self, data: String) -> Result<(), ()> {
        self.send_for(data, None)
    }

    /// `send`, for `owner` alone when there is one (`Held::write_for`).
    fn send_for(&self, data: String, owner: Option<Owner>) -> Result<(), ()> {
        self.held.queued.fetch_add(1, Ordering::SeqCst);
        self.tx.send((data, owner)).map_err(|_| {
            self.held.queued.fetch_sub(1, Ordering::SeqCst);
        })
    }
}

/// A held terminal's two threads: one writes what is typed (`Held::write`, in order, each piece
/// taken before the next), one reads what the holder sends (`read_held`) from output seq `from`
/// on. Where what is typed goes.
fn held_io(held: &Arc<Held>, events: mpsc::Receiver<hold::Event>, output: mpsc::Sender<Pty>, from: u64, refusal: Option<Instant>) -> Input {
    let (tx, typed) = mpsc::channel::<(String, Option<Owner>)>();
    let writer = Arc::clone(held);
    thread::spawn(move || {
        for (data, owner) in typed {
            let taken = match owner {
                Some(owner) => writer.write_for(data.as_bytes(), &owner),
                None => writer.write(data.as_bytes()),
            };
            writer.queued.fetch_sub(1, Ordering::SeqCst);
            if !taken {
                // The holder takes no more: what still waits is lost with it, and no quit waits for it.
                writer.queued.store(0, Ordering::SeqCst);
                break;
            }
        }
    });
    let reader = Arc::clone(held);
    thread::spawn(move || read_held(&reader, events, output, from, refusal));
    Input { tx, held: Arc::clone(held) }
}

/// Hands a terminal's output on (`stream_terminal`) from seq `next` (a fresh tab's 0, a found
/// one's snapshot): the holder's output in its order, then its child's end, after which the
/// holder is let go. A holder that went without telling the end ended its child, unless Pitwall
/// let it go at a quit (`Held::leave`). An admin tab whose child ended as a refused prompt does
/// (`refusal`, when it opened) says so in the terminal first.
fn read_held(held: &Held, events: mpsc::Receiver<hold::Event>, output: mpsc::Sender<Pty>, mut next: u64, refusal: Option<Instant>) {
    for event in events.iter() {
        let Some(event) = forward_held(event, &output, &mut next) else { continue };
        match event {
            // The holder's model is gone: it answers no query from now on, the window's does, from
            // the output after this on (`Pty::Degraded`).
            hold::Event::Ctl(hold::Ctl::Degraded { .. }) => {
                let _ = output.send(Pty::Degraded);
            }
            hold::Event::Ctl(hold::Ctl::Program { state, kind, app }) => {
                let _ = output.send(Pty::Program { state, kind, app });
            }
            hold::Event::Ctl(hold::Ctl::Exited { code, .. }) => {
                let code = code.and_then(|code| u32::try_from(code).ok());
                if refusal.is_some_and(|opened| refused_exit(code != Some(0), code, opened.elapsed())) {
                    let message = format!("\r\n\x1b[2m── {} ──\x1b[0m\r\n", t!("terminal.adminDenied"));
                    if held.feed(message.as_bytes()) {
                        // Feed's answer comes after its output on the wire, and the client queued
                        // that output before the call woke: it goes on before the end does.
                        for event in events.try_iter() {
                            if matches!(forward_held(event, &output, &mut next), Some(hold::Event::Ctl(hold::Ctl::Degraded { .. }))) {
                                let _ = output.send(Pty::Degraded);
                            }
                        }
                    } else {
                        let _ = output.send(Pty::Output(message.into_bytes()));
                    }
                }
                let _ = output.send(Pty::Exited { failed: code != Some(0), code });
                held.release();
                return;
            }
            hold::Event::Closed => break,
            _ => {}
        }
    }
    if held.letting_go.load(Ordering::SeqCst) {
        return;
    }
    let _ = output.send(Pty::Exited { failed: true, code: None });
}

/// Output, and a `Gap`'s redraw, handed on from seq `next`; any other event back. What ends at or
/// before `next` the terminal has (a found tab's snapshot covers it), and an overlap is cut. A
/// `Gap` (output dropped on its way, or a snapshot's cut sequence ended: a zero-width one) resets
/// the terminal and draws the holder's screen as of its `to`, unless the terminal stands past it.
fn forward_held(event: hold::Event, output: &mpsc::Sender<Pty>, next: &mut u64) -> Option<hold::Event> {
    match event {
        hold::Event::Output { seq, bytes } => {
            let end = seq + bytes.len() as u64;
            if end > *next {
                let skip = usize::try_from(next.saturating_sub(seq)).unwrap_or(usize::MAX).min(bytes.len());
                *next = end;
                let _ = output.send(Pty::Output(bytes[skip..].to_vec()));
            }
            None
        }
        hold::Event::Ctl(hold::Ctl::Gap { to, screen, .. }) => {
            if to >= *next {
                *next = to;
                let _ = output.send(Pty::Output(hold::redraw(screen.as_ref())));
            }
            None
        }
        other => Some(other),
    }
}

/// Text out of `pending`; an unfinished UTF-8 sequence at the end waits for the next read.
fn take_text(pending: &mut Vec<u8>) -> String {
    match std::str::from_utf8(pending) {
        Ok(text) => {
            let text = text.to_owned();
            pending.clear();
            text
        }
        Err(error) if error.error_len().is_none() => {
            let valid = error.valid_up_to();
            let text = String::from_utf8_lossy(&pending[..valid]).into_owned();
            pending.drain(..valid);
            text
        }
        Err(_) => {
            let text = String::from_utf8_lossy(pending).into_owned();
            pending.clear();
            text
        }
    }
}

/// Whether the terminals run on the ConPTY bundled beside the app (`conpty.dll` and
/// `OpenConsole.exe`, Microsoft's, `src-tauri/windows/conpty`), which portable-pty loads before
/// Windows' own when it is there. Windows 10's own passes no mouse to a program and keeps SI and
/// SO as characters; the window's xterm is set for the one its terminals talk to
/// (`lib/terminals`). Never anywhere but Windows.
pub fn conpty_bundled() -> bool {
    cfg!(windows)
        && std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf)).is_some_and(|dir| dir.join("conpty.dll").is_file() && dir.join("OpenConsole.exe").is_file())
}

/// Keeps the scrollback under its limit, cutting at a line start. It grows to half as long again
/// before it is cut back to the limit: cut back on every chunk, the whole of it moved each time.
fn trim_scrollback(scrollback: &mut String) -> usize {
    if scrollback.len() <= SCROLLBACK_BYTES + SCROLLBACK_BYTES / 2 {
        return 0;
    }

    let mut cut = scrollback.len() - SCROLLBACK_BYTES;
    while !scrollback.is_char_boundary(cut) {
        cut += 1;
    }
    let cut = scrollback[cut..].find('\n').map_or(cut, |at| cut + at + 1);
    scrollback.drain(..cut);
    cut
}

#[cfg(all(test, windows))]
mod kept_tests {
    use super::*;
    use crate::core::{CoreConfig, CoreEvent};

    /// Ends the holders a test that failed leaves.
    struct Ended(PathBuf);

    impl Drop for Ended {
        fn drop(&mut self) {
            hold::end_every_holder(&self.0);
        }
    }

    fn core_in(tmp: &Path) -> (Arc<Core>, String) {
        let core = Core::new(
            CoreConfig {
                registry_dir: tmp.join("registry"),
                claude_dir: tmp.join("claude").join("projects"),
                codex_home: tmp.join("codex"),
                antigravity_home: tmp.join("antigravity"),
                settings_file: tmp.join("config").join("settings.json"),
                claude_settings: tmp.join("claude").join("settings.json"),
                legacy_registries: Vec::new(),
                title: "Pitwall".into(),
            },
            Arc::new(|_: CoreEvent| {}),
        );
        let project = tmp.join("paddock");
        fs::create_dir_all(&project).unwrap();
        (core, project.to_string_lossy().into_owned())
    }

    /// Unix's `a_kept_tab_comes_back_as_itself_and_an_ended_one_never`, on Windows: a tab a quit
    /// keeps runs on with no Pitwall there, the next one takes it back with what it showed and
    /// types into it, and a quit that ends it leaves no process.
    #[test]
    fn a_kept_tab_comes_back_as_itself_and_an_ended_one_never() {
        use pitwall_hold::meta::{self, Life};
        // Cargo's own job lets a process leave (1.101 on), the one around it may not and can't be read.
        if pitwall_hold::launch::in_job() {
            eprintln!("left out: this test runs in a job");
            return;
        }
        let limit = Duration::from_secs(60);
        let tmp = tempfile::tempdir().unwrap();
        let holders = tmp.path().join("config").join("hold");
        let running = || meta::list(&holders).iter().filter(|meta| meta::life(meta) == Life::Alive).count();

        let (first, project) = core_in(tmp.path());
        first.add_project(&project).unwrap();
        first.holds.detach_in_tests();
        // As at a start: a tab opened at once waits for the trial.
        first.try_holders();
        let _ended = Ended(tmp.path().join("config"));
        let id = first.open_terminal(&project, false, Some((80, 24))).unwrap().id;
        assert!(first.terminal_sessions().get(&id).is_some_and(|session| session.pane.held.detached));
        first.write_terminal(id, "set /a 123456+1\r");
        assert!(process::wait_until(limit, || first.terminal_buffer(id).data.contains("123457")));
        let shell = first.terminal_sessions()[&id].pid;
        first.keep_sessions_at_quit();
        first.dispose();
        assert_eq!(running(), 1, "the kept tab's holder didn't run on");
        drop(first);

        let (second, _) = core_in(tmp.path());
        assert_eq!(second.reattach_holders(), 1);
        let id = second.terminal_tabs()[0].id;
        assert!(second.terminal_buffer(id).data.contains("123457"), "the tab came back without what it showed");
        // The phone's guard looks for the agent under this pid: the shell's own, not the holder's.
        assert!(shell.is_some() && second.terminal_sessions()[&id].pid == shell);
        second.write_terminal(id, "set /a 222221+1\r");
        assert!(process::wait_until(limit, || second.terminal_buffer(id).data.contains("222222")));
        second.end_sessions_at_quit();
        second.dispose();
        assert!(process::wait_until(limit, || running() == 0), "the tab ended at the quit runs on");
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::start::{CodexMode, CodexModel, CodexStart, Mode, Model};

    /// A found tab's terminal stands at its snapshot's seq: what the holder queued before it is
    /// dropped, an overlap cut, an older `Gap` left alone, and one at or past it (a cut sequence
    /// ended) applied. Output shown twice or a screen drawn back in time would stay in the tab.
    #[test]
    fn a_found_tab_takes_its_output_once_from_its_snapshot_on() {
        let screen = |seq| Some(pitwall_hold::proto::Screen { seq, cols: 80, rows: 24, alt: false, data: format!("at{seq}"), pending: String::new(), history_end: None, history_open: None });
        let (output, read) = mpsc::channel();
        let mut next = 10;
        let events = [
            hold::Event::Output { seq: 4, bytes: b"abcdef".to_vec() },
            hold::Event::Ctl(hold::Ctl::Gap { from: 2, to: 8, screen: screen(8) }),
            hold::Event::Output { seq: 8, bytes: b"ghijkl".to_vec() },
            hold::Event::Ctl(hold::Ctl::Gap { from: 14, to: 14, screen: screen(14) }),
            hold::Event::Output { seq: 14, bytes: b"mn".to_vec() },
        ];
        for event in events {
            assert!(forward_held(event, &output, &mut next).is_none());
        }
        let got: Vec<Vec<u8>> = read.try_iter().map(|pty| match pty {
            Pty::Output(bytes) => bytes,
            _ => panic!("only output goes on"),
        }).collect();
        assert_eq!(got, [b"ijkl".to_vec(), b"\x1bcat14".to_vec(), b"mn".to_vec()]);
        assert_eq!(next, 16);
    }

    /// Every way a Claude session starts, with what it must put on the command line, written out:
    /// on Unix as part of the shell's line, on Windows as arguments of `cmd.exe`.
    const STARTS: [(Option<Model>, Mode, &str, &[&str]); 15] = [
        (None, Mode::Normal, "", &[]),
        (None, Mode::Plan, " --permission-mode plan", &["--permission-mode", "plan"]),
        (None, Mode::AcceptEdits, " --permission-mode acceptEdits", &["--permission-mode", "acceptEdits"]),
        (Some(Model::Fable), Mode::Normal, " --model fable", &["--model", "fable"]),
        (Some(Model::Fable), Mode::Plan, " --model fable --permission-mode plan", &["--model", "fable", "--permission-mode", "plan"]),
        (Some(Model::Fable), Mode::AcceptEdits, " --model fable --permission-mode acceptEdits", &["--model", "fable", "--permission-mode", "acceptEdits"]),
        (Some(Model::Opus), Mode::Normal, " --model opus", &["--model", "opus"]),
        (Some(Model::Opus), Mode::Plan, " --model opus --permission-mode plan", &["--model", "opus", "--permission-mode", "plan"]),
        (Some(Model::Opus), Mode::AcceptEdits, " --model opus --permission-mode acceptEdits", &["--model", "opus", "--permission-mode", "acceptEdits"]),
        (Some(Model::Sonnet), Mode::Normal, " --model sonnet", &["--model", "sonnet"]),
        (Some(Model::Sonnet), Mode::Plan, " --model sonnet --permission-mode plan", &["--model", "sonnet", "--permission-mode", "plan"]),
        (Some(Model::Sonnet), Mode::AcceptEdits, " --model sonnet --permission-mode acceptEdits", &["--model", "sonnet", "--permission-mode", "acceptEdits"]),
        (Some(Model::Haiku), Mode::Normal, " --model haiku", &["--model", "haiku"]),
        (Some(Model::Haiku), Mode::Plan, " --model haiku --permission-mode plan", &["--model", "haiku", "--permission-mode", "plan"]),
        (Some(Model::Haiku), Mode::AcceptEdits, " --model haiku --permission-mode acceptEdits", &["--model", "haiku", "--permission-mode", "acceptEdits"]),
    ];

    /// Every way a Codex session starts, the same way, after `codex --no-daemon`.
    const CODEX_STARTS: [(Option<&str>, CodexMode, &str, &[&str]); 10] = [
        (None, CodexMode::Normal, "", &[]),
        (None, CodexMode::ReadOnly, " -s read-only", &["-s", "read-only"]),
        (Some("gpt-6.1-sol"), CodexMode::Normal, " -m gpt-6.1-sol", &["-m", "gpt-6.1-sol"]),
        (Some("gpt-6.1-sol"), CodexMode::ReadOnly, " -m gpt-6.1-sol -s read-only", &["-m", "gpt-6.1-sol", "-s", "read-only"]),
        (Some("gpt-6.1-terra"), CodexMode::Normal, " -m gpt-6.1-terra", &["-m", "gpt-6.1-terra"]),
        (Some("gpt-6.1-terra"), CodexMode::ReadOnly, " -m gpt-6.1-terra -s read-only", &["-m", "gpt-6.1-terra", "-s", "read-only"]),
        (Some("gpt-6-astra"), CodexMode::Normal, " -m gpt-6-astra", &["-m", "gpt-6-astra"]),
        (Some("gpt-6-astra"), CodexMode::ReadOnly, " -m gpt-6-astra -s read-only", &["-m", "gpt-6-astra", "-s", "read-only"]),
        (Some("gpt-6-luna"), CodexMode::Normal, " -m gpt-6-luna", &["-m", "gpt-6-luna"]),
        (Some("gpt-6-luna"), CodexMode::ReadOnly, " -m gpt-6-luna -s read-only", &["-m", "gpt-6-luna", "-s", "read-only"]),
    ];

    /// Both agents' starts: the start, how its line begins, its own words for the model and the
    /// mode, and everything `cmd.exe` is given on Windows.
    fn every_start() -> Vec<(Start, &'static str, &'static str, Vec<&'static str>)> {
        let claude = STARTS.into_iter().map(|(model, mode, line, args)| (Start::claude(model, mode), "claude", line, [&["/K", "claude"][..], args].concat()));
        let codex = CODEX_STARTS.into_iter().map(|(model, mode, line, args)| {
            (Start { agent: Agent::Codex, codex: CodexStart { model: model.and_then(CodexModel::parse), mode }, ..Start::default() }, "codex --no-daemon", line, [&["/K", "codex", "--no-daemon"][..], args].concat())
        });
        claude.chain(codex).collect()
    }

    /// The tab's command for `start`, as `open_terminal_with` makes it for its agent.
    fn command(start: Start, prompt: Option<&str>, images: Option<&Path>) -> CommandBuilder {
        start_command("/bin/zsh", prompt, start, images, false, None)
    }

    fn windows(start: Start) -> Vec<String> {
        windows_args(start.agent.module().start_words(start, None))
    }

    /// `agent`'s session opened again as it was, or with what it goes on with (`start`).
    fn again(agent: Agent, session: &str, start: Option<Start>) -> Result<String, String> {
        resume_command("/bin/zsh", agent, session, start).map(|command| script(&command))
    }

    /// What a Codex session opened again is told of `mode`.
    fn told(mode: CodexMode) -> Option<Start> {
        Agent::Codex.module().again(mode.read_only())
    }

    fn script(command: &CommandBuilder) -> String {
        command.get_argv().last().unwrap().to_string_lossy().into_owned()
    }

    /// The model and the mode are the one thing of the user's choosing that is written into an
    /// agent's command line. In both forms of it (the script the Unix shell runs, the arguments
    /// `cmd.exe` gets on Windows) that is the fixed words of the agent's two lists, before `--`,
    /// and nothing else: a choice named in any other words starts the agent as if none had been
    /// made, and Codex never with an option that skips its approvals or its sandbox.
    #[test]
    fn the_model_and_the_mode_are_on_the_command_line_in_their_own_words_only() {
        for (start, program, line, args) in every_start() {
            assert_eq!(script(&command(start, None, None)), format!("{program}{line}; exec '/bin/zsh' -l"));
            assert_eq!(script(&command(start, Some("x"), None)), format!("{program}{line} -- \"$PITWALL_PROMPT\"; exec env -u PITWALL_PROMPT '/bin/zsh' -l"));
            // The images' folder: Claude may read it (never asked to trust it as a directory of
            // its own); Codex reads anywhere, and with a folder added to write to it wouldn't
            // start read-only.
            let folder = Path::new("/Users/me/Library/Application Support/com.aenzenith.pitwall/prompt-images/0f3c");
            let with_images = match start.agent {
                Agent::Claude => format!("{program}{line} --allowedTools \"Read(/$PITWALL_IMAGES/**)\" -- \"$PITWALL_PROMPT\"; exec env -u PITWALL_PROMPT -u PITWALL_IMAGES '/bin/zsh' -l"),
                Agent::Codex => format!("{program}{line} -- \"$PITWALL_PROMPT\"; exec env -u PITWALL_PROMPT '/bin/zsh' -l"),
                Agent::Antigravity => unreachable!("not among every_start's"),
            };
            assert_eq!(script(&command(start, Some("x"), Some(folder))), with_images);

            assert_eq!(windows(start), args);
        }

        // Named in other words (by the window, a settings file, the board's file): nothing of it
        // is on either command line.
        for (model, mode) in [
            ("opus; touch /tmp/pwned", "plan; touch /tmp/pwned"),
            ("sonnet --dangerously-skip-permissions", "bypassPermissions"),
            ("$(touch /tmp/pwned)", "`touch /tmp/pwned`"),
            ("claude-opus-5-5 ", "acceptEdits --dangerously-skip-permissions"),
            ("' -- ; touch /tmp/pwned #", "dontAsk"),
            ("gpt-6.1-sol; touch /tmp/pwned", "read-only; touch /tmp/pwned"),
            ("gpt-6.1-sol --dangerously-bypass-approvals-and-sandbox", "danger-full-access"),
            ("GPT-6-LUNA", "workspace-write"),
            ("gpt_5.5", "--yolo"),
            ("-c sandbox_mode=danger-full-access", "readOnly --full-auto"),
        ] {
            let said = Start::chosen(None, Some(model), Some(mode));
            let read: Start = serde_json::from_value(serde_json::json!({ "model": model, "mode": mode })).unwrap();
            for start in [said, read] {
                assert_eq!(script(&command(start, None, None)), "claude; exec '/bin/zsh' -l", "{model} {mode}");
                assert_eq!(script(&command(start, Some("x"), None)), "claude -- \"$PITWALL_PROMPT\"; exec env -u PITWALL_PROMPT '/bin/zsh' -l", "{model} {mode}");
                assert_eq!(windows(start), ["/K", "claude"], "{model} {mode}");
            }

            let said = Start::chosen(Some("codex"), Some(model), Some(mode));
            let read: Start = serde_json::from_value(serde_json::json!({ "agent": "codex", "codex": { "model": model, "mode": mode } })).unwrap();
            for start in [said, read] {
                assert_eq!(script(&command(start, None, None)), "codex --no-daemon; exec '/bin/zsh' -l", "{model} {mode}");
                assert_eq!(script(&command(start, Some("x"), None)), "codex --no-daemon -- \"$PITWALL_PROMPT\"; exec env -u PITWALL_PROMPT '/bin/zsh' -l", "{model} {mode}");
                assert_eq!(windows(start), ["/K", "codex", "--no-daemon"], "{model} {mode}");
            }
        }
    }

    /// A session opened again on Windows, whose command no other system's tests run: by its id,
    /// and a Codex one that writes nothing still writes nothing.
    #[test]
    fn a_session_is_opened_again_on_windows_as_it_was_started() {
        let id = "0b7c2f4e-9a51-4c1d-8f3e-2d6a5b9c1e07";
        let windows = |agent: Agent, start: Option<Start>| windows_args(agent.module().resume_words(id, start));
        assert_eq!(windows(Agent::Claude, None), ["/K", "claude", "--resume", id]);
        let start = Start::chosen(None, Some("sonnet"), Some("plan"));
        assert_eq!(windows(Agent::Claude, Some(start)), ["/K", "claude", "--resume", id, "--model", "sonnet", "--permission-mode", "plan"]);
        assert_eq!(windows(Agent::Codex, told(CodexMode::Normal)), ["/K", "codex", "resume", "--no-daemon", id]);
        assert_eq!(windows(Agent::Codex, told(CodexMode::ReadOnly)), ["/K", "codex", "resume", "--no-daemon", "-s", "read-only", id]);
    }

    /// A card's text reaches the agent only through `PITWALL_PROMPT`: shell syntax in it never
    /// becomes part of the command line, whatever it holds.
    #[test]
    fn a_card_never_reaches_the_command_line() {
        let title = r#""; touch /tmp/pwned; echo ""#;
        let prompt = format!("{title}\n\n$(touch /tmp/pwned) `touch /tmp/pwned` ' --dangerously-skip-permissions --yolo");
        let argv = |command: &CommandBuilder| -> Vec<String> { command.get_argv().iter().map(|arg| arg.to_string_lossy().into_owned()).collect() };

        for (start, _, _, _) in every_start() {
            let made = command(start, Some(&prompt), None);
            let args = argv(&made);
            for arg in &args {
                assert!(!arg.contains("pwned") && !arg.contains("dangerously") && !arg.contains("yolo"), "{arg}");
            }
            assert_eq!(made.get_env("PITWALL_PROMPT"), Some(std::ffi::OsStr::new(&prompt)));
            // The same command line for any text: it only names the variable.
            assert_eq!(args, argv(&command(start, Some("x"), None)));

            let script = args.last().unwrap();
            assert!(script.contains(r#"-- "$PITWALL_PROMPT";"#), "{script}");
            // The shell that stays after the agent doesn't keep it.
            assert!(script.ends_with("exec env -u PITWALL_PROMPT '/bin/zsh' -l"), "{script}");

            // The folder of its images travels the same way, whatever its path holds.
            let folder = Path::new(r#"/Users/it's "me"; touch /tmp/pwned/board-images/a-0"#);
            let made = command(start, Some(&prompt), Some(folder));
            let args = argv(&made);
            for arg in &args {
                assert!(!arg.contains("pwned") && !arg.contains("dangerously") && !arg.contains("yolo"), "{arg}");
            }
            assert_eq!(made.get_env("PITWALL_PROMPT"), Some(std::ffi::OsStr::new(&prompt)));
            let script = args.last().unwrap();
            // Only an agent that needs an option to read it is told of it.
            if start.agent == Agent::Codex {
                assert!(made.get_env("PITWALL_IMAGES").is_none() && !script.contains("PITWALL_IMAGES"), "{script}");
                continue;
            }
            assert_eq!(made.get_env("PITWALL_IMAGES"), Some(folder.as_os_str()));
            assert!(script.contains(r#" --add-dir "$PITWALL_IMAGES" -- "$PITWALL_PROMPT";"#), "{script}");
            assert!(script.ends_with("exec env -u PITWALL_PROMPT -u PITWALL_IMAGES '/bin/zsh' -l"), "{script}");
        }

        // Claude's read rule takes only a path it reads as written: one that a pattern or the
        // rule's end could hide in is added as a directory instead, never widened into a rule.
        for folder in ["/Users/me/**", "/Users/me/a*b/board-images/a-0", "/Users/me/a)/b", "/Users/[me]/x", "/Users/me/!x", r"/Users/me\x", "relative/board-images/a-0"] {
            let script = script(&command(Start::default(), Some("x"), Some(Path::new(folder))));
            assert!(script.contains(r#" --add-dir "$PITWALL_IMAGES" -- "#) && !script.contains("--allowedTools"), "{folder}: {script}");
        }
    }

    /// A Codex session started read-only opens again read-only, in a new tab and woken in its own
    /// (a rest, the radio's `tab_wake`), and a tab of it comes back from an update's record so: a
    /// Codex before 0.174.0 let it write after its second resume when the line named no mode.
    #[test]
    fn a_read_only_codex_session_opens_again_read_only() {
        let id = "9bb85e86-f618-4861-9858-03ec8fc36c28";
        assert_eq!(again(Agent::Codex, id, told(CodexMode::ReadOnly)).unwrap(), format!("codex resume --no-daemon -s read-only {id}; exec '/bin/zsh' -l"));
        assert_eq!(wake_line(Agent::Codex, id, CodexMode::ReadOnly), format!("codex resume --no-daemon -s read-only {id}"));
        assert_eq!(wake_line(Agent::Codex, id, CodexMode::Normal), format!("codex resume --no-daemon {id}"));
        assert_eq!(wake_line(Agent::Claude, id, CodexMode::ReadOnly), format!("claude --resume {id}"));

        // The update's record writes it only when so, and one written before it reads as before.
        let tab = serde_json::json!({ "path": "/paddock", "name": "codex", "session": id, "agent": "codex", "readOnly": true, "cut": false, "cols": 80, "rows": 24, "scrollback": "" });
        let read: super::super::restore::Tab = serde_json::from_value(tab.clone()).unwrap();
        assert!(read.read_only);
        assert_eq!(super::super::restore::codex_mode(read.read_only), CodexMode::ReadOnly);
        assert_eq!(serde_json::to_value(&read).unwrap()["readOnly"], true);
        let mut older = tab;
        older.as_object_mut().unwrap().remove("readOnly");
        let read: super::super::restore::Tab = serde_json::from_value(older).unwrap();
        assert!(!read.read_only);
        assert!(serde_json::to_value(&read).unwrap().get("readOnly").is_none());
    }

    /// A session opened again has its id written into the command line: nothing but a session
    /// id is ever written there, for either agent (never a Codex session's name, which
    /// `codex resume` would take too).
    #[test]
    fn only_a_session_id_reaches_the_resume_command() {
        let id = "9bb85e86-f618-4861-9858-03ec8fc36c28";
        assert_eq!(again(Agent::Claude, id, None).unwrap(), format!("claude --resume {id}; exec '/bin/zsh' -l"));
        assert_eq!(again(Agent::Codex, id, told(CodexMode::Normal)).unwrap(), format!("codex resume --no-daemon {id}; exec '/bin/zsh' -l"));
        // A session moved to another account goes on with its tab's model and mode, words of the lists.
        let moved = Start { model: Some(crate::start::Model::Opus), mode: crate::start::Mode::AcceptEdits, ..Start::default() };
        assert_eq!(again(Agent::Claude, id, Some(moved)).unwrap(), format!("claude --resume {id} --model opus --permission-mode acceptEdits; exec '/bin/zsh' -l"));

        for bad in ["", "x; touch /tmp/pwned", "$(touch /tmp/pwned)", "9bb85e86-f618-4861-9858-03ec8fc36c2;", "--dangerously-skip-permissions", "--last", "my session", "--yolo"] {
            assert!(again(Agent::Claude, bad, Some(moved)).is_err(), "{bad}");
            assert!(again(Agent::Codex, bad, told(CodexMode::ReadOnly)).is_err(), "{bad}");
        }
    }

    /// A prompt typed into the empty panel's box: no NUL reaches the variable, a blank one opens
    /// the agent with none, a long one is cut on a character's boundary, and a lone word is never
    /// the whole name of one of Claude's subcommands.
    #[test]
    fn a_first_prompt_is_cleaned() {
        assert_eq!(first_prompt(Some("  fix\0 the tests \n".into())), Some("fix the tests".into()));
        assert_eq!(first_prompt(None), None);
        for blank in ["", "  \n\t ", "\0\0", " \0 \n"] {
            assert_eq!(first_prompt(Some(blank.into())), None, "{blank:?}");
        }
        assert_eq!(first_prompt(Some(" update ".into())), Some("update\n".into()));

        // Three bytes, then two-byte letters: the bound falls inside one, which is left out.
        let cut = first_prompt(Some(format!("ab {}", "ğ".repeat(FIRST_PROMPT_BYTES)))).unwrap();
        assert_eq!(cut.len(), FIRST_PROMPT_BYTES - 1);
        assert!(cut.starts_with("ab ğ") && cut.ends_with('ğ'));
    }

    /// What the window would hear of terminals: each chunk's number and text, and a tab's end.
    #[derive(Debug, Clone, PartialEq)]
    enum Heard {
        Data(u64, String),
        Exit,
    }

    fn shell_core(tmp: &Path) -> (Arc<Core>, String, Arc<Mutex<Vec<Heard>>>) {
        let heard: Arc<Mutex<Vec<Heard>>> = Arc::default();
        let into = Arc::clone(&heard);
        let sink: Sink = Arc::new(move |event| match event {
            CoreEvent::Terminal { seq, data, .. } => into.lock().unwrap().push(Heard::Data(seq, data)),
            CoreEvent::TerminalExit { .. } => into.lock().unwrap().push(Heard::Exit),
            _ => {}
        });
        let core = Core::new(
            CoreConfig {
                registry_dir: tmp.join("registry"),
                claude_dir: tmp.join("claude").join("projects"),
                codex_home: tmp.join("codex"),
                antigravity_home: tmp.join("antigravity"),
                settings_file: tmp.join("config").join("settings.json"),
                claude_settings: tmp.join("claude").join("settings.json"),
                legacy_registries: Vec::new(),
                title: "Pitwall".into(),
            },
            sink,
        );
        let project = tmp.join("paddock");
        fs::create_dir_all(&project).unwrap();
        (core, project.to_string_lossy().into_owned(), heard)
    }

    fn wait_for(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            if done() {
                return true;
            }
            thread::sleep(Duration::from_millis(10));
        }
        done()
    }

    /// The text of every chunk heard, their numbers checked: each one after the last, none left
    /// out (a window drops a chunk numbered at or below the last it drew).
    fn text_of(heard: &Mutex<Vec<Heard>>) -> String {
        let heard = heard.lock().unwrap();
        let mut text = String::new();
        let mut last = 0;
        for each in heard.iter() {
            if let Heard::Data(seq, data) = each {
                assert_eq!(*seq, last + 1, "a chunk out of its place");
                last = *seq;
                text.push_str(data);
            }
        }
        text
    }

    fn scrollback_of(core: &Core, id: u64) -> String {
        core.terminal_tabs().into_iter().find(|tab| tab.id == id).map(|tab| tab.scrollback).unwrap_or_default()
    }

    /// The output of a tab the panel doesn't show is held back from the window, never lost: the
    /// window gets every byte the scrollback took, once and in order, at once when the tab is
    /// shown; a view drawn meanwhile gets the history up to the last chunk sent and the rest as
    /// chunks; and the tab's end comes after its last output. Before the panel said anything,
    /// output goes as it always did.
    #[test]
    fn a_tab_not_shown_loses_no_output_and_ends_after_it() {
        let tmp = tempfile::tempdir().unwrap();
        let (core, project, heard) = shell_core(tmp.path());
        // Longer than the test: only being shown, or the end, sends what is held.
        core.shown.set_hold(Duration::from_secs(600));
        let id = core.open_terminal(&project, false, Some((80, 24))).unwrap().id;

        // Nothing said yet: every tab counts as shown.
        core.write_terminal(id, "printf 'one%s\\n' -$((40+2))\r");
        assert!(wait_for(Duration::from_secs(15), || text_of(&heard).contains("one-42")), "{:?}", heard.lock().unwrap());

        // Hidden: the scrollback takes the output, the window isn't sent it.
        core.set_tabs_shown("main", Vec::new());
        core.write_terminal(id, "printf 'two%s\\n' -$((40+3))\r");
        assert!(wait_for(Duration::from_secs(15), || scrollback_of(&core, id).contains("two-43")));
        thread::sleep(Duration::from_millis(200));
        let before = text_of(&heard);
        assert!(!before.contains("two-43"), "a hidden tab's output wasn't held");
        // A view drawn now: the history it reads and the chunks after it are the whole.
        let buffer = core.terminal_buffer(id);
        assert_eq!(buffer.seq, heard.lock().unwrap().iter().filter(|each| matches!(each, Heard::Data(..))).count() as u64);
        assert_eq!(buffer.data, before);

        // Shown: at once, whatever the hold.
        core.set_tabs_shown("main", vec![id]);
        assert!(wait_for(Duration::from_secs(2), || text_of(&heard).contains("two-43")), "being shown didn't send what was held");
        assert_eq!(text_of(&heard), scrollback_of(&core, id));

        // Hidden again, and the shell ends: its last output first, then its end.
        core.set_tabs_shown("main", Vec::new());
        core.write_terminal(id, "printf 'three%s\\n' -$((40+4)); exit\r");
        assert!(wait_for(Duration::from_secs(15), || heard.lock().unwrap().contains(&Heard::Exit)), "the tab never ended");
        assert!(text_of(&heard).contains("three-44"), "the end overtook the last output");
        assert_eq!(heard.lock().unwrap().last(), Some(&Heard::Exit));

        core.dispose();
    }

    /// A tab kept at a quit runs on in its holder and the next start takes it back as itself:
    /// what it showed, then what is typed into it, each once, and no end told for it at the quit.
    /// A quit that ends everything ("Close everything") ends it, whatever came before, and no
    /// start after finds it. A session ended that was to be kept, or kept that was to end, or
    /// output shown twice, would go unseen.
    #[cfg(unix)]
    #[test]
    fn a_kept_tab_comes_back_as_itself_and_an_ended_one_never() {
        let tmp = tempfile::tempdir().unwrap();
        let holders = tmp.path().join("config").join("hold");
        let running = || pitwall_hold::meta::list(&holders).into_iter().filter(|meta| pitwall_hold::meta::life(meta) == pitwall_hold::meta::Life::Alive).count();

        let (first, project, heard) = shell_core(tmp.path());
        first.add_project(&project).unwrap();
        first.holds.detach_in_tests();
        let id = first.open_terminal(&project, false, Some((80, 24))).unwrap().id;
        assert!(first.terminal_sessions().get(&id).is_some_and(|session| session.pane.held.detached));
        first.write_terminal(id, "printf 'kept%s\\n' -$((40+2))\r");
        assert!(wait_for(Duration::from_secs(15), || text_of(&heard).contains("kept-42")), "{:?}", heard.lock().unwrap());
        first.keep_sessions_at_quit();
        first.dispose();
        assert_eq!(running(), 1, "the kept tab's holder didn't run on");
        assert!(!heard.lock().unwrap().contains(&Heard::Exit), "the kept tab was told ended");
        drop(first);

        let (second, _, heard) = shell_core(tmp.path());
        assert_eq!(second.reattach_holders(), 1);
        let back = second.terminal_tabs();
        assert_eq!(back.len(), 1);
        let id = back[0].id;
        assert!(second.terminal_buffer(id).data.contains("kept-42"), "the tab came back without what it showed");
        second.write_terminal(id, "printf 'again%s\\n' -$((40+3))\r");
        assert!(wait_for(Duration::from_secs(15), || text_of(&heard).contains("again-43")), "{:?}", heard.lock().unwrap());
        thread::sleep(Duration::from_millis(300));
        assert_eq!(text_of(&heard).matches("again-43").count(), 1, "output came twice");
        second.end_sessions_at_quit();
        second.dispose();
        assert!(wait_for(Duration::from_secs(10), || running() == 0), "the tab ended at the quit runs on");
        drop(second);

        let (third, _, _) = shell_core(tmp.path());
        assert_eq!(third.reattach_holders(), 0);
        third.dispose();
    }

    /// A Codex tab a holder kept through a quit comes back with its session known to run in it,
    /// though the hook's events of it went to the Pitwall before. Brought up (the Overview's
    /// light, the Sessions page, the terminals' history), it shows that tab. It read as unknown
    /// while its own `codex` ran untied, and a click opened it a second time in a new tab
    /// (`codex resume`), beside the one that ran it.
    #[cfg(unix)]
    #[test]
    fn a_kept_codex_tab_is_brought_up_not_opened_again() {
        use super::super::reveal::{Liveness, Resumed};
        use super::super::sessions::lineage;
        use crate::codex::tests::{write_rollouts, CLI, CLI_ID};
        use crate::process;
        let tmp = tempfile::tempdir().unwrap();
        write_rollouts(&tmp.path().join("codex"), &[(CLI_ID, CLI)]);
        let (first, project, _) = shell_core(tmp.path());
        first.add_project(&project).unwrap();
        first.holds.detach_in_tests();
        let id = first.open_terminal(&project, false, Some((80, 24))).unwrap().id;
        let shell = first.terminal_sessions().get(&id).and_then(|session| session.pid).unwrap();
        {
            let mut inner = first.lock();
            inner.terminal_list.iter_mut().find(|view| view.id == id).unwrap().kind = "codex".into();
            inner.tab_seen.insert(id, (Agent::Codex, CLI_ID.to_string()));
        }
        first.held_meta(id);
        // Codex's TUI at work in it, as the tab's command starts it.
        first.write_terminal(id, "/bin/bash -c 'exec -a codex /bin/sleep 60'\r");
        let codex_in = |shell: u32| process::process_table().is_some_and(|table| table.iter().any(|(pid, info)| process::is_codex(info) && lineage(&table, *pid).contains(&shell)));
        assert!(wait_for(Duration::from_secs(15), || codex_in(shell)), "no codex in the tab");
        // Its Codex asks for a permission, as the hook tells this Pitwall: the tab's holder keeps
        // it, for the next Pitwall hears no event of it.
        let codex = process::process_table().and_then(|table| table.iter().find(|(pid, info)| process::is_codex(info) && lineage(&table, **pid).contains(&shell)).map(|(pid, _)| *pid)).unwrap();
        let asked = crate::registry::now_ms() - 5_000;
        first.codex.lock().unwrap().tie_back(CLI_ID, codex, &project, Some((String::new(), Some("exec_command".into()), asked)));
        first.sessions_cache().codex_stale = true;
        first.remember_tab_sessions();
        assert_eq!(first.lock().tab_waits.get(&id).map(|wait| wait.since), Some(asked), "the wait is the holder's");
        first.keep_sessions_at_quit();
        first.dispose();
        drop(first);

        let (second, _, _) = shell_core(tmp.path());
        assert_eq!(second.reattach_holders(), 1);
        assert!(second.agent_on(Agent::Codex));
        let liveness = second.codex_liveness(CLI_ID);
        assert!(matches!(&liveness, Liveness::Running { lineage, .. } if lineage.contains(&shell)), "{liveness:?}");
        assert_eq!(second.codex.lock().unwrap().permission_of(CLI_ID), Some((String::new(), Some("exec_command".into()), asked)), "the permission it waits on");
        assert_eq!(second.resume_codex(&project, CLI_ID), Resumed::Shown);
        assert_eq!(second.terminal_tabs().len(), 1, "the session was opened a second time");
        second.end_sessions_at_quit();
        second.dispose();
    }

    /// A tab whose Claude rested (its process ended, the first key starts it again) and that ran
    /// on through a quit comes back resting with its session: else it would come back a bare
    /// shell, and its session would read as ended.
    #[test]
    fn a_kept_tab_that_rested_comes_back_resting() {
        let tmp = tempfile::tempdir().unwrap();
        let session = "6f1c2a3b-4d5e-4f60-8a1b-2c3d4e5f6a7b".to_string();
        let (first, project, _) = shell_core(tmp.path());
        first.add_project(&project).unwrap();
        first.holds.detach_in_tests();
        let id = first.open_terminal(&project, false, Some((80, 24))).unwrap().id;
        let shell = first.terminal_sessions().get(&id).and_then(|session| session.pid).unwrap();
        {
            let mut inner = first.lock();
            inner.terminal_list.iter_mut().find(|view| view.id == id).unwrap().kind = "claude".into();
            inner.tab_seen.insert(id, (Agent::Claude, session.clone()));
        }
        first.rest_back(id, Agent::Claude, session.clone(), shell, HeldRest { cwd: None, started_at: None, since: 7 });
        first.keep_sessions_at_quit();
        first.dispose();
        drop(first);

        let (second, _, _) = shell_core(tmp.path());
        assert_eq!(second.reattach_holders(), 1);
        let back = second.terminal_tabs()[0].id;
        assert_eq!(second.rest_session(back), Some((session.clone(), true)), "the tab came back without its rest");
        assert_eq!(second.resting_sessions().get(&session), Some(&7));
        second.end_sessions_at_quit();
        second.dispose();
    }

    /// A tab a newer Pitwall's agent ran in comes back from its holder as a shell, and its meta
    /// keeps that agent's word, so that the newer Pitwall takes it back as its own.
    #[test]
    fn a_kept_tab_of_a_newer_agent_comes_back_a_shell_and_keeps_its_word() {
        let tmp = tempfile::tempdir().unwrap();
        let (first, project, _) = shell_core(tmp.path());
        first.add_project(&project).unwrap();
        first.holds.detach_in_tests();
        let id = first.open_terminal(&project, false, Some((80, 24))).unwrap().id;
        let session = "9bb85e86-f618-4861-9858-03ec8fc36c28";
        {
            // A tab of that agent's, its session's id beside it, as the newer Pitwall's meta has it.
            let mut inner = first.lock();
            inner.terminal_list.iter_mut().find(|view| view.id == id).unwrap().kind = "opencode".into();
            inner.tab_seen.insert(id, (crate::agent::Agent::Claude, session.to_string()));
        }
        first.held_meta(id);
        first.keep_sessions_at_quit();
        first.dispose();
        drop(first);

        let (second, _, _) = shell_core(tmp.path());
        assert_eq!(second.reattach_holders(), 1);
        let back = second.terminal_tabs()[0].id;
        assert_eq!(second.lock().terminal_list.iter().find(|view| view.id == back).map(|view| view.kind.clone()).as_deref(), Some("shell"));
        second.rename_terminal(back, "renamed");
        let kinds = || -> Vec<(String, String, String)> {
            fs::read_dir(second.cfg.settings_file.with_file_name("hold"))
                .unwrap()
                .filter_map(|entry| fs::read_to_string(entry.ok()?.path()).ok())
                .filter_map(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
                .filter_map(|meta| {
                    let tab = meta.get("tab")?;
                    Some((tab.get("kind")?.as_str()?.to_string(), tab.get("name")?.as_str()?.to_string(), tab.get("session")?.as_str()?.to_string()))
                })
                .collect()
        };
        let kept = vec![("opencode".to_string(), "renamed".to_string(), session.to_string())];
        assert!(wait_for(Duration::from_secs(5), || kinds() == kept), "{:?}", kinds());
        second.end_sessions_at_quit();
        second.dispose();
    }

    /// How many events a tab at work costs the window, shown and not: a line every few
    /// milliseconds for two seconds, and a flood of 20 MB. Run by hand (`--ignored --nocapture`); it asserts only that
    /// nothing was lost.
    #[test]
    #[ignore]
    fn measure_the_events_of_a_busy_tab() {
        for (what, line) in [
            ("steady", "i=0; while [ $i -lt 400 ]; do echo \"line $i aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"; i=$((i+1)); sleep 0.005; done; printf 'done%s\\n' -$((1+1))\r"),
            ("flood", "yes aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa | head -c 20000000; printf 'done%s\\n' -$((1+1))\r"),
        ] {
            for hidden in [false, true] {
                let tmp = tempfile::tempdir().unwrap();
                let (core, project, heard) = shell_core(tmp.path());
                let id = core.open_terminal(&project, false, Some((80, 24))).unwrap().id;
                assert!(wait_for(Duration::from_secs(15), || !scrollback_of(&core, id).is_empty()));
                thread::sleep(Duration::from_millis(500));
                if hidden {
                    core.set_tabs_shown("main", Vec::new());
                }
                let events = |heard: &Mutex<Vec<Heard>>| heard.lock().unwrap().len();
                let (first, began) = (events(&heard), Instant::now());
                core.write_terminal(id, line);
                let done = |heard: &Mutex<Vec<Heard>>| heard.lock().unwrap().iter().rev().take(8).any(|each| matches!(each, Heard::Data(_, data) if data.contains("done-2")));
                assert!(wait_for(Duration::from_secs(60), || done(&heard)), "{what}: {} events", events(&heard));
                text_of(&heard);
                let (took, count) = (began.elapsed(), events(&heard) - first);
                let bytes: usize = heard.lock().unwrap()[first..].iter().map(|each| if let Heard::Data(_, data) = each { data.len() } else { 0 }).sum();
                println!("{what} hidden={hidden}: {count} events, {bytes} bytes in {took:?} ({:.1} events/s)", count as f64 / took.as_secs_f64());
                core.dispose();
            }
        }
    }
}
