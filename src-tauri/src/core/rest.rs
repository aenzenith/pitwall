//! Rest for the idle Claude and Codex sessions of the terminal panel's tabs (the user's word,
//! 2026-12-01: after four or five hours the idle sessions pile up and hold gigabytes). Every
//! `WEIGH_EVERY` seconds, while the idle sessions that may rest hold more memory together than
//! Settings › Terminal's bound (`Settings::rest_above`), the one idle longest has its agent's
//! process ended (`SIGTERM`; Claude Code puts its terminal's modes back itself, Codex's are put
//! off for it, `MODES_OFF`). Its tab stays with what it showed and its shell at the prompt, and to
//! the rest of the core its session runs on, idle in that tab (`stand_in`, `stand_idle`): no list
//! drops it, nothing tells of an end. The first key typed into the tab starts it again there
//! (`wake_terminal`: `claude --resume`, `codex resume`, as the radio's `tab_wake` does), what is
//! typed meanwhile held for it; so does a click on the strip under the tab (`wake_rest`).
//!
//! Never rested: a session at work or waiting on the user (Claude Code's own `status` other than
//! `idle`, a turn or a prompt open, a finished turn not looked at yet, subagents at work); a tab on
//! screen, pinned, an administrator's or the laps'; one whose card is with its agent or in review;
//! an agent that runs under anything but the tab's own shell. What is read for it: each tab's
//! process tree's memory (`memory.rs`) and what the core holds already. What is kept, in memory
//! only: which tab rests, its session and when it went idle.

use super::sessions::Running;
use super::*;
use crate::settings::REST_ABOVE;

/// How often the idle sessions are weighed, in ticks (seconds).
pub(super) const WEIGH_EVERY: u64 = 30;
/// How long a session that rests has to come up again before its tab is left as it is.
const WAKE_LIMIT: Duration = Duration::from_secs(60);
/// How long the shell has after the agent ended before the line that starts it again is typed:
/// it was just started again as a login shell (`exec "$SHELL" -l`).
const SHELL_SETTLES: Duration = Duration::from_millis(1500);
/// How long an agent has to end after it was asked to, before it is ended.
const END_WAIT: Duration = Duration::from_secs(5);
/// The most of what is typed while a session wakes that is held for it.
const HELD_MAX: usize = 64 * 1024;
/// A gigabyte, as the bound counts it.
const GB: u64 = 1 << 30;
/// What an agent ended by force leaves on in its terminal, put off as Claude Code does it at its
/// own end: the other screen, the mouse, focus reports, bracketed paste, the keyboard's
/// enhancements, synchronised output, a hidden cursor.
const MODES_OFF: &str = "\x1b[?1049l\x1b[?2026l\x1b[?1006l\x1b[?1003l\x1b[?1002l\x1b[?1000l\x1b[?1004l\x1b[?2004l\x1b[>4m\x1b[<u\x1b[0m\x1b[?7h\x1b[?25h";

/// Where a tab whose session rests stands, for the window (`TerminalView::rest`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RestState {
    /// Its agent's process was ended; the first key starts it again.
    Resting,
    /// It is starting again; what is typed is held for it.
    Waking,
}

/// A tab whose session rests.
pub(super) struct Rest {
    agent: Agent,
    session: String,
    /// The tab's shell, which the session stands under while it rests.
    shell: u32,
    cwd: Option<String>,
    started_at: Option<u64>,
    /// When it went idle (ms), for the Sessions page.
    since: u64,
    /// The agent's process, while it ends; and whether it was ended by force.
    ending: Option<(u32, Instant, bool)>,
    /// When its agent's process was found gone.
    ended: Option<Instant>,
    /// Since when it wakes, and whether the line that starts it was typed.
    waking: Option<(Instant, bool)>,
    /// When its new process was first seen.
    up: Option<Instant>,
    /// What was typed while it woke, in the pieces it came in.
    held: VecDeque<String>,
    /// It is up and being given what was held: it rests no more, and what is typed meanwhile still
    /// goes behind that.
    handing: bool,
}

/// An idle session in a tab, as the weighing found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Idle {
    tab: u64,
    agent: Agent,
    session: String,
    /// The agent's own process.
    pid: u32,
    shell: u32,
    cwd: Option<String>,
    started_at: Option<u64>,
    /// When it went idle (ms).
    since: u64,
    /// What its process tree holds.
    bytes: u64,
}

