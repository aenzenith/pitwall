//! Claude Code session watcher. Port of the extension's `src/claude.ts`.
//! Reads only the last lines of each session log, and only to see whether the turn ended;
//! message text is never kept. One exception: what Claude last said in a session, read when
//! that session's details ask for it (`last_message`: the Sessions page, a board card) and
//! handed over, never kept. Where the opt-in hook is installed (hooks.rs), its events decide
//! instead: a prompt sent, the turn over, a permission prompt or question open, the session
//! gone. Logs stay the fallback for sessions the hook hasn't reported. Either way a turn that
//! ended isn't over while Claude Code itself still calls the session busy (`set_busy`): the
//! subagents it left running in the background are at work. And a turn under way is over once
//! Claude Code calls the session idle from that turn's start on (`set_idle`): the user
//! interrupted it, and no `Stop` comes. "Seen" state lives in the shared `claude-seen.json`.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf, MAIN_SEPARATOR};
use std::sync::Mutex;
use std::time::SystemTime;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::agent::{Agent, AgentWatch};
use crate::registry::{base36, now_ms, path_key, same_path, write_atomic};

const ASKING_TOOLS: [&str; 2] = ["AskUserQuestion", "ExitPlanMode"];
const TAIL_START: u64 = 64 * 1024;
const TAIL_MAX: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TurnKind {
    /// The turn ended; your move.
    Finished,
    /// Claude asked a question (AskUserQuestion, plan approval).
    Asking,
    /// Claude waits for a permission prompt. Only the hook reports this; the session log
    /// doesn't record it.
    Permission,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Turn {
    pub kind: TurnKind,
    pub at: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Verdict {
    pub turn: Option<Turn>,
    pub cwd: Option<String>,
    /// The session's name, as Claude Code shows it in `/resume`: a title set by hand, else the
    /// one Claude Code wrote itself. Only these title lines are read, never message text.
    pub title: Option<String>,
    /// The time on the deciding line. Of a turn under way: that turn began no later
    /// (`log_state`).
    pub at: Option<u64>,
    /// The deciding line is Claude Code's mark of a turn it cut (`interruptedByCancel`: Esc, or
    /// its input closed, as Pitwall's quit closes a chat's): that turn is over, though no `Stop`
    /// came and no process may be left to call the session idle (`cut_at`). The field alone is
    /// read, never the line's text.
    pub cut: bool,
}

/// Where one session stands, for the day's timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SessionPhase {
    Working,
    Waiting,
    Idle,
}

/// Work a session left running once its turn was over, which the Overview draws apart (its light's
/// dimmed beam). Claude Code tells of it in its running sessions (`shell`: a background command of
/// its runs; `busy` after the turn's `Stop`: subagents it left at work), a chat's CLI by the tasks
/// it lists. Held in memory only, as the rest of a session's state is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Background {
    /// A background command of its runs; Claude Code doesn't say how many.
    Shell { since: u64 },
    /// Subagents it left at work, as many as the hook heard start and not stop.
    Agents { since: u64, count: u32 },
    /// Tasks a chat's CLI lists in its background, of either kind.
    Tasks { since: u64, count: u32 },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionState {
    /// The session log's file name, without `.jsonl` (Codex: its thread's id).
    pub id: String,
    /// The agent it is a session of: Claude for every one this file reads.
    pub agent: Agent,
    /// The listed project it belongs to; empty for a session elsewhere (`ScanResult::others`).
    pub path: String,
    /// The folder it runs in, as its log or the hook says.
    pub folder: Option<String>,
    pub title: Option<String>,
    pub phase: SessionPhase,
    /// While it waits on you: the turn it waits with.
    pub turn: Option<Turn>,
    /// When its phase began: the hook's event (for a turn the user interrupted, when Claude Code
    /// called it idle), else the turn it waits with.
    pub since: Option<u64>,
    /// Its hook events decide where it stands (else its log does).
    pub hooked: bool,
    /// The hook heard it end (`SessionEnd`).
    pub ended: bool,
    /// While it waits on a permission prompt: the tool's name, when the hook told it.
    pub tool: Option<String>,
    /// Subagents that ran tools in its current turn, as the hook heard them.
    pub subagents: u32,
    /// Subagents at work now: started and not stopped yet, as the hook heard them.
    pub helping: u32,
    /// Idle from a turn the user interrupted: Claude Code called it idle with no `Stop`
    /// (`set_idle`).
    pub interrupted: bool,
    /// Its turn is over and work it left runs on (`Background`).
    pub background: Option<Background>,
    /// Codex: a turn is under way by the hook's word (else by its rollout's last turn line),
    /// however long either has been quiet, while its process runs. A turn may sleep for hours
    /// (Persistent mode's `clock.sleep`, up to 12) with nothing written, and `phase` calls it idle
    /// after `WORKING_WINDOW_MS`. Never set for Claude, whose own `status` tells.
    pub turn_open: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SeenBook {
    /// The first run; older turns count as seen.
    pub since: u64,
    pub paths: HashMap<String, u64>,
}

impl SeenBook {
    /// When the project was last looked at, under whichever spelling of its path (on Windows
    /// the extension writes `c:\…`, the app `C:\…`); the latest look counts.
    pub(crate) fn seen(&self, folder_path: &str) -> Option<u64> {
        self.paths.iter().filter(|(path, _)| same_path(path, folder_path)).map(|(_, at)| *at).max()
    }
}

/// Both sides write the book: keep the larger timestamp per project and the earlier start, so
/// nobody's "I looked" is lost.
pub fn merge_seen(disk: Option<SeenBook>, mine: SeenBook) -> SeenBook {
    let Some(mut merged) = disk else {
        return mine;
    };

    for (path, at) in mine.paths {
        let slot = merged.paths.entry(path).or_insert(0);
        *slot = (*slot).max(at);
    }

    merged.since = merged.since.min(mine.since);
    merged
}

/// Every "I looked" of the legacy books into `book`, the latest look winning.
fn add_legacy_seen(book: &mut SeenBook, legacy: &[PathBuf]) {
    for file in legacy {
        let Some(legacy) = fs::read_to_string(file).ok().and_then(|raw| serde_json::from_str::<SeenBook>(&raw).ok()) else {
            continue;
        };

        for (path, at) in legacy.paths {
            let slot = book.paths.entry(path).or_insert(0);
            *slot = (*slot).max(at);
        }
    }
}

/// The shared seen book at `file` with the legacy books' looks, as `ClaudeWatch` reads it, for a
/// reader that never writes it (another agent's watch: a look clears every agent's turns); none
/// before the book is made.
pub(crate) fn read_seen_books(file: &Path, legacy: &[PathBuf]) -> Option<SeenBook> {
    let mut book: SeenBook = serde_json::from_str(&fs::read_to_string(file).ok()?).ok()?;
    add_legacy_seen(&mut book, legacy);
    Some(book)
}

/// Milliseconds since the epoch for `2026-09-24T17:33:19.947Z`.
pub(crate) fn parse_iso_ms(value: &str) -> Option<u64> {
    let (date, time) = value.trim_end_matches('Z').split_once('T')?;
    let mut d = date.split('-').map(|part| part.parse::<i64>());
    let (year, month, day) = (d.next()?.ok()?, d.next()?.ok()?, d.next()?.ok()?);
    let mut t = time.split(':');
    let (hour, minute) = (t.next()?.parse::<i64>().ok()?, t.next()?.parse::<i64>().ok()?);
    let seconds: f64 = t.next()?.parse().ok()?;

    // Days from civil (Howard Hinnant).
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (month + if month > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;

    let ms = ((days * 86_400 + hour * 3_600 + minute * 60) as f64 + seconds) * 1000.0;

    (ms >= 0.0).then_some(ms as u64)
}

/// What the last decisive line of a session log says. Side-chain (sub-agent) and meta entries
/// are skipped. `None` if no line decides.
pub fn read_tail(lines: &[&str]) -> Option<Verdict> {
    for line in lines.iter().rev() {
        let line = line.trim();

        if line.is_empty() {
            continue;
        }

        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            continue;
        };

        let kind = entry.get("type").and_then(Value::as_str);
        let flag = |key: &str| entry.get(key).and_then(Value::as_bool).unwrap_or(false);

        if !matches!(kind, Some("user") | Some("assistant")) || flag("isSidechain") || flag("isMeta") {
            continue;
        }

        let cwd = entry.get("cwd").and_then(Value::as_str).map(str::to_string);
        let stamped = entry.get("timestamp").and_then(Value::as_str).and_then(parse_iso_ms);

        if kind == Some("user") {
            return Some(Verdict { turn: None, cwd, title: None, at: stamped, cut: flag("interruptedByCancel") });
        }

        let message = entry.get("message");
        let at = stamped.unwrap_or(0);
        let asking = message
            .and_then(|m| m.get("content"))
            .and_then(Value::as_array)
            .is_some_and(|blocks| {
                blocks.iter().any(|block| {
                    block.get("type").and_then(Value::as_str) == Some("tool_use")
                        && block.get("name").and_then(Value::as_str).is_some_and(|name| ASKING_TOOLS.contains(&name))
                })
            });

        if asking {
            return Some(Verdict { turn: Some(Turn { kind: TurnKind::Asking, at }), cwd, title: None, at: stamped, cut: false });
        }

        let stop = message.and_then(|m| m.get("stop_reason")).and_then(Value::as_str);

        if stop.is_some_and(|reason| reason != "tool_use") {
            return Some(Verdict { turn: Some(Turn { kind: TurnKind::Finished, at }), cwd, title: None, at: stamped, cut: false });
        }

        return Some(Verdict { turn: None, cwd, title: None, at: stamped, cut: false });
    }

    None
}

/// The session's latest name in these lines: one set by hand (`custom-title`) wins over Claude
/// Code's own (`ai-title`). Both are rewritten often, so the last lines have them.
pub fn read_title(lines: &[&str]) -> Option<String> {
    let mut generated: Option<String> = None;

    for line in lines.iter().rev() {
        let custom = line.contains("\"custom-title\"");
        if !custom && (generated.is_some() || !line.contains("\"ai-title\"")) {
            continue;
        }

        let Ok(entry) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        let key = if custom { "customTitle" } else { "aiTitle" };
        let Some(title) = entry.get(key).and_then(Value::as_str).map(str::trim).filter(|t| !t.is_empty()) else {
            continue;
        };

        if custom {
            return Some(title.to_string());
        }
        generated = Some(title.to_string());
    }

    generated
}

/// What Claude last said in these lines: the text blocks of the last assistant line that has
/// any, nothing of its thinking or of a tool's input. Side-chain (sub-agent) and meta entries
/// are skipped, and nothing the user wrote is read. For a session's details only
/// (`last_message`).
pub fn read_last_message(lines: &[&str]) -> Option<String> {
    for line in lines.iter().rev() {
        if !line.contains("\"assistant\"") {
            continue;
        }

        let Ok(entry) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        let flag = |key: &str| entry.get(key).and_then(Value::as_bool).unwrap_or(false);

        if entry.get("type").and_then(Value::as_str) != Some("assistant") || flag("isSidechain") || flag("isMeta") {
            continue;
        }

        let Some(blocks) = entry.get("message").and_then(|m| m.get("content")).and_then(Value::as_array) else {
            continue;
        };
        let said: Vec<&str> = blocks
            .iter()
            .filter(|block| block.get("type").and_then(Value::as_str) == Some("text"))
            .filter_map(|block| block.get("text").and_then(Value::as_str))
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .collect();

        if !said.is_empty() {
            return Some(said.join("\n\n"));
        }
    }

    None
}

/// What Claude last said in the session logged in `file` (`read_last_message`): read from the
/// file's end when asked and handed over, never kept or logged.
pub fn last_message(file: &Path) -> Option<String> {
    let size = fs::metadata(file).ok()?.len();
    scan_tail(file, size, read_last_message)
}

/// A turn an agent's usage limit cut short: when, and when the limit refills as the agent's own log
/// has it (ms).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LimitCut {
    pub at: u64,
    pub resets: Option<u64>,
    /// Its agent goes on by itself at the refill, while it runs (Claude Code's own setting).
    pub own: bool,
}

/// Whether the log's last word is Claude Code's own note that the usage limit ended the turn: the
/// line's fields alone tell it (`error`, `quotaLimits`), never its text. Any later line of the
/// conversation, the user's or Claude's, means it went on. Claude Code says in a notice of its own
/// after it when it goes on by itself at the refill; no field tells that notice apart, so this one
/// line of Claude Code's (`system`, `informational`) is compared with those words, never kept.
pub fn read_limit_cut(lines: &[&str]) -> Option<Option<LimitCut>> {
    // The latest notice after the cut decides.
    let mut own: Option<bool> = None;
    for line in lines.iter().rev() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let Ok(entry) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        let flag = |key: &str| entry.get(key).and_then(Value::as_bool).unwrap_or(false);
        let kind = entry.get("type").and_then(Value::as_str);
        if own.is_none() && kind == Some("system") && entry.get("subtype").and_then(Value::as_str) == Some("informational") {
            own = Some(entry.get("content").and_then(Value::as_str).is_some_and(|said| said.contains("set to continue automatically")));
        }
        // Claude Code went on by itself: a line of its own, not the user's.
        if entry.get("origin").and_then(|origin| origin.get("kind")).and_then(Value::as_str) == Some("auto-continuation") {
            return Some(None);
        }
        if !matches!(kind, Some("user" | "assistant")) || flag("isSidechain") || flag("isMeta") {
            continue;
        }
        let limits = entry.get("quotaLimits");
        let refused = limits.and_then(|limits| limits.get("status")).and_then(Value::as_str) == Some("rejected");
        let cut = kind == Some("assistant") && flag("isApiErrorMessage") && entry.get("error").and_then(Value::as_str) == Some("rate_limit") && refused;
        return Some(cut.then(|| LimitCut {
            at: entry.get("timestamp").and_then(Value::as_str).and_then(parse_iso_ms).unwrap_or(0),
            resets: limits.and_then(|limits| limits.get("resetsAt")).and_then(Value::as_u64).map(|seconds| seconds * 1000),
            own: own == Some(true),
        }));
    }
    None
}

