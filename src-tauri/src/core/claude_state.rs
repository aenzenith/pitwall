//! Where Claude stands in each project, from its logs and the hook's events: the sessions that
//! work or wait on you, a waiting turn's notification and sound once it is due, turns seen, and
//! the Claude Code hook itself.

use super::*;
use super::night::NightHeld;
use super::signals::{long_turns, name_of, turn_seen, turns_seen, Signal};
use super::snapshot::build_snapshot;
use crate::claude::TurnKind;

/// A waiting turn is announced only if it is still waiting this long after it was first seen:
/// a focused VS Code window marks it seen in the meantime.
const NOTIFY_AFTER: Duration = Duration::from_secs(4);

/// How old a prompt may be when it is first seen beside a newer turn of its project and still be
/// told of: a project listed just now has questions of long ago in its logs.
const PROMPT_FRESH_MS: u64 = 60_000;

impl Core {
    /// The whole project looked at (its "Mark as seen", its editor's window brought up): what
    /// Claude waits on you with there counts as seen, up to a permission prompt or a question
    /// still open in a session that runs, which waits until it is answered
    /// (`ClaudeWatch::mark_seen`), and so does whatever came after it. One session brought up is
    /// no look at its project: that is `mark_session_seen`.
    pub fn mark_seen(&self, path: &str) {
        self.mark_seen_held(path, None, None);
    }

    /// `mark_seen`, held back also before `held`, the earliest turn that still waits in the
    /// project after one of its sessions was looked at (`mark_session_seen`), as a prompt still
    /// open holds the look back, and written no later than `upto`, that session's own finished
    /// turn.
    fn mark_seen_held(&self, path: &str, held: Option<u64>, upto: Option<u64>) {
        // Before the watch is locked: it may read the process table.
        let running: Option<HashSet<String>> = self.running_cached().map(|running| running.into_keys().collect());
        // Codex's permission requests still open there wait as Claude's do; the seen book is
        // shared, so a look clears both agents' finished turns.
        let elsewhere = self.codex_open_prompt(path).into_iter().chain(held).min();
        let seen = match self.claude.lock() {
            Ok(mut watch) => watch.mark_seen_before(path, running.as_ref(), elsewhere, upto),
            Err(_) => now_ms(),
        };
        let unseen = |turn: Option<Turn>| turn.is_some_and(|turn| turn.at > seen);
        {
            let mut inner = self.lock();
            if unseen(inner.waiting.get(path).copied()) {
                // What still waits keeps its line; a long turn listed of the project was seen.
                inner.missed.retain(|entry| !(entry.kind == SignalKind::ClaudeLongTurn && same_path(&entry.path, path)));
            } else {
                inner.waiting.remove(path);
                turn_seen(&mut inner, path);
            }
            if let Some(sessions) = inner.claude_sessions.get_mut(path) {
                sessions.retain(|session| session.phase != SessionPhase::Waiting || unseen(session.turn));
            }
            // The Sessions page's too, a folder that isn't listed included, until the next scan.
            for session in inner.scanned.iter_mut().filter(|session| session.phase == SessionPhase::Waiting && !unseen(session.turn)) {
                let here = if session.path.is_empty() { session.folder.as_deref().is_some_and(|folder| same_path(folder, path)) } else { session.path == path };
                if here {
                    session.phase = SessionPhase::Idle;
                    session.turn = None;
                }
            }
        }
        self.notify();
    }

    /// Whether the session waits with a finished turn that ended no later than `at`: the one a
    /// paired phone showed, before its "Seen" counts as a look.
    pub(super) fn finished_by(&self, id: &str, at: u64) -> bool {
        self.lock().scanned.iter().any(|session| session.id == id && session.phase == SessionPhase::Waiting && session.turn.is_some_and(|turn| turn.kind == TurnKind::Finished && turn.at <= at))
    }