/// What decides whether a tab's session may rest.
#[derive(Debug, Clone, Copy, Default)]
pub struct Weighed<'a> {
    agent: Agent,
    /// The tab is on screen, pinned, an administrator's or the laps'.
    kept: bool,
    /// A board card it holds is with its agent or in review.
    carded: bool,
    /// The agent runs right under the tab's shell (or under a wrapper of its own there).
    under_shell: bool,
    /// Claude Code's own `status`.
    pub(super) status: Option<&'a str>,
    /// Where the scan has it; none when it doesn't.
    pub(super) phase: Option<SessionPhase>,
    /// Its subagents at work.
    helping: u32,
    /// The scan's word of it comes from the hook (for Codex, a session only its rollout tells of
    /// may sit at a dialog unseen).
    pub(super) hooked: bool,
    /// Codex: a turn under way however quiet (`SessionState::turn_open`); a Persistent turn
    /// sleeps idle-looking for hours, and ending its process ends its work.
    pub(super) turn_open: bool,
}

/// Whether a session may rest: idle by every account, as its agent tells (`AgentCore::may_rest`:
/// Claude Code's own word too, for Claude; the scan's alone and from the hook, for Codex, with no
/// turn open however quiet), no subagent at work, in a tab that is no one's to keep and holds no
/// card at work.
pub(super) fn may_rest(weighed: &Weighed) -> bool {
    if weighed.kept || weighed.carded || !weighed.under_shell || weighed.helping > 0 {
        return false;
    }
    weighed.agent.module().may_rest(weighed)
}

/// Which of `idle` rest, by their places, so that the others hold no more than `bound` bytes
/// together: the one idle longest first.
pub(super) fn to_rest(idle: &[Idle], bound: u64) -> Vec<usize> {
    let mut total: u64 = idle.iter().map(|idle| idle.bytes).sum();
    let mut order: Vec<usize> = (0..idle.len()).collect();
    order.sort_by_key(|&at| (idle[at].since, idle[at].tab));
    let mut picked = Vec::new();
    for at in order {
        if total <= bound {
            break;
        }
        total = total.saturating_sub(idle[at].bytes);
        picked.push(at);
    }
    picked
}

/// The agent's process right under the tab's shell: `run`'s own, or a wrapper that names the
/// agent (npm's `codex` script runs Codex's binary). What the tab runs, and what holds its memory;
/// none for an agent under anything else in the tab (tmux, ssh, another program).
pub(super) fn head(table: &HashMap<u32, process::ProcessInfo>, run: &Running, shell: u32, agent: Agent) -> Option<u32> {
    match run.lineage.iter().position(|&pid| pid == shell)? {
        1 => Some(run.lineage[0]),
        2 => table.get(&run.lineage[1]).filter(|wrapper| wrapper.line.to_lowercase().contains(agent.tab_kind())).map(|_| run.lineage[1]),
        _ => None,
    }
}

/// What a terminal says of itself rather than what is typed: a report a program asked for (the
/// cursor's place, the terminal's kind, a mode, a colour), a focus change or the mouse. It goes
/// to the shell as ever, and wakes nothing.
pub(super) fn is_report(data: &str) -> bool {
    let Some(rest) = data.strip_prefix('\x1b') else {
        return false;
    };
    if rest.starts_with([']', 'P', '_', '^']) {
        return true;
    }
    let Some(csi) = rest.strip_prefix('[') else {
        return false;
    };
    if matches!(csi, "I" | "O") || csi.starts_with(['M', '<']) {
        return true;
    }
    match csi.chars().last() {
        Some('R' | 'n' | 't') => csi.chars().next().is_some_and(|c| c.is_ascii_digit() || c == '?'),
        Some('c') => csi.starts_with(['?', '>']),
        Some('y') => csi.contains('$'),
        Some('u') => csi.starts_with('?'),
        _ => false,
    }
}

/// Enter alone: as the first key, what wakes a session the user meant only to wake.
fn only_enter(data: &str) -> bool {
    matches!(data, "\r" | "\n" | "\r\n")
}

impl Core {
    fn rests(&self) -> MutexGuard<'_, HashMap<u64, Rest>> {
        self.rests.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The sessions of `agent` that rest, laid among the running ones as they were read: each
    /// stands as its idle process did, under its tab's shell, unless a process that runs it is
    /// listed (its own, woken), which stands as read. The stand-in's pid is no process's and is
    /// never signalled (`chat::resting_pid`).
    pub(super) fn stand_in(&self, agent: Agent, running: &mut HashMap<String, Running>) {
        for (&tab, rest) in self.rests().iter().filter(|(_, rest)| rest.agent == agent) {
            let pid = super::chat::resting_pid(tab);
            running.entry(rest.session.clone()).or_insert_with(|| Running {
                pid,
                entrypoint: Some("cli".into()),
                cwd: rest.cwd.clone(),
                started_at: rest.started_at,
                status: agent.module().idle_status().map(str::to_string),
                status_at: None,
                lineage: vec![pid, rest.shell],
                app: None,
            });
        }
    }

