//! The night shift: the cards the user lined up from "Up next", given one after another between
//! two hours while they are away (the board's "Gece vardiyası"). What is decided is `Shift::step`,
//! from what the core sees (`World`) and the clock alone; what is done about it is `Core`'s, below.
//!
//! One card at a time in a project's folder, and one an agent. A card is given with the very start
//! its plan showed, through the board's own way (`board_give_night`), and is in `night.json` as on
//! its way before that, so that nothing gives it twice. A card done is the board's word (it is in
//! review), never a guess: one its usage limit cut isn't, and goes on at the refill
//! (`continues.rs`). A dialog is answered by nobody: two minutes of it, and that project gets
//! nothing more that night. An agent gets nothing once the week's share the user keeps is reached,
//! nor while its limits can't be read.
//!
//! The time a card runs is added up look by look, never the clock's difference: a Mac that slept
//! or a clock that was moved ends no card's patience. The hours are the clock's.
//!
//! `night.json` beside the settings, readable by the user alone and in no backup: the cards by
//! their ids, a print of each one's words, how each starts, what came of it, counts, moments and a
//! permission's tool by its name. No title, no text.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::board::{Card, Column, Stand};
use super::card_costs::CardEstimate;
use super::continues::{AFTER_REFILL_MS, LATE_MS};
use super::restore::write_private;
use super::sessions::Running;
use super::signals::{next_at, Signal};
use super::*;
use crate::awake::Awake;
use crate::claude::TurnKind;
use crate::start::{CodexMode, Mode, Start};
use crate::usage::{Status, UsageState};

const FILE: &str = "night.json";
const LOCK: &str = "night.lock";
/// Every how many ticks the shift is looked at.
const LOOK: u64 = 5;
/// The longest one look adds to a card's time.
const STEP_MS: u64 = 15_000;
const MINUTE_MS: u64 = 60_000;
const DAY_MINUTES: u32 = 24 * 60;
/// How long a dialog stands before its project is let be.
const ASK_MS: u64 = 2 * MINUTE_MS;
/// An agent that hasn't come up after this never will.
const OPEN_MS: u64 = 10 * MINUTE_MS;
/// A card at work this long is left to the user.
const LONG_MS: u64 = 180 * MINUTE_MS;
/// How long a card stands in review before the next is given: a limit's cut may be told late.
const REST_MS: u64 = 10_000;
/// The same after a start: its session's tab may be coming back.
const REST_AFTER_START_MS: u64 = 60_000;
/// A cut card told to go on that still stands this long after its refill waits for the user.
const STUCK_MS: u64 = 40 * MINUTE_MS;
/// A look this long after the one before: the Mac slept, or Pitwall was closed.
const AWAY_MS: u64 = 5 * MINUTE_MS;
/// A reading older than this says nothing of what is left (they are read every half hour).
const READING_MS: u64 = 90 * MINUTE_MS;
/// A session this used up is.
const FULL: f64 = 99.5;
/// How long after the end the last counts are still taken in.
const SETTLE_MS: u64 = 10 * MINUTE_MS;
/// How long after the end the morning may take to come.
const MORNING_MS: u64 = 12 * 60 * MINUTE_MS;
/// The running cards' times are written down this often.
const SAVE_MS: u64 = MINUTE_MS;
const EVENTS_MAX: usize = 200;
pub const CARDS_MAX: usize = 40;
/// Never less than this left to the user is offered, nor more kept than a week.
const KEEP_MAX: u8 = 95;

/// What the user set for the shift; the last ones are offered the next time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Rules {
    /// Minutes into the day, on this Mac's clock.
    pub from: u32,
    pub to: u32,
    /// Percent of each agent's week that is left alone.
    pub keep: u8,
    /// Claude's cards not given yet go to Codex while Claude has nothing left.
    pub codex: bool,
    /// A card that waits on the user holds only its own project, not the whole shift.
    pub move_on: bool,
    /// The computer is kept from sleeping until the last card ends.
    pub awake: bool,
    /// A permission or a question is told at night too.
    pub tell: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Self { from: 23 * 60, to: 7 * 60, keep: 35, codex: false, move_on: true, awake: true, tell: false }
    }
}

impl Rules {
    fn fits(&self) -> bool {
        self.from < DAY_MINUTES && self.to < DAY_MINUTES && self.from != self.to && self.keep <= KEEP_MAX
    }

