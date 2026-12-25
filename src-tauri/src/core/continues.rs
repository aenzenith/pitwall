//! The sessions their usage limit cut, and those told to go on once it refills (the user's word,
//! 2026-12-22). Which session was cut is read off its agent's own log, by the line's fields alone
//! (`AgentCore::limit_cut`), for the sessions in the terminal panel's own tabs. One the user told
//! to go on is given a fixed sentence once its limit refilled, by the way a message goes to a tab
//! (`send_to_agent`), and only while its log still ends with the very cut it was told about: one
//! the user or the agent itself went on with meanwhile is left alone. What waits is kept in
//! `continues.json` beside the settings, readable by the user alone and in no backup: the agent,
//! the session, its project and two moments, never a word of a conversation.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::SystemTime;

use serde::Deserialize;

use super::agents::agent_on;
use super::canvas::{tab_of, Place};
use super::restore::write_private;
use super::reveal::is_session_id;
use super::send::SendSkip;
use super::*;
use crate::claude::LimitCut;

const FILE: &str = "continues.json";
/// Every how many ticks the logs are looked at and what is due goes, one session at a time.
const LOOK: u64 = 5;
/// How long after a refill a session goes on: the agent's own servers have it by then.
pub(super) const AFTER_REFILL_MS: u64 = 60_000;
/// How long after its moment one is still given; past it (the Mac slept, Pitwall was closed, a
/// dialog stayed up) it is let go, and the session shows as cut again.
pub(super) const LATE_MS: u64 = 30 * 60_000;
/// How long a cut stands: this long after its refill, or after the cut where no refill is known.
const STANDS_AFTER_MS: u64 = 12 * 3_600_000;
const STANDS_MS: u64 = 24 * 3_600_000;
/// How long a session that was just given its sentence isn't shown as cut: its log hasn't it yet.
const JUST_GONE: Duration = Duration::from_secs(60);
/// How long an agent started again has to come up before it is started once more.
const WAKES: Duration = Duration::from_secs(90);
/// A session whose log isn't found is looked for again after this.
const NO_LOG: Duration = Duration::from_secs(30);
/// What was read of a session outside the panel's tabs (a board card's) is kept this long after it
/// was last asked for.
const READ_KEPT: Duration = Duration::from_secs(120);
/// How long after its refill an agent that goes on by itself is left to it.
const OWN_LATE_MS: u64 = 5 * 60_000;

/// A session told to go on, as it is kept.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Waiting {
    agent: Agent,
    session: String,
    path: String,
    /// When it goes on (ms).
    due: u64,
    /// The cut it was told about (`LimitCut::at`).
    cut: u64,
    /// Being given right now: out of the file, so that nothing gives it twice.
    #[serde(skip)]
    flying: bool,
    /// When its agent was last started again (a wake, a move, a tab put back), until it is up.
    #[serde(skip)]
    woken: Option<Instant>,
}

/// What was last read of a session's log.
struct Read {
    log: Option<PathBuf>,
    changed: Option<SystemTime>,
    looked: Instant,
    cut: Option<LimitCut>,
}

#[derive(Default)]
pub(super) struct Continues {
    waiting: Vec<Waiting>,
    reads: HashMap<(Agent, String), Read>,
    /// The cut sessions of the panel's tabs, as last looked at.
    cuts: Vec<(Agent, String, LimitCut)>,
    /// Those just given their sentence, by the cut it was for.
    gone: HashMap<(Agent, String), (u64, Instant)>,
}

/// A session its usage limit cut, for the windows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CutView {
    pub agent: Agent,
    pub session: String,
    pub tab: u64,
    pub path: String,
    /// When it was cut, and when its limit refills as its log says (ms).
    pub at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub resets: Option<u64>,
    /// Its agent goes on by itself then: only another account is offered.
    pub own: bool,
    /// It was told to go on then (ms).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub due: Option<u64>,
}

