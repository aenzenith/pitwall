//! "İkinci göz": what a card changed, read by another agent before the user calls it done. The
//! reader runs once in the background, read-only and with no session kept, as Posta's drafts do
//! (`once.rs`): the change goes in on stdin (`change.rs`), its answer is JSON of one shape
//! (`answer.rs`). It starts at the user's click, or by itself once a card's turn is over, where the
//! project's settings say so (`ProjectSettings::second_eye`) or the user asked for another look at
//! what was fixed (`Record::again`). Two run at once, the rest wait their turn.
//!
//! What it found is kept per card in `reviews/` beside the settings, readable by the user alone and
//! in no backup: `<card>.base.json`, the project's Git state as the card was given (names and hashes,
//! no text), and `<card>.json`, the findings. Both go with the card, and as it is done. What the user
//! ticks goes to the card's own session and nowhere else (`send_to_agent`): to none that shows a
//! dialog, and to no shell.

mod answer;
mod change;
#[cfg(test)]
mod tests;

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Receiver, Sender};

use serde::Deserialize;

use super::board::{stand, Carry, Card, Column, Stand, CUT_LATE_MS};
use super::canvas::Place;
use super::restore::write_private;
use super::send::SendSkip;
use super::*;
use crate::agent::{Judged, Schema, SessionId};
use answer::{outcome, prompt, FOCUS_MOST, SCHEMA};
pub(in crate::core) use change::{account_key, secret};
use change::{build, closed, take_base, Base};
pub use change::Scope;

const DIR: &str = "reviews";
/// In `reviews/`: the schema's file, and the mark that the user was told where the change goes. No
/// card is ever called so.
const SCHEMA_FILE: &str = "_schema.json";
const TOLD_FILE: &str = "_told";
/// How many read at once, and for how long at most.
const AT_ONCE: usize = 2;
const READS_FOR: Duration = Duration::from_secs(10 * 60);
/// How long a give waits for the record of the project's state before its tab opens.
const BASE_WAIT: Duration = Duration::from_millis(800);
/// Nothing starts by itself with less than this left of the reader's week.
const WEEK_LEAST: f64 = 15.0;
/// How long findings wait for a session that is coming up.
const HELD_FOR: Duration = Duration::from_secs(90);
const NOTE_MOST: usize = 4_000;
/// The size of a review's file, at most.
const FILE_MOST: u64 = 4 * 1024 * 1024;

/// How sure a finding is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Error,
    Risk,
    Suggestion,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Finding {
    /// Its own in the card's review, over every round.
    pub id: u32,
    pub kind: Kind,
    pub title: String,
    pub detail: String,
    /// In the project, by its path from there.
    pub file: Option<String>,
    pub line: Option<u32>,
}

impl Finding {
    fn place(&self) -> Option<String> {
        let file = self.file.as_ref()?;
        Some(self.line.map_or_else(|| file.clone(), |line| format!("{file}:{line}")))
    }
}

/// A finding of the look before, and what this one says of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Earlier {
    #[serde(flatten)]
    pub finding: Finding,
    /// None: the reader said nothing of it.
    pub fixed: Option<bool>,
    pub said: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Outcome {
    Findings { findings: Vec<Finding> },
    /// An answer of another shape, as it was written.
    Text { text: String },
}

/// Why a look came to nothing, or wasn't begun.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Why {
    /// Nothing changed.
    Nothing,
    /// Every changed file is one that is never given.
    Withheld,
    NoGit,
    /// No record of the project as the card was given.
    NoBase,
    Git,
    /// The reader is off, or can't read.
    AgentOff,
    /// It ended without an answer.
    Agent,
    Limit,
    Timeout,
    /// It answered nothing, or that it couldn't look.
    Unread,
    /// The card isn't in review any more, or its folder is gone.
    Gone,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Failed {
    pub why: Why,
    pub reader: Agent,
    pub at: u64,
}

/// What stands beside the findings: what the change may hold beside the card's own work, and what of
/// it the reader wasn't given.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Notes {
    /// Files that had changes of their own as the card was given.
    pub mixed: Vec<String>,
    /// Another card or session worked in the folder too.
    pub others: bool,
    /// Commits that may be others'.
    pub foreign: bool,
    /// How many files the reader was left to read itself.
    pub cut: u32,
    /// How many files were left out because their names can't be read.
    pub unnamed: u32,
    /// Never given: secrets, and what the project's ignore files match.
    pub withheld: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sent {
    /// When it was last sent to, and everything sent since the look.
    pub at: u64,
    pub ids: Vec<u32>,
}

/// A card's review as it is kept: the last look that answered, and the one that failed since.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Record {
    pub writer: Agent,
    pub reader: Agent,
    pub scope: Scope,
    pub focus: String,
    /// 1 for the first look that answered; 0 while none did.
    pub round: u32,
    /// When that look began, and how long it took (ms).
    pub at: u64,
    pub took: u64,
    pub files: u32,
    #[serde(default)]
    pub notes: Notes,
    pub outcome: Option<Outcome>,
    #[serde(default)]
    pub earlier: Vec<Earlier>,
    #[serde(default)]
    pub failed: Option<Failed>,
    #[serde(default)]
    pub sent: Option<Sent>,
    /// "Düzelince yeniden okut": the card is read again once its session is done with it.
    #[serde(default)]
    pub again: bool,
    /// The change that was read (`Change::print`).
    #[serde(default)]
    print: String,
    /// The id the next new finding takes.
    #[serde(default)]
    next: u32,
}

