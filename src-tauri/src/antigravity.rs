//! Antigravity's CLI (`agy`) beside Claude and Codex: where each of its conversations stands, from
//! Pitwall's hook alone (`antigravity_hooks.rs`: `SessionStart`, `PreInvocation`, `Stop`), what its
//! tab's OSC 7501 says of a dialog (`set_wait`, the hook has no event for one), and of a conversation
//! at work with no word since, its transcript's last line (`status` `CANCELED`: the user's Esc, which
//! brings no `Stop`). Of a transcript only a line's `source`, `type`, `status` and `created_at` are
//! read, and of the agent's own last message (`last_message`) its `content`, when asked; nothing of
//! it is kept. Its conversations database, sign-in and settings are never opened.
//!
//! A conversation is the root's (`conversationId` == `rootConversationId`): a subagent's events keep
//! its root's turn alive and count as its helpers, never a session of their own.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use serde::Deserialize;

use crate::agent::{Agent, AgentWatch};
use crate::claude::{owner, parse_iso_ms, LimitCut, read_seen_books, system_ms, Background, ScanResult, SeenBook, SessionPhase, SessionState, Turn, TurnKind, EVENT_MAX_AGE_MS, WORKING_WINDOW_MS};
use crate::registry::now_ms;

/// How much of a transcript's end is read for its last lines.
const TAIL_BYTES: u64 = 256 * 1024;

/// One event of the hook, as its file holds it.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct HookEvent {
    event: String,
    conversation: String,
    root: String,
    cwd: Option<String>,
    /// `Stop`: no work left running (`fullyIdle`).
    fully_idle: Option<bool>,
    ppid: Option<u32>,
    at: u64,
}

impl HookEvent {
    fn parse(text: &str, at: u64) -> Option<Self> {
        let mut event = HookEvent { at, ..HookEvent::default() };
        for line in text.lines() {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            match key {
                "event" if value.chars().all(|c| c.is_ascii_alphabetic()) => event.event = value.to_string(),
                "conversationId" if crate::start::is_uuid(value) => event.conversation = value.to_string(),
                "rootConversationId" if crate::start::is_uuid(value) => event.root = value.to_string(),
                "cwd" if !value.is_empty() => event.cwd = Some(value.to_string()),
                "fullyIdle" => event.fully_idle = value.parse().ok(),
                "ppid" => event.ppid = value.parse().ok().filter(|pid| *pid > 1),
                _ => {}
            }
        }
        if event.root.is_empty() {
            event.root = event.conversation.clone();
        }
        (!event.event.is_empty() && !event.conversation.is_empty()).then_some(event)
    }
}

/// The hook's event files in `dir`, in the order they were written, deleted as they are read; one
/// older than a day is deleted unread.
fn read_events(dir: &Path) -> Vec<HookEvent> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let now = now_ms();
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "event"))
        .filter_map(|entry| Some((entry.metadata().ok()?.modified().ok()?, entry.path())))
        .collect();
    files.sort();
    let mut events = Vec::new();
    for (modified, file) in files {
        let at = system_ms(modified);
        let raw = if now.saturating_sub(at) >= EVENT_MAX_AGE_MS { String::new() } else { fs::read_to_string(&file).unwrap_or_default() };
        let _ = fs::remove_file(&file);
        events.extend(HookEvent::parse(&raw, at));
    }
    events
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// Started, or over with nothing to tell (an Esc, its process gone).
    Idle,
    Working,
    /// Its turn ended; `background`: work it left runs on (`fullyIdle` false).
    Finished { background: bool },
    /// The user pressed Esc: over, with nothing to tell.
    Cut,
}

#[derive(Debug, Clone)]
struct Conv {
    cwd: Option<String>,
    ppid: Option<u32>,
    phase: Phase,
    /// When the phase began.
    since: u64,
    /// The latest event of it or of its subagents.
    last: u64,
    started: Option<u64>,
    /// Subagents heard of in this turn, and those not stopped yet.
    helpers: HashSet<String>,
    helping: HashSet<String>,
    /// A dialog its tab's 7501 shows now (`set_wait`): its kind, since when.
    wait: Option<(TurnKind, u64)>,
    /// The transcript's modification time when its end was last looked at.
    looked: u64,
}