    /// When a shift set at `now` starts and ends: now, when the hours run already.
    fn hours(&self, now: u64) -> Option<(u64, u64)> {
        let (from, to) = (next_at(now, self.from)?, next_at(now, self.to)?);
        // The end comes first: `now` is between the two.
        if to < from {
            return Some((now, to));
        }
        Some((from, next_at(from, self.to)?))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Stage {
    /// Not given yet.
    Waiting,
    /// On its way: written down before its tab opens.
    Giving,
    Running,
    /// In review.
    Done,
    /// Up next again: it wasn't worked on (`why`).
    Back,
}

/// Why a card isn't given, or came back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Why {
    /// Its agent never came up.
    NotOpened,
    /// It couldn't be started.
    Refused,
    /// Pitwall ended as it was being given: whether it was is not known, so it isn't again.
    Crash,
    /// A card before it in the same project isn't over, or waits on the user.
    Project,
    /// An agent of the user's works there.
    Busy,
    /// Its agent is at another card.
    Agent,
    /// Another card waits on the user, and the shift waits with it.
    Asked,
    /// The session's limit is used up, or its agent stands cut by it: until its refill (`until`).
    Refill,
    /// The week's share the user keeps is reached.
    Share,
    /// Its limits can't be read.
    NoReading,
    Off,
    NotListed,
    /// The hours were over first.
    Hours,
    /// The user ended the shift first.
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Ask {
    Question,
    Permission,
    /// It came up and did nothing with its card.
    Idle,
    /// It was told to go on at the refill and didn't.
    Cut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Cut {
    pub at: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resets: Option<u64>,
    /// It was told to go on then, once.
    #[serde(default)]
    told: bool,
    /// Its refill passed while the Mac slept or Pitwall was closed, too long ago for that word: it
    /// is told once more.
    #[serde(default)]
    anew: bool,
    /// When it was last told, or woke to be; before that, when it was first seen.
    #[serde(default)]
    told_at: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub card: String,
    pub path: String,
    /// The print of its words as the plan showed them (`print_of`).
    print: String,
    pub start: Start,
    /// The user put it in beside another card of its project, warned.
    #[serde(default)]
    pub second: bool,
    pub stage: Stage,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<Why>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub given_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<u64>,
    /// What it waits on the user with, since when, and the permission's tool.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<Ask>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub asked_at: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    /// It waited on the user once: its project gets no other card this shift, whatever comes after.
    #[serde(default)]
    pub held: bool,
    /// At work for over three hours.
    #[serde(default)]
    pub long: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cut: Option<Cut>,
    /// Handed from Claude to Codex.
    #[serde(default)]
    pub handed: bool,
    /// Pitwall closed while it was at work, and nothing says it finished.
    #[serde(default)]
    pub half: bool,
    /// What it took, as counted (`card_costs.rs`).
    #[serde(default)]
    pub ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub share: Option<f64>,
    /// The board's own moment of the give: another one is the user's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    board_given: Option<u64>,
    #[serde(default)]
    ran_ms: u64,
    #[serde(default)]
    asked_ms: u64,
    #[serde(default)]
    rest_ms: u64,
    /// Its turn is over, and work it left in the background goes on: its folder isn't free yet.
    #[serde(default)]
    behind: bool,
    /// Read from the file: it was under way when Pitwall ended.
    #[serde(skip)]
    found: bool,
}

impl Item {
    fn new(card: String, path: String, print: String, start: Start, second: bool) -> Self {
        Self {
            card,
            path,
            print,
            start,
            second,
            stage: Stage::Waiting,
            why: None,
            until: None,
            given_at: None,
            ended_at: None,
            ask: None,
            asked_at: None,
            tool: None,
            held: false,
            long: false,
            cut: None,
            handed: false,
            half: false,
            ms: 0,
            share: None,
            board_given: None,
            ran_ms: 0,
            asked_ms: 0,
            rest_ms: 0,
            behind: false,
            found: false,
        }
    }

    fn under_way(&self) -> bool {
        matches!(self.stage, Stage::Giving | Stage::Running)
    }

    /// Its agent is taken by it: not while it waits on the user, nor once it ran too long, nor for
    /// what it left in the background (a server it started would hold the whole night up).
    fn takes_agent(&self) -> bool {
        self.under_way() && self.ask.is_none() && !self.long && !self.behind
    }

    /// The shift goes on for it. A cut one, only while its refill comes before the end.
    fn holds(&self, now: u64, end: u64) -> bool {
        self.takes_agent() && self.cut.is_none_or(|cut| now < end && cut.resets.is_none_or(|at| at < end)) || (self.under_way() && (self.long || self.behind) && self.ask.is_none() && now < end)
    }
}

/// What happened, for the list beside the cards.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Happened {
    Started,
    Given,
    /// A card went to the other agent before it was given.
    Handed,
    Done,
    Asked,
    /// The limit cut it.
    Cut,
    /// It went on after a cut.
    WentOn,
    Back,
    /// The user took it: given, edited, moved or deleted by hand.
    Left,
    Long,
    /// An agent reached the share the user keeps.
    Share,
    /// The Mac slept, or Pitwall was closed.
    Away,
    /// No card is given from here on.
    Stopping,
    Ended,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub at: u64,
    pub kind: Happened,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub card: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<Agent>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<Why>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<Ask>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
    /// A refill's moment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<u64>,
    /// How long: a card's work, or an absence.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ms: Option<u64>,
}

impl Event {
    fn of(at: u64, kind: Happened) -> Self {
        Self { at, kind, card: None, agent: None, why: None, ask: None, tool: None, until: None, ms: None }
    }

    fn card(at: u64, kind: Happened, item: &Item) -> Self {
        Self { card: Some(item.card.clone()), agent: Some(item.start.agent), ..Self::of(at, kind) }
    }
}

/// An agent's week as last read in the shift, the account in use whose week it is, and what the
/// shift saw used of it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct WeekSeen {
    used: f64,
    #[serde(default)]
    refill: Option<u64>,
    #[serde(default)]
    account: Option<String>,
    spent: f64,
}

impl WeekSeen {
    /// The week as read now. Only what was used within one account's week, or of its new one once it
    /// refilled, is the shift's: another account's use was there before, and a lower share of the
    /// same week is an older reading of it.
    fn read(&mut self, used: f64, refill: Option<u64>, account: Option<&String>) {
        if account.is_some() && self.account.is_some() && self.account.as_ref() != account {
            (self.used, self.refill, self.account) = (used, refill, account.cloned());
            return;
        }
        // The moment is told anew with each reading, seconds apart.
        let refilled = match (self.refill, refill) {
            (Some(was), Some(is)) => is > was.saturating_add(60 * 60 * 1000),
            _ => used < self.used,
        };
        if refilled {
            (self.used, self.refill) = (0.0, refill);
        }
        self.spent += (used - self.used).max(0.0);
        self.used = self.used.max(used);
        self.refill = refill.or(self.refill);
        self.account = account.cloned().or(self.account.take());
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Shift {
    rules: Rules,
    starts: u64,
    ends: u64,
    begun: bool,
    /// The user said no card after the ones at work.
    stopping: bool,
    #[serde(default)]
    ended: Option<u64>,
    /// The user ended it by hand: nothing to tell them.
    #[serde(default)]
    by_hand: bool,
    #[serde(default)]
    told: bool,
    #[serde(default)]
    seen: bool,
    items: Vec<Item>,
    #[serde(default)]
    events: Vec<Event>,
    #[serde(default)]
    weeks: BTreeMap<Agent, WeekSeen>,
    /// The agents whose kept share was reached, told once each.
    #[serde(default)]
    shared: Vec<Agent>,
    /// The last look.
    last: u64,
}

/// An agent's limits as last read: its session's and its week's share used, each with its refill.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Reading {
    session: Option<(f64, Option<u64>)>,
    week: Option<(f64, Option<u64>)>,
}

/// What of the week is left, a week whose refill passed since the reading being full. The laps'
/// fuel guard and the night's kept share both go by it.
pub(super) fn week_left(week: (f64, Option<u64>), now: u64) -> f64 {
    if week.1.is_some_and(|at| at <= now) {
        100.0
    } else {
        (100.0 - week.0).max(0.0)
    }
}

/// Where a card's session stands.
#[derive(Debug, Clone, PartialEq)]
enum Now {
    Working,
    /// Its turn is over, work it left in the background isn't.
    Behind,
    Asking { ask: Ask, tool: Option<String>, since: u64 },
    /// `goes`: it was told to go on, or goes on by itself.
    Cut { at: u64, resets: Option<u64>, goes: bool },
    /// At rest, or nothing is known; `finished`: its turn is known to have ended.
    Quiet { finished: bool },
}

/// A card as the board and its session have it.
#[derive(Debug, Clone, PartialEq)]
struct Seen {
    path: String,
    print: String,
    column: Column,
    given: Option<u64>,
    scheduled: bool,
    session: bool,
    worked: bool,
    now: Now,
    spent: Option<(u64, Option<f64>)>,
}

/// All a step goes by.
#[derive(Debug, Clone, Default)]
struct World {
    cards: HashMap<String, Seen>,
    on: HashSet<Agent>,
    fuel: HashMap<Agent, Reading>,
    /// The account in use each of those is of.
    accounts: HashMap<Agent, String>,
    listed: HashSet<String>,
    /// Folders an agent not the shift's is at work in.
    busy: Vec<String>,
    /// How each project starts Codex.
    codex: HashMap<String, Start>,
    /// Where those folders really are: one may be listed by a link too.
    real: HashMap<String, PathBuf>,
}

impl World {
    /// `meet`, by where the two folders really are.
    fn meet(&self, a: &str, b: &str) -> bool {
        let real = |path: &str| self.real.get(path).cloned().unwrap_or_else(|| path.into());
        met(&real(a), &real(b))
    }
}

/// Where the folder `path` really is; as it is written while that can't be told. Not under a lock.
fn real(path: &str) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.into())
}

/// What a step asks for.
#[derive(Debug, Clone, PartialEq)]
enum Act {
    Give { card: String, print: String, start: Start },
    /// Its agent hasn't come up: back to "Up next", its tab closed, unless an agent runs there.
    Back { card: String },
    /// Told to go on at its refill.
    GoOn { card: String },
}

/// Two folders where one agent's work may meet another's: the same, or one inside the other.
fn meet(a: &str, b: &str) -> bool {
    met(Path::new(a), Path::new(b))
}