impl Record {
    fn new(writer: Agent, reader: Agent, scope: Scope, focus: String) -> Self {
        Self {
            writer,
            reader,
            scope,
            focus,
            round: 0,
            at: 0,
            took: 0,
            files: 0,
            notes: Notes::default(),
            outcome: None,
            earlier: Vec::new(),
            failed: None,
            sent: None,
            again: false,
            print: String::new(),
            next: 1,
        }
    }

    /// What is still open: the earlier findings not said to be fixed, then the new ones.
    fn open(&self) -> Vec<&Finding> {
        let new = match &self.outcome {
            Some(Outcome::Findings { findings }) => findings.as_slice(),
            _ => &[],
        };
        self.earlier.iter().filter(|earlier| earlier.fixed != Some(true)).map(|earlier| &earlier.finding).chain(new).collect()
    }

    /// What the next look is asked about: all that is open, sent to be fixed or not.
    fn asked_again(&self) -> Vec<Finding> {
        self.open().into_iter().cloned().collect()
    }
}

/// Where a look that goes or waits its turn stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Going {
    pub reader: Agent,
    /// When it began (ms); none while it waits its turn.
    pub since: Option<u64>,
}

/// Why a look that would have started by itself didn't.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Skip {
    /// Too little is left of the reader's week.
    Fuel,
    /// The change is the one read last.
    Same,
}

/// What came of sending the findings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Came {
    Sent,
    /// Its text stands in the agent's input, without its Return.
    Typed,
    /// The session is coming up: they go by themselves once it is.
    Starting,
    Dialog,
    Ended,
    /// It runs outside Pitwall.
    Away,
    /// Where it stands can't be read.
    Unheard,
    Failed,
    /// The card holds no session.
    NoSession,
    /// Nothing was ticked or written.
    Nothing,
}

/// A card's second eye, for the window.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EyeView {
    pub card: String,
    /// The project's state at the give is known: the card's own change can be told.
    pub base: bool,
    pub going: Option<Going>,
    pub record: Option<Record>,
    pub skipped: Option<Skip>,
    /// Findings wait for the session, or (`unsent`) never went.
    pub held: bool,
    pub unsent: Option<Came>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EyesView {
    /// The user was told that the change goes to the reader's provider.
    pub told: bool,
    pub cards: Vec<EyeView>,
}

/// A look that was asked for.
#[derive(Debug, Clone)]
struct Order {
    card: String,
    reader: Agent,
    scope: Scope,
    focus: String,
    /// Nobody clicked: a change read already isn't read again.
    auto: bool,
}

struct Run {
    order: Order,
    since: u64,
    cancel: Arc<AtomicBool>,
    pid: Option<u32>,
}

/// Findings on their way to a session that is coming up.
struct Held {
    /// The session they are for: the card may be given another meanwhile.
    session: String,
    text: String,
    ids: Vec<u32>,
    until: Instant,
}

/// A card that reached review and may be read by itself.
struct Wanted {
    since: u64,
    /// Its session has to be seen at work first: it was just sent what to fix, and the card stays in
    /// review meanwhile (`Card::taken`).
    work_first: bool,
}

#[derive(Default)]
struct State {
    told: bool,
    records: HashMap<String, Record>,
    bases: HashSet<String>,
    queue: VecDeque<Order>,
    running: HashMap<String, Run>,
    wanted: HashMap<String, Wanted>,
    skipped: HashMap<String, Skip>,
    held: HashMap<String, Held>,
    unsent: HashMap<String, Came>,
    /// Pitwall quits: nothing starts any more.
    over: bool,
}

impl State {
    /// Whether a look at card `id` runs or waits its turn.
    fn reads(&self, id: &str) -> bool {
        self.running.contains_key(id) || self.queue.iter().any(|order| order.card == id)
    }
}

pub(super) struct Eyes {
    dir: PathBuf,
    /// A leaf: held for a look or a change, never over a file or another lock.
    state: Mutex<State>,
    /// The readers' sessions, no project's (`Core::lap_sessions`).
    sessions: Arc<Mutex<HashSet<String>>>,
    /// What waits is being looked at (`Core::eyes_tick`).
    busy: AtomicBool,
    /// Held while the schema's file is written: two looks may start at once.
    schema: Mutex<()>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A card's id as the board gives them: no other names a file.
fn own_id(id: &str) -> bool {
    !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
}

impl Eyes {
    /// The reviews kept for `cards`; those of a card that is gone or done are deleted (not when the
    /// board has no card at all: its file may not have been read).
    pub(super) fn load(settings: &Path, cards: &[Card]) -> Self {
        let dir = settings.with_file_name(DIR);
        let mut state = State { told: dir.join(TOLD_FILE).exists(), ..State::default() };
        for file in fs::read_dir(&dir).into_iter().flatten().flatten().map(|entry| entry.path()) {
            let Some(name) = file.file_name().and_then(|name| name.to_str()) else {
                continue;
            };
            let (Some(id), base) = (name.strip_suffix(".base.json").or_else(|| name.strip_suffix(".json")).filter(|id| own_id(id)), name.ends_with(".base.json")) else {
                continue;
            };
            if !cards.is_empty() && !cards.iter().any(|card| card.id == id && card.column != Column::Done) {
                let _ = fs::remove_file(&file);
            } else if base {
                state.bases.insert(id.to_string());
            } else if let Some(record) = crate::files::read_regular_string(&file, FILE_MOST).and_then(|text| serde_json::from_str(&text).ok()) {
                state.records.insert(id.to_string(), record);
            }
        }
        Self { dir, state: Mutex::new(state), sessions: Arc::default(), busy: AtomicBool::new(false), schema: Mutex::new(()) }
    }