impl Conv {
    fn new(at: u64) -> Self {
        Conv { cwd: None, ppid: None, phase: Phase::Idle, since: at, last: at, started: None, helpers: HashSet::new(), helping: HashSet::new(), wait: None, looked: 0 }
    }
}

/// A conversation the hook told of, for telling whether its process runs (`Core::antigravity_running`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tied {
    pub id: String,
    /// The hook's parent: the tab's own `agy`.
    pub ppid: u32,
    pub cwd: Option<String>,
    pub started: Option<u64>,
}

/// Where the hook's latest word leaves a conversation (`AntigravityWatch::hook_word`).
pub use crate::codex::HookWord;

pub struct AntigravityWatch {
    /// The CLI's folder (`~/.gemini/antigravity-cli`).
    home: PathBuf,
    events_dir: PathBuf,
    seen_file: PathBuf,
    legacy_seen: Vec<PathBuf>,
    /// The listed projects, each beside its folder as the file system names it (`agy` gives a
    /// conversation's folder resolved: `/private/tmp/…` for `/tmp/…`).
    listed: Vec<String>,
    real: Vec<(String, String)>,
    alone: Option<String>,
    on: bool,
    convs: HashMap<String, Conv>,
    running: Option<HashSet<String>>,
    moved: bool,
    ready: bool,
}

impl AntigravityWatch {
    pub fn new(home: PathBuf, registry_dir: &Path) -> Self {
        Self {
            home,
            events_dir: registry_dir.join("antigravity-events"),
            seen_file: registry_dir.join("claude-seen.json"),
            legacy_seen: Vec::new(),
            listed: Vec::new(),
            real: Vec::new(),
            alone: None,
            on: false,
            convs: HashMap::new(),
            running: None,
            moved: false,
            ready: false,
        }
    }

    pub fn events_dir(&self) -> &Path {
        &self.events_dir
    }

    /// Followed or not (Antigravity on): off, everything read of it is forgotten.
    pub fn set_on(&mut self, on: bool) {
        if !on {
            self.convs.clear();
            self.running = None;
            self.ready = false;
        }
        self.on = on;
    }

    pub fn set_legacy_seen(&mut self, files: Vec<PathBuf>) {
        self.legacy_seen = files;
    }

    pub fn set_running(&mut self, running: Option<HashSet<String>>) {
        self.running = running;
    }

    pub fn take_moved(&mut self) -> bool {
        std::mem::take(&mut self.moved)
    }

    fn book(&self) -> SeenBook {
        read_seen_books(&self.seen_file, &self.legacy_seen).unwrap_or_else(|| SeenBook { since: now_ms(), paths: HashMap::new() })
    }

    /// The transcript of conversation `id`, by its place under the CLI's folder alone.
    pub fn transcript(&self, id: &str) -> Option<PathBuf> {
        crate::start::is_uuid(id).then(|| self.home.join("brain").join(id).join(".system_generated").join("logs").join("transcript_full.jsonl"))
    }

