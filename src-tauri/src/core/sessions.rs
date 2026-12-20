//! The Sessions page: one row per Claude session Pitwall knows of, in a listed project or not,
//! with where it stands, where it runs, its time today and its tokens. Built on request from
//! what is already at hand: the last scan (`ClaudeWatch::evaluate`), the day's file (no git),
//! today's token counts (`spend.rs`), and Claude Code's running sessions.
//!
//! Claude Code keeps `~/.claude/sessions/<pid>.json` while a session runs. Only `pid`,
//! `sessionId`, `entrypoint`, `cwd`, `startedAt`, `status` and `statusUpdatedAt` are read from
//! it: `SessionFile` declares nothing else, so every other field (`name`, which Claude Code
//! derives from the conversation, the socket and key fields) is skipped unread. The process table
//! tells which of them still run and in what; a process's arguments are only tested, never kept
//! or shown, and a terminal app is named only from a fixed list.

use serde::Deserialize;

use super::activity::{DayCache, SessionDay, Sighting};
use super::reveal::is_session_id;
use super::snapshot::build_snapshot;
use super::*;
use crate::claude::{inside, Background, Peek, SessionState, TurnKind, WORKING_WINDOW_MS};
use crate::process::ProcessInfo;
use crate::spend::SessionSpend;

/// How long the processes under a tab's shell are taken to be ending after the tab went: its
/// processes get their signals at once and are ended for good 600 ms on (`close_terminal`).
const GONE_FOR: Duration = Duration::from_secs(5);

/// Running sessions are read again at most this often, unless their folder changed.
const READ_EVERY: Duration = Duration::from_secs(30);
/// The longest chain of parent processes followed.
const LINEAGE_MAX: usize = 32;

/// Terminal apps a session can run in, by the lower-case name of one of its parent processes:
/// the executable, or on macOS the app bundle it lives in. Nothing else names one.
const TERMINAL_APPS: &[(&str, &str)] = &[
    ("iterm2", "iTerm2"),
    ("iterm", "iTerm2"),
    ("terminal", "Terminal"),
    ("ghostty", "Ghostty"),
    ("wezterm", "WezTerm"),
    ("wezterm-gui", "WezTerm"),
    ("wezterm-mux-server", "WezTerm"),
    ("alacritty", "Alacritty"),
    ("kitty", "kitty"),
    ("warp", "Warp"),
    ("hyper", "Hyper"),
    ("tabby", "Tabby"),
    ("rio", "Rio"),
    ("wave", "Wave"),
    ("windowsterminal", "Windows Terminal"),
    ("openconsole", "Windows Terminal"),
    ("tmux", "tmux"),
    ("zellij", "Zellij"),
    ("screen", "screen"),
    ("konsole", "Konsole"),
    ("gnome-terminal-server", "GNOME Terminal"),
    ("kgx", "Console"),
    ("ptyxis", "Ptyxis"),
    ("xfce4-terminal", "Xfce Terminal"),
    ("tilix", "Tilix"),
    ("terminator", "Terminator"),
    ("foot", "foot"),
    ("xterm", "xterm"),
    ("urxvt", "urxvt"),
    ("visual studio code", "VS Code"),
    ("code", "VS Code"),
    ("cursor", "Cursor"),
    ("windsurf", "Windsurf"),
    ("zed", "Zed"),
];

/// iTerm2's shells run under a server named for its version (`iTermServer-3.5.4`).
const TERMINAL_PREFIXES: &[(&str, &str)] = &[("itermserver", "iTerm2")];

/// A file in `~/.claude/sessions`, as far as it is read. Every other field is skipped unread.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionFile {
    pid: u32,
    session_id: String,
    #[serde(default)]
    entrypoint: Option<String>,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    started_at: Option<f64>,
    /// `busy` | `idle` | `waiting` | `shell`
    #[serde(default)]
    status: Option<String>,
    /// When `status` was last written, in ms.
    #[serde(default)]
    status_updated_at: Option<f64>,
}

/// A session whose process runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Running {
    pub pid: u32,
    /// How it was started: `cli`, `claude-vscode`, `sdk-ts`…
    pub entrypoint: Option<String>,
    pub cwd: Option<String>,
    pub started_at: Option<u64>,
    /// Claude Code's own word for where it stands: `busy` (at work, its background subagents
    /// included) | `idle` | `waiting` | `shell` (idle, a background command still runs).
    pub status: Option<String>,
    /// When it last said so (`statusUpdatedAt`).
    pub status_at: Option<u64>,
    /// The process and its parents, nearest first.
    pub lineage: Vec<u32>,
    /// The terminal app among its parents, from `TERMINAL_APPS`.
    pub app: Option<&'static str>,
}

impl Running {
    /// Started by VS Code's Claude Code or Codex extension.
    pub fn in_vscode(&self) -> bool {
        matches!(self.entrypoint.as_deref(), Some("claude-vscode" | "codex-vscode"))
    }
}