    /// The sessions that rest, with when they went idle: they stand idle in the scan
    /// (`claude_state::stand_idle`).
    pub(super) fn resting_sessions(&self) -> HashMap<String, u64> {
        self.rests().values().filter(|rest| !rest.handing).map(|rest| (rest.session.clone(), rest.since)).collect()
    }

    /// Tab `id`'s session rests or wakes.
    pub(super) fn resting(&self, id: u64) -> bool {
        self.rests().contains_key(&id)
    }

    /// The tab's `rest` as the window sees it.
    fn show_rest(&self, id: u64, rest: Option<RestState>) {
        let changed = {
            let mut inner = self.lock();
            match inner.terminal_list.iter_mut().find(|view| view.id == id) {
                Some(view) if view.rest != rest => {
                    view.rest = rest;
                    true
                }
                _ => false,
            }
        };
        if changed {
            self.sessions_changed();
            self.sessions_cache().codex_stale = true;
            self.notify();
            // A tab held apart carries its rest to the Pitwall that takes it back (`rest_back`).
            self.held_meta(id);
        }
    }

    /// What tab `id`'s rest is, for its holder's meta: its session's start and since when it
    /// idles, while it rests and doesn't wake.
    pub(super) fn held_rest(&self, id: u64) -> Option<super::terminal::HeldRest> {
        self.rests().get(&id).filter(|rest| rest.waking.is_none()).map(|rest| super::terminal::HeldRest { cwd: rest.cwd.clone(), started_at: rest.started_at, since: rest.since })
    }

    /// A tab taken back from its holder (`terminal_back`) whose session rested when Pitwall let it
    /// go: it rests on, its agent's process long ended, and the first key starts it again there.
    pub(super) fn rest_back(&self, id: u64, agent: Agent, session: String, shell: u32, rest: super::terminal::HeldRest) {
        self.rests().insert(
            id,
            Rest {
                agent,
                session,
                shell,
                cwd: rest.cwd,
                started_at: rest.started_at,
                since: rest.since,
                ending: None,
                ended: Some(Instant::now()),
                waking: None,
                up: None,
                held: VecDeque::new(),
                handing: false,
            },
        );
        self.show_rest(id, Some(RestState::Resting));
    }

    /// The session tab `id` rests with, and whether it rests settled: its agent's process ended,
    /// and not waking.
    pub(super) fn rest_session(&self, id: u64) -> Option<(String, bool)> {
        self.rests().get(&id).map(|rest| (rest.session.clone(), rest.ending.is_none() && rest.waking.is_none()))
    }

    /// Tab `id` closed: whatever rested in it is let go.
    pub(super) fn rest_gone(&self, id: u64) {
        self.rests().remove(&id);
    }

    /// Every second: the agents asked to end followed, the sessions that wake looked for; every
    /// `WEIGH_EVERY` seconds the idle sessions weighed.
    pub(super) fn rest_tick(&self, tick: u64) {
        if !self.rests().is_empty() {
            self.follow_rests();
        }
        if tick > 0 && tick.is_multiple_of(WEIGH_EVERY) {
            self.weigh_idle();
        }
    }

    /// While the idle sessions that may rest hold more than the bound together, the one idle
    /// longest rests. A session that rests and runs again elsewhere meanwhile is let go first: its
    /// tab is an ordinary one whose agent ended.
    fn weigh_idle(&self) {
        self.rests_elsewhere();
        let bound = self.lock().settings.rest_above;
        if bound == 0 || !REST_ABOVE.contains(&bound) {
            return;
        }
        let idle = self.idle_in_tabs();
        for at in to_rest(&idle, u64::from(bound) * GB) {
            self.rest(&idle[at]);
        }
    }