/// `read_limit_cut` of the session logged in `file`.
pub fn limit_cut(file: &Path) -> Option<LimitCut> {
    let size = fs::metadata(file).ok()?.len();
    scan_tail(file, size, read_limit_cut).flatten()
}

/// What the user last asked in these lines: the text of the last line they wrote themselves
/// (`origin` `human`), whatever its images. A line of a tool's, a subagent's or a peer's, Claude
/// Code's own notes and a command (`/…`, `!…`) are none. For the Overview's call of a finished
/// session only (`last_request`).
pub fn read_last_request(lines: &[&str]) -> Option<String> {
    for line in lines.iter().rev() {
        if !line.contains("\"human\"") {
            continue;
        }
        let Ok(entry) = serde_json::from_str::<Value>(line.trim()) else {
            continue;
        };
        let flag = |key: &str| entry.get(key).and_then(Value::as_bool).unwrap_or(false);
        let human = entry.get("origin").and_then(|origin| origin.get("kind")).and_then(Value::as_str) == Some("human");
        if entry.get("type").and_then(Value::as_str) != Some("user") || !human || ["isSidechain", "isMeta", "isCompactSummary", "interruptedByCancel"].into_iter().any(flag) {
            continue;
        }
        let content = entry.get("message").and_then(|message| message.get("content"));
        let asked = match content {
            Some(Value::String(text)) => text.trim().to_string(),
            Some(Value::Array(blocks)) => {
                let kind = |block: &Value, kind: &str| block.get("type").and_then(Value::as_str) == Some(kind);
                if blocks.iter().any(|block| kind(block, "tool_result")) {
                    continue;
                }
                let texts: Vec<&str> = blocks.iter().filter(|block| kind(block, "text")).filter_map(|block| block.get("text").and_then(Value::as_str)).map(str::trim).collect();
                texts.join("\n").trim().to_string()
            }
            _ => continue,
        };
        let own = ["<command-", "<bash-", "<local-command-"].iter().any(|tag| asked.starts_with(tag));
        if !asked.is_empty() && !own {
            return Some(asked);
        }
    }
    None
}

/// What the user last asked in the session logged in `file` (`read_last_request`): read when asked
/// and handed over, never kept or logged.
pub fn last_request(file: &Path) -> Option<String> {
    let size = fs::metadata(file).ok()?.len();
    scan_tail(file, size, read_last_request)
}

/// Claude Code's folder name for a project, as Claude Code makes it: every UTF-16 unit that isn't
/// an ASCII letter or digit becomes `-` (`C:\Users\me\proj` is `C--Users-me-proj`). A name
/// longer than 200 is cut there and gets the path's hash, in base 36, after a `-`.
pub fn encode_project_path(folder_path: &str) -> String {
    const MAX: usize = 200;
    let name: String = folder_path
        .encode_utf16()
        .map(|unit| char::from_u32(u32::from(unit)).filter(char::is_ascii_alphanumeric).unwrap_or('-'))
        .collect();

    if name.len() <= MAX {
        return name;
    }
    format!("{}-{}", &name[..MAX], base36(path_hash(folder_path)))
}

/// Claude Code's hash of a path: `hash * 31 + unit` over its UTF-16 units in 32 bits, made
/// positive.
fn path_hash(folder_path: &str) -> u64 {
    let hash = folder_path.encode_utf16().fold(0i32, |hash, unit| (hash << 5).wrapping_sub(hash).wrapping_add(i32::from(unit)));
    i64::from(hash).unsigned_abs()
}

/// Reads from the end of the file, growing the window until `read` finds what it looks for. A
/// single tool output line can be hundreds of KB, so a fixed tail is not enough.
pub(crate) fn scan_tail<T>(file: &Path, size: u64, read: impl Fn(&[&str]) -> Option<T>) -> Option<T> {
    let mut handle = File::open(file).ok()?;
    let mut span = TAIL_START;

    loop {
        let length = span.min(size);
        let mut buffer = vec![0u8; length as usize];

        handle.seek(SeekFrom::Start(size - length)).ok()?;
        handle.read_exact(&mut buffer).ok()?;

        let text = String::from_utf8_lossy(&buffer);
        let mut lines: Vec<&str> = text.split('\n').collect();

        if length < size && !lines.is_empty() {
            lines.remove(0);
        }

        let found = read(&lines);

        if found.is_some() || length >= size || span >= TAIL_MAX {
            return found;
        }

        span *= 4;
    }
}

/// What the log's last decisive line says, with the session's name from the same lines.
fn read_file_tail(file: &Path, size: u64) -> Option<Verdict> {
    scan_tail(file, size, |lines| read_tail(lines).map(|verdict| Verdict { title: read_title(lines), ..verdict }))
}

/// All that is read of an earlier day's session, from its log's last lines: its name, the folder
/// it runs in, and when it last said or was told something.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LogBrief {
    pub title: Option<String>,
    pub cwd: Option<String>,
    /// The time on the conversation's last line. The file's own time is no stand-in: a session
    /// only opened again writes to its log too.
    pub at: Option<u64>,
}

/// The brief of the session logged in `file`: its last line of the conversation itself
/// (side-chain and meta entries are skipped) tells the folder and the time, the same lines the
/// name. Nothing of what was said is read. `None` when no line tells.
pub fn log_brief(file: &Path, size: u64) -> Option<LogBrief> {
    scan_tail(file, size, |lines| {
        let (cwd, at) = lines.iter().rev().find_map(|line| {
            let entry = serde_json::from_str::<Value>(line.trim()).ok()?;
            let flag = |key: &str| entry.get(key).and_then(Value::as_bool).unwrap_or(false);
            if !matches!(entry.get("type").and_then(Value::as_str), Some("user") | Some("assistant")) || flag("isSidechain") || flag("isMeta") {
                return None;
            }
            let text = |key: &str| entry.get(key).and_then(Value::as_str);
            Some((text("cwd").map(str::to_string), text("timestamp").and_then(parse_iso_ms)))
        })?;
        Some(LogBrief { title: read_title(lines), cwd, at })
    })
}

/// A session log as last read.
struct Log {
    modified: SystemTime,
    modified_ms: u64,
    size: u64,
    verdict: Option<Verdict>,
}

/// A session counts as working while its log changed this recently and the turn isn't over, or
/// for as long as Claude Code itself calls it busy.
pub(crate) const WORKING_WINDOW_MS: u64 = 5 * 60 * 1000;
/// Hook events, and sessions known only from them, are dropped after a day.
pub(crate) const EVENT_MAX_AGE_MS: u64 = 24 * 60 * 60 * 1000;
/// A turn Claude Code has called under way this long with nothing of it from the hook says the
/// hook may not run (`ClaudeWatch::quiet`): a working hook tells of a turn as it begins.
const QUIET_AFTER_MS: u64 = 10 * 60 * 1000;
/// The hook's event of a turn's start may come a moment before Claude Code writes the turn's
/// status.
const QUIET_SLACK_MS: u64 = 30_000;
/// Claude Code reports a permission prompt only once it has been open this long.
const PROMPT_NOTICE_MS: u64 = 6_000;
/// Log writes this soon after a prompt was reported are the turn catching up, not an answer.
pub(crate) const ANSWER_SLACK_MS: u64 = 1_500;
/// A look stops this long before a prompt still open (`mark_seen`): the VS Code extension dates
/// the same prompt from Claude Code's own status, written a moment apart from the hook's event,
/// and a prompt only Claude Code's notification told of is dated `PROMPT_NOTICE_MS` back.
const PROMPT_LEAD_MS: u64 = 8_000;

#[derive(Debug, Default)]
pub struct ScanResult {
    /// Projects whose newest turn ended (or that wait on a prompt) after the user last looked.
    pub waiting: HashMap<String, Turn>,
    /// Projects where Claude is busy right now.
    pub working: HashSet<String>,
    /// Every session changed lately, with its name and where it stands.
    pub sessions: Vec<SessionState>,
    /// Sessions the hook reported in folders that aren't listed (`path` empty).
    pub others: Vec<SessionState>,
}

impl ScanResult {
    /// Another agent's result into this one, as if one agent had both: a project waits with the
    /// newest turn any agent waits with, and works only while none waits there. Sessions keep
    /// each agent's order, this one's first, so an unchanged state never looks changed.
    pub fn merge(&mut self, other: ScanResult) {
        for (path, turn) in other.waiting {
            match self.waiting.get(&path) {
                Some(have) if have.at >= turn.at => {}
                _ => {
                    self.waiting.insert(path, turn);
                }
            }
        }
        self.working.extend(other.working);
        let waiting = &self.waiting;
        self.working.retain(|path| !waiting.contains_key(path));
        self.sessions.extend(other.sessions);
        self.others.extend(other.others);
        self.others.sort_by(|a, b| a.id.cmp(&b.id));
    }
}

/// One event from the hook script (see hooks.rs). Only these fields are ever written; never
/// the prompt, a message or a tool's input.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct HookEvent {
    /// Claude Code's event: `UserPromptSubmit`, `Stop`, `Notification`…
    event: String,
    session_id: String,
    /// The subagent it came from; none for the session's own thread.
    agent_id: Option<String>,
    cwd: Option<String>,
    transcript_path: Option<String>,
    notification_type: Option<String>,
    /// Why a session started: `startup` | `resume` | `clear` | `compact`.
    source: Option<String>,
    /// The tool a permission dialog is for, or that just ran, by name only.
    tool_name: Option<String>,
    /// When it happened: the file's modification time.
    at: u64,
}

/// A file of the first hook script: Claude Code's whole Notification input. Only these fields
/// are read.
#[derive(Debug, Deserialize)]
struct LegacyInput {
    #[serde(default)]
    session_id: Option<String>,
    #[serde(default)]
    transcript_path: Option<String>,
    #[serde(default)]
    cwd: Option<String>,
    #[serde(default)]
    notification_type: Option<String>,
}

impl HookEvent {
    /// The script's `key=value` lines; unknown keys are skipped.
    fn parse(text: &str, at: u64) -> Option<Self> {
        let mut event = HookEvent { at, ..HookEvent::default() };

        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = Some(value.to_string()).filter(|value| !value.is_empty());

            match key {
                "event" => event.event = value.unwrap_or_default(),
                "session_id" => event.session_id = value.unwrap_or_default(),
                "agent_id" => event.agent_id = value,
                "cwd" => event.cwd = value,
                "transcript_path" => event.transcript_path = value,
                "notification_type" => event.notification_type = value,
                "source" => event.source = value,
                "tool_name" => event.tool_name = value.filter(|name| is_tool_name(name)),
                _ => {}
            }
        }

        (!event.event.is_empty() && !event.session_id.is_empty()).then_some(event)
    }

    fn parse_legacy(raw: &str, at: u64) -> Option<Self> {
        let input: LegacyInput = serde_json::from_str(raw).ok()?;

        Some(HookEvent {
            event: "Notification".into(),
            session_id: input.session_id?,
            cwd: input.cwd,
            transcript_path: input.transcript_path,
            notification_type: input.notification_type,
            at,
            ..HookEvent::default()
        })
    }
}

/// A tool's name as Claude Code gives it (`Bash`, `mcp__github__create_issue`); anything else is
/// dropped, so nothing but a name ever reaches the screen.
pub(crate) fn is_tool_name(name: &str) -> bool {
    name.len() <= 128 && name.chars().all(|c| c.is_ascii_alphanumeric() || "_-.:".contains(c))
}