/// Where a session runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SessionOrigin {
    /// One of Pitwall's own terminals, by its id.
    Pitwall { terminal: u64 },
    /// A Claude Code tab of a VS Code window (by its title) that runs Pitwall for VS Code.
    VscodeTab { window: String },
    /// A terminal of such a window.
    VscodeTerminal { window: String },
    /// A terminal app, named when it is a known one.
    Terminal { app: Option<String> },
    /// Started some other way (`sdk-ts`, the desktop app…).
    Other { entrypoint: Option<String> },
    /// A Codex chat of Pitwall's that holds it no more (its thread's `originator`): where it ran.
    Chat,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RowPhase {
    Working,
    Waiting,
    Idle,
    Ended,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionSpan {
    pub start: u64,
    pub end: u64,
    /// `work` | `wait`
    pub kind: &'static str,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionToday {
    /// Milliseconds Claude worked, and waited on you, today.
    pub work: u64,
    pub wait: u64,
    pub turns: u32,
    pub spans: Vec<SessionSpan>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionRow {
    pub id: String,
    /// The agent it is a session of.
    pub agent: Agent,
    /// The listed project it belongs to; `None` for a folder that isn't listed.
    pub path: Option<String>,
    /// The folder it runs in.
    pub folder: String,
    /// The project's name, or the folder's.
    pub project: String,
    /// Its name as Claude Code shows it in `/resume`.
    pub title: Option<String>,
    pub phase: RowPhase,
    /// While it waits on you: the turn it waits with.
    pub turn: Option<Turn>,
    /// While it waits on a permission prompt: the tool's name, when the hook told it.
    pub tool: Option<String>,
    /// When its phase began (when it ended, once ended), when known.
    pub since: Option<u64>,
    /// Its process runs; `None` when that can't be told.
    pub running: Option<bool>,
    pub origin: SessionOrigin,
    /// Its time today, for sessions of listed projects.
    pub today: Option<SessionToday>,
    /// Its tokens today, subagents included.
    pub spend: Option<SessionSpend>,
    pub subagents: u32,
    /// Its process was ended while it idled in a tab of Pitwall's, and the tab starts it again
    /// (`rest.rs`): it counts as running and idle all the same.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub resting: bool,
    /// Its turn is over and work it left runs on (`Background`), while it runs.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub background: Option<Background>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionsView {
    pub now: u64,
    /// Pitwall's Claude Code hook is installed.
    pub hook: bool,
    /// Waiting first (the longest wait first), then working, idle and ended (the latest first).
    pub sessions: Vec<SessionRow>,
    /// How many of them run in folders that aren't listed (`path` is `None`).
    pub unlisted: usize,
}

/// What the page keeps between two requests.
#[derive(Default)]
pub(super) struct SessionsCache {
    /// Claude is off (Settings › Agents): its running sessions are read for nothing.
    pub(super) claude_off: bool,
    /// Running sessions as last read (`None`: can't be told) and when.
    running: Option<HashMap<String, Running>>,
    read_at: Option<Instant>,
    /// The sessions folder changed since.
    stale: bool,
    /// The origin each session had while it ran, with the pid it ran as, kept for after it ends.
    origins: HashMap<String, (u32, SessionOrigin)>,
    day: DayCache,
    /// When each session was first seen in its phase, where nothing better tells.
    first: HashMap<String, (RowPhase, u64)>,
    /// The names and folders read from the logs of earlier days' sessions (`history.rs`).
    pub(super) briefs: HashMap<String, super::history::Brief>,
    /// The tab each session that had stopped was opened again in (`reveal.rs`: `reopen`).
    pub(super) reopened: HashMap<String, u64>,
    /// Codex's running sessions as last read (`Core::codex_running`; `None`: can't be told), when,
    /// and whether the hook told of one starting or ending since.
    pub(super) codex: Option<HashMap<String, Running>>,
    pub(super) codex_at: Option<Instant>,
    pub(super) codex_stale: bool,
    /// Read with those: whether a process of Codex's runs that may hold a session they don't list
    /// (`reveal::untied_codex`), a thread of Codex's TUI and any other; `None`: can't be told.
    pub(super) codex_held: Option<(bool, bool)>,
    /// The shells of the tabs that just went (`Core::tab_gone`), and when: what ran under one is
    /// ending with it, so it runs no more.
    pub(super) gone_shells: Vec<(u32, Instant)>,
}

impl SessionsCache {
    pub(super) fn new(claude_off: bool) -> Self {
        Self { claude_off, ..Default::default() }
    }

    /// Claude turned off: its running sessions as last read are let go.
    pub(super) fn forget_claude(&mut self) {
        self.running = None;
        self.read_at = None;
        self.stale = true;
    }
}

/// The process and its parents, nearest first.
pub(super) fn lineage(table: &HashMap<u32, ProcessInfo>, pid: u32) -> Vec<u32> {
    let mut chain = vec![pid];

    while let Some(parent) = chain.last().and_then(|pid| table.get(pid)).map(|process| process.parent) {
        if parent <= 1 || chain.contains(&parent) || chain.len() >= LINEAGE_MAX {
            break;
        }
        chain.push(parent);
    }

    chain
}

/// The terminal app a process is, by its name or its macOS app bundle; only from the list.
fn app_of(process: &ProcessInfo) -> Option<&'static str> {
    let parts: Vec<&str> = process.program.split(['/', '\\']).filter(|part| !part.is_empty()).collect();
    let bundle = parts.iter().find_map(|part| part.strip_suffix(".app"));
    let base = parts.last().copied();
    let names = [bundle, base, Some(process.name.as_str())];

    names.into_iter().flatten().find_map(|name| {
        let name = name.to_lowercase();
        let name = name.strip_suffix(".exe").unwrap_or(&name);
        TERMINAL_APPS
            .iter()
            .find(|(key, _)| *key == name)
            .or_else(|| TERMINAL_PREFIXES.iter().find(|(prefix, _)| name.starts_with(prefix)))
            .map(|(_, app)| *app)
    })
}

/// The nearest of the session's parents that is a known terminal app.
pub(super) fn terminal_app(table: &HashMap<u32, ProcessInfo>, lineage: &[u32]) -> Option<&'static str> {
    lineage.iter().skip(1).filter_map(|pid| table.get(pid)).find_map(app_of)
}