fn met(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

/// `start` handed to Codex as its project starts it. Claude's plan mode writes nothing, and so does
/// what takes its place.
fn to_codex(start: Start, project: Start) -> Start {
    let mut codex = project;
    if start.mode == Mode::Plan {
        codex.codex.mode = CodexMode::ReadOnly;
    }
    codex
}

/// A card's words, by a print of them.
fn print_of(card: &Card) -> String {
    let mut hash = Sha256::new();
    hash.update(card.title.as_bytes());
    hash.update([0]);
    hash.update(card.note.as_bytes());
    for image in &card.images {
        hash.update(image.n.to_le_bytes());
    }
    hash.finalize().iter().take(8).map(|byte| format!("{byte:02x}")).collect()
}

impl Shift {
    fn new(rules: Rules, items: Vec<Item>, now: u64) -> Option<Self> {
        let (starts, ends) = rules.hours(now)?;
        Some(Self { rules, starts, ends, begun: false, stopping: false, ended: None, by_hand: false, told: false, seen: false, items, events: Vec::new(), weeks: BTreeMap::new(), shared: Vec::new(), last: now })
    }

    fn note(&mut self, event: Event) {
        self.events.push(event);
        let over = self.events.len().saturating_sub(EVENTS_MAX);
        self.events.drain(..over);
    }

    fn item(&mut self, card: &str) -> Option<&mut Item> {
        self.items.iter_mut().find(|item| item.card == card)
    }

    /// Why `agent` can be given nothing now, and until when that is.
    fn barred(&self, agent: Agent, world: &World, now: u64) -> Option<(Why, Option<u64>)> {
        if !world.on.contains(&agent) {
            return Some((Why::Off, None));
        }
        // Without its week nothing tells how much of it is left.
        let Some((fuel, week)) = world.fuel.get(&agent).and_then(|fuel| Some((fuel, fuel.week?))) else {
            return Some((Why::NoReading, None));
        };
        if week_left(week, now) <= f64::from(self.rules.keep) {
            return Some((Why::Share, week.1));
        }
        // One of its own stands cut: the next would be too.
        if let Some(cut) = self.items.iter().find(|item| item.takes_agent() && item.start.agent == agent).and_then(|item| item.cut) {
            return Some((Why::Refill, cut.resets));
        }
        let full = fuel.session.filter(|(used, refill)| *used >= FULL && refill.is_none_or(|at| at > now));
        full.map(|(_, refill)| (Why::Refill, refill))
    }

    /// Why the folder of `item` can't take a card now.
    fn folder(&self, item: &Item, world: &World) -> Option<Why> {
        if !world.listed.contains(&item.path) {
            return Some(Why::NotListed);
        }
        // One that waited on the user or ran too long leaves its project alone for the night.
        let holds = |other: &Item| other.under_way() || other.held || other.half || other.long;
        if self.neighbours(item, world).any(holds) || self.before(item, world).any(|other| other.stage != Stage::Done) {
            return Some(Why::Project);
        }
        world.busy.iter().any(|path| world.meet(path, &item.path)).then_some(Why::Busy)
    }

    /// The other cards of `item`'s folder.
    fn neighbours<'a>(&'a self, item: &'a Item, world: &'a World) -> impl Iterator<Item = &'a Item> {
        self.items.iter().filter(|other| other.card != item.card && world.meet(&other.path, &item.path))
    }

    /// Those lined up before it: they go first, whatever agent each is for.
    fn before<'a>(&'a self, item: &'a Item, world: &'a World) -> impl Iterator<Item = &'a Item> {
        self.items.iter().take_while(|other| other.card != item.card).filter(|other| world.meet(&other.path, &item.path))
    }

    /// Whether something that keeps a waiting card back may pass before the end.
    fn may_pass(&self, why: Why, until: Option<u64>, item: &Item, world: &World, now: u64) -> bool {
        match why {
            // A card of its project that waits on the user holds it until morning, and so does one
            // before it that won't go any more.
            Why::Project => {
                let gone = |other: &Item| other.stage == Stage::Back || other.stage == Stage::Waiting && !self.has_hope(other, world, now);
                !self.neighbours(item, world).any(|other| other.held || other.half || other.long) && !self.before(item, world).any(gone)
            }
            Why::Refill | Why::Share => until.is_none_or(|at| at < self.ends) && !(why == Why::Share && until.is_none()),
            Why::Off | Why::NotListed => false,
            _ => true,
        }
    }

    /// Whether Codex may take a card of Claude's that `why` keeps back.
    fn hands(&self, item: &Item, why: Why, world: &World) -> bool {
        self.rules.codex && item.start.agent == Agent::Claude && matches!(why, Why::Refill | Why::Share) && world.on.contains(&Agent::Codex) && world.codex.contains_key(&item.path)
    }

    /// One look: what changed is taken in, what is to be done comes back.
    fn step(&mut self, world: &World, now: u64) -> Vec<Act> {
        let gone = now.saturating_sub(self.last);
        let step = gone.min(STEP_MS);
        let mut acts = Vec::new();

        if let Some(ended) = self.ended {
            self.last = now;
            if now.saturating_sub(ended) < SETTLE_MS {
                self.count(world);
            }
            return acts;
        }
        if self.begun && gone >= AWAY_MS {
            self.note(Event { ms: Some(gone), ..Event::of(now, Happened::Away) });
            // A session told to go on at a refill nobody was there for is let go (`continues.rs`).
            let last = self.last;
            let missed = |at: u64| at.saturating_add(AFTER_REFILL_MS) >= last && now > at.saturating_add(AFTER_REFILL_MS + LATE_MS);
            for cut in self.items.iter_mut().filter(|item| item.stage == Stage::Running).filter_map(|item| item.cut.as_mut()) {
                if cut.told && cut.resets.is_some_and(missed) {
                    (cut.anew, cut.told_at) = (true, now);
                }
            }
        }
        self.last = now;

        self.let_go(world, now);
        if !self.begun {
            if self.items.is_empty() {
                (self.ended, self.seen, self.told) = (Some(now), true, true);
                return acts;
            }
            if now < self.starts {
                self.wait_why(world, now);
                return acts;
            }
            self.begun = true;
            self.note(Event::of(now, Happened::Started));
        }

        self.count(world);
        for at in 0..self.items.len() {
            if self.items[at].stage == Stage::Giving && self.items[at].found {
                self.found_giving(at, world, now);
            }
            if matches!(self.items[at].stage, Stage::Running | Stage::Done) {
                self.follow(at, world, now, step, &mut acts);
            }
        }
        // A card at work the user took out of the agent's hands.
        self.items.retain(|item| item.path != GONE);

        self.wait_why(world, now);
        if !self.stopping && now < self.ends {
            self.pick(world, now, &mut acts);
        }

        let more = !self.stopping && now < self.ends && self.items.iter().any(|item| item.stage == Stage::Waiting && self.has_hope(item, world, now));
        if !more && !self.items.iter().any(|item| item.holds(now, self.ends)) {
            self.end(now);
        }
        acts
    }

    /// The cards that wait and that the user took by hand leave the plan.
    fn let_go(&mut self, world: &World, now: u64) {
        let (mut kept, mut left) = (Vec::new(), Vec::new());
        for item in std::mem::take(&mut self.items) {
            let ours = item.stage != Stage::Waiting || world.cards.get(&item.card).is_some_and(|card| card.column == Column::Queued && card.path == item.path && card.print == item.print && !card.scheduled);
            if ours { &mut kept } else { &mut left }.push(item);
        }
        self.items = kept;
        for item in left {
            self.note(Event::card(now, Happened::Left, &item));
        }
    }

    /// What the agents' weeks and the cards took so far.
    fn count(&mut self, world: &World) {
        for (agent, fuel) in &world.fuel {
            let Some((used, refill)) = fuel.week else {
                continue;
            };
            let account = world.accounts.get(agent);
            self.weeks.entry(*agent).or_insert_with(|| WeekSeen { used, refill, account: account.cloned(), spent: 0.0 }).read(used, refill, account);
        }
        for item in &mut self.items {
            if let (Stage::Running | Stage::Done, Some((ms, share))) = (item.stage, world.cards.get(&item.card).and_then(|card| card.spent)) {
                (item.ms, item.share) = (ms.max(item.ms), share.or(item.share));
            }
        }
    }

    /// One Pitwall ended while giving: at work it goes on being followed; up next still, it may
    /// have been started all the same, and isn't again.
    fn found_giving(&mut self, at: usize, world: &World, now: u64) {
        let item = &mut self.items[at];
        let taken = world.cards.get(&item.card).filter(|card| matches!(card.column, Column::Claude | Column::Review) && card.given >= item.given_at);
        if taken.is_some() {
            item.stage = Stage::Running;
            return;
        }
        (item.stage, item.why) = (Stage::Back, Some(Why::Crash));
        let event = Event { why: Some(Why::Crash), ..Event::card(now, Happened::Back, item) };
        self.note(event);
    }

    /// The card at `at`, given before, as it stands now.
    fn follow(&mut self, at: usize, world: &World, now: u64, step: u64, acts: &mut Vec<Act>) {
        let item = &mut self.items[at];
        let Some(card) = world.cards.get(&item.card).filter(|card| card.path == item.path) else {
            return self.left(at, now);
        };
        if item.board_given.is_none() {
            item.board_given = card.given;
        }
        if card.given != item.board_given {
            return self.left(at, now);
        }
        if item.stage == Stage::Done {
            // It went on after its turn, or its limit's cut was told late.
            if card.column != Column::Done && matches!(card.now, Now::Working | Now::Behind | Now::Cut { .. }) {
                (item.stage, item.ended_at, item.rest_ms) = (Stage::Running, None, 0);
            } else {
                return;
            }
        }
        // Waiting for its limit's refill is no work: the hours of it make no card a long one.
        if !matches!(card.now, Now::Cut { .. }) {
            item.ran_ms += step;
        }
        let mut events = Vec::new();

        if card.column == Column::Queued {
            if card.worked {
                return self.left(at, now);
            }
            // The board took it back (`board_first_lost`): its agent never came up.
            (item.stage, item.why) = (Stage::Back, Some(Why::NotOpened));
            let event = Event { why: item.why, ..Event::card(now, Happened::Back, item) };
            return self.note(event);
        }
        if item.cut.is_some() && !matches!(card.now, Now::Cut { .. }) {
            item.cut = None;
            if card.now == Now::Working {
                if item.ask == Some(Ask::Cut) {
                    item.ask = None;
                }
                events.push(Event::card(now, Happened::WentOn, item));
            }
        }
        // Closed by the user, whatever still runs there.
        let stands = if card.now == Now::Behind && card.column == Column::Done { &Now::Quiet { finished: true } } else { &card.now };
        item.behind = *stands == Now::Behind && card.column == Column::Review;
        match stands {
            Now::Working | Now::Behind => {
                (item.rest_ms, item.asked_ms, item.found) = (0, 0, false);
                (item.ask, item.asked_at, item.tool) = (None, None, None);
            }
            Now::Asking { ask, tool, since } => {
                item.rest_ms = 0;
                item.asked_ms += step;
                if item.asked_ms >= ASK_MS && item.ask.is_none() {
                    (item.ask, item.asked_at, item.tool, item.held) = (Some(*ask), Some(*since), tool.clone(), true);
                    events.push(Event { ask: Some(*ask), tool: tool.clone(), ..Event::card(now, Happened::Asked, item) });
                }
            }
            Now::Cut { at, resets, goes } => {
                (item.rest_ms, item.asked_ms) = (0, 0);
                if item.cut.is_none_or(|known| known.at != *at) {
                    item.cut = Some(Cut { at: *at, resets: *resets, told: false, anew: false, told_at: now });
                    events.push(Event { until: *resets, ..Event::card(now, Happened::Cut, item) });
                }
                if let Some(cut) = item.cut.as_mut() {
                    cut.resets = cut.resets.or(*resets);
                    cut.told |= *goes;
                    let soon = cut.resets.is_some_and(|at| at < self.ends);
                    if !cut.told && soon || cut.anew && now < self.ends {
                        acts.push(Act::GoOn { card: item.card.clone() });
                    }
                    // Told and stood still, or never told: its tab is closed, so nothing can go on there.
                    if !goes && cut.resets.is_some_and(|at| now >= at.max(cut.told_at).saturating_add(STUCK_MS)) && item.ask.is_none() {
                        (item.ask, item.asked_at, item.held) = (Some(Ask::Cut), Some(now), true);
                        events.push(Event { ask: Some(Ask::Cut), ..Event::card(now, Happened::Asked, item) });
                    }
                }
            }
            Now::Quiet { finished } => match card.column {
                Column::Review | Column::Done => {
                    // Counted from the look that first found it so, however long ago the last one was.
                    item.rest_ms += if item.rest_ms == 0 { 1 } else { step };
                    let settled = if item.found { REST_AFTER_START_MS } else { REST_MS };
                    if item.rest_ms >= settled || card.column == Column::Done {
                        item.half = item.found && !finished && card.column == Column::Review;
                        (item.stage, item.found, item.ask, item.cut) = (Stage::Done, false, None, None);
                        item.ended_at = Some(now.saturating_sub(item.rest_ms));
                        if item.ms == 0 {
                            item.ms = item.ran_ms.saturating_sub(item.rest_ms);
                        }
                        events.push(Event { ms: Some(item.ms), ..Event::card(now, Happened::Done, item) });
                    }
                }
                Column::Claude if !card.worked && item.ran_ms >= OPEN_MS && item.ask.is_none() => {
                    if card.session {
                        (item.ask, item.asked_at, item.held) = (Some(Ask::Idle), Some(now), true);
                        events.push(Event { ask: Some(Ask::Idle), ..Event::card(now, Happened::Asked, item) });
                    } else {
                        acts.push(Act::Back { card: item.card.clone() });
                    }
                }
                _ => {}
            },
        }
        if item.stage == Stage::Running && item.ran_ms >= LONG_MS && !item.long {
            item.long = true;
            events.push(Event { ms: Some(item.ran_ms), ..Event::card(now, Happened::Long, item) });
        }
        for event in events {
            self.note(event);
        }
    }

    /// The card at `at` is the user's again: marked, and dropped once the look is over.
    fn left(&mut self, at: usize, now: u64) {
        let event = Event::card(now, Happened::Left, &self.items[at]);
        self.items[at].path = GONE.into();
        self.note(event);
    }

    /// What keeps `item` back now, if anything does.
    fn back(&self, item: &Item, world: &World, now: u64) -> Option<(Why, Option<u64>)> {
        if !self.rules.move_on && self.items.iter().any(|other| other.under_way() && other.ask.is_some()) {
            return Some((Why::Asked, None));
        }
        if let Some(why) = self.folder(item, world) {
            return Some((why, None));
        }
        if let Some(barred) = self.barred(item.start.agent, world, now) {
            return Some(barred);
        }
        self.items.iter().any(|other| other.start.agent == item.start.agent && other.takes_agent()).then_some((Why::Agent, None))
    }

    fn has_hope(&self, item: &Item, world: &World, now: u64) -> bool {
        let Some((why, until)) = self.back(item, world, now) else {
            return true;
        };
        if self.may_pass(why, until, item, world, now) {
            return true;
        }
        self.hands(item, why, world) && self.barred(Agent::Codex, world, now).is_none_or(|(why, until)| self.may_pass(why, until, item, world, now))
    }

    /// Each waiting card says what it waits for.
    fn wait_why(&mut self, world: &World, now: u64) {
        let told: Vec<Option<(Why, Option<u64>)>> = self.items.iter().map(|item| if item.stage == Stage::Waiting { self.back(item, world, now) } else { None }).collect();
        for (item, back) in self.items.iter_mut().zip(told) {
            if item.stage == Stage::Waiting {
                (item.why, item.until) = back.map_or((None, None), |(why, until)| (Some(why), until));
            }
        }
        let reached: Vec<Agent> = Agent::ALL.into_iter().filter(|agent| self.begun && !self.shared.contains(agent) && self.items.iter().any(|item| item.start.agent == *agent && item.why == Some(Why::Share) && item.stage == Stage::Waiting)).collect();
        for agent in reached {
            self.shared.push(agent);
            self.note(Event { agent: Some(agent), ..Event::of(now, Happened::Share) });
        }
    }

    /// The next card of each agent that is free, in the plan's order; then, for a Codex with
    /// nothing of its own, one of Claude's that Claude has nothing left for.
    fn pick(&mut self, world: &World, now: u64, acts: &mut Vec<Act>) {
        while let Some(at) = self.items.iter().position(|item| item.stage == Stage::Waiting && self.back(item, world, now).is_none()) {
            self.give(at, now, acts);
        }
        let codex_free = |shift: &Self| shift.barred(Agent::Codex, world, now).is_none() && !shift.items.iter().any(|item| item.start.agent == Agent::Codex && item.takes_agent());
        if !self.rules.codex || !codex_free(self) {
            return;
        }
        let next = self.items.iter().position(|item| item.stage == Stage::Waiting && self.back(item, world, now).is_some_and(|(why, _)| self.hands(item, why, world)));
        if let Some((at, project)) = next.and_then(|at| Some((at, *world.codex.get(&self.items[at].path)?))) {
            let item = &mut self.items[at];
            (item.start, item.handed) = (to_codex(item.start, project), true);
            let event = Event::card(now, Happened::Handed, item);
            self.note(event);
            self.give(at, now, acts);
        }
    }

    fn give(&mut self, at: usize, now: u64, acts: &mut Vec<Act>) {
        let item = &mut self.items[at];
        (item.stage, item.why, item.until, item.given_at) = (Stage::Giving, None, None, Some(now));
        acts.push(Act::Give { card: item.card.clone(), print: item.print.clone(), start: item.start });
    }

    /// What came of a give: none when the board had it otherwise by then.
    fn gave(&mut self, card: &str, came: Option<bool>, now: u64) {
        let over = self.ended.map(|_| if self.stopping { Why::Stopped } else { Why::Hours });
        let Some(item) = self.item(card) else {
            return;
        };
        let event = match came {
            Some(true) => {
                item.stage = Stage::Running;
                Event::card(now, Happened::Given, item)
            }
            Some(false) => {
                (item.stage, item.why) = (Stage::Back, Some(Why::Refused));
                Event { why: item.why, ..Event::card(now, Happened::Back, item) }
            }
            // The next look lets it go, if it is the user's now.
            None => {
                (item.stage, item.given_at) = (Stage::Waiting, None);
                item.why = over;
                return;
            }
        };
        self.note(event);
    }

    /// What came of a card whose agent didn't come up: back to "Up next", or left as it is, since
    /// an agent runs in its tab and Pitwall can't tell what it does.
    fn came_back(&mut self, card: &str, back: bool, now: u64) {
        let Some(item) = self.item(card) else {
            return;
        };
        let event = if back {
            (item.stage, item.why) = (Stage::Back, Some(Why::NotOpened));
            Event { why: item.why, ..Event::card(now, Happened::Back, item) }
        } else {
            (item.ask, item.asked_at, item.held) = (Some(Ask::Idle), Some(now), true);
            Event { ask: item.ask, ..Event::card(now, Happened::Asked, item) }
        };
        self.note(event);
    }

    /// Whether the card on its way may still start: the hours run and the user stopped nothing.
    fn still_gives(&self, card: &str, now: u64) -> bool {
        self.ended.is_none() && !self.stopping && now < self.ends && self.items.iter().any(|item| item.card == card && item.stage == Stage::Giving)
    }

    fn end(&mut self, now: u64) {
        for item in self.items.iter_mut().filter(|item| item.behind && item.stage == Stage::Running) {
            (item.stage, item.behind, item.ended_at) = (Stage::Done, false, Some(now));
            item.ms = if item.ms == 0 { item.ran_ms } else { item.ms };
        }
        let why = if self.stopping { Why::Stopped } else { Why::Hours };
        for item in self.items.iter_mut().filter(|item| item.stage == Stage::Waiting) {
            // What kept it back all along says more than the hour.
            if !matches!(item.why, Some(Why::Share | Why::NoReading | Why::Off | Why::Project | Why::Refill | Why::NotListed)) || why == Why::Stopped {
                (item.why, item.until) = (Some(why), None);
            }
        }
        self.ended = Some(now);
        self.note(Event::of(now, Happened::Ended));
    }

    /// The numbers the morning notice says: to review, waiting on the user.
    fn tally(&self) -> (usize, usize) {
        let done = self.items.iter().filter(|item| item.stage == Stage::Done).count();
        (done, self.items.iter().filter(|item| item.under_way() && (item.ask.is_some() || item.cut.is_some())).count())
    }

    /// Whether the notice is due: at the end of the hours, or when the last card ends after them,
    /// and never of a shift the user ended or whose summary they saw.
    fn tells(&self, now: u64) -> bool {
        self.ended.is_some() && !self.told && !self.seen && !self.by_hand && now >= self.ends
    }

    /// Whether the word of `item` waits for the morning.
    fn keeps_quiet(&self, item: &Item, now: u64) -> bool {
        self.begun && self.ended.is_none_or(|at| now.saturating_sub(at) < ASK_MS) && (item.under_way() || (item.stage == Stage::Done && item.ended_at.is_some_and(|at| now.saturating_sub(at) < ASK_MS)))
    }
}