impl Continues {
    pub(super) fn load(settings: &Path, now: u64) -> Self {
        let read = fs::read_to_string(settings.with_file_name(FILE)).ok().and_then(|text| serde_json::from_str::<Vec<Waiting>>(&text).ok());
        let mut waiting = read.unwrap_or_default();
        waiting.retain(|one| is_session_id(&one.session) && now <= one.due.saturating_add(LATE_MS));
        // Their tabs open again only now.
        for one in &mut waiting {
            one.woken = Some(Instant::now());
        }
        Self { waiting, ..Self::default() }
    }
}

/// Whether a cut still stands: not once its limit refilled long ago.
fn stands(cut: &LimitCut, now: u64) -> bool {
    match cut.resets {
        Some(resets) => now < resets.saturating_add(STANDS_AFTER_MS),
        None => now < cut.at.saturating_add(STANDS_MS),
    }
}

pub(super) fn views(inner: &Inner) -> Vec<CutView> {
    let held = &inner.continues;
    let view = |(agent, session, cut): &(Agent, String, LimitCut)| {
        if held.gone.get(&(*agent, session.clone())).is_some_and(|(at, when)| *at == cut.at && when.elapsed() < JUST_GONE) {
            return None;
        }
        let tab = tab_of(inner, *agent, session)?;
        let path = inner.terminal_list.iter().find(|view| view.id == tab)?.path.clone();
        let due = held.waiting.iter().find(|one| one.agent == *agent && one.session == *session && one.cut == cut.at).map(|one| one.due);
        Some(CutView { agent: *agent, session: session.clone(), tab, path, at: cut.at, resets: cut.resets, own: cut.own, due })
    };
    held.cuts.iter().filter_map(view).collect()
}

/// What came of giving a session its sentence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Came {
    Went,
    /// Not yet: it is tried again until it is late.
    Later,
    /// It can't, or needn't, any more.
    Over,
}

impl Core {
    fn continues_save(&self) {
        static WRITING: Mutex<()> = Mutex::new(());
        let _writing = WRITING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let kept: Vec<Waiting> = self.lock().continues.waiting.iter().filter(|one| !one.flying).cloned().collect();
        let file = self.cfg.settings_file.with_file_name(FILE);
        if kept.is_empty() {
            let _ = fs::remove_file(file);
        } else if let Ok(json) = serde_json::to_string(&kept) {
            let _ = write_private(&file, &json);
        }
    }

    /// Looks at the logs of the panel's sessions and gives what is due, off this thread.
    pub(super) fn continues_tick(self: &Arc<Self>, tick: u64) {
        if !tick.is_multiple_of(LOOK) || self.continues_busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let core = Arc::clone(self);
        thread::spawn(move || {
            core.cuts_look(now_ms());
            core.continues_due(now_ms());
            core.continues_busy.store(false, Ordering::SeqCst);
        });
    }

    /// Which sessions of the panel's own tabs stand where their limit cut them. A log is opened
    /// only once it changed, and a session at work isn't looked at.
    fn cuts_look(&self, now: u64) {
        let sessions: Vec<(Agent, String, bool)> = {
            let inner = self.lock();
            let mut sessions: Vec<(Agent, String, bool)> = Vec::new();
            for view in inner.terminal_list.iter().filter(|view| !view.apart && !view.elevated) {
                let held = match &view.chat {
                    Some(chat) => chat.session.clone().map(|session| (chat.agent, session)),
                    None => inner.tab_seen.get(&view.id).cloned(),
                };
                let Some((agent, session)) = held.filter(|(agent, session)| agent_on(&inner, *agent) && is_session_id(session)) else {
                    continue;
                };
                if sessions.iter().any(|(known, id, _)| *known == agent && *id == session) {
                    continue;
                }
                let working = inner.scanned.iter().any(|state| state.agent == agent && state.id == session && state.phase == SessionPhase::Working);
                sessions.push((agent, session, working));
            }
            sessions
        };

        let mut cuts = Vec::new();
        for (agent, session, working) in &sessions {
            if *working {
                continue;
            }
            if let Some(mut cut) = self.cut_of(*agent, session).filter(|cut| stands(cut, now)) {
                // It goes on by itself only while it runs, and at its moment.
                cut.own = cut.own && cut.resets.is_none_or(|resets| now < resets.saturating_add(OWN_LATE_MS)) && matches!(self.canvas_place(*agent, session), Place::Tab(_) | Place::Unsure);
                cuts.push((*agent, session.clone(), cut));
            }
        }

        let moved = {
            let mut inner = self.lock();
            let held = &mut inner.continues;
            held.reads.retain(|(agent, session), read| read.looked.elapsed() < READ_KEPT || sessions.iter().any(|(known, id, _)| known == agent && id == session));
            held.gone.retain(|_, (_, when)| when.elapsed() < JUST_GONE);
            let moved = held.cuts != cuts;
            held.cuts = cuts;
            moved
        };
        if moved {
            self.notify();
        }
    }