/// The sessions of `dir` whose process runs, by session id. A file left behind by a process that
/// died is skipped: its pid is gone or belongs to something else now (a Claude process that took
/// the pid over writes the same file name).
fn read_running(dir: &Path, table: &HashMap<u32, ProcessInfo>) -> HashMap<String, Running> {
    let files: Vec<PathBuf> = fs::read_dir(dir).map(|entries| entries.flatten().map(|entry| entry.path()).collect()).unwrap_or_default();
    let mut found = HashMap::new();

    for file in files.iter().filter(|file| file.extension().is_some_and(|ext| ext == "json")) {
        let Some(record) = fs::read_to_string(file).ok().and_then(|text| serde_json::from_str::<SessionFile>(&text).ok()) else {
            continue;
        };
        let alive = table.get(&record.pid).is_some_and(|process| process.line.to_lowercase().contains("claude"));
        if !alive || !is_session_id(&record.session_id) {
            continue;
        }

        let lineage = lineage(table, record.pid);
        let running = Running {
            pid: record.pid,
            entrypoint: record.entrypoint.filter(|entry| is_word(entry)),
            cwd: record.cwd.filter(|cwd| !cwd.is_empty()),
            started_at: record.started_at.filter(|at| at.is_finite() && *at > 0.0).map(|at| at as u64),
            status: record.status.filter(|status| is_word(status)),
            status_at: record.status_updated_at.filter(|at| at.is_finite() && *at > 0.0).map(|at| at as u64),
            app: terminal_app(table, &lineage),
            lineage,
        };
        found.insert(record.session_id, running);
    }

    found
}

/// A short identifier (`cli`, `sdk-ts`, `busy`); anything else is dropped.
fn is_word(text: &str) -> bool {
    !text.is_empty() && text.len() <= 40 && text.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
}

/// Where a running session runs: one of Pitwall's terminals (`(shell pid, terminal id)`), a
/// VS Code window's terminal or Claude Code tab, a terminal app, or something else.
fn origin_of(running: &Running, pitwall: &[(u32, u64)], peers: &[WindowRecord]) -> SessionOrigin {
    if let Some((_, id)) = pitwall.iter().find(|(shell, _)| running.lineage.contains(shell)) {
        return SessionOrigin::Pitwall { terminal: *id };
    }

    for peer in peers {
        let terminals = peer.terminals.as_deref().unwrap_or_default();
        if running.lineage.iter().any(|pid| terminals.contains(pid)) {
            return SessionOrigin::VscodeTerminal { window: peer.title.clone() };
        }
    }

    match running.entrypoint.as_deref() {
        Some(entry @ ("claude-vscode" | "codex-vscode")) => peers
            .iter()
            .find(|peer| peer.pid().is_some_and(|host| running.lineage.contains(&host)))
            .map(|peer| SessionOrigin::VscodeTab { window: peer.title.clone() })
            .unwrap_or(SessionOrigin::Other { entrypoint: Some(entry.into()) }),
        None | Some("cli") => SessionOrigin::Terminal { app: running.app.map(str::to_string) },
        Some(other) => SessionOrigin::Other { entrypoint: Some(other.to_string()) },
    }
}

/// Where a session stands by Claude Code's own `status`, for a session whose phase the hook
/// doesn't decide: busy is working, waiting is a prompt open; idle at the prompt (`shell`: with
/// a background command of its still running) keeps a finished turn that still waits on you.
pub(super) fn status_phase(status: Option<&str>, scanned: Option<(RowPhase, Option<Turn>)>) -> Option<(RowPhase, Option<Turn>)> {
    let waiting_turn = scanned.and_then(|(phase, turn)| turn.filter(|_| phase == RowPhase::Waiting));

    match status? {
        "busy" => Some((RowPhase::Working, None)),
        "waiting" => Some((RowPhase::Waiting, waiting_turn.filter(|turn| turn.kind != TurnKind::Finished))),
        "idle" | "shell" => Some(match waiting_turn {
            Some(turn) if turn.kind == TurnKind::Finished => (RowPhase::Waiting, Some(turn)),
            _ => (RowPhase::Idle, None),
        }),
        _ => None,
    }
}