    /// One session looked at, its tab picked or the session brought up (`reveal_claude`): its
    /// finished turn counts as seen, and the project's other sessions keep waiting on you until
    /// they are looked at too. Only a finished turn no later than the look goes (`looked_at`); a
    /// prompt never does. Of either agent.
    ///
    /// The look is kept in memory, and the seen book (one moment per project, shared with the
    /// extension) is written as far as it can go without hiding anything else: up to the earliest
    /// turn that still waits in the project, held back as before a prompt still open
    /// (`mark_seen`), and never past the session's own finished turn, so the turn stays seen after
    /// a restart. Never further: the watch hears of a file's change a moment late, and another
    /// session's turn that ended just before the look, not read yet, would be written past
    /// unseen. A session with no finished turn the last scan has, or one the scan doesn't have,
    /// writes nothing.
    pub fn mark_session_seen(&self, id: &str) {
        let finished = {
            let mut inner = self.lock();
            let now = now_ms();
            inner.looked.insert(id.to_string(), now);
            inner
                .scanned
                .iter()
                .find(|session| session.id == id && session.phase == SessionPhase::Waiting)
                .and_then(|session| session.turn)
                .filter(|turn| turn.kind == TurnKind::Finished && turn.at <= now)
                .map(|turn| turn.at)
        };
        if !self.refresh_claude() {
            return;
        }
        let Some(finished) = finished else {
            return;
        };
        let (path, held) = {
            let inner = self.lock();
            let Some(looked) = inner.scanned.iter().find(|session| session.id == id) else {
                return;
            };
            // Its project, else the folder it runs in when that isn't listed, as `mark_seen` has it.
            let Some(path) = (if looked.path.is_empty() { looked.folder.clone() } else { Some(looked.path.clone()) }) else {
                return;
            };
            let here = |session: &SessionState| if session.path.is_empty() { session.folder.as_deref().is_some_and(|folder| same_path(folder, &path)) } else { session.path == path };
            // What still waits there after the look: the others', and this one's prompt or a turn
            // that ended after it.
            let waits = inner.scanned.iter().filter(|session| session.phase == SessionPhase::Waiting && here(session)).filter_map(|session| session.turn).map(|turn| turn.at).min();
            (path, waits)
        };
        self.mark_seen_held(&path, held, Some(finished));
    }

    /// A waiting turn's notification falls due before the next heartbeat.
    pub(super) fn claude_due(&self) -> bool {
        self.lock().candidates.values().any(|(_, since)| since.elapsed() >= NOTIFY_AFTER)
    }

    /// Claude's watch set to the listed projects while Claude is on, read once more and its hook's
    /// events taken (its hook's state read again as it comes back on); while it is off, let go:
    /// nothing of it is read (its logs, its running sessions, its hook's file), and what its hook
    /// still writes into `claude-events/` is deleted unread once a day old.
    pub(super) fn follow_claude(&self, paths: &[String]) {
        let on = self.agent_on(Agent::Claude);
        let was_off = {
            let mut cache = self.sessions_cache();
            let was_off = std::mem::replace(&mut cache.claude_off, !on);
            if !on {
                cache.forget_claude();
            }
            was_off
        };
        if on {
            // The projects folder too, which holds its own folder alone (`root.rs`).
            let (folders, alone) = self.agent_folders(paths);
            if let Ok(mut claude) = self.claude.lock() {
                claude.set_listed(&folders);
                claude.set_alone(alone.as_deref());
                claude.rescan();
            }
            crate::claude::take_events(&self.claude);
            if was_off {
                self.update_hook_status();
            }
        } else {
            let events = match self.claude.lock() {
                Ok(mut claude) => {
                    claude.let_go();
                    claude.events_dir().to_path_buf()
                }
                Err(_) => return,
            };
            crate::hooks::sweep_events(&events);
        }
    }