    /// Takes events in; the projects where a turn just ended.
    pub fn apply_events(&mut self, events: Vec<HookEvent>) -> Vec<String> {
        let mut ended = Vec::new();
        for event in events {
            if event.conversation != event.root {
                // A subagent's: its root's turn lives on, and it counts among its helpers.
                let root = self.convs.entry(event.root.clone()).or_insert_with(|| Conv::new(event.at));
                root.last = root.last.max(event.at);
                match event.event.as_str() {
                    "Stop" => {
                        root.helping.remove(&event.conversation);
                    }
                    _ => {
                        root.helping.insert(event.conversation.clone());
                        root.helpers.insert(event.conversation.clone());
                    }
                }
                continue;
            }
            if event.event == "SessionStart" {
                // A `/clear`: what the same `agy` held before is over.
                if let Some(ppid) = event.ppid {
                    for (_, conv) in self.convs.iter_mut().filter(|(id, conv)| **id != event.conversation && conv.ppid == Some(ppid)) {
                        conv.phase = Phase::Idle;
                        conv.ppid = None;
                    }
                }
                self.moved = true;
            }
            let fresh = !self.convs.contains_key(&event.conversation);
            let conv = self.convs.entry(event.conversation.clone()).or_insert_with(|| Conv::new(event.at));
            if fresh || conv.ppid != event.ppid {
                self.moved = true;
            }
            if event.cwd.is_some() {
                conv.cwd = event.cwd.clone();
            }
            if event.ppid.is_some() {
                conv.ppid = event.ppid;
            }
            if event.event == "SessionStart" || conv.started.is_none() {
                conv.started = Some(conv.started.unwrap_or(event.at).min(event.at));
            }
            conv.last = conv.last.max(event.at);
            let next = match event.event.as_str() {
                "PreInvocation" => Phase::Working,
                "Stop" => Phase::Finished { background: event.fully_idle == Some(false) },
                "SessionStart" => conv.phase,
                _ => continue,
            };
            // A turn's end after work left in the background is no new turn: the one that ended is.
            let same = matches!((conv.phase, next), (Phase::Working, Phase::Working) | (Phase::Finished { .. }, Phase::Finished { .. }));
            if !same {
                if next == Phase::Working && conv.phase != Phase::Working {
                    conv.helpers.clear();
                }
                conv.since = event.at;
            }
            if matches!(next, Phase::Finished { .. }) && conv.phase == Phase::Working {
                let cwd = conv.cwd.clone();
                if let Some(path) = cwd.and_then(|cwd| self.project_of(&cwd)) {
                    ended.push(path);
                }
            }
            let conv = self.convs.get_mut(&event.conversation).expect("just put in");
            conv.phase = next;
            conv.wait = None;
        }
        ended
    }

    /// What tab's 7501 says of conversation `id`'s dialog: `Some(kind)` while one shows, `None`
    /// once it went. True when that changed anything.
    pub fn set_wait(&mut self, id: &str, wait: Option<TurnKind>, at: u64) -> bool {
        let Some(conv) = self.convs.get_mut(id) else {
            return false;
        };
        let now = wait.map(|kind| (kind, conv.wait.filter(|(was, _)| *was == kind).map_or(at, |(_, since)| since)));
        if conv.wait == now {
            return false;
        }
        conv.wait = now;
        true
    }

    /// The user's Esc, as its tab's 7501 said it (`idle` mid-turn): over, quietly.
    pub fn set_cut(&mut self, id: &str, at: u64) -> bool {
        match self.convs.get_mut(id) {
            Some(conv) if conv.phase == Phase::Working || conv.wait.is_some() => {
                conv.phase = Phase::Cut;
                conv.since = at;
                conv.wait = None;
                conv.helping.clear();
                true
            }
            _ => false,
        }
    }

    /// The listed project holding `cwd`, as Pitwall lists it.
    fn project_of(&self, cwd: &str) -> Option<String> {
        if let Some(path) = owner(&self.listed, self.alone.as_deref(), cwd) {
            return Some(path.clone());
        }
        let reals: Vec<String> = self.real.iter().map(|(real, _)| real.clone()).collect();
        let alone = self.alone.as_deref().and_then(|alone| self.real.iter().find(|(_, listed)| listed == alone)).map(|(real, _)| real.as_str());
        let real = owner(&reals, alone, cwd)?;
        self.real.iter().find(|(have, _)| have == real).map(|(_, listed)| listed.clone())
    }

    /// The conversations the hook tied to a process.
    pub fn tied(&self) -> Vec<Tied> {
        self.convs.iter().filter_map(|(id, conv)| Some(Tied { id: id.clone(), ppid: conv.ppid?, cwd: conv.cwd.clone(), started: conv.started })).collect()
    }

    /// Where the hook's latest word leaves conversation `id`.
    pub fn hook_word(&self, id: &str) -> Option<HookWord> {
        let conv = self.convs.get(id)?;
        if conv.wait.is_some() {
            return Some(HookWord::Dialog);
        }
        Some(match conv.phase {
            Phase::Working => HookWord::Working(conv.since),
            Phase::Finished { background: true } => HookWord::Working(conv.since),
            _ if !conv.helping.is_empty() => HookWord::Working(conv.since),
            _ => HookWord::Idle,
        })
    }