    /// Where `session` stands cut by its limit, while that cut stands at `now`. Takes the core's
    /// lock, and may read the end of its log.
    pub(super) fn cut_now(&self, agent: Agent, session: &str, now: u64) -> Option<LimitCut> {
        self.cut_of(agent, session).filter(|cut| stands(cut, now))
    }

    /// Whether `session` stands where its limit cut it: from what was last read while its log
    /// didn't change.
    fn cut_of(&self, agent: Agent, session: &str) -> Option<LimitCut> {
        let key = (agent, session.to_string());
        let known = self.lock().continues.reads.get(&key).map(|read| (read.log.clone(), read.changed, read.looked, read.cut));
        let changed = |log: &Path| fs::metadata(log).and_then(|meta| meta.modified()).ok();
        let log = match known {
            Some((Some(log), before, _, cut)) => match changed(&log) {
                Some(now) if Some(now) == before => {
                    if let Some(read) = self.lock().continues.reads.get_mut(&key) {
                        read.looked = Instant::now();
                    }
                    return cut;
                }
                Some(_) => Some(log),
                None => agent.module().log(self, session),
            },
            Some((None, _, looked, _)) if looked.elapsed() < NO_LOG => return None,
            _ => agent.module().log(self, session),
        };
        let stamp = log.as_deref().and_then(changed);
        let cut = log.as_deref().and_then(|log| agent.module().limit_cut(log));
        self.lock().continues.reads.insert(key, Read { log, changed: stamp, looked: Instant::now(), cut });
        cut
    }

    /// Tells the cut `sessions` to go on once their limit refilled: as each one's log says, else
    /// as `refill` does (the reading of the account it runs with, by id). One whose refill is past goes on now; one
    /// whose refill nobody knows isn't told. How many were.
    pub fn continue_at_refill(&self, sessions: &[String], refill: impl Fn(Agent, &str, u64) -> Option<u64>) -> usize {
        let now = now_ms();
        self.continue_at(sessions, |cut| {
            let account = self.lock().terminal_list.iter().find(|view| view.id == cut.tab).and_then(|view| view.account.clone());
            let at = cut.resets.or_else(|| refill(cut.agent, account.as_deref().unwrap_or(crate::accounts::MAIN), cut.at))?;
            Some(if at <= now { now } else { at.saturating_add(AFTER_REFILL_MS) })
        })
    }

    fn continue_at(&self, sessions: &[String], when: impl Fn(&CutView) -> Option<u64>) -> usize {
        let mut told = 0;
        for cut in self.cuts_among(sessions).into_iter().filter(|cut| !cut.own) {
            let Some(due) = when(&cut) else {
                continue;
            };
            let mut inner = self.lock();
            let waiting = &mut inner.continues.waiting;
            if waiting.iter().any(|one| one.session == cut.session && one.flying) {
                continue;
            }
            waiting.retain(|one| one.session != cut.session);
            waiting.push(Waiting { agent: cut.agent, session: cut.session, path: cut.path, due, cut: cut.at, flying: false, woken: None });
            told += 1;
        }
        if told > 0 {
            self.continues_save();
            self.notify();
        }
        told
    }