    fn record_file(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    fn base_file(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.base.json"))
    }

    fn write<T: Serialize>(&self, file: &Path, value: &T) -> bool {
        let written = serde_json::to_string(value).ok().is_some_and(|json| write_private(file, &json).is_ok());
        #[cfg(unix)]
        if written {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&self.dir, fs::Permissions::from_mode(0o700));
        }
        written
    }

    /// The schema's file, written unless it is there as it should be.
    fn schema_file(&self) -> Option<PathBuf> {
        let _one = locked(&self.schema);
        let file = self.dir.join(SCHEMA_FILE);
        let there = crate::files::read_regular_string(&file, FILE_MOST).is_some_and(|text| text == SCHEMA);
        (there || write_private(&file, SCHEMA).is_ok()).then_some(file)
    }

    /// The card's record as it stands now, onto the disk.
    fn keep(&self, id: &str) {
        let record = locked(&self.state).records.get(id).cloned();
        if let Some(record) = record.filter(|_| own_id(id)) {
            if !self.write(&self.record_file(id), &record) {
                eprintln!("[pitwall] a card's review could not be written");
            }
        }
    }

    fn view(&self) -> EyesView {
        let state = locked(&self.state);
        let mut ids: Vec<&String> = state
            .records
            .keys()
            .chain(&state.bases)
            .chain(state.running.keys())
            .chain(state.queue.iter().map(|order| &order.card))
            .chain(state.skipped.keys())
            .chain(state.held.keys())
            .chain(state.unsent.keys())
            .collect();
        ids.sort_unstable();
        ids.dedup();
        let view = |id: &String| EyeView {
            card: id.clone(),
            base: state.bases.contains(id),
            going: state
                .running
                .get(id)
                .map(|run| Going { reader: run.order.reader, since: Some(run.since) })
                .or_else(|| state.queue.iter().find(|order| order.card == *id).map(|order| Going { reader: order.reader, since: None })),
            record: state.records.get(id).cloned(),
            skipped: state.skipped.get(id).copied(),
            held: state.held.contains_key(id),
            unsent: state.unsent.get(id).copied(),
        };
        EyesView { told: state.told, cards: ids.into_iter().map(view).collect() }
    }
}

/// The record of a project's state being taken for a card about to be given (`Core::eye_taking`):
/// dropped without `keep`, nothing of it stays.
pub(super) struct Taking {
    ready: Receiver<()>,
    keep: Sender<()>,
}

impl Taking {
    /// Waits for it a moment, so that the agent changes nothing before it is taken.
    pub(super) fn wait(&self) {
        let _ = self.ready.recv_timeout(BASE_WAIT);
    }

    /// The card went to its agent: the record is the card's, and what was found of its work before
    /// is over.
    pub(super) fn keep(self) {
        let _ = self.keep.send(());
    }
}

/// Whether another card or session worked in the folder while `card` did. A done card only tells
/// when it was done, so one given before counts too once it was done after: too many are named, never
/// too few.
fn worked_beside(cards: &[Card], scanned: &[SessionState], card: &Card, from: u64) -> bool {
    let near = |path: &str| {
        let (one, other) = (Path::new(path), Path::new(&card.path));
        same_path(path, &card.path) || one.starts_with(other) || other.starts_with(one)
    };
    let by_card = cards.iter().filter(|other| other.id != card.id && other.given_at.is_some() && near(&other.path)).any(|other| match other.column {
        Column::Claude => true,
        Column::Review | Column::Done => other.moved_at >= from,
        Column::Queued => other.given_at.is_some_and(|at| at >= from),
    });
    let by_session = || {
        scanned.iter().any(|state| {
            let latest = state.since.max(state.turn.map(|turn| turn.at));
            card.session.as_deref() != Some(state.id.as_str()) && !state.path.is_empty() && near(&state.path) && (state.phase == SessionPhase::Working || latest.is_some_and(|at| at >= from))
        })
    };
    by_card || by_session()
}

/// What goes to the card's session: the findings ticked (or the whole answer, where it had no
/// findings to tick: once) and the user's note.
fn message(record: &Record, ids: &[u32], note: &str) -> Option<String> {
    let picked: Vec<&Finding> = record.open().into_iter().filter(|finding| ids.contains(&finding.id)).collect();
    let text = match &record.outcome {
        Some(Outcome::Text { text }) if record.sent.is_none() => Some(text),
        _ => None,
    };
    let note: String = note.trim().chars().take(NOTE_MOST).collect();
    if picked.is_empty() && text.is_none() && note.is_empty() {
        return None;
    }
    let reader = record.reader.name();
    let mut out = Vec::new();
    if !picked.is_empty() || text.is_some() {
        out.push(format!("{reader} read the change you made for this task and reported what is below. It only read the code and ran nothing, so any of it may be wrong. Check each point against the code first, fix what holds, and say which ones you left as they were and why."));
    }
    for (at, finding) in picked.iter().enumerate() {
        let kind = match finding.kind {
            Kind::Error => "error",
            Kind::Risk => "risk",
            Kind::Suggestion => "suggestion",
        };
        let place = finding.place().map(|place| format!(" ({place})")).unwrap_or_default();
        let detail = if finding.detail.is_empty() { String::new() } else { format!("\n   {}", finding.detail.replace('\n', "\n   ")) };
        out.push(format!("{}. [{kind}] {}{place}{detail}", at + 1, finding.title));
    }
    out.extend(text.cloned());
    if !note.is_empty() {
        out.push(if out.is_empty() { note } else { format!("The user adds:\n{note}") });
    }
    Some(out.join("\n\n"))
}

impl Core {
    pub fn second_eyes(&self) -> EyesView {
        self.eyes.view()
    }