/// Where a session stands by its hook events.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HookPhase {
    /// Started, or back at the prompt; nothing to wait on.
    Idle,
    Working,
    /// Its turn ended, or it waits on a permission prompt or a question.
    Waiting(TurnKind),
    /// Back at the prompt from a turn under way, with no `Stop`: Claude Code called it idle
    /// (the user interrupted the turn). At work again only while Claude Code calls it busy, or
    /// with the next prompt.
    Interrupted,
    /// Nothing decisive heard yet, or a prompt answered without an event saying so (a denied
    /// tool ends the turn silently): the log decides until the next event.
    Log,
    Ended,
}

struct HookSession {
    /// Where it was first seen running.
    cwd: Option<String>,
    transcript: Option<PathBuf>,
    phase: HookPhase,
    /// When the phase began.
    since: u64,
    /// When the latest prompt was sent (`UserPromptSubmit`); 0 before one was heard.
    prompt: u64,
    /// The latest event.
    last: u64,
    /// Each thread's latest finished tool call: `""` for the session's own, else the subagent.
    threads: HashMap<String, u64>,
    /// Threads that kept running while the open prompt waited: their tool calls don't answer it.
    busy: HashSet<String>,
    /// The thread whose permission dialog is open, when `PermissionRequest` said so: only its
    /// tool call answers it.
    asker: Option<String>,
    /// The open permission dialog's tool.
    tool: Option<String>,
    /// When the turn ended after which a permission prompt was told of by `Notification` alone: an
    /// offer over the input of a session that is idle, no wait (`state`).
    over: Option<u64>,
    /// Subagents started and not stopped yet, with when each started (`SubagentStart`). A
    /// background one goes on after the turn's `Stop`.
    helping: HashMap<String, u64>,
}

impl HookSession {
    fn new(at: u64) -> Self {
        Self {
            cwd: None,
            transcript: None,
            phase: HookPhase::Log,
            since: at,
            prompt: 0,
            last: at,
            threads: HashMap::new(),
            busy: HashSet::new(),
            asker: None,
            tool: None,
            over: None,
            helping: HashMap::new(),
        }
    }

    /// Subagents that ran tools in the current turn.
    fn subagents(&self) -> u32 {
        self.threads.keys().filter(|thread| !thread.is_empty()).count() as u32
    }

    fn apply(&mut self, event: &HookEvent) {
        if self.cwd.is_none() {
            self.cwd = event.cwd.clone();
        }
        if let Some(path) = &event.transcript_path {
            self.transcript = Some(PathBuf::from(path));
        }
        self.last = self.last.max(event.at);

        let thread = event.agent_id.clone().unwrap_or_default();
        let prompt_open = matches!(self.phase, HookPhase::Waiting(TurnKind::Permission | TurnKind::Asking));

        let next = match event.event.as_str() {
            "SessionStart" if event.source.as_deref() == Some("compact") => None,
            "SessionStart" => Some(HookPhase::Idle),
            "UserPromptSubmit" => {
                self.prompt = event.at;
                Some(HookPhase::Working)
            }
            // Installed only for the tools that ask: AskUserQuestion, ExitPlanMode.
            "PreToolUse" => Some(HookPhase::Waiting(TurnKind::Asking)),
            // The dialog opened this moment, for this thread.
            "PermissionRequest" => {
                self.asker = Some(thread.clone());
                self.tool = event.tool_name.clone();
                Some(HookPhase::Waiting(TurnKind::Permission))
            }
            "PostToolUse" => {
                self.threads.insert(thread.clone(), event.at);
                let asker = self.asker.as_ref().filter(|_| self.phase == HookPhase::Waiting(TurnKind::Permission));
                match self.phase {
                    // The thread that asked ran its tool: answered. Another thread's tool call,
                    // or another tool the same message ran beside it, ran beside the open dialog.
                    _ if asker.is_some() => {
                        let same_tool = event.tool_name.is_none() || self.tool.is_none() || event.tool_name == self.tool;
                        (asker == Some(&thread) && same_tool).then_some(HookPhase::Working)
                    }
                    // A finished tool call answers the prompt, unless its thread kept running
                    // while the prompt was open (a parallel subagent).
                    _ if prompt_open => (!self.busy.contains(&thread)).then_some(HookPhase::Working),
                    // Another tool's Stop hook can keep the turn going; a subagent left running
                    // in the background doesn't: Claude Code's `busy` tells of that one (`state`).
                    HookPhase::Waiting(TurnKind::Finished) => thread.is_empty().then_some(HookPhase::Working),
                    // A late tool call of the interrupted turn begins nothing.
                    HookPhase::Ended | HookPhase::Interrupted => None,
                    _ => Some(HookPhase::Working),
                }
            }
            "Notification" => match event.notification_type.as_deref() {
                // The dialog `PermissionRequest` already reported, 6 s on.
                Some("permission_prompt") if self.asker.is_some() && self.phase == HookPhase::Waiting(TurnKind::Permission) => None,
                Some("permission_prompt") => {
                    // The waiting thread can't finish a tool call while its prompt is open.
                    let opened = event.at.saturating_sub(PROMPT_NOTICE_MS);
                    self.busy = self.threads.iter().filter(|(_, at)| **at > opened).map(|(thread, _)| thread.clone()).collect();
                    Some(HookPhase::Waiting(TurnKind::Permission))
                }
                Some("elicitation_dialog" | "elicitation_url_dialog" | "agent_needs_input") => Some(HookPhase::Waiting(TurnKind::Asking)),
                Some("elicitation_complete" | "elicitation_response") if prompt_open => Some(HookPhase::Working),
                _ => None,
            },
            "SubagentStart" => {
                if !thread.is_empty() {
                    self.helping.insert(thread, event.at);
                }
                None
            }
            "SubagentStop" => {
                self.helping.remove(&thread);
                None
            }
            "Stop" => Some(HookPhase::Waiting(TurnKind::Finished)),
            "SessionEnd" => Some(HookPhase::Ended),
            _ => None,
        };

        if let Some(phase) = next {
            if matches!(phase, HookPhase::Idle | HookPhase::Ended) {
                self.helping.clear();
            }
            self.over = (event.event == "Notification" && phase == HookPhase::Waiting(TurnKind::Permission))
                .then(|| if self.phase == HookPhase::Waiting(TurnKind::Finished) { Some(self.since) } else { self.over })
                .flatten();
            if phase != HookPhase::Waiting(TurnKind::Permission) {
                self.busy.clear();
                self.asker = None;
                self.tool = None;
            } else if event.event != "PermissionRequest" {
                // Reported by `Notification`: which thread asked, and for what, is unknown.
                self.asker = None;
                self.tool = None;
            }
            if matches!(phase, HookPhase::Idle | HookPhase::Ended | HookPhase::Waiting(TurnKind::Finished)) {
                self.threads.clear();
            }
            // A tool call that finishes mid-turn begins nothing: the work began with its prompt.
            if !(phase == HookPhase::Working && self.phase == HookPhase::Working) {
                self.since = event.at;
            }
            self.phase = phase;
        }
    }

    /// Its phase and the turn it waits with, given when its log was last written; `None` when
    /// the log decides. A prompt counts as answered once the log is written again. `busy`:
    /// Claude Code itself calls the session busy, so a turn that ended isn't over: subagents it
    /// left running in the background are at work, and it takes their results up without a
    /// prompt. Nor is a turn under way idle while it is silent: one tool call can run longer
    /// than the working window, with no event and no log line until it ends. `idle`: Claude Code
    /// itself calls the session idle, since then. A turn under way (at work, or with a prompt
    /// open) that began no later was interrupted (Esc: no `Stop` comes): it is over there, with
    /// nothing to tell, and a prompt sent after that began a new one.
    fn state(&mut self, logged: u64, baseline: u64, recent: u64, busy: bool, idle: Option<u64>) -> Option<(SessionPhase, Option<Turn>)> {
        // Idle to Claude Code: no subagent that started before is at work (its stop went unheard).
        if let (false, Some(idle)) = (busy, idle) {
            self.helping.retain(|_, started| *started > idle);
        }
        // Its turn was over and Claude Code calls it idle: no dialog is up (that is `waiting`, a
        // background subagent's too). What it told of is an offer drawn over the input, which
        // stays open (`sandbox.filesystem.ask`, 2.1.354 on): the turn stays finished.
        if let (Some(over), false, true) = (self.over, busy, idle.is_some()) {
            self.phase = HookPhase::Waiting(TurnKind::Finished);
            self.since = over;
            self.over = None;
            self.busy.clear();
        }
        let under_way = matches!(self.phase, HookPhase::Working | HookPhase::Waiting(TurnKind::Permission | TurnKind::Asking));
        if let (true, false, Some(idle)) = (under_way, busy, idle) {
            if idle >= self.since.max(self.prompt) {
                self.phase = HookPhase::Interrupted;
                self.since = idle;
                self.threads.clear();
                self.busy.clear();
                self.asker = None;
                self.tool = None;
            } else if idle >= self.since {
                self.since = self.prompt;
            }
        }

        let alive = if busy || self.last.max(logged) > recent { SessionPhase::Working } else { SessionPhase::Idle };

        match self.phase {
            HookPhase::Log => None,
            HookPhase::Idle | HookPhase::Ended => Some((SessionPhase::Idle, None)),
            // At work with no prompt heard: a background task's result taken up, or a prompt sent
            // just before Claude Code wrote it busy.
            HookPhase::Interrupted if busy => Some((SessionPhase::Working, None)),
            HookPhase::Interrupted => Some((SessionPhase::Idle, None)),
            HookPhase::Working => Some((alive, None)),
            HookPhase::Waiting(TurnKind::Finished) if busy => Some((SessionPhase::Working, None)),
            HookPhase::Waiting(TurnKind::Finished) if self.since > baseline => {
                Some((SessionPhase::Waiting, Some(Turn { kind: TurnKind::Finished, at: self.since })))
            }
            HookPhase::Waiting(TurnKind::Finished) => Some((SessionPhase::Idle, None)),
            // A permission dialog on screen is `waiting` to Claude Code. While it calls the session
            // busy none is open: the call was turned down unasked (print mode, a lap in the
            // background, `permissions.denyInsteadOfPrompting`) and the turn goes on.
            HookPhase::Waiting(TurnKind::Permission) if busy => Some((SessionPhase::Working, None)),
            HookPhase::Waiting(kind) => {
                let written = self.transcript.as_deref().and_then(modified_ms).unwrap_or(0).max(logged);

                if written > self.since + ANSWER_SLACK_MS {
                    self.phase = HookPhase::Log;
                    self.busy.clear();
                    self.asker = None;
                    self.tool = None;
                    return None;
                }

                if self.since > baseline {
                    Some((SessionPhase::Waiting, Some(Turn { kind, at: self.since })))
                } else {
                    Some((alive, None))
                }
            }
        }
    }
}

pub(crate) fn system_ms(time: SystemTime) -> u64 {
    time.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

fn modified_ms(path: &Path) -> Option<u64> {
    Some(system_ms(fs::metadata(path).ok()?.modified().ok()?))
}

/// `cwd` is the project's folder or under it; on Windows in any letter case and with either
/// separator (see `path_key`).
pub(crate) fn inside(cwd: &str, folder_path: &str) -> bool {
    inside_key(&path_key(cwd), &path_key(folder_path))
}

/// `inside`, of two paths `path_key` folded already.
fn inside_key(cwd: &str, folder: &str) -> bool {
    cwd == folder || cwd.strip_prefix(folder).is_some_and(|rest| rest.starts_with(MAIN_SEPARATOR))
}

/// `cwd` is `folder`'s: the folder or under it; for the projects folder followed as a place of its
/// own (`alone`, `Settings::projects_dir`), that very folder alone, so that a session in a folder
/// under it is a listed project's or no one's.
pub(crate) fn holds(folder: &str, cwd: &str, alone: Option<&str>) -> bool {
    if alone == Some(folder) {
        path_key(cwd) == path_key(folder)
    } else {
        inside(cwd, folder)
    }
}

/// The listed project a session in `cwd` belongs to: of those that hold the folder (`holds`), the
/// innermost. With two listed one inside the other, a session of the inner one is that one's
/// alone: one session is one wait, told once.
pub(crate) fn owner<'a>(listed: &'a [String], alone: Option<&str>, cwd: &str) -> Option<&'a String> {
    listed.iter().filter(|folder| holds(folder, cwd, alone)).max_by_key(|folder| folder.len())
}

/// `owner` for one scan (`ClaudeWatch::evaluate`): the listed projects' folders folded once
/// (`keys`, in `listed`'s order), and each session folder's owner found once, by its place in
/// `listed`.
struct Owners<'a> {
    listed: &'a [String],
    keys: &'a [Cow<'a, str>],
    /// The place in `listed` of the folder that holds itself alone (`holds`).
    alone: Option<usize>,
    found: HashMap<String, Option<usize>>,
}