    /// Each idle session of the panel's agent tabs that may rest, with what its process tree holds.
    fn idle_in_tabs(&self) -> Vec<Idle> {
        let tabs: Vec<(u64, Agent, bool)> = {
            let inner = self.lock();
            inner
                .terminal_list
                .iter()
                .filter(|view| view.rest.is_none() && view.chat.is_none())
                .filter_map(|view| Some((view.id, Agent::of_tab(&view.kind)?, view.first.is_some() || view.apart || view.pinned || view.elevated)))
                .collect()
        };
        let tabs: Vec<(u64, Agent, bool)> = tabs.into_iter().map(|(id, agent, kept)| (id, agent, kept || self.shown.has(id) || self.phone_keeps(id))).filter(|(_, _, kept)| !kept).collect();
        if tabs.is_empty() {
            return Vec::new();
        }
        // A card the night shift finished waits for the morning, and its session needn't hold its
        // memory till then: it may rest, its finished turn not looked at too.
        let night = self.night_done_cards();
        let mut night_sessions: HashSet<String> = HashSet::new();
        let (carded_sessions, carded_tabs): (HashSet<String>, HashSet<u64>) = {
            let board = self.board();
            let nights = |card: &&board::Card| card.column == board::Column::Review && night.contains(&card.id);
            night_sessions.extend(board.cards.iter().filter(nights).filter_map(|card| card.session.clone()));
            let at_work = || board.cards.iter().filter(|card| matches!(card.column, board::Column::Claude | board::Column::Review)).filter(|card| !nights(card));
            (at_work().filter_map(|card| card.session.clone()).collect(), at_work().filter_map(|card| card.terminal).collect())
        };
        let over = |state: &SessionState| night_sessions.contains(&state.id) && state.phase == SessionPhase::Waiting && state.turn.is_some_and(|turn| turn.kind == crate::claude::TurnKind::Finished);
        let phase = |state: &SessionState| if over(state) { SessionPhase::Idle } else { state.phase };
        let scanned: HashMap<String, (SessionPhase, u32, Option<u64>, bool, bool)> =
            self.lock().scanned.iter().map(|state| (state.id.clone(), (phase(state), state.helping, state.since, state.hooked, state.turn_open))).collect();
        let Some(table) = process::process_table() else {
            return Vec::new();
        };
        let shells = self.terminal_shells();
        let now = now_ms();

        let shifted = self.shifted_tabs();
        let goes_on = self.cuts_of_their_own();
        // An Antigravity that says it works or waits isn't idle, whatever its hook said last: a
        // turn's first hook event may come after its own word of it.
        let said_busy: HashSet<u64> = self
            .lock()
            .terminal_list
            .iter()
            .filter(|view| Agent::of_tab(&view.kind) == Some(Agent::Antigravity) && view.program.as_ref().is_some_and(|said| said.state == "working" || said.state == "blocked"))
            .map(|view| view.id)
            .collect();
        let mut idle = Vec::new();
        for agent in Agent::ALL {
            let ids: Vec<u64> = tabs.iter().filter(|(_, of, _)| *of == agent).map(|(id, _, _)| *id).collect();
            if ids.is_empty() || !self.agent_on(agent) {
                continue;
            }
            let Some(running) = self.running_afresh(agent) else {
                continue;
            };
            for (tab, (session, _)) in super::terminal::tab_sessions(&running, &shells, &ids) {
                let (Some(run), Some(shell)) = (running.get(session), shells.iter().find(|(_, id, _)| *id == tab).map(|(shell, _, _)| *shell)) else {
                    continue;
                };
                let own = table.get(&run.pid).is_some_and(|process| agent.module().is_own(process));
                let head = head(&table, run, shell, agent).filter(|_| own);
                let seen = scanned.get(session);
                // A turn another session of its process still runs (Codex's `/new`) would end with it.
                let beside = super::codex_state::beside(&running, session).any(|other| scanned.get(other).is_none_or(|seen| seen.0 != SessionPhase::Idle || seen.4));
                let weighed = Weighed {
                    agent,
                    kept: beside || shifted.contains(&tab) || said_busy.contains(&tab) || goes_on.contains(session),
                    carded: carded_sessions.contains(session) || carded_tabs.contains(&tab),
                    under_shell: head.is_some(),
                    status: run.status.as_deref(),
                    phase: seen.map(|seen| seen.0),
                    helping: seen.map_or(0, |seen| seen.1),
                    hooked: seen.is_some_and(|seen| seen.3),
                    turn_open: seen.is_some_and(|seen| seen.4),
                };
                let Some(head) = head.filter(|_| may_rest(&weighed)) else {
                    continue;
                };
                let since = seen.and_then(|seen| seen.2).or(run.status_at).or(run.started_at).unwrap_or(now);
                idle.push(Idle {
                    tab,
                    agent,
                    session: session.clone(),
                    pid: run.pid,
                    shell,
                    cwd: run.cwd.clone(),
                    started_at: run.started_at,
                    since,
                    bytes: crate::memory::held(&crate::memory::tree(&table, head)),
                });
            }
        }
        idle
    }