/// The sessions whose turns the shift tells of in the morning; `tell`: a question or a permission
/// goes through all the same, by the user's word (`Rules::tell`).
#[derive(Default)]
pub(super) struct NightHeld {
    sessions: HashSet<String>,
    tell: bool,
}

impl NightHeld {
    pub(super) fn holds(&self, kind: SignalKind, session: &str) -> bool {
        self.sessions.contains(session) && !(self.tell && matches!(kind, SignalKind::ClaudeAsking | SignalKind::ClaudePermission))
    }
}

/// The next tick may look again, however this one's look ends.
struct Looked<'a>(&'a AtomicBool);

impl Drop for Looked<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// The folder of an item that is dropped at the end of a look: no path is empty.
const GONE: &str = "";

/* ---------- what is kept, and what the windows are told ---------- */

#[derive(Default, Deserialize)]
#[serde(default)]
struct Kept {
    rules: Rules,
    shift: Option<Shift>,
}

#[derive(Default)]
pub(super) struct Night {
    file: PathBuf,
    rules: Rules,
    shift: Option<Shift>,
    /// Held while this Pitwall runs the shift: a dev build shares the file.
    lock: Option<fs::File>,
    elsewhere: bool,
    awake: Option<Awake>,
    saved: u64,
    /// What the windows were last told.
    told: Option<NightState>,
    quit: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShiftView {
    pub rules: Rules,
    pub starts: u64,
    pub ends: u64,
    pub begun: bool,
    pub stopping: bool,
    pub ended: Option<u64>,
    pub seen: bool,
    pub items: Vec<ItemView>,
    pub events: Vec<Event>,
    /// What of each agent's week was used meanwhile, in percent.
    pub spent: BTreeMap<Agent, f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ItemView {
    pub card: String,
    pub path: String,
    pub start: Start,
    pub stage: Stage,
    pub why: Option<Why>,
    pub until: Option<u64>,
    pub given_at: Option<u64>,
    pub ended_at: Option<u64>,
    pub ask: Option<Ask>,
    pub asked_at: Option<u64>,
    pub tool: Option<String>,
    pub long: bool,
    pub cut: Option<Cut>,
    pub handed: bool,
    pub half: bool,
    /// Once done: while it runs the window counts from `given_at`.
    pub ms: Option<u64>,
    pub share: Option<f64>,
}

/// The night shift as the main window draws it.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NightState {
    pub rules: Rules,
    pub shift: Option<ShiftView>,
    /// Another Pitwall runs it.
    pub elsewhere: bool,
}

/// A running shift, for the chequered flag: what a quit would cost.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FlagNight {
    pub cards: usize,
    pub ends: u64,
}