    fn eyes_changed(&self) {
        self.emit(CoreEvent::SecondEyes(self.eyes.view()));
    }

    /// The readers' sessions: apart from every project's.
    pub(super) fn eye_sessions(&self) -> HashSet<String> {
        locked(&self.eyes.sessions).clone()
    }

    /// The user read that the change goes to the reader's provider: said once.
    pub fn second_eye_told(&self) {
        let new = !std::mem::replace(&mut locked(&self.eyes.state).told, true);
        if new {
            self.eyes.write(&self.eyes.dir.join(TOLD_FILE), &true);
            self.eyes_changed();
        }
    }

    /* ---------- the record at the give ---------- */

    /// Takes the project's Git state on a thread of its own, for a card about to be given.
    pub(super) fn eye_taking(self: &Arc<Self>, card: &Card) -> Taking {
        let (tell, ready) = channel();
        let (keep, kept) = channel();
        let (core, id, path) = (Arc::clone(self), card.id.clone(), card.path.clone());
        thread::spawn(move || {
            let base = take_base(&path, now_ms());
            let _ = tell.send(());
            if kept.recv().is_ok() {
                core.eye_based(&id, base, true);
            }
        });
        Taking { ready, keep }
    }

    /// The state for a card whose work begins otherwise (linked to a session, taken by one, moved to
    /// its agent by hand), unless it has one.
    pub(super) fn eye_base(self: &Arc<Self>, id: &str, path: &str) {
        if !own_id(id) || locked(&self.eyes.state).bases.contains(id) {
            return;
        }
        let (core, id, path) = (Arc::clone(self), id.to_string(), path.to_string());
        thread::spawn(move || {
            let base = take_base(&path, now_ms());
            if base.is_some() {
                core.eye_based(&id, base, false);
            }
        });
    }

    /// Whether the project at `path` was changed since card `id` was given: by its files' and its
    /// commit's names and hashes. Not known: no.
    pub(super) fn eye_moved(&self, id: &str, path: &str) -> bool {
        if !own_id(id) {
            return false;
        }
        let base = crate::files::read_regular_string(&self.eyes.base_file(id), FILE_MOST * 4).and_then(|text| serde_json::from_str::<Base>(&text).ok());
        let Some(base) = base else {
            return false;
        };
        take_base(path, now_ms()).is_some_and(|now| now.head != base.head || now.dirty != base.dirty)
    }

    /// `base` is card `id`'s. `anew`: a new session begins on it, so a record from before and what was
    /// found then are over, though nothing could be taken now.
    fn eye_based(&self, id: &str, base: Option<Base>, anew: bool) {
        if !own_id(id) || !self.board_state().iter().any(|card| card.id == id && card.column != Column::Done) {
            return;
        }
        if anew {
            self.eye_forget(id);
        }
        let Some(base) = base else {
            self.eyes_changed();
            return;
        };
        if self.eyes.write(&self.eyes.base_file(id), &base) {
            locked(&self.eyes.state).bases.insert(id.to_string());
        }
        self.eyes_changed();
    }

    /// Everything of card `id`'s reviews goes: what runs, what waits, its files.
    fn eye_forget(&self, id: &str) {
        {
            let mut state = locked(&self.eyes.state);
            state.records.remove(id);
            state.bases.remove(id);
            state.queue.retain(|order| order.card != id);
            state.wanted.remove(id);
            state.skipped.remove(id);
            state.held.remove(id);
            state.unsent.remove(id);
            if let Some(run) = state.running.get(id) {
                run.cancel.store(true, Ordering::SeqCst);
            }
        }
        if own_id(id) {
            let _ = fs::remove_file(self.eyes.record_file(id));
            let _ = fs::remove_file(self.eyes.base_file(id));
        }
    }

    /// The board changed (`board_told`): the reviews of the cards that are gone or done go with them,
    /// and one that left review isn't read: what waits in line is dropped and a look that began by
    /// itself is called off. One the user started goes on.
    pub(super) fn eyes_follow(&self, cards: &[Card]) {
        let dropped = {
            let mut state = locked(&self.eyes.state);
            let reviewed = |id: &str| cards.iter().any(|card| card.id == id && card.column == Column::Review);
            let before = state.queue.len();
            state.queue.retain(|order| reviewed(&order.card));
            for run in state.running.values().filter(|run| run.order.auto && !reviewed(&run.order.card)) {
                run.cancel.store(true, Ordering::SeqCst);
            }
            state.queue.len() != before
        };
        if dropped {
            self.eyes_changed();
        }
        let over: Vec<String> = {
            let state = locked(&self.eyes.state);
            let known: HashSet<&String> = state.records.keys().chain(&state.bases).chain(state.running.keys()).chain(state.queue.iter().map(|order| &order.card)).collect();
            if known.is_empty() {
                return;
            }
            known.into_iter().filter(|id| !cards.iter().any(|card| card.id == **id && card.column != Column::Done)).cloned().collect()
        };
        for id in &over {
            self.eye_forget(id);
        }
        if !over.is_empty() {
            self.eyes_changed();
        }
    }

    /* ---------- starting ---------- */

    /// The agent that reads `writer`'s work when none is picked: another that is on and can, else the
    /// writer itself.
    fn eye_reader(&self, writer: Agent) -> Option<Agent> {
        let inner = self.lock();
        let can = |agent: &Agent| agents::agent_on(&inner, *agent) && agent.caps().background;
        Agent::ALL.into_iter().filter(|agent| *agent != writer).find(can).or(Some(writer).filter(can))
    }