    /// Where Claude stands, from what was read so far (`ClaudeWatch::evaluate`): working and
    /// waiting projects, their notifications once due, sounds and the day's timeline. Nothing
    /// before the first full read; false then.
    pub(super) fn refresh_claude(&self) -> bool {
        // Before the watch is locked: it may read the process table.
        let busy = self.busy_sessions();
        let idle = self.idle_sessions();
        let shell = self.shell_sessions();
        let turns = self.turns_under_way();
        let waiting = self.waiting_sessions();
        let night = self.night_held();
        // Taken before the watch is locked: the laps take their lock alone.
        let apart = self.lap_sessions();
        self.publish_apart();
        // So are the chats' own states, which stand over what the hook and the logs say, and the
        // tabs' sessions that rest (`rest.rs`).
        // Each agent's chats stand over that agent's own reading, once it is merged.
        let mut chats: HashMap<Agent, Vec<_>> = HashMap::new();
        for truth in self.chat_truths() {
            chats.entry(truth.agent).or_default().push(truth);
        }
        let resting = self.resting_sessions();
        self.codex_set_running();
        self.antigravity_set_running();
        let announce = {
            let Ok(mut watch) = self.claude.lock() else {
                return false;
            };
            if !watch.ready() {
                return false;
            }

            watch.set_busy(busy);
            watch.set_idle(idle);
            watch.set_waiting(waiting);
            watch.set_turns(turns);
            // The hook's latest event and its silence, for Settings' hook row.
            let (heard, quiet) = (watch.heard(), watch.quiet(now_ms()));
            let mut scan = watch.evaluate();
            mark_shell(&mut scan, &shell);
            let book = watch.seen_everywhere();
            let listed = watch.listed().to_vec();
            if let Some(chats) = chats.remove(&Agent::Claude) {
                super::chat::apply_chats(&mut scan, chats, &listed, |path| book.seen(path).unwrap_or(book.since), reckon);
            }
            // Every other agent that is on, as if Claude had its sessions too.
            let merged = self.merge_agents(&mut scan);
            for chats in merged.iter().filter_map(|agent| chats.remove(agent)) {
                super::chat::apply_chats(&mut scan, chats, &listed, |path| book.seen(path).unwrap_or(book.since), reckon);
            }
            // A tab's session that rests stands idle, as its process did: no end is heard of it.
            stand_idle(&mut scan, &resting);
            // The laps' sessions are no project's: none of what follows hears of them.
            let laps_own = set_apart(&mut scan, &apart);
            let (announce, projects, renamed) = {
                let mut inner = self.lock();
                inner.claude_heard = heard;
                inner.claude_quiet = quiet;
                // The finished turns looked at in their own tabs.
                looked_at(&mut scan, &mut inner.looked, now_ms());
                let first = !inner.claude_scanned;
                let fresh = first_scans(&mut inner, &merged, &scan);
                let mut announce = due_notifications(&mut inner, &scan.waiting, &scan.sessions, &night);
                announce.extend(long_turns(&mut inner, &scan.sessions, first, &fresh, &night));
                turns_seen(&mut inner, &scan.waiting);
                inner.waiting = scan.waiting;
                inner.working = scan.working;
                inner.claude_sessions = live_sessions(&scan.sessions);
                let renamed = names_moved(&inner.scanned, &scan.sessions);
                inner.scanned = scan.sessions.iter().chain(&scan.others).cloned().collect();
                inner.lap_scanned = laps_own.clone();
                (announce, build_snapshot(&inner).projects, renamed)
            };
            // Still under the watch's lock: two refreshes never write the timeline out of order.
            self.record_activity(&scan.sessions, &projects);
            (announce, laps_own, renamed)
        };

        // A lap's session ends as the lap tells it (`LapDone`, `LapFailed`); what it waits on is
        // told by the laps (`lap_waits`), asked with no lock held: they take theirs alone.
        let (mut announce, laps_own, renamed) = announce;
        announce.extend(self.lap_waits(&laps_own));

        // Banner, sound, quiet and the phone are the door's to decide (`signals.rs`).
        self.signals(announce);

        // Codex's hook is at work once its events come.
        self.update_codex_hook_status();
        self.notify();
        // A session's new name is in no window's snapshot: only the phones' views hear of it.
        if renamed {
            self.phone_names_moved();
        }
        // Cards given to Claude follow their sessions from the state just read.
        self.follow_board();
        // And a Claude tab takes its session's name.
        self.name_terminals();
        true
    }