impl<'a> Owners<'a> {
    fn new(listed: &'a [String], keys: &'a [Cow<'a, str>], alone: Option<&str>) -> Self {
        let alone = alone.and_then(|alone| listed.iter().position(|folder| folder == alone));
        Self { listed, keys, alone, found: HashMap::new() }
    }

    /// `owner(listed, alone, cwd) == Some(folder_path)`.
    fn is(&mut self, cwd: &str, folder_path: &str) -> bool {
        let owner = match self.found.get(cwd) {
            Some(&owner) => owner,
            None => {
                let cwd_key = path_key(cwd);
                let owner = self
                    .listed
                    .iter()
                    .zip(self.keys)
                    .enumerate()
                    .filter(|(index, (_, key))| if Some(*index) == self.alone { cwd_key == **key } else { inside_key(&cwd_key, key) })
                    .max_by_key(|(_, (folder, _))| folder.len())
                    .map(|(index, _)| index);
                self.found.insert(cwd.to_owned(), owner);
                owner
            }
        };
        owner.is_some_and(|index| self.listed[index] == folder_path)
    }
}

/// Whether a folder under `~/.claude/projects` holds a project's sessions: `Some(true)` for its
/// own folder, `Some(false)` for a subfolder's (`<project>-sub`, which a neighbour such as
/// `pitwall-docs` also looks like; the session's cwd tells them apart).
fn dir_match(dir: &str, encoded: &str) -> Option<bool> {
    let name = path_key(dir);

    if *name == *encoded {
        Some(true)
    } else if name.starts_with(&format!("{encoded}-")) {
        Some(false)
    } else {
        None
    }
}

/// `dir_match` for a listed folder; one that holds itself alone (`holds`) has its own log folder
/// only, never a subfolder's.
fn dir_fits(dir: &str, encoded: &str, alone: bool) -> Option<bool> {
    dir_match(dir, encoded).filter(|exact| *exact || !alone)
}

/// A session decided by its log's last lines. `busy`: Claude Code itself calls it busy, which
/// keeps a finished turn at work, and a silent one under way (`HookSession::state`). `idle`: it
/// calls the session idle, since then (`cut_short`). `waiting`: it calls the session `waiting`, a
/// dialog on screen, since then: with a tool under way that is a permission it waits on, which
/// the log never tells and whose hook event an earlier run of Pitwall's took (`set_waiting`);
/// told as the hook tells one, only once it is newer than the project's last look.
fn log_state(verdict: &Verdict, modified: u64, baseline: u64, recent: u64, busy: bool, idle: Option<u64>, waiting: Option<u64>) -> (SessionPhase, Option<Turn>) {
    if let (None, Some(at)) = (verdict.turn, waiting.filter(|at| *at > baseline)) {
        return (SessionPhase::Waiting, Some(Turn { kind: TurnKind::Permission, at }));
    }
    let phase = match verdict.turn {
        Some(turn) if busy && turn.kind == TurnKind::Finished => SessionPhase::Working,
        Some(turn) if turn.at > baseline => SessionPhase::Waiting,
        None if busy || (modified > recent && !cut_short(verdict, idle)) => SessionPhase::Working,
        _ => SessionPhase::Idle,
    };

    (phase, verdict.turn.filter(|_| phase == SessionPhase::Waiting))
}

/// When the session was last idle to Claude Code: what it said in its own status (`set_idle`),
/// or the turn it cut, as its log's last line marks it (`Verdict::cut`), which tells so when no
/// process is left to say it (a chat Pitwall's quit ended, a terminal closed under it).
fn cut_at(said: Option<u64>, log: Option<&Log>) -> Option<u64> {
    said.max(log.and_then(|log| log.verdict.as_ref()).filter(|verdict| verdict.cut).and_then(|verdict| verdict.at))
}

/// The log's last lines tell of a turn under way, and Claude Code called the session idle from
/// the time on the last of them on (`idle`): that turn was interrupted, and is over.
fn cut_short(verdict: &Verdict, idle: Option<u64>) -> bool {
    verdict.turn.is_none() && idle.zip(verdict.at).is_some_and(|(idle, at)| idle >= at)
}

/// One take of the hook's events at a time (`take_events`): the files of two at once would be
/// applied twice, or out of order.
static TAKING: Mutex<()> = Mutex::new(());

/// Takes the hook's events in: their files read and deleted without the lock on `claude`, then
/// applied under it, so a pile the hook left while Pitwall was closed holds up nothing that waits
/// on Claude's state. Returns the listed projects where a turn just ended.
pub fn take_events(claude: &Mutex<ClaudeWatch>) -> Vec<String> {
    let _taking = TAKING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
    let Ok(dir) = claude.lock().map(|claude| claude.events_dir.clone()) else {
        return Vec::new();
    };
    let events = read_events(&dir);
    match claude.lock() {
        Ok(mut claude) => claude.apply_events(events),
        Err(_) => Vec::new(),
    }
}

/// The hook's event files in `dir`, read in the order they were written, and deleted; one older
/// than a day is deleted unread.
fn read_events(dir: &Path) -> Vec<HookEvent> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };

    let now = now_ms();
    let mut files: Vec<(SystemTime, PathBuf)> = entries
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "event" || ext == "json"))
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .collect();
    // Two of the same time in the order of their names, which begin with when they were written.
    files.sort();

    let mut events = Vec::new();
    for (modified, file) in files {
        let at = system_ms(modified);
        if now.saturating_sub(at) >= EVENT_MAX_AGE_MS {
            let _ = fs::remove_file(&file);
            continue;
        }
        let raw = fs::read_to_string(&file).unwrap_or_default();
        let _ = fs::remove_file(&file);

        let legacy = file.extension().is_some_and(|ext| ext == "json");
        events.extend(if legacy { HookEvent::parse_legacy(&raw, at) } else { HookEvent::parse(&raw, at) });
    }
    events
}

pub struct ClaudeWatch {
    root: PathBuf,
    seen_file: PathBuf,
    /// Seen books of older extension versions. VS Code windows not reloaded since the move
    /// to `~/.pitwall/` still record "I looked" there; read, never written.
    legacy_seen: Vec<PathBuf>,
    events_dir: PathBuf,
    /// Session logs read so far: by folder under `root`, then by session id.
    logs: HashMap<String, HashMap<String, Log>>,
    /// Sessions the hook reported, by session id.
    hooked: HashMap<String, HookSession>,
    /// Logs of sessions outside the listed projects, read only for their state and name when
    /// asked (`peek`): by session id, with when they were last asked for.
    extra: HashMap<String, (u64, Log)>,
    /// The projects listed now.
    listed: Vec<String>,
    /// The one of them that holds its own folder alone, not those under it: the projects folder
    /// (`holds`).
    alone: Option<String>,
    /// The sessions Claude Code itself calls busy now, by session id (`set_busy`).
    busy: HashSet<String>,
    /// The sessions it calls idle now, and since when (`set_idle`).
    idle: HashMap<String, u64>,
    /// The sessions it calls `waiting` now (a dialog on screen), and since when (`set_waiting`).
    waiting: HashMap<String, u64>,
    /// When the hook's latest event came (Settings' "Last event"); 0 before the first. In memory
    /// only.
    heard: u64,
    /// The turns Claude Code calls under way, by session id, with when each began (`set_turns`).
    turns: HashMap<String, u64>,
    /// When this watch was made: a turn that began before it isn't judged (`quiet`), as the
    /// hook's events of its start may have been taken by an earlier run of Pitwall's.
    opened: u64,
    /// A full scan ran; nothing is known before.
    ready: bool,
}

impl ClaudeWatch {
    pub fn new(claude_projects: PathBuf, registry_dir: &Path) -> Self {
        Self {
            root: claude_projects,
            seen_file: registry_dir.join("claude-seen.json"),
            legacy_seen: Vec::new(),
            events_dir: registry_dir.join("claude-events"),
            logs: HashMap::new(),
            hooked: HashMap::new(),
            extra: HashMap::new(),
            listed: Vec::new(),
            alone: None,
            busy: HashSet::new(),
            idle: HashMap::new(),
            waiting: HashMap::new(),
            heard: 0,
            turns: HashMap::new(),
            opened: now_ms(),
            ready: false,
        }
    }

    pub fn with_legacy_seen(mut self, files: Vec<PathBuf>) -> Self {
        self.legacy_seen = files;
        self
    }

    /// The projects folder of Claude Code (`~/.claude/projects`).
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Where the hook drops its events.
    pub fn events_dir(&self) -> &Path {
        &self.events_dir
    }

    pub fn ready(&self) -> bool {
        self.ready
    }

    pub fn listed(&self) -> &[String] {
        &self.listed
    }

    /// The projects to follow; true when the list changed.
    pub fn set_listed(&mut self, paths: &[String]) -> bool {
        if self.listed == paths {
            return false;
        }
        self.listed = paths.to_vec();
        true
    }

    /// The listed folder that holds its own folder alone (`holds`): the projects folder, or none;
    /// true when it changed.
    pub fn set_alone(&mut self, folder: Option<&str>) -> bool {
        if self.alone.as_deref() == folder {
            return false;
        }
        self.alone = folder.map(str::to_string);
        true
    }

    /// Claude turned off (Settings › Agents): everything read of it is let go and nothing is read
    /// until it is on again; the watch still counts as ready, so other agents' sessions merged into
    /// its scan (`Core::merge_agents`) are told as before.
    pub fn let_go(&mut self) {
        self.listed.clear();
        self.logs.clear();
        self.hooked.clear();
        self.extra.clear();
        self.busy.clear();
        self.idle.clear();
        self.heard = 0;
        self.turns.clear();
        self.ready = true;
    }

    /// The sessions Claude Code itself calls busy now: its own `status` in
    /// `~/.claude/sessions/<pid>.json`, of processes that still run (read by the core). A busy
    /// session is followed however long ago its log was written (`evaluate`): one that has just
    /// become busy and whose log the scan left unread, as older than its project's last look, is
    /// looked for at once.
    pub fn set_busy(&mut self, sessions: HashSet<String>) {
        let unread = sessions.iter().any(|id| !self.busy.contains(id) && !self.logs.values().any(|logs| logs.contains_key(id)));
        self.busy = sessions;
        if unread && self.ready {
            self.rescan();
        }
    }

    /// The sessions Claude Code itself calls idle now (`idle`, or `shell`: a background command
    /// of theirs still runs), each with when it said so (`statusUpdatedAt`), of processes that
    /// still run (read by the core). A turn under way since no later was interrupted: it is over
    /// (`HookSession::state`, `log_state`). Said before the turn began, it changes nothing: the
    /// file isn't written yet for a prompt just sent.
    pub fn set_idle(&mut self, sessions: HashMap<String, u64>) {
        self.idle = sessions;
    }

    /// The sessions Claude Code itself calls `waiting` now (a dialog on screen), each with when it
    /// said so (`statusUpdatedAt`), of processes that still run (read by the core). Of a session
    /// the hook told nothing of in this run (a dialog opened before Pitwall started: its event was
    /// read and deleted by the run before, whose tab a holder kept), the log decides, and a tool
    /// under way then waits on a permission (`log_state`).
    pub fn set_waiting(&mut self, sessions: HashMap<String, u64>) {
        self.waiting = sessions;
    }

    /// The turns Claude Code calls under way now (`busy`, or `waiting` on a prompt), by session id,
    /// each with when it said so (read by the core). A turn keeps the time it was first seen with:
    /// a prompt answered writes the status again, and the turn goes on.
    pub fn set_turns(&mut self, under_way: HashMap<String, u64>) {
        self.turns.retain(|id, _| under_way.contains_key(id));
        for (id, at) in under_way {
            self.turns.entry(id).or_insert(at);
        }
    }

    /// When the hook's latest event came, to the minute (Settings' "Last event"); none before the
    /// first.
    pub fn heard(&self) -> Option<u64> {
        (self.heard > 0).then(|| self.heard - self.heard % 60_000)
    }

    /// The hook may not run: since when the longest of the turns under way has gone on with nothing
    /// of it from the hook, once that is `QUIET_AFTER_MS`. A turn that began before this watch was
    /// made isn't judged.
    pub fn quiet(&self, now: u64) -> Option<u64> {
        let told = |id: &str, began: u64| self.hooked.get(id).is_some_and(|session| session.last + QUIET_SLACK_MS >= began);
        self.turns
            .iter()
            .filter(|(id, began)| **began >= self.opened && now.saturating_sub(**began) >= QUIET_AFTER_MS && !told(id, **began))
            .map(|(_, began)| *began)
            .min()
    }

    /// The shared book plus every "I looked" from the legacy books (latest wins). The start
    /// time stays the shared one, so older legacy books can't bring back ancient turns.
    /// When each project was last looked at, the extension's older books too: what a turn that
    /// finished must be newer than to wait on the user.
    pub fn seen_everywhere(&self) -> SeenBook {
        self.read_seen_everywhere()
    }

    fn read_seen_everywhere(&self) -> SeenBook {
        let mut book = self.read_seen();
        add_legacy_seen(&mut book, &self.legacy_seen);
        book
    }