/// A card as the plan sends it.
#[derive(Debug, Clone)]
pub struct Planned {
    pub card: String,
    pub start: Start,
    pub second: bool,
}

impl Night {
    pub(super) fn load(settings: &Path) -> Self {
        let mut night = Self { file: settings.with_file_name(FILE), ..Self::default() };
        night.read(false);
        night
    }

    /// `aside`: a file that doesn't parse is set aside, never written over. Only by the Pitwall
    /// that holds `night.lock`, which alone writes it: to another one it may be a newer one's.
    fn read(&mut self, aside: bool) {
        let kept: Kept = if aside { crate::settings::read_or_set_aside(&self.file) } else { fs::read_to_string(&self.file).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default() };
        self.rules = Some(kept.rules).filter(Rules::fits).unwrap_or_default();
        self.shift = kept.shift;
        for item in self.shift.iter_mut().filter(|shift| shift.ended.is_none()).flat_map(|shift| &mut shift.items) {
            item.found = item.under_way();
        }
    }

    fn runs(&self) -> bool {
        self.shift.as_ref().is_some_and(|shift| shift.ended.is_none())
    }

    /// Holds `night.lock`: the file is read again when it was just taken, since another Pitwall
    /// may have run the shift meanwhile.
    fn own(&mut self) -> bool {
        if self.lock.is_some() {
            return true;
        }
        // Let go of at the quit: another Pitwall may have it by now.
        if self.quit {
            return false;
        }
        let mut options = fs::OpenOptions::new();
        options.create(true).truncate(false).write(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        self.lock = options.open(self.file.with_file_name(LOCK)).ok().filter(|file| file.try_lock().is_ok());
        self.elsewhere = self.lock.is_none();
        if self.lock.is_some() {
            self.read(true);
        }
        self.lock.is_some()
    }

    /// False when it isn't on disk as it is here.
    fn save(&mut self, now: u64) -> bool {
        let json = serde_json::to_string(&serde_json::json!({ "rules": self.rules, "shift": self.shift })).unwrap_or_default();
        let written = write_private(&self.file, &json);
        if let Err(error) = &written {
            eprintln!("[pitwall] {FILE} could not be written: {error}");
        }
        self.saved = now;
        written.is_ok()
    }

    fn state(&self) -> NightState {
        let view = |shift: &Shift| ShiftView {
            rules: shift.rules,
            starts: shift.starts,
            ends: shift.ends,
            begun: shift.begun,
            stopping: shift.stopping,
            ended: shift.ended,
            seen: shift.seen,
            items: shift
                .items
                .iter()
                .map(|item| ItemView {
                    card: item.card.clone(),
                    path: item.path.clone(),
                    start: item.start,
                    stage: item.stage,
                    why: item.why,
                    until: item.until,
                    given_at: item.given_at,
                    ended_at: item.ended_at,
                    ask: item.ask,
                    asked_at: item.asked_at,
                    tool: item.tool.clone(),
                    long: item.long,
                    cut: item.cut,
                    handed: item.handed,
                    half: item.half,
                    ms: (item.stage == Stage::Done).then_some(item.ms),
                    share: item.share.map(|share| (share * 10.0).round() / 10.0),
                })
                .collect(),
            events: shift.events.clone(),
            spent: shift.weeks.iter().map(|(agent, week)| (*agent, (week.spent * 10.0).round() / 10.0)).collect(),
        };
        // One whose cards the user all took back before it began leaves nothing to show.
        NightState { rules: self.rules, shift: self.shift.as_ref().filter(|shift| shift.begun || shift.ended.is_none()).map(view), elsewhere: self.elsewhere }
    }
}

impl Core {
    fn night(&self) -> MutexGuard<'_, Night> {
        self.night.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn night_state(&self) -> NightState {
        self.night().state()
    }