    /// The cut sessions whose agent goes on by itself at the refill: ending one would end that.
    pub(super) fn cuts_of_their_own(&self) -> HashSet<String> {
        self.lock().continues.cuts.iter().filter(|(_, _, cut)| cut.own).map(|(_, session, _)| session.clone()).collect()
    }

    fn cuts_among(&self, sessions: &[String]) -> Vec<CutView> {
        views(&self.lock()).into_iter().filter(|cut| sessions.contains(&cut.session)).collect()
    }

    /// The cut `sessions` go on now, with `account` when one is named: each is moved to it first,
    /// as its tab's menu moves it (`tab_move`), one after another. Why the last one that didn't
    /// move stayed, when none did. Off the main thread.
    pub fn continue_now(self: &Arc<Self>, sessions: &[String], account: Option<&str>) -> Result<usize, String> {
        let mut moved: Vec<String> = Vec::new();
        let mut why = None;
        // One that goes on by itself is only moved.
        for cut in self.cuts_among(sessions).into_iter().filter(|cut| account.is_some() || !cut.own) {
            if let Some(account) = account {
                // A chat that didn't come up with the new account says so in itself and stands with
                // the one it had, whose limit is used up: nothing is given to it.
                let stayed = |moved: Option<_>| moved.is_none() && !self.tab_runs_with(cut.tab, account);
                match self.tab_move(cut.tab, account) {
                    Ok(moved) if stayed(moved.as_ref()) => {
                        why = Some(t!("core.move.stayed").to_string());
                        continue;
                    }
                    Ok(_) => {}
                    Err(error) => {
                        why = Some(error);
                        continue;
                    }
                }
            }
            moved.push(cut.session.clone());
            // Told as it stood before the move: a chat closed and opened again has the same log.
            let mut inner = self.lock();
            inner.continues.waiting.retain(|one| one.session != cut.session || one.flying);
            if !inner.continues.waiting.iter().any(|one| one.session == cut.session) {
                inner.continues.waiting.push(Waiting { agent: cut.agent, session: cut.session, path: cut.path, due: now_ms(), cut: cut.at, flying: false, woken: account.map(|_| Instant::now()) });
            }
        }
        self.continues_save();
        self.notify();
        match why {
            Some(why) if moved.is_empty() => Err(why),
            _ => Ok(moved.len()),
        }
    }

    /// `sessions` no longer go on by themselves.
    pub fn continue_let_go(&self, sessions: &[String]) {
        self.lock().continues.waiting.retain(|one| !sessions.contains(&one.session));
        self.continues_save();
        self.notify();
    }

    /// How many sessions wait for their refill, and the first of their moments, by project: a quit
    /// loses the ones it closes over. One that went on meanwhile waits for nothing any more.
    pub(super) fn continues_waiting(&self) -> Vec<(String, u64)> {
        let inner = self.lock();
        let held = &inner.continues;
        let cut = |one: &&Waiting| held.cuts.iter().any(|(agent, session, cut)| *agent == one.agent && *session == one.session && cut.at == one.cut);
        held.waiting.iter().filter(cut).map(|one| (one.path.clone(), one.due)).collect()
    }

    /// The first session whose moment came is given its sentence, the others after it.
    fn continues_due(self: &Arc<Self>, now: u64) {
        self.continues_due_with(
            now,
            |agent, session| if self.agent_on(agent) { self.canvas_place(agent, session) } else { Place::Ended(None) },
            |agent, session| agent.module().log(self, session).and_then(|log| agent.module().limit_cut(&log)).map(|cut| cut.at),
            // A list of choices on the tab's own screen, as Claude Code's menu of what to do at the
            // limit is: a Return would pick from it. Claude Code says `waiting` while that menu
            // stands, which `send_to_agent` heeds; this look needs no word of the agent's.
            |tab, text| if self.shows_choices(tab) { (Some(SendSkip::Dialog), false) } else { self.send_to_agent(tab, text).map_or((Some(SendSkip::Failed), false), |result| (result.skipped, result.pasted)) },
            |path, place| match place {
                Place::Resting(tab) => self.wake_rest(tab),
                Place::Ended(Some(tab)) => self.radio_wake_tab(path, tab),
                _ => false,
            },
        );
    }