    /// Whether the hook told of conversation `id`.
    pub fn knows(&self, id: &str) -> bool {
        self.convs.contains_key(id)
    }

    /// A conversation at work with no word since: its transcript's last line says whether the user
    /// cut it short (`CANCELED`, which brings no `Stop`). Read only when the file changed.
    fn look_for_cuts(&mut self) {
        let ids: Vec<String> = self.convs.iter().filter(|(_, conv)| conv.phase == Phase::Working).map(|(id, _)| id.clone()).collect();
        for id in ids {
            let Some(file) = self.transcript(&id) else {
                continue;
            };
            let Some(modified) = fs::metadata(&file).and_then(|meta| meta.modified()).ok().map(system_ms) else {
                continue;
            };
            let conv = self.convs.get_mut(&id).expect("listed");
            if modified <= conv.looked {
                continue;
            }
            conv.looked = modified;
            let Some(line) = last_lines(&file).into_iter().rev().find_map(|line| serde_json::from_str::<Step>(&line).ok()) else {
                continue;
            };
            let at = line.created_at.as_deref().and_then(parse_iso_ms).unwrap_or(0);
            if line.status.as_deref() == Some("CANCELED") && at + 1_000 >= conv.since {
                conv.phase = Phase::Cut;
                conv.since = modified.max(conv.since);
                conv.wait = None;
                conv.helping.clear();
            }
        }
    }
}

/// Of a transcript's line, only what tells where it stands.
#[derive(Debug, Deserialize)]
struct Step {
    source: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    status: Option<String>,
    created_at: Option<String>,
    /// Of an `ERROR_MESSAGE` line: the answer's number.
    #[serde(default)]
    error_code: Option<serde_json::Value>,
}

/// A line of the agent's own message, its words alone.
#[derive(Debug, Deserialize)]
struct Said {
    content: Option<String>,
}

/// The whole lines of the last `TAIL_BYTES` of `file`.
fn last_lines(file: &Path) -> Vec<String> {
    // A plain file alone: a link at its place is never followed.
    if !fs::symlink_metadata(file).is_ok_and(|meta| meta.file_type().is_file()) {
        return Vec::new();
    }
    // Nor one put there meanwhile: the open itself follows none.
    #[cfg(unix)]
    let opened = {
        use std::os::unix::fs::OpenOptionsExt;
        fs::OpenOptions::new().read(true).custom_flags(libc::O_NOFOLLOW).open(file)
    };
    #[cfg(not(unix))]
    let opened = fs::File::open(file);
    let Ok(mut handle) = opened else {
        return Vec::new();
    };
    if !handle.metadata().is_ok_and(|meta| meta.is_file()) {
        return Vec::new();
    }
    let size = handle.metadata().map_or(0, |meta| meta.len());
    let from = size.saturating_sub(TAIL_BYTES);
    if handle.seek(SeekFrom::Start(from)).is_err() {
        return Vec::new();
    }
    let mut bytes = Vec::new();
    if handle.take(TAIL_BYTES).read_to_end(&mut bytes).is_err() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&bytes);
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    if from > 0 && !lines.is_empty() {
        lines.remove(0);
    }
    lines
}

/// What the agent last said in the transcript at `file`: the newest line of its own planner with
/// words (`source` `MODEL`, `type` `PLANNER_RESPONSE`), never the user's or a tool's.
pub fn message_in(file: &Path) -> Option<String> {
    last_lines(file).into_iter().rev().find_map(|line| {
        let step: Step = serde_json::from_str(&line).ok()?;
        if step.source.as_deref() != Some("MODEL") || step.kind.as_deref() != Some("PLANNER_RESPONSE") {
            return None;
        }
        serde_json::from_str::<Said>(&line).ok()?.content.filter(|words| !words.trim().is_empty())
    })
}