    /// What each project's cards up next may take, with every agent that is on.
    pub fn night_estimates(&self) -> Vec<CardEstimate> {
        let paths: HashSet<String> = self.board().cards.iter().filter(|card| card.column == Column::Queued).map(|card| card.path.clone()).collect();
        let on: Vec<Agent> = Agent::ALL.into_iter().filter(|&agent| self.agent_on(agent)).collect();
        let pairs: Vec<(String, Agent)> = paths.into_iter().flat_map(|path| on.iter().map(move |agent| (path.clone(), *agent))).collect();
        self.card_estimates(&pairs)
    }

    /// The shift the user planned: written down, then under way from its hour on.
    pub fn night_start(self: &Arc<Self>, rules: Rules, cards: Vec<Planned>) -> Result<(), String> {
        if !rules.fits() {
            return Err(t!("core.night.error.hours"));
        }
        if cards.is_empty() || cards.len() > CARDS_MAX {
            return Err(t!("core.night.error.cards"));
        }
        for card in &cards {
            if !self.agent_on(card.start.agent) {
                return Err(Self::off_for_work(card.start.agent));
            }
            if !card.start.agent.caps().follows() {
                return Err(t!("core.board.error.agentNoCards"));
            }
            if card.start.agent.module().told_by_hook_alone() && !self.lock().hook(card.start.agent).installed() {
                return Err(t!(&super::signals::agent_key(card.start.agent, "core.night.error.unfollowed")));
            }
        }
        let listed = self.listed_paths();
        // No look until the board says too that the shift has them: it would take a card that
        // still waits for its own moment for one the user took back.
        let looking = self.night_looking.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let now = now_ms();
        let items = {
            let board = self.board();
            let mut items: Vec<Item> = Vec::new();
            for planned in &cards {
                let held = board.cards.iter().find(|card| card.id == planned.card).filter(|card| card.column == Column::Queued && card.foreign_agent.is_none() && !board.is_giving(&card.id) && listed.contains(&card.path));
                // A second card of a project only as the user put it in, knowing.
                let fits = held.filter(|card| !items.iter().any(|item| item.card == card.id) && (planned.second || !items.iter().any(|item| meet(&item.path, &card.path))));
                let Some(card) = fits else {
                    return Err(t!("core.night.error.moved"));
                };
                items.push(Item::new(card.id.clone(), card.path.clone(), print_of(card), planned.start, planned.second));
            }
            items
        };
        let shift = Shift::new(rules, items, now).ok_or_else(|| t!("core.night.error.hours"))?;
        {
            let mut night = self.night();
            if !night.own() {
                return Err(t!("core.night.error.elsewhere"));
            }
            if night.runs() {
                return Err(t!("core.night.error.running"));
            }
            let before = (night.rules, night.shift.take());
            (night.rules, night.shift) = (rules, Some(shift));
            if !night.save(now) {
                (night.rules, night.shift) = before;
                return Err(t!("core.night.error.unsaved"));
            }
        }
        // The shift gives them now: none waits for the refill's line as well.
        let ids: Vec<String> = cards.into_iter().map(|card| card.card).collect();
        if !self.board_unschedule_all(&ids) {
            let mut night = self.night();
            night.shift = None;
            night.save(now);
            return Err(t!("core.night.error.unsaved"));
        }
        drop(looking);
        self.night_look(now);
        Ok(())
    }

    /// Whether the shift is this Pitwall's to change; the windows are told when it is another's.
    fn night_owned(&self) -> bool {
        let owned = self.night().own();
        if !owned {
            self.night_show();
        }
        owned
    }

    /// No card after the ones at work, or cards again.
    pub fn night_stopping(self: &Arc<Self>, stopping: bool) {
        let now = now_ms();
        if !self.night_owned() {
            return;
        }
        {
            let mut night = self.night();
            if let Some(shift) = night.shift.as_mut().filter(|shift| shift.ended.is_none() && shift.stopping != stopping) {
                shift.stopping = stopping;
                if stopping {
                    shift.note(Event::of(now, Happened::Stopping));
                }
                night.save(now);
            }
        }
        self.night_look(now);
    }

    /// The user is back: the shift is over now. What is at work goes on as any card does.
    pub fn night_end(&self) {
        let now = now_ms();
        if !self.night_owned() {
            return;
        }
        {
            let mut night = self.night();
            if !night.runs() {
                return;
            }
            let quiet = night.shift.as_ref().is_some_and(|shift| !shift.begun);
            if quiet {
                night.shift = None;
            } else if let Some(shift) = night.shift.as_mut() {
                shift.stopping = true;
                shift.by_hand = true;
                shift.end(now);
            }
            night.awake = None;
            night.save(now);
        }
        self.night_show();
    }

    /// A card not given yet is out of the shift; it stays up next.
    pub fn night_drop(self: &Arc<Self>, card: &str) {
        if !self.night_owned() {
            return;
        }
        let now = now_ms();
        {
            let mut night = self.night();
            if let Some(shift) = night.shift.as_mut().filter(|shift| shift.ended.is_none()) {
                shift.items.retain(|item| item.card != card || item.stage != Stage::Waiting);
                night.save(now);
            }
        }
        self.night_look(now);
    }

    /// The summary was looked at.
    pub fn night_seen(&self) {
        {
            let mut night = self.night();
            let Some(shift) = night.shift.as_mut().filter(|shift| shift.ended.is_some() && !shift.seen) else {
                return;
            };
            shift.seen = true;
            if night.lock.is_some() {
                night.save(now_ms());
            }
        }
        self.night_show();
    }

    /// The windows are told when something they show changed.
    fn night_show(&self) {
        let state = {
            let mut night = self.night();
            let state = night.state();
            if night.told.as_ref() == Some(&state) {
                return;
            }
            night.told = Some(state.clone());
            state
        };
        self.emit(CoreEvent::Night(state));
    }