    /// `idle`'s session rests: written down first, so that it stands idle from the moment its
    /// process is gone, then its agent asked to end.
    fn rest(&self, idle: &Idle) {
        let mut rests = self.rests();
        // A phone that began to watch it or write into it since it was weighed keeps it up: looked
        // at under the rests' lock, which a phone's keys are written under (`write_unrested`).
        if self.phone_keeps(idle.tab) {
            return;
        }
        rests.insert(
            idle.tab,
            Rest {
                agent: idle.agent,
                session: idle.session.clone(),
                shell: idle.shell,
                cwd: idle.cwd.clone(),
                started_at: idle.started_at,
                since: idle.since,
                ending: Some((idle.pid, Instant::now(), false)),
                ended: None,
                waking: None,
                up: None,
                held: VecDeque::new(),
                handing: false,
            },
        );
        drop(rests);
        self.show_rest(idle.tab, Some(RestState::Resting));
        process::end_process(idle.pid, false);
    }

    /// The sessions that rest but run again by a process of their own elsewhere (opened in another
    /// terminal meanwhile): theirs to hold, so their tabs no longer rest. A tab that wakes is
    /// followed by `follow_rests`.
    fn rests_elsewhere(&self) {
        let resting: Vec<(u64, Agent, String)> = self.rests().iter().filter(|(_, rest)| rest.waking.is_none()).map(|(tab, rest)| (*tab, rest.agent, rest.session.clone())).collect();
        if resting.is_empty() {
            return;
        }
        let running = self.running_by(|agent| resting.iter().any(|(_, of, _)| *of == agent), Self::running_now);
        for (tab, agent, session) in resting {
            if running.get(&agent).and_then(|running| running.get(&session)).is_some_and(|run| run.pid != super::chat::resting_pid(tab)) {
                self.rests().remove(&tab);
                self.show_rest(tab, None);
            }
        }
    }

    /// What every second does for the tabs that rest: an agent asked to end is found gone (its
    /// terminal's modes put off when it was ended by force or by Windows, Codex's always: neither
    /// puts them back), or ended after `END_WAIT`; a tab that wakes has its line typed once the
    /// shell settled, and lets its session go on once the new process runs under its shell, given
    /// what was typed meanwhile, or is left as it is after `WAKE_LIMIT`.
    fn follow_rests(&self) {
        let mut modes = Vec::new();
        let mut type_line = Vec::new();
        let mut looking: Vec<(u64, Agent, String, u32)> = Vec::new();
        {
            let mut rests = self.rests();
            for (&tab, rest) in rests.iter_mut() {
                if let Some((pid, asked, forced)) = rest.ending {
                    if !process::process_alive(pid) {
                        rest.ending = None;
                        rest.ended = Some(Instant::now());
                        if forced || rest.agent.module().leaves_modes_on() || cfg!(windows) {
                            modes.push(tab);
                        }
                    } else if !forced && asked.elapsed() >= END_WAIT {
                        process::end_process(pid, true);
                        rest.ending = Some((pid, asked, true));
                    }
                }
                if let Some((_, typed)) = rest.waking.filter(|_| !rest.handing) {
                    if !typed && rest.ended.is_some_and(|ended| ended.elapsed() >= SHELL_SETTLES) {
                        rest.waking = Some((Instant::now(), true));
                        type_line.push((tab, rest.agent, rest.session.clone()));
                    } else if typed {
                        looking.push((tab, rest.agent, rest.session.clone(), rest.shell));
                    }
                }
            }
        }
        for tab in modes {
            self.say_in_terminal(tab, MODES_OFF);
        }
        for (tab, agent, session) in type_line {
            if !self.wake_terminal(tab, agent, &session) {
                self.rests().remove(&tab);
                self.show_rest(tab, None);
            }
        }
        if looking.is_empty() {
            return;
        }

        let running = self.running_by(|agent| looking.iter().any(|(_, of, _, _)| *of == agent), Self::running_afresh);
        for (tab, agent, session, shell) in looking {
            let run = running.get(&agent).and_then(|running| running.get(&session)).filter(|run| run.pid != super::chat::resting_pid(tab) && run.lineage.contains(&shell));
            let present = run.is_some_and(|run| agent.module().is_up(run));
            let (ready, late) = {
                let mut rests = self.rests();
                let Some(rest) = rests.get_mut(&tab) else {
                    continue;
                };
                if present && rest.up.is_none() {
                    rest.up = Some(Instant::now());
                }
                let ready = rest.up.is_some_and(|up| up.elapsed() >= Duration::from_millis(500));
                let late = rest.waking.is_some_and(|(since, _)| since.elapsed() >= WAKE_LIMIT);
                (ready, late)
            };
            if ready || late {
                if ready {
                    self.hand_held(tab);
                } else {
                    self.rests().remove(&tab);
                }
                self.show_rest(tab, None);
            }
        }
    }