/// The work a session's turn left running, for its row: what the scan found (subagents, a chat's
/// tasks, `shell`), else Claude Code's `shell` while it idles or its finished turn waits. Never
/// once ended, nor while a dialog waits on you.
fn background_of(phase: RowPhase, turn: Option<Turn>, scanned: Option<&SessionState>, running: Option<&Running>) -> Option<Background> {
    let dialog = phase == RowPhase::Waiting && turn.is_some_and(|turn| turn.kind != TurnKind::Finished);
    if phase == RowPhase::Ended || dialog {
        return None;
    }
    scanned.and_then(|s| s.background).or_else(|| {
        let run = running?;
        (phase != RowPhase::Working && run.status.as_deref() == Some("shell")).then_some(Background::Shell { since: run.status_at? })
    })
}

pub(super) fn row_phase(phase: SessionPhase) -> RowPhase {
    match phase {
        SessionPhase::Working => RowPhase::Working,
        SessionPhase::Waiting => RowPhase::Waiting,
        SessionPhase::Idle => RowPhase::Idle,
    }
}

/// One session while its row is put together.
#[derive(Default)]
struct Draft {
    scanned: Option<SessionState>,
    running: Option<Running>,
    day: Option<SessionDay>,
    /// A Codex session (`running` from `codex_running`).
    codex: bool,
}

/// The draft of session `id`, new ones in the order met.
fn draft<'a>(order: &mut Vec<String>, drafts: &'a mut HashMap<String, Draft>, id: &str) -> &'a mut Draft {
    if !drafts.contains_key(id) {
        order.push(id.to_string());
    }
    drafts.entry(id.to_string()).or_default()
}

impl Core {
    pub(super) fn sessions_cache(&self) -> MutexGuard<'_, SessionsCache> {
        self.sessions.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// What Claude last said in a session, for its details (the Sessions page's, a board
    /// card's): read whole from the session's log when asked, never kept or logged. `None` for
    /// what isn't a session id (it becomes a file name) and for a session without a log.
    pub fn last_message(&self, session: &str) -> Option<String> {
        if !is_session_id(session) {
            return None;
        }
        // A Codex session's from its rollout (`codex::last_message`), while Codex is on.
        let codex = self.lock().scanned.iter().any(|state| state.id == session && state.agent == Agent::Codex);
        if codex {
            return self.codex_last_message(session);
        }
        if self.sessions_cache().claude_off {
            return None;
        }
        match self.session_log(session) {
            Some((log, _)) => crate::claude::last_message(&log),
            None => self.codex_last_message(session),
        }
    }

    /// `~/.claude/sessions`, beside the projects folder.
    pub(super) fn sessions_dir(&self) -> Option<PathBuf> {
        self.cfg.claude_dir.parent().map(|claude| claude.join("sessions"))
    }

    /// The sessions folder changed: read it again on the next request.
    pub(super) fn sessions_changed(&self) {
        self.sessions_cache().stale = true;
    }

    /// A tab went, its shell `shell`: the running sessions are read again on the next request,
    /// Codex's too, and what runs under that shell is ending with it (`gone_shells`).
    pub(super) fn tab_gone(&self, shell: Option<u32>) {
        let mut cache = self.sessions_cache();
        cache.stale = true;
        cache.codex_stale = true;
        cache.gone_shells.retain(|(_, at)| at.elapsed() < GONE_FOR);
        if let Some(shell) = shell {
            cache.gone_shells.push((shell, Instant::now()));
        }
    }

    /// The shells of tabs that went a moment ago (`tab_gone`).
    pub(super) fn gone_shells(&self) -> Vec<u32> {
        self.sessions_cache().gone_shells.iter().filter(|(_, at)| at.elapsed() < GONE_FOR).map(|(shell, _)| *shell).collect()
    }

    /// The running sessions now (`None` when that can't be told, and while Claude is off), read
    /// afresh.
    pub(super) fn read_running(&self) -> Option<HashMap<String, Running>> {
        if self.sessions_cache().claude_off {
            return None;
        }
        let dir = self.sessions_dir().filter(|dir| dir.is_dir())?;
        let table = process::process_table()?;
        let mut running = read_running(&dir, &table);
        // A chat asleep holds its session as its idle process did (`chats_asleep`), and so does a
        // tab's session that rests (`rest.rs`).
        self.chats_asleep(&mut running);
        self.stand_in(Agent::Claude, &mut running);

        let mut cache = self.sessions_cache();
        cache.running = Some(running.clone());
        cache.read_at = Some(Instant::now());
        cache.stale = false;
        Some(running)
    }

    /// Claude Code's own `status` of session `id`, read from its file now: what `running_cached`
    /// gave (`run`) may be of before the message it was just given. None when the file can't be
    /// read or is another session's by now.
    pub(super) fn status_now(&self, id: &str, run: &Running) -> Option<String> {
        let file = self.sessions_dir()?.join(format!("{}.json", run.pid));
        let record = serde_json::from_str::<SessionFile>(&fs::read_to_string(file).ok()?).ok()?;
        record.status.filter(|status| record.session_id == id && is_word(status))
    }