    /// Off the core's tick: a give waits for its project's pictures and Git state.
    pub(super) fn night_tick(self: &Arc<Self>, tick: u64) {
        if !tick.is_multiple_of(LOOK) || self.night_busy.swap(true, Ordering::SeqCst) {
            return;
        }
        let core = Arc::clone(self);
        thread::spawn(move || {
            let _looked = Looked(&core.night_busy);
            core.costs_tick(now_ms());
            // The other Pitwall may have ended with nothing left to look at here.
            let freed = {
                let mut night = core.night();
                night.elsewhere && night.own()
            };
            if freed {
                core.night_show();
            }
            core.night_look(now_ms());
        });
    }

    /// One look at the shift: what it decided is written down first, then done.
    fn night_look(self: &Arc<Self>, now: u64) {
        // One look at a time: one that saw a card up next must not judge it once another gave it.
        let _looking = self.night_looking.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let (items, settled) = {
            let mut night = self.night();
            let Some(shift) = night.shift.as_ref().filter(|_| !night.quit) else {
                return;
            };
            // Over, counted and told: nothing is left to look at.
            if shift.ended.is_some_and(|at| now.saturating_sub(at) >= SETTLE_MS) && (shift.told || shift.seen || shift.by_hand) {
                return;
            }
            if !night.own() {
                drop(night);
                return self.night_show();
            }
            match night.shift.as_ref() {
                Some(shift) => (shift.items.clone(), shift.ended.is_some()),
                None => return,
            }
        };
        let world = self.night_world(&items, now);
        let (acts, tell, wake) = {
            let mut night = self.night();
            if night.quit {
                return;
            }
            let Some(shift) = night.shift.as_mut() else {
                return;
            };
            let before = (shift.items.iter().map(|item| (item.stage, item.held, item.cut)).collect::<Vec<_>>(), shift.events.len());
            let mut acts = shift.step(&world, now);
            let moved = before != (shift.items.iter().map(|item| (item.stage, item.held, item.cut)).collect(), shift.events.len()) || shift.events.last().is_some_and(|event| event.at == now);
            let tell = shift.tells(now).then(|| shift.tally());
            shift.told |= tell.is_some();
            let (runs, awake) = (shift.ended.is_none(), shift.rules.awake);
            let gives = acts.iter().any(|act| matches!(act, Act::Give { .. }));
            if (moved || tell.is_some() || !settled && now.saturating_sub(night.saved) >= SAVE_MS || now < night.saved) && !night.save(now) && gives {
                // Not on disk: nothing starts, and the next look tries again.
                acts.retain(|act| !matches!(act, Act::Give { .. }));
                for item in night.shift.iter_mut().flat_map(|shift| &mut shift.items).filter(|item| item.stage == Stage::Giving && !item.found) {
                    (item.stage, item.given_at) = (Stage::Waiting, None);
                }
            }
            if !(runs && awake) {
                night.awake = None;
            }
            (acts, tell, runs && awake && night.awake.is_none())
        };
        // Asked of the system with no lock held.
        if wake {
            let held = Awake::hold(&t!("core.night.awake"));
            let mut night = self.night();
            if night.runs() && !night.quit {
                night.awake = held;
            }
        }
        for act in acts {
            self.night_act(act);
        }
        if let Some((done, waiting)) = tell {
            self.night_tell(done, waiting);
        }
        self.night_show();
    }

    fn night_act(self: &Arc<Self>, act: Act) {
        match act {
            Act::Give { card, print, start } => {
                let came = self.board_give_night(&card, start, |held| print_of(held) == print, &|| self.night_still_gives(&card));
                if let Some(Err(error)) = &came {
                    eprintln!("[pitwall] a card of the night shift could not be given: {error}");
                }
                let now = now_ms();
                let mut night = self.night();
                if let Some(shift) = night.shift.as_mut() {
                    shift.gave(&card, came.map(|came| came.is_ok()), now);
                }
                if night.lock.is_some() {
                    night.save(now);
                }
            }
            Act::Back { card } => {
                let back = self.board_give_back(&card);
                let now = now_ms();
                let mut night = self.night();
                if let (Some(back), Some(shift)) = (back, night.shift.as_mut()) {
                    shift.came_back(&card, back, now);
                    if night.lock.is_some() {
                        night.save(now);
                    }
                }
            }
            Act::GoOn { card } => {
                let held = self.board().cards.iter().find(|held| held.id == card).and_then(|held| Some((held.agent(), held.session.clone()?)));
                let Some((agent, session)) = held else {
                    return;
                };
                let limits = self.night_limits(agent);
                let told = self.continue_at_refill(&[session], |of, _, cut| limits.as_ref().filter(|_| of == agent).and_then(|limits| crate::fuel::refill_after_cut(limits, cut, now_ms())));
                if told > 0 {
                    if let Some(cut) = self.night().shift.as_mut().and_then(|shift| shift.item(&card)).and_then(|item| item.cut.as_mut()) {
                        (cut.told, cut.anew, cut.told_at) = (true, false, now_ms());
                    }
                }
            }
        }
    }

    /// The folders something else than `shift` is at work in: another card's agent, a lap, a session
    /// of the user's. `sessions`: those of the shift's cards.
    fn night_busy(&self, shift: impl Fn(&str) -> bool, sessions: &HashSet<String>) -> Vec<String> {
        let mut busy: Vec<String> = {
            let board = self.board();
            board.cards.iter().filter(|card| !shift(&card.id) && (card.column == Column::Claude || board.is_giving(&card.id))).map(|card| card.path.clone()).collect()
        };
        busy.extend(self.laps_going_in());
        let at_work = |state: &&SessionState| {
            let asks = state.phase == SessionPhase::Waiting && state.turn.is_some_and(|turn| turn.kind != TurnKind::Finished);
            !state.ended && !state.path.is_empty() && (state.phase == SessionPhase::Working || asks || state.turn_open || state.helping > 0 || state.background.is_some())
        };
        busy.extend(self.lock().scanned.iter().filter(at_work).filter(|state| !sessions.contains(&state.id)).map(|state| state.path.clone()));
        busy
    }

    /// Asked right before a night card's agent starts: the shift still gives it, and nothing else
    /// went to work in its folder while it waited.
    fn night_still_gives(&self, id: &str) -> bool {
        let still = || {
            let night = self.night();
            let shift = night.shift.as_ref().filter(|shift| !night.quit && shift.still_gives(id, now_ms()))?;
            Some(shift.items.iter().map(|item| item.card.clone()).collect::<HashSet<String>>())
        };
        let Some(own) = still() else {
            return false;
        };
        let (path, sessions) = {
            let board = self.board();
            let path = board.cards.iter().find(|card| card.id == id).map(|card| card.path.clone());
            (path, board.cards.iter().filter(|card| own.contains(&card.id)).filter_map(|card| card.session.clone()).collect::<HashSet<String>>())
        };
        let Some(folder) = path.map(|path| real(&path)) else {
            return false;
        };
        // The shift's other cards count here too: only this one is on its way.
        let busy = self.night_busy(|card| card == id, &sessions);
        !busy.iter().any(|path| met(&real(path), &folder)) && still().is_some()
    }

    /// The one notice of the morning.
    fn night_tell(&self, done: usize, waiting: usize) {
        let said = |count: usize, one: &str, more: &str| match count {
            0 => None,
            1 => Some(t!(one)),
            _ => Some(t!(more, count = count)),
        };
        let parts = [said(done, "core.signal.night.done.one", "core.signal.night.done"), said(waiting, "core.signal.night.waiting.one", "core.signal.night.waiting")];
        let body = parts.into_iter().flatten().collect::<Vec<_>>().join(" ");
        let body = if body.is_empty() { t!("core.signal.night.none") } else { body };
        let signal = Signal { kind: SignalKind::NightDone, path: String::new(), name: t!("core.signal.night.title"), detail: None, agent: Agent::default() };
        self.signal_with(signal, body);
    }