    /// `continues_due` with where a session is, its log's cut, the writing and the waking given.
    fn continues_due_with(&self, now: u64, place: impl Fn(Agent, &str) -> Place, cut: impl Fn(Agent, &str) -> Option<u64>, write: impl Fn(u64, &str) -> (Option<SendSkip>, bool), wake: impl Fn(&str, Place) -> bool) {
        let due: Vec<Waiting> = {
            let mut inner = self.lock();
            let waiting = &mut inner.continues.waiting;
            let mut due: Vec<&mut Waiting> = waiting.iter_mut().filter(|one| one.due <= now && !one.flying).collect();
            due.sort_by_key(|one| one.due);
            due.into_iter()
                .map(|one| {
                    one.flying = true;
                    one.clone()
                })
                .collect()
        };
        if due.is_empty() {
            return;
        }
        // Off the disk before anything is written: a crash midway never gives one twice.
        self.continues_save();

        let mut went = false;
        for one in due {
            // One goes at a time: the next a look later.
            let came = if went {
                (Came::Later, one.woken)
            } else if now > one.due.saturating_add(LATE_MS) || !self.continue_kept(&one) || cut(one.agent, &one.session) != Some(one.cut) {
                (Came::Over, None)
            } else {
                self.continue_give(&one, &place, &write, &wake)
            };
            went |= came.0 == Came::Went;

            let mut inner = self.lock();
            let held = &mut inner.continues;
            if came.0 == Came::Went {
                held.gone.insert((one.agent, one.session.clone()), (one.cut, Instant::now()));
            }
            match came.0 {
                Came::Later => {
                    if let Some(kept) = held.waiting.iter_mut().find(|kept| kept.session == one.session) {
                        kept.flying = false;
                        kept.woken = came.1;
                    }
                }
                _ => held.waiting.retain(|kept| kept.session != one.session),
            }
        }
        self.continues_save();
        self.notify();
    }

    /// Whether the user still wants it: it may be let go while others are given.
    fn continue_kept(&self, one: &Waiting) -> bool {
        self.lock().continues.waiting.iter().any(|kept| kept.session == one.session)
    }