    /// The seen books of older extension versions, read beside the shared one.
    pub fn legacy_seen(&self) -> &[PathBuf] {
        &self.legacy_seen
    }

    fn read_seen_file(&self) -> Option<SeenBook> {
        serde_json::from_str(&fs::read_to_string(&self.seen_file).ok()?).ok()
    }

    fn read_seen(&self) -> SeenBook {
        if let Some(book) = self.read_seen_file() {
            return book;
        }

        let fresh = SeenBook { since: now_ms(), paths: HashMap::new() };
        self.write_seen(fresh.clone());
        fresh
    }

    /// Merged with what is on disk, so a write from the extension in between isn't lost; fields
    /// another participant added stay as they are (rule 4 of PROTOCOL.md).
    fn write_seen(&self, book: SeenBook) {
        let disk = fs::read_to_string(&self.seen_file).ok().and_then(|raw| serde_json::from_str::<Value>(&raw).ok()).filter(Value::is_object);
        let merged = merge_seen(disk.clone().and_then(|raw| serde_json::from_value(raw).ok()), book);
        let mut out = disk.unwrap_or_else(|| Value::Object(serde_json::Map::new()));

        if let (Value::Object(fields), Ok(Value::Object(ours))) = (&mut out, serde_json::to_value(&merged)) {
            fields.extend(ours);
            let _ = write_atomic(&self.seen_file, &out.to_string());
        }
    }

    /// The project looked at now: its turns count as seen up to a permission prompt or a question
    /// still open there, which waits until it is answered. A look at one session's finished turn
    /// never hides another's dialog, nor one that opened just before the look. `running`: the
    /// sessions Claude Code lists as running (`~/.claude/sessions`); a prompt of one that is gone
    /// waits for nothing and is seen with the rest, as every prompt is when that can't be told.
    /// Returns the moment written.
    #[cfg(test)]
    pub fn mark_seen(&mut self, folder_path: &str, running: Option<&HashSet<String>>) -> u64 {
        self.mark_seen_before(folder_path, running, None, None)
    }

    /// `mark_seen`, held back also by a prompt another agent's session has open there since
    /// `elsewhere` (Codex's permission request: `CodexWatch::open_prompt`), and written no later
    /// than `upto` (one session's finished turn looked at: `Core::mark_session_seen`).
    pub fn mark_seen_before(&mut self, folder_path: &str, running: Option<&HashSet<String>>, elsewhere: Option<u64>, upto: Option<u64>) -> u64 {
        let now = now_ms();
        let open = running.and_then(|running| self.open_prompt(folder_path, running));
        let open = open.into_iter().chain(elsewhere).min();
        let at = open.map_or(now, |opened| opened.saturating_sub(PROMPT_LEAD_MS).min(now));
        let at = upto.map_or(at, |upto| at.min(upto));
        let mut paths = HashMap::new();
        paths.insert(folder_path.to_string(), at);
        self.write_seen(SeenBook { since: self.read_seen().since, paths });
        at
    }

    /// When the earliest permission prompt or question still open in the project opened, as its
    /// sessions stand now (`evaluate`), of those still `running`; none when nothing asks there.
    fn open_prompt(&mut self, folder_path: &str, running: &HashSet<String>) -> Option<u64> {
        let scan = self.evaluate();
        scan.sessions
            .iter()
            .chain(&scan.others)
            .filter(|session| if session.path.is_empty() { session.folder.as_deref().is_some_and(|folder| same_path(folder, folder_path)) } else { session.path == folder_path })
            .filter(|session| session.phase == SessionPhase::Waiting && running.contains(&session.id))
            .filter_map(|session| session.turn)
            .filter(|turn| turn.kind != TurnKind::Finished)
            .map(|turn| turn.at)
            .min()
    }

    /// Of `folder_paths`, the one looked at last, as the seen book has it; none when the book
    /// names none of them. Two looked at in the same millisecond: the earlier in `folder_paths`.
    pub fn last_seen(&self, folder_paths: &[String]) -> Option<String> {
        let book = self.read_seen_everywhere();
        let mut last: Option<(u64, &String)> = None;
        for path in folder_paths {
            if let Some(at) = book.seen(path) {
                if last.is_none_or(|(latest, _)| at > latest) {
                    last = Some((at, path));
                }
            }
        }
        last.map(|(_, path)| path.clone())
    }

    /// A full pass: every log of the listed projects, the hook's events, then the verdict.
    #[cfg(test)]
    pub fn scan(&mut self, folder_paths: &[String]) -> ScanResult {
        self.set_listed(folder_paths);
        self.rescan();
        self.apply_events(read_events(&self.events_dir));
        self.evaluate()
    }

    /// Reads the session logs of the listed projects changed since their turns were last seen
    /// (or lately), and those of sessions Claude Code calls busy however old (one tool call can
    /// outlast the working window without a line), and forgets those of projects no longer
    /// listed.
    pub fn rescan(&mut self) {
        let book = self.read_seen_everywhere();
        let recent = now_ms().saturating_sub(WORKING_WINDOW_MS);
        let dirs: Vec<String> = fs::read_dir(&self.root)
            .map(|entries| entries.flatten().filter_map(|entry| entry.file_name().into_string().ok()).collect())
            .unwrap_or_default();
        let mut wanted: HashMap<String, u64> = HashMap::new();

        for folder_path in &self.listed {
            let since = book.seen(folder_path).unwrap_or(book.since).min(recent);
            let encoded = path_key(&encode_project_path(folder_path)).into_owned();
            let alone = self.alone.as_deref() == Some(folder_path.as_str());

            for dir in dirs.iter().filter(|dir| dir_fits(dir, &encoded, alone).is_some()) {
                let slot = wanted.entry(dir.clone()).or_insert(since);
                *slot = (*slot).min(since);
            }
        }

        self.logs.retain(|dir, _| wanted.contains_key(dir));
        for (dir, since) in wanted {
            self.rescan_dir(&dir, since);
        }
        self.ready = true;
    }

    fn rescan_dir(&mut self, dir: &str, since: u64) {
        let Ok(entries) = fs::read_dir(self.root.join(dir)) else {
            self.logs.remove(dir);
            return;
        };

        let mut present = HashSet::new();

        for entry in entries.flatten() {
            let file = entry.path();

            if file.extension().is_none_or(|ext| ext != "jsonl") {
                continue;
            }

            let Some(id) = file.file_stem().map(|stem| stem.to_string_lossy().into_owned()) else {
                continue;
            };
            let Ok(meta) = entry.metadata() else {
                continue;
            };

            present.insert(id.clone());

            if self.busy.contains(&id) || meta.modified().map(system_ms).unwrap_or(0) > since {
                self.read_log(dir, id, &file, &meta);
            }
        }

        if let Some(logs) = self.logs.get_mut(dir) {
            logs.retain(|id, _| present.contains(id));
        }
    }

    /// The log's last lines, unless it is unchanged since they were read.
    fn read_log(&mut self, dir: &str, id: String, file: &Path, meta: &fs::Metadata) {
        let Ok(modified) = meta.modified() else {
            return;
        };
        let logs = self.logs.entry(dir.to_string()).or_default();

        if logs.get(&id).is_some_and(|log| log.modified == modified && log.size == meta.len()) {
            return;
        }

        let verdict = read_file_tail(file, meta.len());
        logs.insert(id, Log { modified, modified_ms: system_ms(modified), size: meta.len(), verdict });
    }

    /// One session log changed (`<folder>/<session>.jsonl` under the projects folder).
    pub fn refresh_log(&mut self, dir: &str, file_name: &str) {
        let Some(id) = file_name.strip_suffix(".jsonl") else {
            return;
        };
        if !self.listed.iter().any(|folder| dir_fits(dir, &path_key(&encode_project_path(folder)), self.alone.as_deref() == Some(folder.as_str())).is_some()) {
            return;
        }

        let file = self.root.join(dir).join(file_name);

        match fs::metadata(&file) {
            Ok(meta) => self.read_log(dir, id.to_string(), &file, &meta),
            Err(_) => {
                if let Some(logs) = self.logs.get_mut(dir) {
                    logs.remove(id);
                }
            }
        }
    }

    /// Applies the hook's events (`read_events`), in the order they were written. Returns the
    /// listed projects where a turn just ended.
    fn apply_events(&mut self, events: Vec<HookEvent>) -> Vec<String> {
        let mut ended = Vec::new();

        for event in events {
            self.heard = self.heard.max(event.at);
            let session = self.hooked.entry(event.session_id.clone()).or_insert_with(|| HookSession::new(event.at));
            session.apply(&event);

            if event.event == "Stop" {
                if let Some(cwd) = session.cwd.as_deref() {
                    ended.extend(self.listed.iter().filter(|folder| holds(folder, cwd, self.alone.as_deref())).cloned());
                }
            }
        }

        ended.sort();
        ended.dedup();
        ended
    }

    /// Where every session of the listed projects stands, from what was read so far: the
    /// hook's events where it reported, else the log's last lines; and the sessions the hook
    /// reported elsewhere. Only the seen book is read.
    pub fn evaluate(&mut self) -> ScanResult {
        let book = self.read_seen_everywhere();
        let now = now_ms();
        let recent = now.saturating_sub(WORKING_WINDOW_MS);
        let mut result = ScanResult::default();

        self.hooked.retain(|_, session| now.saturating_sub(session.last) < EVENT_MAX_AGE_MS);
        self.extra.retain(|_, (asked, _)| now.saturating_sub(*asked) < EXTRA_MAX_AGE_MS);
        let Self { logs, hooked, listed, alone, extra, busy: busy_ids, idle: idle_at, waiting: waiting_at, .. } = self;

        // Each listed project's folder and log folder, as paths are compared, worked out once.
        let keys: Vec<Cow<str>> = listed.iter().map(|folder| path_key(folder)).collect();
        let encodings: Vec<String> = listed.iter().map(|folder| path_key(&encode_project_path(folder)).into_owned()).collect();
        let mut owners = Owners::new(listed, &keys, alone.as_deref());

        for (folder_path, encoded) in listed.iter().zip(&encodings) {
            let lone = alone.as_deref() == Some(folder_path.as_str());
            let baseline = book.seen(folder_path).unwrap_or(book.since);
            let since = baseline.min(recent);
            let mut states: Vec<SessionState> = Vec::new();
            // The ids in `states`.
            let mut stated: HashSet<&str> = HashSet::new();

            for (dir, sessions) in logs.iter() {
                let Some(exact) = dir_fits(dir, encoded, lone) else {
                    continue;
                };

                for (id, log) in sessions {
                    if !exact {
                        let cwd = log.verdict.as_ref().and_then(|v| v.cwd.as_deref()).or_else(|| hooked.get(id).and_then(|h| h.cwd.as_deref()));
                        if !cwd.is_some_and(|cwd| owners.is(cwd, folder_path)) {
                            continue;
                        }
                    }

                    // A busy session is followed however long ago it last wrote: its subagents
                    // log elsewhere.
                    let busy = busy_ids.contains(id);
                    let idle = cut_at(idle_at.get(id).copied(), Some(log));
                    if !busy && hooked.get(id).map_or(0, |h| h.last).max(log.modified_ms) <= since {
                        continue;
                    }

                    let (phase, turn) = match hooked.get_mut(id).and_then(|h| h.state(log.modified_ms, baseline, recent, busy, idle)) {
                        Some(state) => state,
                        None => match &log.verdict {
                            Some(verdict) if busy || log.modified_ms > since => log_state(verdict, log.modified_ms, baseline, recent, busy, idle, waiting_at.get(id).copied()),
                            _ => continue,
                        },
                    };
                    stated.insert(id);
                    states.push(session_state(id, folder_path, Some(log), hooked.get(id), phase, turn, idle));
                }
            }

            // Sessions the hook reported whose log hasn't been read: not written yet, or older.
            for (id, session) in hooked.iter_mut() {
                let busy = busy_ids.contains(id);
                if (!busy && session.last <= since) || stated.contains(id.as_str()) {
                    continue;
                }

                let log_dir = log_folder(session);
                let by_cwd = session.cwd.as_deref().is_some_and(|cwd| owners.is(cwd, folder_path));
                if !by_cwd && log_dir.as_deref().is_none_or(|dir| dir_match(dir, encoded) != Some(true)) {
                    continue;
                }

                let log = log_dir.as_deref().and_then(|dir| logs.get(dir)).and_then(|sessions| sessions.get(id));

                let idle = cut_at(idle_at.get(id).copied(), log);
                if let Some((phase, turn)) = session.state(log.map_or(0, |log| log.modified_ms), baseline, recent, busy, idle) {
                    stated.insert(id);
                    states.push(session_state(id, folder_path, log, Some(&*session), phase, turn, idle));
                }
            }

            // A stable order, so an unchanged state never looks changed.
            states.sort_by(|a, b| a.id.cmp(&b.id));

            let newest = states.iter().filter(|s| s.phase == SessionPhase::Waiting).filter_map(|s| s.turn).max_by_key(|turn| turn.at);
            match newest {
                Some(turn) => {
                    result.waiting.insert(folder_path.clone(), turn);
                }
                None if states.iter().any(|s| s.phase == SessionPhase::Working) => {
                    result.working.insert(folder_path.clone());
                }
                None => {}
            }
            result.sessions.extend(states);
        }

        // Sessions in folders that aren't listed: the hook tells where they run; their own log,
        // as last asked for (`peek`, by the Sessions page), what the hook leaves open. Only its
        // modification time is read here.
        let reported: HashSet<&str> = result.sessions.iter().map(|state| state.id.as_str()).collect();
        for (id, session) in hooked.iter_mut() {
            let Some(cwd) = session.cwd.clone() else {
                continue;
            };
            let log_dir = log_folder(session);
            let cwd_key = path_key(&cwd);
            let listed_here = listed.iter().zip(keys.iter().zip(&encodings)).any(|(folder, (key, encoded))| {
                let holds = if alone.as_deref() == Some(folder.as_str()) { cwd_key == *key } else { inside_key(&cwd_key, key) };
                holds || log_dir.as_deref().is_some_and(|dir| dir_match(dir, encoded) == Some(true))
            });
            if listed_here || reported.contains(id.as_str()) {
                continue;
            }

            let baseline = book.seen(&cwd).unwrap_or(book.since);
            let log = extra.get(id).map(|(_, log)| log);
            let logged = session.transcript.as_deref().and_then(modified_ms).unwrap_or(0);
            let busy = busy_ids.contains(id);
            let idle = cut_at(idle_at.get(id).copied(), log);
            let (phase, turn) = match session.state(logged, baseline, recent, busy, idle) {
                Some(state) => state,
                None => match log.and_then(|log| log.verdict.as_ref()) {
                    Some(verdict) => log_state(verdict, logged, baseline, recent, busy, idle, waiting_at.get(id).copied()),
                    None => (SessionPhase::Idle, None),
                },
            };
            result.others.push(session_state(id, "", log, Some(&*session), phase, turn, idle));
        }
        result.others.sort_by(|a, b| a.id.cmp(&b.id));

        result
    }