    /// Installs the hook, or brings an older one up to date; in every other Claude account's own
    /// settings too (`account_hook`).
    pub fn install_claude_hook(&self) -> Result<(), String> {
        let result = self.hook.install();
        if result.is_ok() {
            self.account_hooks(true);
        }
        self.update_hook_status();
        result
    }

    pub fn uninstall_claude_hook(&self) -> Result<(), String> {
        let result = self.hook.uninstall();
        self.account_hooks(false);
        // Taken out while Claude is off: its settings aren't read again for it.
        if result.is_ok() && self.sessions_cache().claude_off {
            let mut inner = self.lock();
            inner.hooks.insert(Agent::Claude, agents::HookSeen::default());
        }
        self.update_hook_status();
        result
    }

    pub(super) fn update_hook_status(&self) {
        // Claude's own settings file is opened for nothing while it is off: its last state stays.
        if self.sessions_cache().claude_off {
            return;
        }
        let status = self.hook.status();
        {
            let mut inner = self.lock();
            inner.hooks.insert(Agent::Claude, agents::HookSeen::of_claude(status.installed, status.outdated));
        }
        self.notify();
    }
}

/// The sessions the laps' runs hold (`apart`, `Core::lap_sessions`) taken out of `scan` and
/// given back: they are the laps' own layer, in no project's state, count or list (Needs
/// attention, the Sessions page, the day's timeline, the tower). A project one of them was in
/// waits and works by its other sessions alone, reckoned as `evaluate` does: with the newest turn
/// one of them waits with, else at work while one of them works.
fn set_apart(scan: &mut crate::claude::ScanResult, apart: &HashSet<String>) -> Vec<SessionState> {
    if apart.is_empty() {
        return Vec::new();
    }
    let (own, sessions): (Vec<SessionState>, Vec<SessionState>) = std::mem::take(&mut scan.sessions).into_iter().partition(|session| apart.contains(&session.id));
    scan.sessions = sessions;
    let (others, kept): (Vec<SessionState>, Vec<SessionState>) = std::mem::take(&mut scan.others).into_iter().partition(|session| apart.contains(&session.id));
    scan.others = kept;

    let touched: HashSet<&str> = own.iter().map(|session| session.path.as_str()).collect();
    for path in touched {
        reckon(scan, path);
    }
    own.into_iter().chain(others).collect()
}

/// The sessions of `resting` (`Core::resting_sessions`: a tab's session whose process was ended
/// to free memory) stand in `scan` as they did before: idle since they went idle, not ended (the
/// hook heard Claude Code's `SessionEnd`), and a project one of them was in waits and works by its
/// other sessions.
fn stand_idle(scan: &mut crate::claude::ScanResult, resting: &HashMap<String, u64>) {
    if resting.is_empty() {
        return;
    }
    let mut touched: HashSet<String> = HashSet::new();
    for session in scan.sessions.iter_mut().chain(scan.others.iter_mut()) {
        let Some(&since) = resting.get(&session.id) else {
            continue;
        };
        session.phase = SessionPhase::Idle;
        session.turn = None;
        session.since = Some(since);
        session.ended = false;
        session.tool = None;
        session.helping = 0;
        if !session.path.is_empty() {
            touched.insert(session.path.clone());
        }
    }
    for path in touched {
        reckon(scan, &path);
    }
}