    fn continue_give(&self, one: &Waiting, place: &impl Fn(Agent, &str) -> Place, write: &impl Fn(u64, &str) -> (Option<SendSkip>, bool), wake: &impl Fn(&str, Place) -> bool) -> (Came, Option<Instant>) {
        let coming = one.woken.is_some_and(|at| at.elapsed() < WAKES);
        // At work already, by its user's word or its own: its log tells it a moment later.
        if self.lock().scanned.iter().any(|state| state.agent == one.agent && state.id == one.session && state.phase == SessionPhase::Working) {
            return (Came::Later, one.woken);
        }
        match place(one.agent, &one.session) {
            Place::Tab(tab) => match write(tab, &t!("core.continue.prompt")) {
                // Typed and held back by a dialog: it stands in the agent's input.
                (_, true) | (None, _) => (Came::Went, None),
                (Some(SendSkip::Laps | SendSkip::Admin | SendSkip::Gone | SendSkip::Busy | SendSkip::Failed), _) => (Came::Over, None),
                (Some(_), _) => (Came::Later, one.woken),
            },
            to @ (Place::Resting(_) | Place::Ended(Some(_))) => {
                if coming {
                    return (Came::Later, one.woken);
                }
                let woken = wake(&one.path, to).then(Instant::now);
                (Came::Later, woken)
            }
            Place::Unsure => (Came::Later, one.woken),
            // Its agent is still coming up in a new tab: no list has it yet.
            Place::Away | Place::Ended(None) if coming => (Came::Later, one.woken),
            Place::Away | Place::Ended(None) => (Came::Over, None),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::*;

    const SESSION: &str = "0b5f3a52-6c1e-4b0e-9f0a-2f6f0f5f8a11";
    const OTHER: &str = "11111111-2222-4333-8444-555555555555";

    fn core_in(tmp: &Path) -> Arc<Core> {
        Core::new(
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
            Arc::new(|_| {}),
        )
    }

    fn told(core: &Core, session: &str, due: u64) {
        core.lock().continues.waiting.push(Waiting { agent: Agent::Claude, session: session.into(), path: "/p".into(), due, cut: 7, flying: false, woken: None });
    }

    /// Nobody watches an agent go on at night, and what it does can't be taken back: a session goes
    /// on once, after its moment, one at a time, never into a dialog, and never when its log no
    /// longer ends with the cut it was told about.
    #[test]
    fn a_cut_session_goes_on_once_and_only_from_that_cut() {
        let tmp = tempfile::tempdir().unwrap();
        let core = core_in(tmp.path());
        let written: RefCell<Vec<u64>> = RefCell::default();
        let skip: Cell<Option<SendSkip>> = Cell::new(None);
        let give = |now: u64, cut: Option<u64>| {
            core.continues_due_with(
                now,
                |_, session| Place::Tab(if session == SESSION { 1 } else { 2 }),
                |_, _| cut,
                |tab, _| {
                    if skip.get().is_none() {
                        written.borrow_mut().push(tab);
                    }
                    (skip.get(), false)
                },
                |_, _| true,
            )
        };
        told(&core, SESSION, 100);
        told(&core, OTHER, 100);
        give(99, Some(7));
        assert!(written.borrow().is_empty(), "not before its moment");

        skip.set(Some(SendSkip::Dialog));
        give(100, Some(7));
        assert_eq!((written.borrow().len(), core.lock().continues.waiting.len()), (0, 2), "a dialog holds it");

        skip.set(None);
        give(101, Some(7));
        assert_eq!(*written.borrow(), [1], "one at a time");
        give(102, Some(7));
        give(103, Some(7));
        assert_eq!(*written.borrow(), [1, 2], "each once");

        told(&core, SESSION, 200);
        give(200, Some(8));
        told(&core, SESSION, 200);
        give(200, None);
        told(&core, SESSION, 200);
        give(201 + LATE_MS, Some(7));
        assert_eq!((written.borrow().len(), core.lock().continues.waiting.len()), (2, 0), "went on meanwhile, or too late");
    }

    /// A session moved to another account is in no list until its agent is up: its sentence waits.
    #[test]
    fn one_whose_agent_is_coming_up_keeps_its_sentence() {
        let tmp = tempfile::tempdir().unwrap();
        let core = core_in(tmp.path());
        let look = || core.continues_due_with(100, |_, _| Place::Ended(None), |_, _| Some(7), |_, _| (None, false), |_, _| false);
        told(&core, SESSION, 100);
        core.lock().continues.waiting[0].woken = Some(Instant::now());
        look();
        assert_eq!(core.lock().continues.waiting.len(), 1);
        core.lock().continues.waiting[0].woken = None;
        look();
        assert!(core.lock().continues.waiting.is_empty(), "gone for good");
    }

    /// What waits outlives Pitwall, and one let go doesn't come back.
    #[test]
    fn what_waits_is_kept_until_it_is_let_go() {
        let tmp = tempfile::tempdir().unwrap();
        let core = core_in(tmp.path());
        fs::create_dir_all(tmp.path().join("config")).unwrap();
        told(&core, SESSION, 1_000);
        core.continues_save();
        let load = |now| Continues::load(&core.cfg.settings_file, now).waiting.len();
        assert_eq!((load(500), load(1_001 + LATE_MS)), (1, 0));
        core.continue_let_go(&[SESSION.into()]);
        assert_eq!(load(500), 0);
    }
}