    /// A session's log as last read, for its name and when it was last written: a listed
    /// project's from the scan, else its own file, read again only once it changed. That file is
    /// the one the hook named (under the projects folder only), else
    /// `<projects>/<folder, encoded>/<id>.jsonl`. `id` must be a session id (a UUID); it becomes
    /// a file name.
    pub fn peek(&mut self, id: &str, folder: &str) -> Option<Peek> {
        if let Some(log) = self.logs.values().find_map(|sessions| sessions.get(id)) {
            return Some(Peek::of(log));
        }

        let named = self.hooked.get(id).and_then(|session| session.transcript.clone());
        let file = named
            .filter(|file| {
                let plain = file.components().all(|part| !matches!(part, std::path::Component::ParentDir));
                plain && file.starts_with(&self.root) && file.extension().is_some_and(|ext| ext == "jsonl")
            })
            .unwrap_or_else(|| self.root.join(encode_project_path(folder)).join(format!("{id}.jsonl")));
        peek_file(&mut self.extra, id, &file, now_ms()).map(Peek::of)
    }
}

/// What `peek` tells of a session's log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Peek {
    pub title: Option<String>,
    /// When the log was last written.
    pub modified: u64,
}

impl Peek {
    fn of(log: &Log) -> Self {
        Self { title: log.verdict.as_ref().and_then(|v| v.title.clone()), modified: log.modified_ms }
    }
}

/// Logs of other sessions are forgotten once nobody asked for them this long.
const EXTRA_MAX_AGE_MS: u64 = 5 * 60 * 1000;

/// The folder under the projects folder a hooked session logs into, from its transcript path.
fn log_folder(session: &HookSession) -> Option<String> {
    session.transcript.as_deref().and_then(Path::parent).and_then(Path::file_name).map(|dir| dir.to_string_lossy().into_owned())
}

/// A log outside the scan, read again only when it changed.
fn peek_file<'a>(extra: &'a mut HashMap<String, (u64, Log)>, id: &str, file: &Path, now: u64) -> Option<&'a Log> {
    let Ok(meta) = fs::metadata(file) else {
        extra.remove(id);
        return None;
    };
    let modified = meta.modified().ok()?;
    let fresh = extra.get(id).is_some_and(|(_, log)| log.modified == modified && log.size == meta.len());

    if !fresh {
        let verdict = read_file_tail(file, meta.len());
        extra.insert(id.to_string(), (now, Log { modified, modified_ms: system_ms(modified), size: meta.len(), verdict }));
    }

    let entry = extra.get_mut(id)?;
    entry.0 = now;
    Some(&entry.1)
}

/// A session as the scan reports it, from its log and its hook events (`idle`: Claude Code calls
/// it idle, since then).
fn session_state(id: &str, path: &str, log: Option<&Log>, hook: Option<&HookSession>, phase: SessionPhase, turn: Option<Turn>, idle: Option<u64>) -> SessionState {
    let verdict = log.and_then(|log| log.verdict.as_ref());
    let decided = hook.filter(|hook| hook.phase != HookPhase::Log);
    let permission = turn.is_some_and(|turn| turn.kind == TurnKind::Permission);
    // At work again after an interrupted turn with no prompt heard: no event tells since when.
    let unheard = phase == SessionPhase::Working && decided.is_some_and(|hook| hook.phase == HookPhase::Interrupted);

    SessionState {
        id: id.to_string(),
        agent: Agent::Claude,
        path: path.to_string(),
        folder: verdict.and_then(|v| v.cwd.clone()).or_else(|| hook.and_then(|h| h.cwd.clone())),
        title: verdict.and_then(|v| v.title.clone()),
        phase,
        turn,
        since: decided.filter(|_| !unheard).map(|hook| hook.since).or(turn.map(|turn| turn.at)),
        hooked: decided.is_some(),
        ended: hook.is_some_and(|hook| hook.phase == HookPhase::Ended),
        tool: hook.filter(|_| permission).and_then(|hook| hook.tool.clone()),
        subagents: hook.map_or(0, HookSession::subagents),
        helping: hook.map_or(0, |hook| hook.helping.len() as u32),
        interrupted: phase == SessionPhase::Idle
            && match decided {
                Some(hook) => hook.phase == HookPhase::Interrupted,
                None => verdict.is_some_and(|verdict| cut_short(verdict, idle)),
            },
        // At work to Claude Code with its turn over (`HookSession::state`): the subagents it left.
        background: decided
            .filter(|hook| phase == SessionPhase::Working && hook.phase == HookPhase::Waiting(TurnKind::Finished))
            .map(|hook| Background::Agents { since: hook.since, count: hook.helping.len() as u32 }),
        turn_open: false,
    }
}

impl AgentWatch for ClaudeWatch {
    fn agent(&self) -> Agent {
        Agent::Claude
    }

    fn set_listed(&mut self, paths: &[String]) -> bool {
        ClaudeWatch::set_listed(self, paths)
    }

    fn set_alone(&mut self, folder: Option<&str>) -> bool {
        ClaudeWatch::set_alone(self, folder)
    }

    fn rescan(&mut self) {
        ClaudeWatch::rescan(self)
    }

    fn ready(&self) -> bool {
        ClaudeWatch::ready(self)
    }