    /// "Okut": card `id` is read by `reader`, now or once its turn comes.
    pub fn second_eye_read(self: &Arc<Self>, id: &str, reader: Agent, scope: Scope, focus: &str) -> Result<(), Why> {
        if !self.agent_on(reader) || !reader.caps().background {
            return Err(Why::AgentOff);
        }
        if !self.board_state().iter().any(|card| card.id == id && card.column == Column::Review) {
            return Err(Why::Gone);
        }
        let focus = focus.trim().chars().take(FOCUS_MOST).collect();
        self.eye_order(Order { card: id.to_string(), reader, scope, focus, auto: false });
        Ok(())
    }

    fn eye_order(self: &Arc<Self>, order: Order) {
        {
            let mut state = locked(&self.eyes.state);
            if state.reads(&order.card) {
                return;
            }
            state.wanted.remove(&order.card);
            state.skipped.remove(&order.card);
            state.queue.push_back(order);
        }
        self.eyes_pump();
        self.eyes_changed();
    }

    /// Starts what waits while there is room.
    fn eyes_pump(self: &Arc<Self>) {
        loop {
            let (order, cancel) = {
                let mut state = locked(&self.eyes.state);
                if state.over || state.running.len() >= AT_ONCE {
                    return;
                }
                let Some(order) = state.queue.pop_front() else {
                    return;
                };
                let cancel = Arc::new(AtomicBool::new(false));
                state.running.insert(order.card.clone(), Run { order: order.clone(), since: now_ms(), cancel: Arc::clone(&cancel), pid: None });
                (order, cancel)
            };
            let core = Arc::clone(self);
            thread::spawn(move || {
                let since = now_ms();
                let came = core.eye_read(&order, &cancel);
                core.eye_done(&order, &cancel, since, came);
            });
        }
    }

    /// "Durdur": the look at card `id` ends, or never begins. What was found before stays.
    pub fn second_eye_stop(&self, id: &str) {
        {
            let mut state = locked(&self.eyes.state);
            state.queue.retain(|order| order.card != id);
            if let Some(run) = state.running.get(id) {
                run.cancel.store(true, Ordering::SeqCst);
            }
        }
        self.eyes_changed();
    }

    /// "Düzelince yeniden okut".
    pub fn second_eye_again(&self, id: &str, on: bool) {
        let sent = {
            let mut state = locked(&self.eyes.state);
            let Some(record) = state.records.get_mut(id) else {
                return;
            };
            record.again = on;
            record.sent.is_some()
        };
        self.eyes.keep(id);
        if on && sent {
            self.eye_want_taken(id);
        }
        self.eyes_changed();
    }

    /// A card its session took for itself stays in review while that session fixes it, so it never
    /// comes back there: it is looked for at work, then done.
    fn eye_want_taken(&self, id: &str) {
        if self.board_state().iter().any(|card| card.id == id && card.taken && card.column == Column::Review) {
            locked(&self.eyes.state).wanted.insert(id.to_string(), Wanted { since: now_ms(), work_first: true });
        }
    }

    /// A card reached To review: it may be read by itself, once its turn is really over
    /// (`eyes_tick`).
    pub(super) fn eye_reached(&self, id: &str) {
        locked(&self.eyes.state).wanted.insert(id.to_string(), Wanted { since: now_ms(), work_first: false });
    }

    /// The readers end with Pitwall: nothing starts any more, one still being made ready is called
    /// off, and the process groups of the others are the quit's to end.
    pub(super) fn eyes_quit(&self) -> Vec<u32> {
        let mut state = locked(&self.eyes.state);
        state.over = true;
        state.queue.clear();
        for run in state.running.values() {
            run.cancel.store(true, Ordering::SeqCst);
        }
        state.running.values().filter_map(|run| run.pid).collect()
    }

    /* ---------- a look ---------- */

    /// Reads the change of `order`'s card and hands on what came of it: the record as it is now, or
    /// why there is none. `Ok(None)`: nothing new to read.
    fn eye_read(self: &Arc<Self>, order: &Order, cancel: &AtomicBool) -> Result<Option<Record>, Why> {
        let began = now_ms();
        let cards = self.board_state();
        let card = cards.iter().find(|card| card.id == order.card).ok_or(Why::Gone)?;
        // It left review before its turn came: nobody waits for a word of it.
        if card.column != Column::Review {
            cancel.store(true, Ordering::SeqCst);
            return Err(Why::Gone);
        }
        if !self.eye_due(order) {
            cancel.store(true, Ordering::SeqCst);
            return Err(Why::Gone);
        }
        if !Path::new(&card.path).is_dir() {
            return Err(Why::Gone);
        }
        let base: Option<Base> = match order.scope {
            Scope::Card => crate::files::read_regular_string(&self.eyes.base_file(&card.id), FILE_MOST * 4).and_then(|text| serde_json::from_str(&text).ok()),
            Scope::Uncommitted => None,
        };
        let change = build(&card.path, order.scope, base.as_ref())?;
        if change.undone.is_empty() && change.files.iter().all(|file| file.withheld) {
            return Err(Why::Withheld);
        }
        let kept = locked(&self.eyes.state).records.get(&card.id).cloned();
        if order.auto && kept.as_ref().is_some_and(|kept| kept.outcome.is_some() && kept.print == change.print) {
            return Ok(None);
        }

        let from = base.as_ref().map_or_else(|| card.given_at.unwrap_or(card.created_at), |base| base.at);
        let notes = Notes {
            mixed: change.files.iter().filter(|file| file.mixed).map(|file| file.path.clone()).chain(change.undone.iter().cloned()).collect(),
            others: worked_beside(&cards, &self.lock().scanned, card, from),
            foreign: change.foreign,
            cut: change.cut(),
            unnamed: change.unnamed,
            withheld: change.files.iter().filter(|file| file.withheld).map(|file| file.path.clone()).collect(),
        };
        let earlier = kept.as_ref().map(Record::asked_again).unwrap_or_default();
        let mark = crate::start::new_uuid();
        let given = prompt(&change, order.scope, &card.title, &card.note, &order.focus, notes.others, &earlier, super::mail::language(), &mark);
        let next = kept.as_ref().map_or(1, |kept| kept.next);
        let (ended, said) = self.eye_ask(order, &card.path, given, &closed(&change), cancel)?;
        let (outcome, earlier) = outcome(ended, &said, &earlier, next)?;

        let new = match &outcome {
            Outcome::Findings { findings } => findings.len() as u32,
            Outcome::Text { .. } => 0,
        };
        Ok(Some(Record {
            round: kept.as_ref().map_or(0, |kept| kept.round) + 1,
            at: began,
            took: now_ms().saturating_sub(began),
            files: (change.files.len() + change.undone.len()) as u32,
            notes,
            outcome: Some(outcome),
            earlier,
            print: change.print,
            next: next + new,
            ..Record::new(card.agent(), order.reader, order.scope, order.focus.clone())
        }))
    }