    /// The account in use's limits of `agent`, as last read; none signed out or before a reading.
    fn night_limits(&self, agent: Agent) -> Option<UsageState> {
        self.fuel_in_use(agent).filter(|limits| limits.status != Status::SignedOut)
    }

    fn night_world(&self, items: &[Item], now: u64) -> World {
        let mut world = World { listed: self.listed_paths().into_iter().collect(), ..World::default() };
        for agent in Agent::ALL {
            if !self.agent_on(agent) {
                continue;
            }
            world.on.insert(agent);
            // Codex's are its own last words, which nothing but its own work moves; the others' are
            // asked for, and an old answer is none.
            let fresh = |limits: &UsageState| agent == Agent::Codex || limits.fetched_at.and_then(|at| u64::try_from(at).ok()).is_some_and(|at| now.saturating_sub(at) <= READING_MS);
            if let Some(limits) = self.night_limits(agent).filter(fresh) {
                if let Some(reading) = reading_of(&limits, now) {
                    world.fuel.insert(agent, reading);
                    world.accounts.insert(agent, crate::accounts::in_use_id(&self.accounts_of(agent)));
                }
            }
        }

        let own = |id: &str| items.iter().any(|item| item.card == id);
        let cards: Vec<Card> = self.board().cards.iter().filter(|card| own(&card.id)).cloned().collect();
        // The board's word of a card at work it follows; nothing here opens or reads anything new.
        let sessions: HashSet<String> = cards.iter().filter_map(|card| card.session.clone()).collect();
        world.busy = self.night_busy(own, &sessions);
        world.real = world.busy.iter().chain(items.iter().map(|item| &item.path)).map(|path| (path.clone(), real(path))).collect();
        let scanned: HashMap<String, SessionState> = {
            let inner = self.lock();
            for item in items.iter().filter(|item| item.stage == Stage::Waiting && item.start.agent == Agent::Claude) {
                world.codex.insert(item.path.clone(), inner.settings.project(&item.path).start_with(Agent::Codex));
            }
            inner.scanned.iter().filter(|state| sessions.contains(&state.id)).map(|state| (state.id.clone(), state.clone())).collect()
        };
        let running: HashMap<Agent, HashMap<String, Running>> = cards.iter().filter(|card| card.session.is_some()).map(Card::agent).collect::<HashSet<Agent>>().into_iter().filter_map(|agent| Some((agent, self.running_of(agent)?))).collect();

        for card in cards {
            let agent = card.agent();
            let now_at = card.session.as_deref().map_or(Now::Quiet { finished: false }, |session| self.night_stands(agent, session, scanned.get(session), running.get(&agent), card.given_at, now));
            let spent = self.card_spent(&card.id).map(|spent| (spent.ms, spent.share));
            let seen = Seen { print: print_of(&card), path: card.path, column: card.column, given: card.given_at, scheduled: card.schedule.is_some(), session: card.session.is_some(), worked: card.worked, now: now_at, spent };
            world.cards.insert(card.id, seen);
        }
        world
    }

    fn night_stands(&self, agent: Agent, session: &str, scanned: Option<&SessionState>, running: Option<&HashMap<String, Running>>, given: Option<u64>, now: u64) -> Now {
        let turn = scanned.filter(|state| state.phase == SessionPhase::Waiting).and_then(|state| state.turn);
        if let Some(turn) = turn.filter(|turn| turn.kind != TurnKind::Finished) {
            let ask = if turn.kind == TurnKind::Asking { Ask::Question } else { Ask::Permission };
            return Now::Asking { ask, tool: scanned.and_then(|state| state.tool.clone()).filter(|_| ask == Ask::Permission), since: turn.at };
        }
        let stands = board::stand(session, scanned, running, false);
        if stands == Stand::Busy {
            return Now::Working;
        }
        if let Some(cut) = self.cut_now(agent, session, now) {
            let told = super::continues::views(&self.lock()).into_iter().find(|view| view.agent == agent && view.session == session);
            let resets = cut.resets.or_else(|| self.night_limits(agent).and_then(|limits| crate::fuel::refill_after_cut(&limits, cut.at, now)));
            return Now::Cut { at: cut.at, resets, goes: told.is_some_and(|view| view.own || view.due.is_some()) };
        }
        if scanned.is_some_and(|state| !state.ended && (state.helping > 0 || state.background.is_some())) {
            return Now::Behind;
        }
        let finished = turn.is_some_and(|turn| given.is_none_or(|given| turn.at > given)) || (stands == Stand::Over(None) && scanned.is_some_and(|state| !state.interrupted && !state.ended));
        Now::Quiet { finished }
    }

    /// The sessions of the shift's cards, whose turns are told of in the morning. Asked before the
    /// core's lock is taken; nothing while another Pitwall runs the shift.
    pub(super) fn night_held(&self) -> NightHeld {
        let (cards, tell) = {
            let night = self.night();
            let Some(shift) = night.shift.as_ref().filter(|_| night.lock.is_some()) else {
                return NightHeld::default();
            };
            let now = now_ms();
            (shift.items.iter().filter(|item| shift.keeps_quiet(item, now)).map(|item| item.card.clone()).collect::<HashSet<String>>(), shift.rules.tell)
        };
        if cards.is_empty() {
            return NightHeld::default();
        }
        NightHeld { sessions: self.board().cards.iter().filter(|card| cards.contains(&card.id)).filter_map(|card| card.session.clone()).collect(), tell }
    }

    /// Whether card `id`'s review is told of in the morning.
    pub(super) fn night_holds_card(&self, id: &str) -> bool {
        let night = self.night();
        night.lock.is_some() && night.shift.as_ref().is_some_and(|shift| shift.items.iter().any(|item| item.card == id && shift.keeps_quiet(item, now_ms())))
    }

    /// The cards the shift finished: their sessions may rest while they wait in
    /// review for the morning, until the summary was looked at.
    pub(super) fn night_done_cards(&self) -> HashSet<String> {
        let now = now_ms();
        let morning = |shift: &&Shift| shift.begun && shift.ended.is_none_or(|at| !shift.seen && now.saturating_sub(at) < MORNING_MS);
        self.night().shift.iter().filter(morning).flat_map(|shift| &shift.items).filter(|item| item.stage == Stage::Done && !item.half).map(|item| item.card.clone()).collect()
    }

    /// The week's share the user keeps through the shift that runs now: nothing else that starts by
    /// itself (the second eye's own reads) spends below it meanwhile.
    pub(super) fn night_keep(&self, now: u64) -> Option<f64> {
        let night = self.night();
        let shift = night.shift.as_ref().filter(|shift| shift.ended.is_none() && shift.starts <= now)?;
        Some(f64::from(shift.rules.keep))
    }

    pub(super) fn night_flag(&self) -> Option<FlagNight> {
        let night = self.night();
        let shift = night.shift.as_ref().filter(|shift| shift.ended.is_none() && night.lock.is_some())?;
        Some(FlagNight { cards: shift.items.iter().filter(|item| item.stage == Stage::Waiting || item.under_way()).count(), ends: shift.ends })
    }

    /// Pitwall quits: nothing is given from here on, and the next start goes on from the file.
    pub(super) fn night_quit(&self) {
        let mut night = self.night();
        night.quit = true;
        if night.runs() && night.lock.is_some() {
            night.save(now_ms());
        }
        night.awake = None;
        // A look under way may still have a give to write down: then it goes with the process.
        if self.night_looking.try_lock().is_ok() {
            night.lock = None;
        }
    }
}

fn reading_of(limits: &UsageState, now: u64) -> Option<Reading> {
    let windows = &limits.usage.as_ref()?.windows;
    let of = |id: &str| {
        let window = windows.iter().find(|window| window.id == id)?;
        let at = window.resets_at.and_then(|at| u64::try_from(at).ok());
        // Refilled since it was read.
        Some(if at.is_some_and(|at| at <= now) { (0.0, None) } else { (window.used, at) })
    };
    Some(Reading { session: of("five_hour"), week: of("seven_day") })
}

#[cfg(test)]
#[path = "night_tests.rs"]
mod tests;