    fn evaluate(&mut self) -> ScanResult {
        ClaudeWatch::evaluate(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_limit_cut_is_the_last_word_alone_and_a_request_is_the_users_own_words() {
        let asked = r#"{"type":"user","origin":{"kind":"human"},"message":{"content":[{"type":"image"},{"type":"text","text":" Add the export. "}]}}"#;
        let tool = r#"{"type":"user","origin":{"kind":"human"},"message":{"content":[{"type":"tool_result","content":"SECRET"},{"type":"text","text":"SECRET"}]}}"#;
        let peer = r#"{"type":"user","origin":{"kind":"peer"},"message":{"content":"SECRET \"human\""}}"#;
        let command = r#"{"type":"user","origin":{"kind":"human"},"message":{"content":"<command-name>/clear</command-name>"}}"#;
        let cut = r#"{"type":"assistant","isApiErrorMessage":true,"error":"rate_limit","quotaLimits":{"status":"rejected","resetsAt":1800000000},"timestamp":"2027-01-15T07:00:00.000Z"}"#;
        let warned = r#"{"type":"assistant","isApiErrorMessage":true,"error":"rate_limit","quotaLimits":{"status":"allowed_warning","resetsAt":1800000000}}"#;

        assert_eq!(read_last_request(&[asked, tool, peer, command, cut]).as_deref(), Some("Add the export."));
        assert_eq!(read_last_request(&[tool, peer, command]), None);

        let found = read_limit_cut(&[asked, cut, r#"{"type":"system"}"#]).flatten().expect("cut");
        assert_eq!((found.resets, found.own), (Some(1_800_000_000_000), false));
        // Claude Code goes on by itself: never told to as well.
        let set = r#"{"type":"system","subtype":"informational","content":"Usage limit reached · set to continue automatically at 9pm"}"#;
        let went = r#"{"type":"user","isMeta":true,"origin":{"kind":"auto-continuation"},"message":{"content":"SECRET"}}"#;
        assert!(read_limit_cut(&[asked, cut, set]).flatten().expect("cut").own);
        assert_eq!(read_limit_cut(&[asked, cut, set, went]), Some(None));
        // It went on since, or was only warned: never told to go on again.
        assert_eq!(read_limit_cut(&[cut, asked]), Some(None));
        assert_eq!(read_limit_cut(&[asked, warned]), Some(None));
    }

    #[test]
    fn seen_state_from_another_writer_is_never_lost() {
        let disk = SeenBook { since: 100, paths: HashMap::from([("/a".into(), 500), ("/b".into(), 300)]) };
        let mine = SeenBook { since: 200, paths: HashMap::from([("/a".into(), 400), ("/c".into(), 600)]) };
        let merged = merge_seen(Some(disk), mine);

        assert_eq!(merged.since, 100);
        assert_eq!(merged.paths, HashMap::from([("/a".into(), 500), ("/b".into(), 300), ("/c".into(), 600)]));
    }

    /// The folder Claude Code keeps a project's logs in, as its own code names it (expected
    /// values from Claude Code 2.1.287's function): a wrong name loses every session silently.
    #[test]
    fn project_folders_are_named_as_claude_code_names_them() {
        assert_eq!(encode_project_path(r"C:\Users\me\proj"), "C--Users-me-proj");
        assert_eq!(encode_project_path("/Users/me/🚀 app"), "-Users-me----app");

        let long = format!(r"C:\Users\me\{}proj", "çok-uzun-klasör-".repeat(14));
        let expected = format!("C--Users-me-{}-ok-uzun-kla-yvlsze", "-ok-uzun-klas-r-".repeat(11));
        assert_eq!(encode_project_path(&long), expected);
    }

    /// Rule 4 of PROTOCOL.md: what the extension adds to the shared book survives our write.
    #[test]
    fn a_look_written_here_keeps_the_books_other_fields() {
        let tmp = tempfile::tempdir().unwrap();
        fs::write(tmp.path().join("claude-seen.json"), r#"{"since":1,"paths":{"/a":5},"future":{"x":1}}"#).unwrap();

        ClaudeWatch::new(tmp.path().join("claude"), tmp.path()).mark_seen("/b", None);

        let book: Value = serde_json::from_str(&fs::read_to_string(tmp.path().join("claude-seen.json")).unwrap()).unwrap();
        assert_eq!(book["future"], serde_json::json!({"x": 1}));
        assert_eq!(book["paths"]["/a"], 5);
        assert!(book["paths"]["/b"].as_u64().is_some_and(|at| at > 5));
    }

    #[test]
    fn a_look_recorded_by_an_old_extension_window_counts() {
        let tmp = tempfile::tempdir().unwrap();
        let claude = tmp.path().join("claude");
        let registry = tmp.path().join("registry");
        let legacy = tmp.path().join("old-claude-seen.json");
        let project = "/Users/me/projects/paddock";
        let session_dir = claude.join(encode_project_path(project));

        fs::create_dir_all(&session_dir).unwrap();
        fs::create_dir_all(&registry).unwrap();
        fs::write(registry.join("claude-seen.json"), r#"{"since":0,"paths":{}}"#).unwrap();
        fs::write(
            session_dir.join("s.jsonl"),
            "{\"type\":\"assistant\",\"timestamp\":\"2026-09-24T17:33:19.947Z\",\"message\":{\"stop_reason\":\"end_turn\"}}\n",
        )
        .unwrap();
        // An old window looked after the turn ended; its book still says since=0 elsewhere.
        fs::write(&legacy, format!(r#"{{"since":0,"paths":{{"{project}":1790271299947}}}}"#)).unwrap();

        let mut watch = ClaudeWatch::new(claude.clone(), &registry);
        assert_eq!(watch.scan(&[project.to_string()]).waiting.len(), 1, "without the legacy book it waits");

        let mut watch = ClaudeWatch::new(claude, &registry).with_legacy_seen(vec![legacy, tmp.path().join("missing.json")]);
        assert!(watch.scan(&[project.to_string()]).waiting.is_empty());
        assert!(!fs::read_to_string(registry.join("claude-seen.json")).unwrap().contains("paddock"), "legacy looks are read, not copied");
    }

    #[test]
    fn tail_verdicts() {
        let finished = r#"{"type":"assistant","timestamp":"2026-09-24T17:33:19.947Z","cwd":"/p","message":{"stop_reason":"end_turn","content":[{"type":"text","text":"x"}]}}"#;
        let asking = r#"{"type":"assistant","timestamp":"2026-09-24T17:33:19.000Z","message":{"stop_reason":"tool_use","content":[{"type":"tool_use","name":"AskUserQuestion"}]}}"#;
        let working = r#"{"type":"assistant","message":{"stop_reason":"tool_use","content":[{"type":"tool_use","name":"Bash"}]}}"#;
        let sidechain = r#"{"type":"assistant","isSidechain":true,"message":{"stop_reason":"end_turn"}}"#;
        let noise = r#"{"type":"cost-state"}"#;

        let verdict = read_tail(&[finished, sidechain, noise]).unwrap();
        assert_eq!(verdict.turn, Some(Turn { kind: TurnKind::Finished, at: 1_790_271_199_947 }));
        assert_eq!(verdict.cwd.as_deref(), Some("/p"));
        assert_eq!(read_tail(&[asking]).unwrap().turn.unwrap().kind, TurnKind::Asking);
        assert_eq!(read_tail(&[finished, working]).unwrap().turn, None);
        assert_eq!(read_tail(&[noise]), None);
    }

    /// A turn Claude Code cut (Esc, or its input closed: Pitwall's quit closes a chat's) is over,
    /// with no `Stop` and no process left to call it idle: its log's last line says so by a field
    /// of its own (`interruptedByCancel`), never by its text. Read from the log alone, and over
    /// the hook's word that the turn was at work.
    #[test]
    fn a_turn_claude_code_cut_is_over_once_its_log_says_so() {
        use std::time::Duration;

        let tmp = tempfile::tempdir().unwrap();
        let claude = tmp.path().join("claude");
        let registry = tmp.path().join("registry");
        let events = registry.join("claude-events");
        let project = "/Users/me/projects/paddock";
        let session_dir = claude.join(encode_project_path(project));
        fs::create_dir_all(&session_dir).unwrap();
        fs::create_dir_all(&events).unwrap();
        fs::write(registry.join("claude-seen.json"), r#"{"since":0,"paths":{}}"#).unwrap();

        let now = now_ms();
        let iso = |ms: u64| chrono::DateTime::<chrono::Utc>::from_timestamp_millis(ms as i64).unwrap().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let prompt = format!(r#"{{"type":"user","timestamp":"{}","cwd":"{project}","message":{{"role":"user","content":[{{"type":"text","text":"go on"}}]}}}}"#, iso(now - 30_000));
        let tool = format!(r#"{{"type":"assistant","timestamp":"{}","message":{{"stop_reason":"tool_use","content":[{{"type":"tool_use","name":"Bash"}}]}}}}"#, iso(now - 20_000));
        let refused = format!(r#"{{"type":"user","timestamp":"{}","toolUseResult":"User rejected tool use","message":{{"role":"user","content":[{{"type":"tool_result","is_error":true,"content":"x"}}]}}}}"#, iso(now - 10_000));
        let cut = format!(r#"{{"type":"user","timestamp":"{}","interruptedByCancel":true,"message":{{"role":"user","content":[{{"type":"text","text":"[Request interrupted by user for tool use]"}}]}}}}"#, iso(now - 10_000));
        let at_work = format!("{prompt}\n{tool}\n");
        let was_cut = format!("{prompt}\n{tool}\n{refused}\n{cut}\n");

        // s1: no hook heard of it, its log decides. s2: the hook heard its prompt.
        fs::write(session_dir.join("s1.jsonl"), &at_work).unwrap();
        fs::write(session_dir.join("s2.jsonl"), &at_work).unwrap();
        let event = events.join("1.event");
        fs::write(&event, format!("event=UserPromptSubmit\nsession_id=s2\ncwd={project}\n")).unwrap();
        File::options().write(true).open(&event).unwrap().set_modified(SystemTime::now() - Duration::from_secs(30)).unwrap();

        let mut watch = ClaudeWatch::new(claude, &registry);
        let paths = vec![project.to_string()];
        let phases = |watch: &mut ClaudeWatch| {
            let result = watch.scan(&paths);
            ["s1", "s2"].map(|id| result.sessions.iter().find(|s| s.id == id).map(|s| s.phase))
        };
        assert_eq!(phases(&mut watch), [Some(SessionPhase::Working); 2], "at work");

        fs::write(session_dir.join("s1.jsonl"), &was_cut).unwrap();
        fs::write(session_dir.join("s2.jsonl"), &was_cut).unwrap();
        assert_eq!(phases(&mut watch), [Some(SessionPhase::Idle); 2], "cut: over, with no process to say so");

        // Still busy to Claude Code (subagents it left at work in the background): at work.
        watch.set_busy(HashSet::from(["s1".to_string(), "s2".to_string()]));
        assert_eq!(phases(&mut watch), [Some(SessionPhase::Working); 2]);
        watch.set_busy(HashSet::new());

        // A prompt sent after the cut began a turn of its own.
        let next = format!(r#"{{"type":"user","timestamp":"{}","message":{{"role":"user","content":[{{"type":"text","text":"again"}}]}}}}"#, iso(now - 1_000));
        fs::write(session_dir.join("s1.jsonl"), format!("{was_cut}{next}\n")).unwrap();
        fs::write(session_dir.join("s2.jsonl"), format!("{was_cut}{next}\n")).unwrap();
        let event = events.join("2.event");
        fs::write(&event, format!("event=UserPromptSubmit\nsession_id=s2\ncwd={project}\n")).unwrap();
        assert_eq!(phases(&mut watch), [Some(SessionPhase::Working); 2], "a new turn");
    }

    /// A permission dialog opened before Pitwall started (a tab a holder kept through a quit, an
    /// update's restart or a crash): the hook's event of it was read and deleted by the run before,
    /// and the log tells only of a tool under way. Claude Code's own `waiting` says what it waits
    /// on, as the hook would have; once the project was looked at since, it is at work, as the
    /// hook's is.
    #[test]
    fn a_dialog_opened_before_pitwall_started_waits_on_a_permission() {
        let tmp = tempfile::tempdir().unwrap();
        let claude = tmp.path().join("claude");
        let registry = tmp.path().join("registry");
        let project = "/Users/me/projects/paddock";
        let session_dir = claude.join(encode_project_path(project));
        fs::create_dir_all(&session_dir).unwrap();
        fs::create_dir_all(registry.join("claude-events")).unwrap();
        fs::write(registry.join("claude-seen.json"), r#"{"since":0,"paths":{}}"#).unwrap();

        let now = now_ms();
        let iso = |ms: u64| chrono::DateTime::<chrono::Utc>::from_timestamp_millis(ms as i64).unwrap().to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let prompt = format!(r#"{{"type":"user","timestamp":"{}","cwd":"{project}","message":{{"role":"user","content":[{{"type":"text","text":"go on"}}]}}}}"#, iso(now - 30_000));
        let tool = format!(r#"{{"type":"assistant","timestamp":"{}","message":{{"stop_reason":"tool_use","content":[{{"type":"tool_use","name":"Bash"}}]}}}}"#, iso(now - 20_000));
        fs::write(session_dir.join("s1.jsonl"), format!("{prompt}\n{tool}\n")).unwrap();

        let mut watch = ClaudeWatch::new(claude, &registry);
        let paths = vec![project.to_string()];
        let state = |watch: &mut ClaudeWatch| {
            let result = watch.scan(&paths);
            let session = result.sessions.iter().find(|s| s.id == "s1").map(|s| (s.phase, s.turn));
            (session, result.waiting.get(project).copied(), result.working.contains(project))
        };
        assert_eq!(state(&mut watch), (Some((SessionPhase::Working, None)), None, true), "a tool under way");

        let asked = now - 15_000;
        watch.set_waiting(HashMap::from([("s1".to_string(), asked)]));
        let permission = Turn { kind: TurnKind::Permission, at: asked };
        assert_eq!(state(&mut watch), (Some((SessionPhase::Waiting, Some(permission))), Some(permission), false), "the dialog waits on you");

        // Looked at since the dialog opened: at work, as a dialog the hook told of.
        fs::write(registry.join("claude-seen.json"), format!(r#"{{"since":0,"paths":{{"{project}":{}}}}}"#, now - 5_000)).unwrap();
        assert_eq!(state(&mut watch).0, Some((SessionPhase::Working, None)));

        // Answered: Claude Code calls it busy again.
        fs::write(registry.join("claude-seen.json"), r#"{"since":0,"paths":{}}"#).unwrap();
        watch.set_waiting(HashMap::new());
        assert_eq!(state(&mut watch).0, Some((SessionPhase::Working, None)));
    }

    /// A session's details are the one place message text is read: only what Claude last said,
    /// never the user's words, Claude's thinking, a tool's input or a sub-agent's lines.
    #[test]
    fn the_last_message_is_only_what_claude_said() {
        let prompt = r#"{"type":"user","message":{"role":"user","content":"my secret prompt"}}"#;
        let earlier = r#"{"type":"assistant","message":{"content":[{"type":"text","text":"Looking into it."}]}}"#;
        let tool = r#"{"type":"assistant","message":{"stop_reason":"tool_use","content":[{"type":"thinking","thinking":"private thought"},{"type":"tool_use","name":"Bash","input":{"command":"cat .env"}}]}}"#;
        let result = r#"{"type":"user","message":{"role":"user","content":[{"type":"tool_result","content":"\"type\":\"assistant\" TOKEN=abc"}]}}"#;
        let answer = r#"{"type":"assistant","message":{"stop_reason":"end_turn","content":[{"type":"thinking","thinking":"private thought"},{"type":"text","text":" Moved the port check. "},{"type":"text","text":"Tests pass."}]}}"#;
        let sidechain = r#"{"type":"assistant","isSidechain":true,"message":{"content":[{"type":"text","text":"sub-agent report"}]}}"#;
        let meta = r#"{"type":"assistant","isMeta":true,"message":{"content":[{"type":"text","text":"meta line"}]}}"#;

        assert_eq!(read_last_message(&[prompt, earlier, tool, result, answer, sidechain, meta]).as_deref(), Some("Moved the port check.\n\nTests pass."));
        // Still at work: the last thing said, nothing of the tool call after it.
        assert_eq!(read_last_message(&[prompt, earlier, tool, result]).as_deref(), Some("Looking into it."));
        assert_eq!(read_last_message(&[prompt, tool, result, sidechain, meta]), None);
    }

    #[test]
    fn hook_events_drive_the_session_and_a_running_subagent_never_answers_a_prompt() {
        use std::time::Duration;

        let tmp = tempfile::tempdir().unwrap();
        let claude = tmp.path().join("claude");
        let registry = tmp.path().join("registry");
        let events = registry.join("claude-events");
        let project = "/Users/me/projects/paddock";
        let session_dir = claude.join(encode_project_path(project));
        let transcript = session_dir.join("s1.jsonl");
        let base = SystemTime::now() - Duration::from_secs(60);
        let at = |seconds: u64| base + Duration::from_secs(seconds);

        fs::create_dir_all(&session_dir).unwrap();
        fs::create_dir_all(&events).unwrap();
        fs::write(registry.join("claude-seen.json"), r#"{"since":0,"paths":{}}"#).unwrap();
        // Its log, last written before all of this, ends with an older finished turn.
        fs::write(&transcript, "{\"type\":\"assistant\",\"timestamp\":\"2026-09-24T17:33:19.947Z\",\"message\":{\"stop_reason\":\"end_turn\"}}\n").unwrap();
        File::options().write(true).open(&transcript).unwrap().set_modified(base - Duration::from_secs(60)).unwrap();

        let mut watch = ClaudeWatch::new(claude, &registry);
        let paths = vec![project.to_string()];
        let common = format!("session_id=s1\ncwd={project}/app\ntranscript_path={}\n", transcript.display());
        let mut step = |name: &str, seconds: u64, lines: String| {
            let file = events.join(format!("{name}.event"));
            fs::write(&file, lines).unwrap();
            File::options().write(true).open(&file).unwrap().set_modified(at(seconds)).unwrap();
            let result = watch.scan(&paths);
            let session = result.sessions.iter().find(|s| s.id == "s1").expect("the session is listed");
            (session.phase, session.turn.map(|turn| turn.kind), result)
        };

        let (phase, _, result) = step("1", 0, format!("event=UserPromptSubmit\n{common}"));
        assert_eq!(phase, SessionPhase::Working);
        assert!(result.working.contains(project) && result.waiting.is_empty());

        // A subagent runs tools; a prompt opens (reported 6 s later) for another thread.
        step("2", 3, "event=PostToolUse\nsession_id=s1\nagent_id=a1\n".into());
        let (phase, kind, result) = step("3", 8, format!("event=Notification\nnotification_type=permission_prompt\n{common}"));
        assert_eq!((phase, kind), (SessionPhase::Waiting, Some(TurnKind::Permission)));
        assert_eq!(result.waiting[project].kind, TurnKind::Permission);
        assert!(!result.working.contains(project));

        let (_, kind, _) = step("4", 9, "event=PostToolUse\nsession_id=s1\nagent_id=a1\n".into());
        assert_eq!(kind, Some(TurnKind::Permission), "the subagent that kept running didn't answer it");

        let (phase, kind, _) = step("5", 12, "event=PostToolUse\nsession_id=s1\n".into());
        assert_eq!((phase, kind), (SessionPhase::Working, None), "the waiting thread's tool ran: answered");

        let (_, kind, _) = step("6", 14, format!("event=PreToolUse\n{common}"));
        assert_eq!(kind, Some(TurnKind::Asking));
        let (phase, _, _) = step("7", 16, "event=PostToolUse\nsession_id=s1\n".into());
        assert_eq!(phase, SessionPhase::Working);

        let (phase, _, result) = step("8", 20, format!("event=Stop\n{common}"));
        assert_eq!(phase, SessionPhase::Waiting);
        assert_eq!(result.waiting[project], Turn { kind: TurnKind::Finished, at: system_ms(at(20)) });

        let (phase, _, result) = step("9", 25, "event=SessionEnd\nsession_id=s1\n".into());
        assert_eq!(phase, SessionPhase::Idle, "gone, and its older turn in the log doesn't come back");
        assert!(result.waiting.is_empty() && result.working.is_empty());
        assert_eq!(fs::read_dir(&events).unwrap().count(), 0, "applied events are deleted");
    }

    /// The sandbox's offer (`sandbox.filesystem.ask`, Claude Code 2.1.354 on), as seen live: 7 s
    /// after the turn's `Stop` a `permission_prompt` comes while Claude Code calls the session idle
    /// and its input stays open. Read as a dialog it waited until the next prompt, and no message
    /// could be sent. A background subagent's dialog after the `Stop` (`waiting`) still waits.
    #[test]
    fn an_offer_after_the_turn_leaves_it_finished() {
        let tmp = tempfile::tempdir().unwrap();
        let registry = tmp.path().join("registry");
        let events = registry.join("claude-events");
        let project = "/Users/me/projects/paddock";
        fs::create_dir_all(&events).unwrap();
        fs::write(registry.join("claude-seen.json"), r#"{"since":0,"paths":{}}"#).unwrap();
        let base = SystemTime::now() - std::time::Duration::from_secs(60);
        let at = |seconds: u64| base + std::time::Duration::from_secs(seconds);
        for idle in [true, false] {
            let mut watch = ClaudeWatch::new(tmp.path().join("claude"), &registry);
            let paths = vec![project.to_string()];
            let mut last = None;
            for (seconds, event) in [(1, "event=UserPromptSubmit"), (20, "event=Stop"), (27, "event=Notification\nnotification_type=permission_prompt")] {
                if seconds == 20 && idle {
                    watch.set_idle(HashMap::from([("s1".to_string(), system_ms(at(20)))]));
                }
                let file = events.join(format!("{seconds}.event"));
                fs::write(&file, format!("{event}\nsession_id=s1\ncwd={project}\n")).unwrap();
                File::options().write(true).open(&file).unwrap().set_modified(at(seconds)).unwrap();
                last = watch.scan(&paths).sessions.into_iter().find(|session| session.id == "s1").and_then(|session| session.turn);
            }
            let kind = if idle { TurnKind::Finished } else { TurnKind::Permission };
            assert_eq!(last.map(|turn| turn.kind), Some(kind), "idle: {idle}");
            if idle {
                assert_eq!(last.map(|turn| turn.at), Some(system_ms(at(20))));
            }
        }
    }

    /// A permission dialog waits from the moment it opens, with its tool's name; only the
    /// asking thread's tool call answers it, and the late `Notification` for it changes nothing.
    #[test]
    fn a_permission_request_waits_at_once_until_its_tool_runs() {
        use std::time::Duration;

        let tmp = tempfile::tempdir().unwrap();
        let claude = tmp.path().join("claude");
        let registry = tmp.path().join("registry");
        let events = registry.join("claude-events");
        let project = "/Users/me/projects/paddock";
        let transcript = claude.join(encode_project_path(project)).join("s1.jsonl");
        let base = SystemTime::now() - Duration::from_secs(60);
        let at = |seconds: u64| base + Duration::from_secs(seconds);

        fs::create_dir_all(transcript.parent().unwrap()).unwrap();
        fs::create_dir_all(&events).unwrap();
        fs::write(registry.join("claude-seen.json"), r#"{"since":0,"paths":{}}"#).unwrap();
        fs::write(&transcript, "{}\n").unwrap();
        File::options().write(true).open(&transcript).unwrap().set_modified(base).unwrap();

        let mut watch = ClaudeWatch::new(claude, &registry);
        let paths = vec![project.to_string()];
        let common = format!("session_id=s1\ncwd={project}\ntranscript_path={}\n", transcript.display());
        let mut step = |name: &str, seconds: u64, lines: String| {
            let file = events.join(format!("{name}.event"));
            fs::write(&file, lines).unwrap();
            File::options().write(true).open(&file).unwrap().set_modified(at(seconds)).unwrap();
            let result = watch.scan(&paths);
            result.sessions.into_iter().find(|s| s.id == "s1").expect("the session is listed")
        };

        let session = step("1", 1, format!("event=UserPromptSubmit\n{common}"));
        assert_eq!((session.phase, session.since), (SessionPhase::Working, Some(system_ms(at(1)))));

        let session = step("2", 5, format!("event=PermissionRequest\ntool_name=Bash\n{common}"));
        assert_eq!(session.phase, SessionPhase::Waiting);
        assert_eq!(session.turn, Some(Turn { kind: TurnKind::Permission, at: system_ms(at(5)) }), "no 6 s wait for the notification");
        assert_eq!(session.tool.as_deref(), Some("Bash"));

        // A subagent's tool call, and another tool of the same message, ran beside the dialog;
        // the notification comes 6 s on.
        let session = step("3", 7, "event=PostToolUse\nsession_id=s1\nagent_id=a1\ntool_name=Bash\n".into());
        assert_eq!((session.phase, session.tool.as_deref()), (SessionPhase::Waiting, Some("Bash")));
        let session = step("3b", 8, "event=PostToolUse\nsession_id=s1\ntool_name=Read\n".into());
        assert_eq!((session.phase, session.tool.as_deref()), (SessionPhase::Waiting, Some("Bash")));
        let session = step("4", 11, format!("event=Notification\nnotification_type=permission_prompt\n{common}"));
        assert_eq!(session.turn.map(|turn| turn.at), Some(system_ms(at(5))), "still waiting since the dialog opened");
        assert_eq!(session.tool.as_deref(), Some("Bash"));
        assert_eq!(session.subagents, 1);

        // Allowed: the tool ran.
        let session = step("5", 14, "event=PostToolUse\nsession_id=s1\ntool_name=Bash\n".into());
        assert_eq!((session.phase, session.turn, session.tool), (SessionPhase::Working, None, None));

        let session = step("6", 20, format!("event=Stop\n{common}"));
        assert_eq!(session.turn, Some(Turn { kind: TurnKind::Finished, at: system_ms(at(20)) }));
        assert_eq!((session.tool, session.subagents), (None, 0));

        // A name that isn't a tool's never gets through.
        let session = step("7", 25, format!("event=PermissionRequest\ntool_name=rm -rf /\n{common}"));
        assert_eq!((session.turn.map(|turn| turn.kind), session.tool), (Some(TurnKind::Permission), None));
    }

    /// Claude Code shows a permission dialog as `waiting`. A `PermissionRequest` while it calls
    /// the session busy opened none: the call was turned down unasked (`claude -p`, a lap in the
    /// background, `permissions.denyInsteadOfPrompting`; seen on Claude Code 2.1.322) and the turn
    /// goes on, so nothing waits and nothing is told. A dialog read while Claude Code was still
    /// written busy waits from when it opened, once Claude Code says so.
    #[test]
    fn a_permission_turned_down_unasked_is_no_wait() {
        use std::time::Duration;

        let tmp = tempfile::tempdir().unwrap();
        let claude = tmp.path().join("claude");
        let registry = tmp.path().join("registry");
        let events = registry.join("claude-events");
        let project = "/Users/me/projects/paddock";
        let transcript = claude.join(encode_project_path(project)).join("s1.jsonl");
        let base = SystemTime::now() - Duration::from_secs(60);
        let at = |seconds: u64| base + Duration::from_secs(seconds);

        fs::create_dir_all(transcript.parent().unwrap()).unwrap();
        fs::create_dir_all(&events).unwrap();
        fs::write(registry.join("claude-seen.json"), r#"{"since":0,"paths":{}}"#).unwrap();
        fs::write(&transcript, "{}\n").unwrap();
        File::options().write(true).open(&transcript).unwrap().set_modified(base).unwrap();

        let mut watch = ClaudeWatch::new(claude, &registry);
        let paths = vec![project.to_string()];
        let common = format!("session_id=s1\ncwd={project}\ntranscript_path={}\n", transcript.display());
        // Claude Code's own word: busy, else (`waiting`, `idle`) not.
        let mut step = |name: &str, seconds: u64, lines: Option<String>, busy: bool| {
            watch.set_busy(if busy { HashSet::from(["s1".to_string()]) } else { HashSet::new() });
            if let Some(lines) = lines {
                let file = events.join(format!("{name}.event"));
                fs::write(&file, lines).unwrap();
                File::options().write(true).open(&file).unwrap().set_modified(at(seconds)).unwrap();
            }
            let result = watch.scan(&paths);
            let waiting = result.waiting.contains_key(project);
            (result.sessions.into_iter().find(|s| s.id == "s1").expect("the session is listed"), waiting)
        };

        step("1", 1, Some(format!("event=UserPromptSubmit\n{common}")), true);
        let (session, waiting) = step("2", 5, Some(format!("event=PermissionRequest\ntool_name=Bash\n{common}")), true);
        assert_eq!((session.phase, session.turn, waiting), (SessionPhase::Working, None, false), "no dialog opened");
        let (session, waiting) = step("3", 7, Some("event=PostToolUse\nsession_id=s1\ntool_name=Read\n".into()), true);
        assert_eq!((session.phase, session.turn, waiting), (SessionPhase::Working, None, false), "the turn goes on");
        let (session, _) = step("4", 9, Some(format!("event=Stop\n{common}")), false);
        assert_eq!(session.turn, Some(Turn { kind: TurnKind::Finished, at: system_ms(at(9)) }));

        // A real dialog, its hook read before Claude Code's `waiting`.
        step("5", 12, Some(format!("event=UserPromptSubmit\n{common}")), true);
        let (session, _) = step("6", 15, Some(format!("event=PermissionRequest\ntool_name=Bash\n{common}")), true);
        assert_eq!(session.phase, SessionPhase::Working);
        let (session, waiting) = step("7", 15, None, false);
        assert_eq!((session.phase, session.turn, waiting), (SessionPhase::Waiting, Some(Turn { kind: TurnKind::Permission, at: system_ms(at(15)) }), true));
        assert_eq!(session.tool.as_deref(), Some("Bash"));
    }

    #[test]
    fn a_finished_turn_shows_until_marked_seen() {
        let tmp = tempfile::tempdir().unwrap();
        let claude = tmp.path().join("claude");
        let registry = tmp.path().join("registry");
        let project = "/Users/me/projects/paddock";
        let session_dir = claude.join(encode_project_path(project));

        fs::create_dir_all(&session_dir).unwrap();
        fs::create_dir_all(&registry).unwrap();
        fs::write(registry.join("claude-seen.json"), r#"{"since":0,"paths":{}}"#).unwrap();
        fs::write(
            session_dir.join("s.jsonl"),
            "{\"type\":\"assistant\",\"timestamp\":\"2026-09-24T17:33:19.947Z\",\"message\":{\"stop_reason\":\"end_turn\"}}\n",
        )
        .unwrap();

        let mut watch = ClaudeWatch::new(claude, &registry);
        let paths = vec![project.to_string(), "/Users/me/projects/paddock-docs".to_string()];

        let pending = watch.scan(&paths).waiting;
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[project].kind, TurnKind::Finished);

        watch.mark_seen(project, None);
        assert!(watch.scan(&paths).waiting.is_empty());
    }
}