    /// Runs the reader over `given` in the project at `path`, with none of the user's MCP servers and
    /// with what is `closed` to it: whether it ended well, and what it said.
    fn eye_ask(&self, order: &Order, path: &str, given: String, closed: &[String], cancel: &AtomicBool) -> Result<(bool, Judged), Why> {
        let agent = order.reader;
        if !self.agent_on(agent) {
            return Err(Why::AgentOff);
        }
        let (start, account) = {
            let inner = self.lock();
            (inner.settings.project(path).start_with(agent), crate::accounts::start_of(&inner.settings, agent, None))
        };
        let home = account.map_err(|_| Why::Agent)?.map(|(_, dir)| dir);
        let program = process::terminal_program(agent.profile().program).ok_or(Why::Agent)?;
        let file = self.eyes.schema_file().ok_or(Why::Agent)?;
        // An npm install's `.cmd` goes through a shell that reads the quotes of the schema.
        let inline = !cfg!(windows) || program.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("exe"));
        let session = (agent.profile().session_id == SessionId::Given).then(crate::start::new_uuid);
        // Codex has no flag that leaves its servers out. Unknown, it isn't started with them.
        let servers = match agent {
            Agent::Codex => self.codex_servers(home.as_deref(), path).ok_or(Why::Agent)?,
            _ => Vec::new(),
        };
        let schema = Schema { text: SCHEMA, file: &file, inline, closed, servers: &servers };
        let args = agent.module().judge_args(self.start_listed(start, home.as_deref()), session.as_deref(), &schema).ok_or(Why::AgentOff)?;
        if let Some(session) = session {
            locked(&self.eyes.sessions).insert(session);
        }

        let apart = Arc::clone(&self.eyes.sessions);
        let read = move |lines: &mut dyn Iterator<Item = String>| {
            let mut said = Judged::default();
            for line in lines {
                agent.module().judged(&line, &mut said);
                if let Some(session) = said.session.take().filter(|session| super::reveal::is_session_id(session)) {
                    locked(&apart).insert(session);
                }
            }
            said
        };
        let started = |pid| {
            let mut state = locked(&self.eyes.state);
            if let Some(run) = state.running.get_mut(&order.card) {
                run.pid = Some(pid);
            }
            // The quit has gathered its pids already.
            if state.over {
                process::kill_tree(pid, true);
            }
        };
        // The change took a while to gather: asked again right before the reader starts.
        if !self.eye_due(order) {
            cancel.store(true, Ordering::SeqCst);
        }
        let job = once::Job { agent, program, args, dir: Path::new(path), account: home.as_deref(), given, limit: READS_FOR };
        match once::run(job, cancel, started, read) {
            Ok((ended, said)) => Ok((ended, said.unwrap_or_default())),
            Err(once::Cut::Timeout) => Err(Why::Timeout),
            // Called off: nothing is said of it (`eye_done`).
            Err(once::Cut::Failed | once::Cut::Cancelled) => Err(Why::Agent),
        }
    }

    /// A look ended: what came of it is kept, and the next in line starts.
    fn eye_done(self: &Arc<Self>, order: &Order, cancel: &AtomicBool, since: u64, came: Result<Option<Record>, Why>) {
        let id = &order.card;
        let writer = self.board_state().iter().find(|card| card.id == *id).map(Card::agent);
        let kept = {
            let mut state = locked(&self.eyes.state);
            state.running.remove(id);
            // Called off, or its card is gone: nothing is kept of it.
            match (came, writer) {
                _ if cancel.load(Ordering::SeqCst) || state.over => false,
                (_, None) => false,
                (Ok(Some(record)), _) => {
                    state.unsent.remove(id);
                    state.records.insert(id.clone(), record);
                    true
                }
                (Ok(None), _) => {
                    state.skipped.insert(id.clone(), Skip::Same);
                    if let Some(record) = state.records.get_mut(id) {
                        record.again = false;
                    }
                    true
                }
                (Err(why), Some(writer)) => {
                    let record = state.records.entry(id.clone()).or_insert_with(|| Record::new(writer, order.reader, order.scope, order.focus.clone()));
                    record.failed = Some(Failed { why, reader: order.reader, at: since });
                    record.again = false;
                    true
                }
            }
        };
        if kept {
            self.eyes.keep(id);
        }
        self.eyes_pump();
        self.eyes_changed();
    }