/// The finished turns looked at in their own session's tab (`Core::mark_session_seen`), seen in
/// `scan` as a look at their project would see them: those sessions are idle, and a project they
/// were in waits and works by its other sessions. A turn that finished after the look, and any
/// prompt, still waits. A look a day old is forgotten once its session is no longer there: one
/// idle for days would wait on you anew.
fn looked_at(scan: &mut crate::claude::ScanResult, looked: &mut HashMap<String, u64>, now: u64) {
    looked.retain(|id, at| now.saturating_sub(*at) < crate::claude::EVENT_MAX_AGE_MS || scan.sessions.iter().chain(&scan.others).any(|session| &session.id == id));
    if looked.is_empty() {
        return;
    }
    let mut touched: HashSet<String> = HashSet::new();
    for session in scan.sessions.iter_mut().chain(scan.others.iter_mut()) {
        let seen = session.phase == SessionPhase::Waiting
            && session.turn.is_some_and(|turn| turn.kind == TurnKind::Finished && looked.get(&session.id).is_some_and(|at| turn.at <= *at));
        if seen {
            session.phase = SessionPhase::Idle;
            session.turn = None;
            touched.insert(session.path.clone());
        }
    }
    // A folder that isn't listed (`others`, `path` empty) is no project's.
    for path in touched.iter().filter(|path| !path.is_empty()) {
        reckon(scan, path);
    }
}

/// A project's waiting and working in `scan` worked out again from its sessions, as `evaluate`
/// does: with the newest turn one of them waits with, else at work while one of them works.
fn reckon(scan: &mut crate::claude::ScanResult, path: &str) {
    scan.waiting.remove(path);
    scan.working.remove(path);
    let left = || scan.sessions.iter().filter(|session| session.path == path);
    match left().filter(|session| session.phase == SessionPhase::Waiting).filter_map(|session| session.turn).max_by_key(|turn| turn.at) {
        Some(turn) => {
            scan.waiting.insert(path.to_string(), turn);
        }
        None if left().any(|session| session.phase == SessionPhase::Working) => {
            scan.working.insert(path.to_string());
        }
        None => {}
    }
}

/// Claude's sessions Claude Code calls `shell` (`shell`, with when it said so): a turn over with a
/// background command of theirs still running. Only one idle or with a finished turn: a dialog the
/// hook told of stands as it is. A chat's own word stands over it (`apply_chats`).
fn mark_shell(scan: &mut crate::claude::ScanResult, shell: &HashMap<String, u64>) {
    for session in scan.sessions.iter_mut().chain(scan.others.iter_mut()) {
        let over = session.phase == SessionPhase::Idle || (session.phase == SessionPhase::Waiting && session.turn.is_some_and(|turn| turn.kind == TurnKind::Finished));
        if let (Agent::Claude, true, Some(at)) = (session.agent, over, shell.get(&session.id)) {
            session.background = Some(crate::claude::Background::Shell { since: *at });
        }
    }
}

/// The sessions working or waiting on you, by project.
fn live_sessions(sessions: &[crate::claude::SessionState]) -> HashMap<String, Vec<LiveSession>> {
    let mut found: HashMap<String, Vec<LiveSession>> = HashMap::new();
    for session in sessions.iter().filter(|s| s.phase != SessionPhase::Idle) {
        // Only the hook tells when the work began; a log's last line doesn't.
        let since = session.since.filter(|_| session.hooked && session.phase == SessionPhase::Working);
        let helpers = if session.phase == SessionPhase::Working { session.helping } else { 0 };
        let live = LiveSession { id: session.id.clone(), agent: session.agent, phase: session.phase, turn: session.turn, since, tool: session.tool.clone(), helpers, background: session.background };
        found.entry(session.path.clone()).or_default().push(live);
    }
    found
}