    /// What was typed while tab `id`'s session woke, written to it in the pieces it came in, a
    /// moment apart: Claude Code reads a piece with a Return in it as a paste, not as Enter. What
    /// is typed until the last of it went is held behind it (`rest_typed`), else a key typed
    /// meanwhile would land in the middle of the words before it.
    fn hand_held(&self, id: u64) {
        let input = self.terminal_input(id);
        let mut rests = self.rests();
        let Some(rest) = rests.get_mut(&id) else {
            return;
        };
        let Some(input) = input.filter(|_| !rest.held.is_empty()) else {
            rests.remove(&id);
            return;
        };
        rest.handing = true;
        drop(rests);
        let rests = Arc::clone(&self.rests);
        thread::spawn(move || loop {
            let piece = {
                let mut rests = rests.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                let piece = rests.get_mut(&id).filter(|rest| rest.handing).and_then(|rest| rest.held.pop_front());
                if piece.is_none() && rests.get(&id).is_some_and(|rest| rest.handing) {
                    rests.remove(&id);
                }
                piece
            };
            let Some(piece) = piece else {
                return;
            };
            // Its terminal is gone: the next look finds the rest let go, or lets it go.
            let _ = input.send(piece);
            thread::sleep(Duration::from_millis(30));
        });
    }

    /// `data` written into tab `id` while its session doesn't rest, the look and the write under
    /// the rests' lock (`rest` begins under it too), for `owner` alone when there is one; false,
    /// nothing written, while it rests.
    pub(super) fn write_unrested(&self, id: u64, data: &str, owner: Option<pitwall_hold::proto::Owner>) -> bool {
        let rests = self.rests();
        if rests.contains_key(&id) {
            return false;
        }
        self.tab_input_for(id, data, owner);
        drop(rests);
        true
    }

    /// What is typed into tab `id` while its session rests: taken here, held for the session, and
    /// the first of it starts the session again (`wake_rest`). A terminal's own report goes to the
    /// shell as ever, and Enter alone as the first key only wakes it. False for a tab that doesn't
    /// rest.
    pub(super) fn rest_typed(&self, id: u64, data: &str) -> bool {
        {
            let mut rests = self.rests();
            let Some(rest) = rests.get_mut(&id) else {
                return false;
            };
            if is_report(data) {
                return false;
            }
            // Enter alone as the first key only wakes it; after other keys it is theirs.
            let held: usize = rest.held.iter().map(String::len).sum();
            let wakes_only = rest.held.is_empty() && !rest.handing && only_enter(data);
            if !wakes_only && held + data.len() <= HELD_MAX {
                rest.held.push_back(data.to_string());
            }
            if rest.handing {
                return true;
            }
        }
        self.wake_rest(id);
        true
    }