    /// The sessions Claude Code itself calls busy now, by session id: a turn of theirs that ended
    /// isn't over (`ClaudeWatch::set_busy`). Empty when the running sessions can't be told.
    pub(super) fn busy_sessions(&self) -> HashSet<String> {
        let running = self.running_cached().unwrap_or_default();
        running.into_iter().filter(|(_, run)| run.status.as_deref() == Some("busy")).map(|(id, _)| id).collect()
    }

    /// The sessions Claude Code itself calls idle now (`idle`, or `shell`), by session id, with
    /// when it said so: a turn of theirs under way since no later was interrupted
    /// (`ClaudeWatch::set_idle`). Without `statusUpdatedAt` (an older Claude Code) none is.
    pub(super) fn idle_sessions(&self) -> HashMap<String, u64> {
        let running = self.running_cached().unwrap_or_default();
        let idle = |run: &Running| matches!(run.status.as_deref(), Some("idle" | "shell"));
        running.into_iter().filter(|(_, run)| idle(run)).filter_map(|(id, run)| Some((id, run.status_at?))).collect()
    }

    /// The sessions Claude Code calls `shell` now (idle, a background command of theirs still
    /// runs), by session id, with when it said so: a turn over with work left running
    /// (`Background::Shell`). Without `statusUpdatedAt` (an older Claude Code) none is.
    pub(super) fn shell_sessions(&self) -> HashMap<String, u64> {
        let running = self.running_cached().unwrap_or_default();
        running.into_iter().filter(|(_, run)| run.status.as_deref() == Some("shell")).filter_map(|(id, run)| Some((id, run.status_at?))).collect()
    }

    /// The sessions Claude Code calls `waiting` now (a dialog on screen), by session id, with when
    /// it said so (`ClaudeWatch::set_waiting`). Without `statusUpdatedAt` (an older Claude Code)
    /// none is.
    pub(super) fn waiting_sessions(&self) -> HashMap<String, u64> {
        let running = self.running_cached().unwrap_or_default();
        running.into_iter().filter(|(_, run)| run.status.as_deref() == Some("waiting")).filter_map(|(id, run)| Some((id, run.status_at?))).collect()
    }

    /// The turns Claude Code calls under way (`busy`, or `waiting` on a prompt), by session id,
    /// with when it said so: of sessions in a terminal or VS Code only, which run the user's hooks
    /// (one an SDK started may load none). For the hook's silence (`ClaudeWatch::quiet`).
    pub(super) fn turns_under_way(&self) -> HashMap<String, u64> {
        let running = self.running_cached().unwrap_or_default();
        let judged = |run: &Running| matches!(run.entrypoint.as_deref(), Some("cli" | "claude-vscode"));
        let under_way = |run: &Running| matches!(run.status.as_deref(), Some("busy" | "waiting"));
        running.into_iter().filter(|(_, run)| judged(run) && under_way(run)).filter_map(|(id, run)| Some((id, run.status_at?))).collect()
    }

    /// The running sessions as last read; again when the folder changed, or 30 s on.
    pub(super) fn running_cached(&self) -> Option<HashMap<String, Running>> {
        let due = {
            let cache = self.sessions_cache();
            if cache.claude_off {
                return None;
            }
            cache.stale || cache.read_at.is_none_or(|at| at.elapsed() >= READ_EVERY)
        };
        if !due {
            return self.sessions_cache().running.clone();
        }

        let running = self.read_running();
        if running.is_none() {
            let mut cache = self.sessions_cache();
            cache.running = None;
            cache.read_at = Some(Instant::now());
            cache.stale = false;
        }
        running
    }