/// The agents `merged` into this scan for the first time since they came on (found, switched on);
/// one no longer merged is forgotten, and is new again when it comes back. What they wait with now
/// waited before: it is taken note of as announced, as Claude's first scan after launch does, so
/// an agent coming on tells of nothing that was there already.
fn first_scans(inner: &mut Inner, merged: &[Agent], scan: &crate::claude::ScanResult) -> Vec<Agent> {
    inner.agents_scanned.retain(|agent| merged.contains(agent));
    let fresh: Vec<Agent> = merged.iter().copied().filter(|agent| inner.agents_scanned.insert(*agent)).collect();
    for session in scan.sessions.iter().filter(|session| session.phase == SessionPhase::Waiting && !session.path.is_empty() && fresh.contains(&session.agent)) {
        if let Some(turn) = session.turn {
            let noted = inner.notified.entry(session.path.clone()).or_insert(0);
            *noted = (*noted).max(turn.at);
        }
    }
    fresh
}

/// Waiting turns to announce now, a permission's with the tool the hook named (`sessions`: the
/// scan's; `waiting`: each project's newest). Each session's turn waits its own `NOTIFY_AFTER`: a
/// prompt isn't lost to another session of its project that ends meanwhile. The first scan after
/// launch only takes note, so turns that were already waiting don't arrive as a burst. Nor is a
/// night card's told of but in the morning (`night`).
fn due_notifications(inner: &mut Inner, waiting: &HashMap<String, Turn>, sessions: &[SessionState], night: &NightHeld) -> Vec<Signal> {
    let first = !inner.claude_scanned;
    inner.claude_scanned = true;

    if first {
        for (path, turn) in waiting {
            let noted = inner.notified.entry(path.clone()).or_insert(0);
            *noted = (*noted).max(turn.at);
        }
        return Vec::new();
    }

    // One that went back to work, or was looked at, is let go.
    let mut candidates = std::mem::take(&mut inner.candidates);
    let mut due = Vec::new();

    for session in sessions.iter().filter(|session| session.phase == SessionPhase::Waiting && !session.path.is_empty()) {
        let Some(turn) = session.turn else {
            continue;
        };
        let path = &session.path;
        let key = (path.clone(), session.id.clone());

        match candidates.remove(&key) {
            Some((at, since)) if at == turn.at => {
                if since.elapsed() < NOTIFY_AFTER {
                    inner.candidates.insert(key, (at, since));
                    continue;
                }
                let noted = inner.notified.entry(path.clone()).or_insert(0);
                *noted = (*noted).max(turn.at);

                let name = name_of(inner, path);
                let (kind, detail) = match turn.kind {
                    TurnKind::Finished => (SignalKind::ClaudeFinished, None),
                    TurnKind::Asking => (SignalKind::ClaudeAsking, None),
                    TurnKind::Permission => (SignalKind::ClaudePermission, session.tool.clone()),
                };
                if !night.holds(kind, &session.id) {
                    due.push((turn.at, Signal { kind, path: path.clone(), name, detail, agent: session.agent }));
                }
            }
            _ => {
                // Not newer than the turn announced last: one that waited all along, or the same
                // turn as its log dates it (the hook's event comes after the log's line).
                let old = inner.notified.get(path).is_some_and(|announced| turn.at <= *announced);
                // Of turns that come in one scan the newest is told, and every prompt just opened.
                let newest = waiting.get(path).is_some_and(|newest| newest.at == turn.at);
                let told = newest || (turn.kind != TurnKind::Finished && now_ms().saturating_sub(turn.at) < PROMPT_FRESH_MS);
                if !old && told {
                    inner.candidates.insert(key, (turn.at, Instant::now()));
                }
            }
        }
    }

    // A project's banners share one place: of those due at once, a prompt's is the one that stays.
    due.sort_by_key(|(at, signal)| (signal.kind.asks(), *at));
    due.into_iter().map(|(_, signal)| signal).collect()
}

/// Whether a project's session got a name, or another, since the last scan (`SessionState::title`).
fn names_moved(before: &[SessionState], now: &[SessionState]) -> bool {
    now.iter().any(|state| state.title.is_some() && !before.iter().any(|old| old.agent == state.agent && old.id == state.id && old.title == state.title))
}