    /* ---------- by itself ---------- */

    /// The cards that reached review and may be read by themselves, and the findings that wait for a
    /// session, looked at every other second, off the loop's thread.
    pub(super) fn eyes_tick(self: &Arc<Self>, tick: u64) {
        if !tick.is_multiple_of(2) {
            return;
        }
        let (wanted, held): (Vec<String>, Vec<String>) = {
            let state = locked(&self.eyes.state);
            (state.wanted.keys().cloned().collect(), state.held.keys().cloned().collect())
        };
        if (wanted.is_empty() && held.is_empty()) || self.eyes.busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let core = Arc::clone(self);
        thread::spawn(move || {
            for id in wanted {
                core.eye_wanted(&id);
            }
            for id in held {
                core.eye_held(&id);
            }
            core.eyes.busy.store(false, Ordering::SeqCst);
        });
    }

    /// Whether card `id`, which reached review, is read by itself now, later or not at all.
    fn eye_wanted(self: &Arc<Self>, id: &str) {
        let card = self.board_state().into_iter().find(|card| card.id == id && card.column == Column::Review);
        let again = locked(&self.eyes.state).records.get(id).filter(|record| record.again).map(|record| (record.reader, record.scope, record.focus.clone()));
        let order = card.as_ref().and_then(|card| match again {
            Some((reader, scope, focus)) => Some(Order { card: id.to_string(), reader, scope, focus, auto: true }),
            None if self.lock().settings.project(&card.path).second_eye => {
                Some(Order { card: id.to_string(), reader: self.eye_reader(card.agent())?, scope: Scope::Card, focus: String::new(), auto: true })
            }
            None => None,
        });
        let (Some(card), Some(order)) = (card, order) else {
            locked(&self.eyes.state).wanted.remove(id);
            return;
        };
        match self.eye_settled(&card) {
            Some(true) => {}
            Some(false) => {
                locked(&self.eyes.state).wanted.remove(id);
                return;
            }
            None => return,
        }
        self.eye_by_itself(order);
    }

    /// `order` starts by itself, unless the card's own change can't be told or too little is left of
    /// the reader's week (through a night shift, no less than the share the user keeps of it).
    fn eye_by_itself(self: &Arc<Self>, order: Order) {
        let Some(enough) = self.eye_week(order.reader) else {
            return;
        };
        {
            let mut state = locked(&self.eyes.state);
            // The look before is still under way, called off or not: this one is due after it.
            if state.reads(&order.card) {
                return;
            }
            state.wanted.remove(&order.card);
            if order.scope == Scope::Card && !state.bases.contains(&order.card) {
                return;
            }
            if !enough {
                state.skipped.insert(order.card.clone(), Skip::Fuel);
                drop(state);
                self.eyes_changed();
                return;
            }
        }
        self.eye_order(order);
    }

    /// Whether enough is left of `reader`'s week for a look nobody asked for: none while it is unread
    /// through a night shift, which waits for a reading or for the shift's end. Unread outside one, it
    /// isn't known to be low.
    fn eye_week(&self, reader: Agent) -> Option<bool> {
        let now = now_ms();
        match (self.laps_week_left(reader, now), self.night_keep(now)) {
            (None, Some(_)) => None,
            (None, None) => Some(true),
            (Some(left), keep) => Some(left >= keep.map_or(WEEK_LEAST, |keep| keep.max(WEEK_LEAST))),
        }
    }

    /// Whether `order`, its turn come, is still to be read. One the user started is; one that began by
    /// itself only while what began it still holds: its card in review, the project's switch or the
    /// card's own "read again", its reader on, enough left of the week.
    fn eye_due(&self, order: &Order) -> bool {
        if !order.auto {
            return true;
        }
        let Some(card) = self.board_state().into_iter().find(|card| card.id == order.card && card.column == Column::Review) else {
            return false;
        };
        let again = locked(&self.eyes.state).records.get(&order.card).is_some_and(|record| record.again);
        if !self.agent_on(order.reader) || !(again || self.lock().settings.project(&card.path).second_eye) {
            return false;
        }
        let enough = self.eye_week(order.reader);
        let mut state = locked(&self.eyes.state);
        match enough {
            Some(true) => return true,
            Some(false) => {
                state.skipped.insert(order.card.clone(), Skip::Fuel);
            }
            // Asked again once the week was read, unless the card came back to review meanwhile.
            None => {
                state.wanted.entry(order.card.clone()).or_insert(Wanted { since: now_ms(), work_first: false });
            }
        }
        false
    }

    /// Whether the work on `card` is over: none while its session is at it, in the background too, or
    /// can't be told; `false` when the user cut its turn, which nothing reads by itself.
    fn eye_settled(&self, card: &Card) -> Option<bool> {
        let now = now_ms();
        // It may still be found that its usage limit cut it, which takes it back out of review.
        if now.saturating_sub(card.moved_at) < CUT_LATE_MS {
            return None;
        }
        let Some(session) = card.session.as_deref() else {
            return Some(true);
        };
        let running = self.running_of(card.agent());
        let scanned = self.lock().scanned.iter().find(|state| state.id == session).cloned();
        let stood = stand(session, scanned.as_ref(), running.as_ref(), card.ran);
        let behind = scanned.as_ref().is_some_and(|state| state.background.is_some() || state.helping > 0);
        let mut state = locked(&self.eyes.state);
        let wanted = state.wanted.get_mut(&card.id)?;
        match stood {
            Stand::Busy => {
                wanted.work_first = false;
                None
            }
            Stand::Interrupted => Some(false),
            // Its work wasn't seen to begin: let go after a while.
            Stand::Over(_) | Stand::Ended if wanted.work_first => (now.saturating_sub(wanted.since) > 10 * 60_000).then_some(false),
            Stand::Ended => Some(true),
            Stand::Over(_) if behind => None,
            Stand::Over(_) => card.rested.then_some(true),
            Stand::Unknown => (now.saturating_sub(wanted.since) > 60 * 60_000).then_some(false),
        }
    }