    /// Every Claude session Pitwall knows of, one row each (see the top of this file). `spend`
    /// is today's tokens per session.
    pub fn sessions_view(&self, spend: &HashMap<String, SessionSpend>) -> SessionsView {
        let now = now_ms();
        let (midnight, _, _) = crate::clock::local_day(now);

        let (scanned, hook, projects, peers) = {
            let inner = self.lock();
            let projects: Vec<(String, String)> = build_snapshot(&inner).projects.into_iter().map(|p| (p.path, p.name)).collect();
            (inner.scanned.clone(), inner.hook(Agent::Claude).installed(), projects, inner.peers.clone())
        };
        let pitwall: Vec<(u32, u64)> = self.terminal_shells().into_iter().map(|(shell, id, _)| (shell, id)).collect();
        let sightings: HashMap<String, Sighting> = self.sightings();
        let running = self.running_cached();
        let codex_running = self.codex_running();
        let codex_held = self.sessions_cache().codex_held;
        // The tabs' sessions that rest (`rest.rs`).
        let resting = self.resting_sessions();
        let days = {
            let mut cache = self.sessions_cache();
            self.day_sessions(&mut cache.day)
        };

        // Every session once: the scan's, the running ones, then the day's; none the laps' runs
        // hold, which are a layer of their own (`lap_sessions`; the scan has none of them).
        let apart = self.lap_sessions();
        let mut order: Vec<String> = Vec::new();
        let mut drafts: HashMap<String, Draft> = HashMap::new();
        for state in scanned {
            let id = state.id.clone();
            let draft = draft(&mut order, &mut drafts, &id);
            draft.codex = state.agent == Agent::Codex;
            draft.scanned = Some(state);
        }
        for (id, run) in running.iter().flatten().filter(|(id, _)| !apart.contains(*id)) {
            draft(&mut order, &mut drafts, id).running = Some(run.clone());
        }
        for (id, run) in codex_running.iter().flatten().filter(|(id, _)| !apart.contains(*id)) {
            let draft = draft(&mut order, &mut drafts, id);
            draft.codex = true;
            draft.running = Some(run.clone());
        }
        for (id, day) in days.into_iter().filter(|(id, _)| !apart.contains(id)) {
            let draft = draft(&mut order, &mut drafts, &id);
            draft.codex |= day.agent == Agent::Codex;
            draft.day = Some(day);
        }

        let listed_for = |folder: &str| -> Option<&(String, String)> {
            projects.iter().filter(|(path, _)| inside(folder, path)).max_by_key(|(path, _)| path.len())
        };

        // Where each one runs, and its log's name and last write; read once, outside the cache.
        let located: Vec<(String, Option<String>, String)> = order
            .iter()
            .map(|id| {
                let draft = &drafts[id];
                let scanned = draft.scanned.as_ref();
                // The projects folder's sessions (`root.rs`) are a folder's here, as before: no project's.
                let listed = scanned.map(|s| s.path.clone()).filter(|path| !path.is_empty() && projects.iter().any(|(p, _)| p == path));
                let folder = scanned
                    .and_then(|s| s.folder.clone())
                    .or_else(|| draft.running.as_ref().and_then(|r| r.cwd.clone()))
                    .or_else(|| listed.clone())
                    .or_else(|| draft.day.as_ref().map(|d| d.path.clone()))
                    .unwrap_or_default();
                let path = listed
                    .or_else(|| draft.day.as_ref().and_then(|d| projects.iter().find(|(p, _)| same_path(p, &d.path))).map(|(p, _)| p.clone()))
                    .or_else(|| listed_for(&folder).map(|(p, _)| p.clone()));
                (id.clone(), path, folder)
            })
            .collect();
        let mut peeks: HashMap<String, Peek> = match self.claude.lock() {
            Ok(mut watch) => located
                .iter()
                .filter(|(id, _, folder)| is_session_id(id) && !folder.is_empty() && !drafts[id].codex)
                .filter_map(|(id, _, folder)| Some((id.clone(), watch.peek(id, folder)?)))
                .collect(),
            Err(_) => HashMap::new(),
        };
        // Codex's: its rollout's last write and its name, from what its watch read, whether it is
        // a thread of Codex's TUI or of a Codex chat of Pitwall's, and the threads that are no
        // session of their own, which only the day's file still holds (Claude Code's Codex
        // plugin's jobs, from before they were told apart).
        let mut codex_cli: HashSet<String> = HashSet::new();
        let mut codex_chat: HashSet<String> = HashSet::new();
        let mut no_session: HashSet<String> = HashSet::new();
        if located.iter().any(|(id, _, _)| drafts[id].codex) {
            if let Ok(mut watch) = self.codex.lock() {
                peeks.extend(located.iter().filter(|(id, _, _)| drafts[id].codex).filter_map(|(id, _, _)| Some((id.clone(), watch.peek(id)?))));
                codex_cli.extend(located.iter().filter(|(id, _, _)| drafts[id].codex && watch.is_cli(id)).map(|(id, _, _)| id.clone()));
                codex_chat.extend(located.iter().filter(|(id, _, _)| drafts[id].codex && watch.is_chat(id)).map(|(id, _, _)| id.clone()));
                no_session.extend(located.iter().filter(|(id, _, _)| drafts[id].codex && watch.no_session(id)).map(|(id, _, _)| id.clone()));
            }
        }

        let mut cache = self.sessions_cache();
        let mut rows: Vec<SessionRow> = Vec::new();

        for (id, path, folder) in located {
            let Some(draft) = drafts.remove(&id).filter(|_| !no_session.contains(&id)) else {
                continue;
            };
            let peek = peeks.get(&id);
            let scanned = draft.scanned.as_ref().map(|s| (row_phase(s.phase), s.turn.filter(|_| s.phase == SessionPhase::Waiting)));
            let decided = draft.scanned.as_ref().is_some_and(|s| s.hooked);
            let status = draft.running.as_ref().and_then(|r| r.status.as_deref());

            let (mut phase, mut turn) = match (decided, status_phase(status, scanned)) {
                (false, Some(by_status)) => by_status,
                _ => scanned.unwrap_or((RowPhase::Idle, None)),
            };

            // Not running: ended, once its log has been quiet a while (an older Claude Code keeps
            // no sessions folder, so a session that writes now may well run).
            let last = peek.map(|p| p.modified).or(draft.day.as_ref().map(|d| d.end)).unwrap_or(0);
            let running_now = match (&draft.running, &running) {
                (Some(_), _) => Some(true),
                // Codex's sessions the hook didn't tie to a process can't be told while a process of
                // Codex's may hold them; once none may, one quiet a while has ended, as a click on it
                // finds (`codex_liveness`). Those it told of end by it. A Codex chat's thread runs
                // only where Codex's running sessions have it, in its chat (`codex_chats`) or in the
                // process the hook tied it to: no other process of Codex's holds it.
                (None, _) if draft.codex => match codex_held {
                    Some(_) if codex_chat.contains(&id) && now.saturating_sub(last) > WORKING_WINDOW_MS => Some(false),
                    Some((cli, other)) if !(if codex_cli.contains(&id) { cli } else { other }) && now.saturating_sub(last) > WORKING_WINDOW_MS => Some(false),
                    _ => None,
                },
                (None, None) => None,
                (None, Some(_)) if now.saturating_sub(last) > WORKING_WINDOW_MS => Some(false),
                (None, Some(_)) => None,
            };
            let ended_by_hook = draft.scanned.as_ref().is_some_and(|s| s.ended);
            let running_now = if ended_by_hook && draft.running.is_none() { Some(false) } else { running_now };
            if ended_by_hook || running_now == Some(false) {
                phase = RowPhase::Ended;
            }
            if phase != RowPhase::Waiting {
                turn = None;
            }

            let sighting = sightings.get(&id);
            let first = match cache.first.get(&id) {
                Some((seen, at)) if *seen == phase => *at,
                _ => now,
            };
            cache.first.insert(id.clone(), (phase, first));
            let since = match phase {
                RowPhase::Ended => draft.scanned.as_ref().filter(|s| s.ended).and_then(|s| s.since).or(Some(last).filter(|at| *at > 0)),
                RowPhase::Idle => draft.scanned.as_ref().and_then(|s| s.since).or(Some(last).filter(|at| *at > 0)),
                _ => draft
                    .scanned
                    .as_ref()
                    .filter(|s| row_phase(s.phase) == phase)
                    .and_then(|s| s.since)
                    .or(sighting.filter(|seen| row_phase(seen.phase) == phase).map(|seen| seen.since))
                    .or(Some(first)),
            };
            // Claude Code says a prompt is open, the hook didn't say which: a permission prompt
            // is by far the likeliest.
            if phase == RowPhase::Waiting && turn.is_none() {
                turn = Some(Turn { kind: TurnKind::Permission, at: since.unwrap_or(first) });
            }
            let tool = draft
                .scanned
                .as_ref()
                .filter(|_| turn.is_some_and(|turn| turn.kind == TurnKind::Permission))
                .and_then(|s| s.tool.clone());

            let title = peek
                .and_then(|p| p.title.clone())
                .or_else(|| draft.scanned.as_ref().and_then(|s| s.title.clone()))
                .or_else(|| sighting.and_then(|seen| seen.title.clone()))
                .or_else(|| draft.day.as_ref().and_then(|d| d.title.clone()));

            let origin = match &draft.running {
                Some(run) => {
                    let fresh = origin_of(run, &pitwall, &peers);
                    // A process never moves to another tab: one whose tab of Pitwall's just closed
                    // (its shell gone first, it a moment later) is still that tab's.
                    let origin = match cache.origins.get(&id) {
                        Some((pid, was @ SessionOrigin::Pitwall { .. })) if *pid == run.pid && !matches!(fresh, SessionOrigin::Pitwall { .. }) => was.clone(),
                        _ => fresh,
                    };
                    cache.origins.insert(id.clone(), (run.pid, origin.clone()));
                    origin
                }
                // A Codex chat's thread no chat holds now ran in one of Pitwall's.
                None => cache.origins.get(&id).map(|(_, origin)| origin.clone()).unwrap_or(if codex_chat.contains(&id) { SessionOrigin::Chat } else { SessionOrigin::Unknown }),
            };

            let today = draft.day.map(|day| SessionToday {
                work: day.work,
                wait: day.wait,
                turns: day.turns,
                spans: day.spans.into_iter().map(|(start, end, working)| SessionSpan { start, end, kind: if working { "work" } else { "wait" } }).collect(),
            });
            let spend = spend.get(&id).cloned();

            // Ended or quiet sessions show only when they did something today.
            let lively = running_now == Some(true) || matches!(phase, RowPhase::Working | RowPhase::Waiting);
            let today_too = today.is_some() || spend.is_some() || since.is_some_and(|at| at >= midnight) || last >= midnight;
            if !lively && !today_too {
                continue;
            }

            let project = match path.as_deref().and_then(|path| projects.iter().find(|(p, _)| p == path)) {
                Some((_, name)) => name.clone(),
                None => folder_name(&folder),
            };
            rows.push(SessionRow {
                id: id.clone(),
                agent: draft.scanned.as_ref().map_or(if draft.codex { Agent::Codex } else { Agent::Claude }, |s| s.agent),
                path,
                folder,
                project,
                title,
                phase,
                turn,
                tool,
                since,
                running: running_now,
                origin,
                today,
                spend,
                subagents: draft.scanned.as_ref().map_or(0, |s| s.subagents),
                resting: resting.contains_key(&id),
                background: background_of(phase, turn, draft.scanned.as_ref(), draft.running.as_ref()),
            });
        }

        cache.first.retain(|id, _| rows.iter().any(|row| &row.id == id));
        cache.origins.retain(|id, _| rows.iter().any(|row| &row.id == id));
        drop(cache);

        let rank = |phase: RowPhase| match phase {
            RowPhase::Waiting => 0,
            RowPhase::Working => 1,
            RowPhase::Idle => 2,
            RowPhase::Ended => 3,
        };
        rows.sort_by(|a, b| {
            let by_since = match a.phase {
                // The longest wait, and the longest run, first; the latest of the rest first.
                RowPhase::Waiting | RowPhase::Working => a.since.cmp(&b.since),
                RowPhase::Idle | RowPhase::Ended => b.since.cmp(&a.since),
            };
            rank(a.phase).cmp(&rank(b.phase)).then(by_since).then(a.id.cmp(&b.id))
        });

        SessionsView { now, hook, unlisted: rows.iter().filter(|row| row.path.is_none()).count(), sessions: rows }
    }