    /// Starts tab `id`'s session again, which rests there: the strip under the tab, its first key,
    /// the radio's `tab_wake`, a session brought up from the Sessions page. Its line is typed once
    /// its agent has ended and the shell settled (`follow_rests`); a session that runs elsewhere
    /// meanwhile is never started a second time, and its tab no longer rests. Whether it rests and
    /// wakes now.
    pub fn wake_rest(&self, id: u64) -> bool {
        let (agent, session) = {
            let mut rests = self.rests();
            let Some(rest) = rests.get_mut(&id) else {
                return false;
            };
            if rest.waking.is_some() {
                return true;
            }
            rest.waking = Some((Instant::now(), false));
            (rest.agent, rest.session.clone())
        };
        let elsewhere = self.running_afresh(agent).and_then(|running| running.get(&session).map(|run| run.pid)).is_some_and(|pid| pid != super::chat::resting_pid(id));
        if elsewhere {
            self.rests().remove(&id);
            self.show_rest(id, None);
            return false;
        }
        self.show_rest(id, Some(RestState::Waking));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn idle(tab: u64, since: u64, mb: u64) -> Idle {
        Idle { tab, agent: Agent::Claude, session: format!("s{tab}"), pid: 1000 + tab as u32, shell: 2000 + tab as u32, cwd: None, started_at: None, since, bytes: mb << 20 }
    }

    /// Ending an agent's process can't be taken back, and nothing says so where the user looks: a
    /// session at work, waiting on them, kept in view or tied to a card at work never rests, and
    /// of those that may, the ones idle longest go first, no more than bring the rest within the
    /// bound.
    #[test]
    fn only_the_longest_idle_sessions_rest_and_only_as_many_as_the_bound_needs() {
        let claude = Weighed { agent: Agent::Claude, under_shell: true, status: Some("idle"), phase: Some(SessionPhase::Idle), ..Weighed::default() };
        let codex = Weighed { agent: Agent::Codex, under_shell: true, phase: Some(SessionPhase::Idle), hooked: true, ..Weighed::default() };
        assert!(may_rest(&claude) && may_rest(&codex));
        assert!(may_rest(&Weighed { phase: None, ..claude }), "an idle Claude the scan no longer lists");

        let never = [
            Weighed { status: Some("busy"), ..claude },
            Weighed { status: Some("waiting"), ..claude },
            Weighed { status: Some("shell"), ..claude },
            Weighed { status: None, ..claude },
            Weighed { phase: Some(SessionPhase::Waiting), ..claude },
            Weighed { phase: Some(SessionPhase::Working), ..claude },
            Weighed { helping: 1, ..claude },
            Weighed { kept: true, ..claude },
            Weighed { carded: true, ..claude },
            Weighed { under_shell: false, ..claude },
            Weighed { phase: None, ..codex },
            Weighed { hooked: false, ..codex },
            Weighed { phase: Some(SessionPhase::Waiting), ..codex },
            Weighed { phase: Some(SessionPhase::Working), ..codex },
            Weighed { turn_open: true, ..codex },
            Weighed { kept: true, ..codex },
            Weighed { carded: true, ..codex },
            Weighed { under_shell: false, ..codex },
        ];
        for weighed in never {
            assert!(!may_rest(&weighed), "{weighed:?}");
        }

        // 4 × 1 GB idle under a 2 GB bound: the two idle longest, in that order.
        let sessions = [idle(1, 300, 1024), idle(2, 100, 1024), idle(3, 400, 1024), idle(4, 200, 1024)];
        let picked: Vec<u64> = to_rest(&sessions, 2 * GB).into_iter().map(|at| sessions[at].tab).collect();
        assert_eq!(picked, vec![2, 4]);
        // Within the bound: none.
        assert!(to_rest(&sessions, 4 * GB).is_empty());
        // One large session idle longest is enough.
        let sessions = [idle(1, 100, 3000), idle(2, 200, 500), idle(3, 300, 500)];
        assert_eq!(to_rest(&sessions, 2 * GB), vec![0]);
    }

    /// What is typed into a tab whose session rests may be a whole message for the agent, Return
    /// and all: it never reaches the shell the tab is left at, where a line runs as a command. The
    /// agent ends, its session stands idle in its tab, and what is typed waits for the session to
    /// run again under that shell, then goes to it alone. Real tabs; a stand-in agent whose
    /// command line names Claude, and the shell's own `claude` for the line that wakes it.
    #[cfg(unix)]
    #[test]
    fn what_is_typed_while_a_session_rests_reaches_the_agent_alone() {
        use serde_json::json;

        let tmp = tempfile::tempdir().unwrap();
        let core = Core::new(
            CoreConfig {
                registry_dir: tmp.path().join("registry"),
                claude_dir: tmp.path().join("claude").join("projects"),
                codex_home: tmp.path().join("codex"),
                antigravity_home: tmp.path().join("antigravity"),
                settings_file: tmp.path().join("config").join("settings.json"),
                claude_settings: tmp.path().join("claude").join("settings.json"),
                legacy_registries: Vec::new(),
                title: "Pitwall".into(),
            },
            Arc::new(|_| {}),
        );
        let sessions = tmp.path().join("claude").join("sessions");
        fs::create_dir_all(&sessions).unwrap();
        let project = fs::canonicalize(tmp.path()).unwrap().to_string_lossy().into_owned();
        let session = "6a1f2b3c-4d5e-4f60-8a9b-0c1d2e3f4a5b";
        let wait = |what: &str, mut done: Box<dyn FnMut() -> bool + '_>| {
            let deadline = Instant::now() + Duration::from_secs(20);
            while !done() {
                assert!(Instant::now() < deadline, "{what}");
                core.follow_rests();
                thread::sleep(Duration::from_millis(100));
            }
        };
        let shown = |id: u64| core.terminal_buffer(id).data;
        let shell_of = |id: u64| core.terminal_shells().into_iter().find(|(_, tab, _)| *tab == id).map(|(shell, _, _)| shell).unwrap();
        // The stand-in under the tab's shell, once it runs: its pid, written down as Claude Code
        // writes a running session. Told by its own command line: a shell's hook may run a
        // program of its own under the shell with the typed line in its arguments (atuin's
        // `history start`), which ends at once.
        let stand_in = |line: &str| line.starts_with("sh -c ") && line.ends_with(" claude");
        let agent_under = |shell: u32, seen: Option<u32>| {
            let table = process::process_table()?;
            let pid = table.iter().find(|(pid, info)| info.parent == shell && stand_in(&info.line) && Some(**pid) != seen).map(|(pid, _)| *pid)?;
            let record = json!({ "pid": pid, "sessionId": session, "cwd": project, "status": "idle", "entrypoint": "cli" });
            fs::write(sessions.join(format!("{pid}.json")), record.to_string()).unwrap();
            Some(pid)
        };

        // Wide enough that no line typed into it wraps.
        let tab = core.open_terminal(&project, false, Some((240, 24))).unwrap().id;
        core.lock().terminal_list.iter_mut().find(|view| view.id == tab).unwrap().kind = "claude".into();
        core.set_tabs_shown("main", Vec::new());
        wait("the shell never came up", Box::new(|| !shown(tab).is_empty() && !core.terminal_busy(tab, &mut None)));
        let shell = shell_of(tab);
        // The shell's `claude`, which the line that wakes the session runs: a reader that says
        // what it is given.
        core.write_terminal(tab, "claude() { sh -c 'stty -echo; echo AGENT-$((40+2))-UP; while read -r line; do echo \"AGENT-$((40+2))-GOT $line\"; done' claude; }\r");
        core.write_terminal(tab, "sh -c 'while :; do sleep 1; done' claude\r");
        let mut first = None;
        wait("the agent never ran", Box::new(|| {
            first = agent_under(shell, None);
            first.is_some()
        }));
        let first = first.unwrap();

        let idle = core.idle_in_tabs();
        assert_eq!(idle.iter().map(|idle| (idle.tab, idle.pid)).collect::<Vec<_>>(), vec![(tab, first)]);
        core.rest(&idle[0]);
        wait("the agent never ended", Box::new(|| !process::process_alive(first)));

        // It stands idle in its tab, as its process did.
        let running = core.read_running().unwrap();
        let stand_in = running.get(session).expect("the session no longer runs");
        assert!(stand_in.pid == super::super::chat::resting_pid(tab) && stand_in.lineage.contains(&shell));
        assert_eq!(core.lock().terminal_list.iter().find(|view| view.id == tab).unwrap().rest, Some(RestState::Resting));

        // A message typed into it waits; the shell is given none of it.
        core.write_terminal(tab, "hello");
        core.write_terminal(tab, "\r");
        thread::sleep(Duration::from_millis(300));
        assert!(!shown(tab).contains("hello"), "the shell was given what was typed:\n{}", shown(tab));
        assert_eq!(core.lock().terminal_list.iter().find(|view| view.id == tab).unwrap().rest, Some(RestState::Waking));

        // The line that wakes it runs, and once the session runs under the shell again it is
        // given the message.
        wait("the session was never woken", Box::new(|| shown(tab).contains("AGENT-42-UP")));
        assert!(shown(tab).contains(session), "the line that wakes it names its session:\n{:?}", shown(tab));
        assert!(!shown(tab).contains("hello"), "the shell was given what was typed:\n{}", shown(tab));
        wait("the woken agent never ran", Box::new(|| agent_under(shell, Some(first)).is_some()));
        wait("the tab never stopped resting", Box::new(|| core.lock().terminal_list.iter().find(|view| view.id == tab).unwrap().rest.is_none()));
        wait("the agent was never given the message", Box::new(|| shown(tab).contains("AGENT-42-GOT hello")));

        // What is typed as the held keys are being given goes behind them, never among them.
        let run = core.read_running().unwrap().remove(session).unwrap();
        core.rests().insert(
            tab,
            Rest {
                agent: Agent::Claude,
                session: session.into(),
                shell,
                cwd: None,
                started_at: None,
                since: 0,
                ending: None,
                ended: Some(Instant::now()),
                waking: Some((Instant::now(), true)),
                up: Some(Instant::now()),
                held: "abcdefghijklmnopqrst".chars().map(String::from).collect(),
                handing: false,
            },
        );
        assert!(process::process_alive(run.pid));
        core.hand_held(tab);
        for key in ["u", "v", "w", "\r"] {
            core.write_terminal(tab, key);
        }
        wait("the agent was given the keys out of order", Box::new(|| shown(tab).contains("AGENT-42-GOT abcdefghijklmnopqrstuvw")));
        wait("the last key given, something still holds the tab", Box::new(|| !core.resting(tab)));
        core.close_terminal(tab);
    }
}