/// Whether the transcript at `file` ends with the usage limit's refusal (`ERROR_MESSAGE`, 429), by
/// the line's fields alone. `agy` writes no refill time there.
pub fn limit_cut(file: &Path) -> Option<LimitCut> {
    let step = last_lines(file).into_iter().rev().find_map(|line| serde_json::from_str::<Step>(&line).ok())?;
    let refused = step.error_code.as_ref().is_some_and(|code| code.as_u64() == Some(429) || code.as_str() == Some("429"));
    (step.source.as_deref() == Some("SYSTEM") && step.kind.as_deref() == Some("ERROR_MESSAGE") && refused)
        .then(|| LimitCut { at: step.created_at.as_deref().and_then(parse_iso_ms).unwrap_or(0), resets: None, own: false })
}

/// What the user last asked in the transcript at `file`: the newest line they wrote themselves
/// (`USER_EXPLICIT`, `USER_INPUT`), the words inside `agy`'s own marks alone.
pub fn request_in(file: &Path) -> Option<String> {
    last_lines(file).into_iter().rev().find_map(|line| {
        let step: Step = serde_json::from_str(&line).ok()?;
        if step.source.as_deref() != Some("USER_EXPLICIT") || step.kind.as_deref() != Some("USER_INPUT") {
            return None;
        }
        let content = serde_json::from_str::<Said>(&line).ok()?.content?;
        let asked = match content.split_once("<USER_REQUEST>") {
            Some((_, rest)) => rest.split_once("</USER_REQUEST>").map_or(rest, |(asked, _)| asked),
            None => &content,
        };
        Some(asked.trim().to_string()).filter(|asked| !asked.is_empty())
    })
}

impl AgentWatch for AntigravityWatch {
    fn agent(&self) -> Agent {
        Agent::Antigravity
    }

    fn set_listed(&mut self, paths: &[String]) -> bool {
        if self.listed == paths {
            return false;
        }
        self.listed = paths.to_vec();
        self.real = paths
            .iter()
            .filter_map(|path| Some((fs::canonicalize(path).ok()?.to_string_lossy().into_owned(), path.clone())))
            .filter(|(real, path)| real != path)
            .collect();
        true
    }

    fn set_alone(&mut self, folder: Option<&str>) -> bool {
        if self.alone.as_deref() == folder {
            return false;
        }
        self.alone = folder.map(str::to_string);
        true
    }

    fn rescan(&mut self) {
        if self.on {
            let events = read_events(&self.events_dir);
            self.apply_events(events);
            self.ready = true;
        }
    }

    fn ready(&self) -> bool {
        self.ready
    }