    /* ---------- the findings, sent ---------- */

    /// The findings `ids` of card `id` and `note` go to the card's session as one message. `resume`:
    /// a session that ended is continued first.
    pub fn second_eye_send(self: &Arc<Self>, id: &str, ids: &[u32], note: &str, resume: bool) -> Came {
        let text = {
            let mut state = locked(&self.eyes.state);
            state.unsent.remove(id);
            if state.held.contains_key(id) {
                return Came::Starting;
            }
            state.records.get(id).and_then(|record| message(record, ids, note))
        };
        let Some(text) = text else {
            return Came::Nothing;
        };
        let Some(session) = self.eye_session(id) else {
            return Came::NoSession;
        };
        let mut came = self.eye_give(id, &text);
        if came == Came::Ended && resume {
            let card = self.board_state().into_iter().find(|card| card.id == id);
            // Never a second time where it may still run, nor as a new session.
            let ended = card.is_some_and(|card| self.carry_of(&card) == Carry::Resume);
            came = if ended && self.board_give(id, Give::Continue, None).is_ok() { Came::Starting } else { Came::Failed };
        }
        match came {
            Came::Sent | Came::Typed => self.eye_sent(id, ids.to_vec()),
            Came::Starting => {
                locked(&self.eyes.state).held.insert(id.to_string(), Held { session, text, ids: ids.to_vec(), until: Instant::now() + HELD_FOR });
                self.eyes_changed();
            }
            _ => self.eyes_changed(),
        }
        came
    }

    /// The session card `id` holds now.
    fn eye_session(&self, id: &str) -> Option<String> {
        self.board_state().into_iter().find(|card| card.id == id)?.session
    }

    fn eye_sent(&self, id: &str, ids: Vec<u32>) {
        let again = {
            let mut state = locked(&self.eyes.state);
            state.held.remove(id);
            let Some(record) = state.records.get_mut(id) else {
                return;
            };
            let mut all = record.sent.take().map(|sent| sent.ids).unwrap_or_default();
            all.extend(ids);
            all.sort_unstable();
            all.dedup();
            record.sent = Some(Sent { at: now_ms(), ids: all });
            record.again
        };
        self.eyes.keep(id);
        if again {
            self.eye_want_taken(id);
        }
        self.eyes_changed();
    }

    /// Findings that wait for their session are tried again.
    fn eye_held(self: &Arc<Self>, id: &str) {
        let Some((session, text, ids, late)) = locked(&self.eyes.state).held.get(id).map(|held| (held.session.clone(), held.text.clone(), held.ids.clone(), Instant::now() >= held.until)) else {
            return;
        };
        // The card went to another session meanwhile: they aren't that one's.
        let came = if self.eye_session(id).as_ref() == Some(&session) { self.eye_give(id, &text) } else { Came::Failed };
        match came {
            Came::Sent | Came::Typed => return self.eye_sent(id, ids),
            // Coming up: its shell stands at its prompt, or its hook hasn't spoken yet.
            Came::Starting | Came::Ended | Came::Unheard if !late => return,
            came => {
                let mut state = locked(&self.eyes.state);
                state.held.remove(id);
                state.unsent.insert(id.to_string(), if came == Came::Starting { Came::Failed } else { came });
            }
        }
        self.eyes_changed();
    }

    fn eye_give(self: &Arc<Self>, id: &str, text: &str) -> Came {
        self.eye_give_with(
            id,
            text,
            |agent, session| if self.agent_on(agent) { self.canvas_place(agent, session) } else { Place::Unsure },
            |tab, text| self.send_to_agent(tab, text).map_or((Some(SendSkip::Failed), false), |result| (result.skipped, result.pasted)),
            |tab| self.wake_rest(tab),
        )
    }

    /// `eye_give` with where a session is, the writing and the waking given.
    fn eye_give_with(&self, id: &str, text: &str, place: impl Fn(Agent, &str) -> Place, write: impl Fn(u64, &str) -> (Option<SendSkip>, bool), wake: impl Fn(u64) -> bool) -> Came {
        let Some((agent, session)) = self.board_state().iter().find(|card| card.id == id).and_then(|card| Some((card.agent(), card.session.clone()?))) else {
            return Came::NoSession;
        };
        match place(agent, &session) {
            Place::Tab(tab) => match write(tab, text) {
                (_, true) => Came::Typed,
                (None, _) => Came::Sent,
                (Some(SendSkip::Dialog), _) => Came::Dialog,
                (Some(SendSkip::Resting), _) => {
                    wake(tab);
                    Came::Starting
                }
                (Some(SendSkip::Starting), _) => Came::Starting,
                (Some(SendSkip::Ended), _) => Came::Ended,
                (Some(SendSkip::Unknown | SendSkip::Unhooked), _) => Came::Unheard,
                (Some(_), _) => Came::Failed,
            },
            Place::Resting(tab) if wake(tab) => Came::Starting,
            Place::Resting(_) => Came::Failed,
            Place::Away => Came::Away,
            Place::Ended(_) => Came::Ended,
            Place::Unsure => Came::Unheard,
        }
    }
}