    /// The Pitwall terminal a session runs in, by its parents: its id and project.
    pub(super) fn pitwall_terminal(&self, lineage: &[u32]) -> Option<(u64, String)> {
        self.terminal_shells().into_iter().find(|(shell, _, _)| lineage.contains(shell)).map(|(_, id, path)| (id, path))
    }
}

// A Claude process in the process table, `sh` named `claude`, needs a Unix shell.
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// Claude Code's sessions file carries the session's name, which it derives from the
    /// conversation, and its log the conversation itself: neither reaches the page, whatever
    /// else of them does.
    #[test]
    fn a_running_session_shows_without_its_name_or_its_words() {
        let tmp = tempfile::tempdir().unwrap();
        let claude = tmp.path().join("claude");
        let folder = tmp.path().join("elsewhere").join("app").to_string_lossy().into_owned();
        let id = "9bb85e86-f618-4861-9858-03ec8fc36c28";
        let secret = "SECRET fix the login bug for ACME";

        // A Claude process, as far as the process table tells (`claude` in its command line).
        let mut child = std::process::Command::new("sh").args(["-c", "sleep 30; true", "claude"]).spawn().unwrap();
        let pid = child.id();
        let seen = crate::process::seen_with(pid, "claude");

        fs::create_dir_all(claude.join("sessions")).unwrap();
        fs::write(
            claude.join("sessions").join(format!("{pid}.json")),
            serde_json::json!({
                "pid": pid, "sessionId": id, "cwd": folder, "startedAt": 1_790_855_479_000_u64, "kind": "interactive",
                "entrypoint": "cli", "status": "busy", "statusUpdatedAt": 1_790_855_479_500_u64, "name": secret,
                "nameSource": "derived", "messagingSocketPath": format!("/tmp/{secret}.sock"),
            })
            .to_string(),
        )
        .unwrap();
        fs::write(claude.join("sessions").join(format!("{secret}.key")), secret).unwrap();

        let log = claude.join("projects").join(crate::claude::encode_project_path(&folder)).join(format!("{id}.jsonl"));
        fs::create_dir_all(log.parent().unwrap()).unwrap();
        let lines = [
            serde_json::json!({ "type": "user", "cwd": folder, "message": { "role": "user", "content": secret } }),
            serde_json::json!({ "type": "assistant", "cwd": folder, "timestamp": "2026-10-02T10:00:00.000Z",
                "message": { "stop_reason": "end_turn", "content": [{ "type": "text", "text": secret }] } }),
            serde_json::json!({ "type": "ai-title", "aiTitle": "Login page", "sessionId": id }),
        ];
        fs::write(&log, lines.iter().map(|line| format!("{line}\n")).collect::<String>()).unwrap();

        let core = Core::new(
            CoreConfig {
                registry_dir: tmp.path().join("registry"),
                claude_dir: claude.join("projects"),
                codex_home: claude.with_file_name("codex"),
                settings_file: tmp.path().join("config").join("settings.json"),
                claude_settings: claude.join("settings.json"),
                legacy_registries: Vec::new(),
                title: "Pitwall".into(),
            },
            Arc::new(|_| {}),
        );
        let view = core.sessions_view(&HashMap::new());
        let _ = child.kill();
        let _ = child.wait();

        assert!(seen, "the stand-in shows as Claude Code's process");
        let row = view.sessions.iter().find(|row| row.id == id).expect("the running session has a row");
        assert_eq!((row.path.as_deref(), row.folder.as_str(), row.project.as_str()), (None, folder.as_str(), "app"));
        assert_eq!((row.phase, row.running, row.title.as_deref()), (RowPhase::Working, Some(true), Some("Login page")));
        assert!(matches!(row.origin, SessionOrigin::Terminal { .. }), "{:?}", row.origin);
        assert_eq!(view.unlisted, 1);

        let json = serde_json::to_string(&view).unwrap();
        assert!(!json.contains("SECRET"), "{json}");
    }
}