    fn evaluate(&mut self) -> ScanResult {
        if !self.on {
            return ScanResult::default();
        }
        self.look_for_cuts();
        let book = self.book();
        let now = now_ms();
        let recent = now.saturating_sub(WORKING_WINDOW_MS);
        // One idle for a day whose `agy` still runs (or can't be told) stays tied to it, as Codex's do.
        let running = &self.running;
        self.convs.retain(|id, conv| {
            now.saturating_sub(conv.last) < EVENT_MAX_AGE_MS || (conv.ppid.is_some() && running.as_ref().is_none_or(|running| running.contains(id)))
        });

        let mut by_project: HashMap<String, Vec<SessionState>> = HashMap::new();
        let mut others = Vec::new();
        let mut ids: Vec<&String> = self.convs.keys().collect();
        ids.sort();
        for id in ids {
            let conv = &self.convs[id];
            let Some(cwd) = conv.cwd.clone() else {
                continue;
            };
            let path = self.project_of(&cwd);
            let baseline = book.seen(path.as_deref().unwrap_or(&cwd)).unwrap_or(book.since);
            let gone = conv.ppid.is_some() && self.running.as_ref().is_some_and(|running| !running.contains(id));
            let alive = conv.last > recent || !conv.helping.is_empty();
            let (mut phase, mut turn, mut background) = match (conv.wait, conv.phase) {
                (Some((kind, at)), _) => (SessionPhase::Waiting, Some(Turn { kind, at }), None),
                (None, Phase::Working) if !conv.helping.is_empty() || alive => (SessionPhase::Working, None, None),
                (None, Phase::Finished { background }) if conv.since > baseline => {
                    let left = if !conv.helping.is_empty() {
                        Some(Background::Agents { since: conv.since, count: conv.helping.len() as u32 })
                    } else if background {
                        Some(Background::Shell { since: conv.since })
                    } else {
                        None
                    };
                    (SessionPhase::Waiting, Some(Turn { kind: TurnKind::Finished, at: conv.since }), left)
                }
                // Seen, with work it left running: idle, and drawn as such (S5).
                (None, Phase::Finished { background: true }) => (SessionPhase::Idle, None, Some(Background::Shell { since: conv.since })),
                _ => (SessionPhase::Idle, None, None),
            };
            if gone && turn.is_none_or(|turn| turn.kind != TurnKind::Finished) {
                phase = SessionPhase::Idle;
                turn = None;
                background = None;
            }
            let state = SessionState {
                id: id.clone(),
                agent: Agent::Antigravity,
                path: path.clone().unwrap_or_default(),
                folder: Some(cwd),
                title: None,
                phase,
                turn,
                since: Some(conv.since),
                hooked: true,
                ended: gone,
                tool: None,
                subagents: conv.helpers.len() as u32,
                helping: conv.helping.len() as u32,
                interrupted: conv.phase == Phase::Cut,
                background: background.filter(|_| !gone),
                turn_open: !gone && (matches!(conv.phase, Phase::Working | Phase::Finished { background: true }) || conv.wait.is_some()),
            };
            match path {
                Some(path) => by_project.entry(path).or_default().push(state),
                None => others.push(state),
            }
        }

        let mut result = ScanResult::default();
        for folder_path in &self.listed {
            let Some(states) = by_project.remove(folder_path) else {
                continue;
            };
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
        result.others = others;
        result
    }
}

/// Takes the hook's events in, under the watch's lock: their files read and deleted first, without
/// it. The listed projects where a turn just ended.
pub fn take_events(watch: &std::sync::Mutex<AntigravityWatch>) -> Vec<String> {
    let Ok(dir) = watch.lock().map(|watch| watch.events_dir.clone()) else {
        return Vec::new();
    };
    let events = read_events(&dir);
    watch.lock().map(|mut watch| watch.apply_events(events)).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOT: &str = "6f1c2b0e-8a8e-4c9a-9a51-6f6f00000001";
    const SUB: &str = "6f1c2b0e-8a8e-4c9a-9a51-6f6f00000002";

    fn event(name: &str, conversation: &str, at: u64, extra: &str) -> HookEvent {
        HookEvent::parse(&format!("event={name}\nconversationId={conversation}\nrootConversationId={ROOT}\ncwd=/private/tmp/p\nppid=77\n{extra}"), at).unwrap()
    }

    fn watch(dir: &Path) -> AntigravityWatch {
        let mut watch = AntigravityWatch::new(dir.join("cli"), dir);
        watch.set_on(true);
        watch.set_listed(&["/private/tmp/p".to_string()]);
        fs::write(dir.join("claude-seen.json"), r#"{"since":1,"paths":{}}"#).unwrap();
        watch.ready = true;
        watch
    }

    fn of(scan: &ScanResult) -> &SessionState {
        scan.sessions.iter().find(|state| state.id == ROOT).unwrap()
    }

    /// A subagent that finishes while its root works ends nothing: the root stays at work, and only
    /// the root's `Stop` tells its turn over; work it left in the background is told as such.
    #[test]
    fn a_subagents_end_is_not_its_roots() {
        let tmp = tempfile::tempdir().unwrap();
        let mut watch = watch(tmp.path());
        let now = now_ms();
        let ended = watch.apply_events(vec![event("SessionStart", ROOT, now - 50, ""), event("PreInvocation", ROOT, now - 40, ""), event("PreInvocation", SUB, now - 30, ""), event("Stop", SUB, now - 20, "fullyIdle=true\n")]);
        assert!(ended.is_empty());
        let scan = watch.evaluate();
        assert_eq!((of(&scan).phase, of(&scan).subagents), (SessionPhase::Working, 1));
        assert!(scan.sessions.iter().all(|state| state.id != SUB));

        let ended = watch.apply_events(vec![event("Stop", ROOT, now - 10, "fullyIdle=false\n")]);
        assert_eq!(ended, ["/private/tmp/p"]);
        let scan = watch.evaluate();
        assert_eq!(of(&scan).phase, SessionPhase::Waiting);
        assert!(matches!(of(&scan).background, Some(Background::Shell { .. })));
        // The background's own end keeps the turn that ended, not a new one.
        let since = of(&scan).since;
        watch.apply_events(vec![event("Stop", ROOT, now - 5, "fullyIdle=true\n")]);
        assert_eq!(of(&watch.evaluate()).since, since);
    }

    /// A conversation idle for over a day stays tied while its `agy` runs, or can't be told; it
    /// goes once the process does.
    #[test]
    fn a_conversation_whose_process_runs_is_never_forgotten() {
        let tmp = tempfile::tempdir().unwrap();
        let mut watch = watch(tmp.path());
        watch.apply_events(vec![event("SessionStart", ROOT, now_ms() - EVENT_MAX_AGE_MS - 60_000, "")]);
        for running in [None, Some(HashSet::from([ROOT.to_string()]))] {
            watch.set_running(running);
            watch.evaluate();
            assert_eq!(watch.tied().len(), 1);
        }
        watch.set_running(Some(HashSet::new()));
        watch.evaluate();
        assert!(watch.tied().is_empty());
    }

    /// A dialog its tab shows waits, and the user's Esc ends the turn quietly; a word that only
    /// looks like a field in a message (an event file's other line) changes nothing.
    #[test]
    fn a_dialog_waits_and_an_esc_cuts_quietly() {
        let tmp = tempfile::tempdir().unwrap();
        let mut watch = watch(tmp.path());
        let now = now_ms();
        watch.apply_events(vec![event("PreInvocation", ROOT, now - 40, "conversationId=not-a-uuid\nfullyIdle=maybe\n")]);
        assert!(watch.set_wait(ROOT, Some(TurnKind::Permission), now - 30));
        let scan = watch.evaluate();
        assert_eq!(of(&scan).turn.map(|turn| turn.kind), Some(TurnKind::Permission));
        assert!(watch.set_cut(ROOT, now - 20));
        let scan = watch.evaluate();
        assert_eq!((of(&scan).phase, of(&scan).interrupted), (SessionPhase::Idle, true));
        assert!(scan.waiting.is_empty());
    }

    /// `agy` gives a folder resolved (`/private/tmp/…`); a project listed by its link still holds it.
    #[cfg(unix)]
    #[test]
    fn a_project_listed_by_a_link_holds_its_conversations() {
        let tmp = tempfile::tempdir().unwrap();
        let real = tmp.path().join("real");
        fs::create_dir_all(&real).unwrap();
        std::os::unix::fs::symlink(&real, tmp.path().join("link")).unwrap();
        let link = tmp.path().join("link").to_string_lossy().into_owned();
        let mut watch = watch(tmp.path());
        watch.set_listed(std::slice::from_ref(&link));
        let cwd = fs::canonicalize(&real).unwrap().join("src").to_string_lossy().into_owned();
        assert_eq!(watch.project_of(&cwd), Some(link));
    }

    /// The agent's last words are its planner's, never the user's or a tool's.
    #[test]
    fn the_last_message_is_the_agents_own() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("t.jsonl");
        let lines = [
            r#"{"step_index":1,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","created_at":"2026-12-21T19:02:10Z","content":"mine"}"#,
            r#"{"step_index":2,"source":"MODEL","type":"PLANNER_RESPONSE","status":"DONE","tool_calls":[]}"#,
            r#"{"step_index":3,"source":"USER_EXPLICIT","type":"USER_INPUT","status":"DONE","content":"user's"}"#,
        ];
        fs::write(&file, lines.join("\n")).unwrap();
        assert_eq!(message_in(&file).as_deref(), Some("mine"));
    }
}
