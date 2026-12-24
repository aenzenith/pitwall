//! Laps started by an event: a card in To review, a crashed server, a red CI run, a commit on the
//! main branch, a new vulnerability, a meeting that ended. See `docs/TURLAR.md`.
//!
//! Each source tells its event here itself (`lap_heard`, `lap_card_reviewed`…), before and apart
//! from what `signals.rs` decides to tell the user: a mute, quiet or a switch stops no lap. They
//! are held in a door of their own (`Door`, a lock nothing is taken under) and judged by the loop's
//! second (`Laps::judge`), so an event's run is begun, checked and written down as any other is.
//!
//! An event is heard only while a lap waits for it, and what a source finds at its first look is
//! where it starts from: nothing that happened while Pitwall was closed starts anything. One starts
//! a lap once (its key is kept), no sooner than the lap's gap after its last run, within its day's
//! number of runs, and never when the laps' own work brought it about: a server or a commit in a
//! project a lap runs in, or ran in two minutes ago, and a red run of a commit made meanwhile.

use std::collections::{BTreeMap, HashSet};
use std::time::SystemTime;

use serde::{Deserialize, Serialize};

use super::super::board::{Column, CUT_LATE_MS};
use super::due::Second;
use super::*;

/// How long after a run what happens in its project is still its doing.
const AFTERMATH_MS: u64 = 2 * 60_000;
/// The commits are looked at this often.
const COMMITS_MS: u64 = 30_000;
/// The packages of a project a lap waits on are scanned this often; after a scan that failed, sooner.
const SCAN_MS: u64 = 24 * 60 * 60_000;
const SCAN_RETRY_MS: u64 = 60 * 60_000;
const SCAN_FIRST_MS: u64 = 60_000;
/// A list this long may be cut: what was cut from it would look like news later. Nothing is told
/// from it, and the next shorter list is where it starts from again.
const ADVISORIES_MAX: usize = 300;
/// A card whose session can't be read is taken as at rest after this.
const CARD_WAIT_MS: u64 = 2 * 60_000;
/// Without a word of when a run ended (a crash), its commits are those of this long at most.
const CUT_MS: u64 = 60 * 60_000;
const KEYS_MAX: usize = 200;
const OWN_MAX: usize = 1000;
const CARDS_MAX: usize = 500;
const QUEUE_MAX: usize = 100;
/// A look back over a longer gap is one after a sleep.
const LOOK_GAP_MS: u64 = 90_000;

/// Something that happened, as its source told it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::core) struct Event {
    pub kind: EventKind,
    /// What makes it this one and no other (a run's id, a commit's, a card's with its move).
    pub key: String,
    /// The listed project it is about; none for a meeting.
    pub project: Option<String>,
    pub at: u64,
    /// The card's title or the red step's name.
    pub detail: Option<String>,
    /// The commits it is about: those that came to the main branch, or the red run's (which may be
    /// cut short).
    pub commits: Vec<String>,
    /// Made up for a run started by hand.
    pub sample: bool,
}

impl Event {
    fn mark(&self) -> String {
        let word = serde_json::to_value(self.kind).ok().and_then(|word| word.as_str().map(str::to_string)).unwrap_or_default();
        format!("{word}:{}:{}", self.project.as_deref().unwrap_or_default(), self.key)
    }

    pub(super) fn on_run(&self) -> RunEvent {
        RunEvent { kind: self.kind, project: self.project.clone() }
    }

    /// What a run started by hand is given in an event's place.
    pub(super) fn sample(lap: &Lap, now: u64) -> Option<Self> {
        let When::Event { event, project, .. } = &lap.when else {
            return None;
        };
        let place = matches!(lap.place, Place::Project { .. }).then(|| lap.place.path().to_string());
        let detail = match event {
            EventKind::Card => Some(t!("core.laps.sample.card")),
            EventKind::Ci => Some(t!("core.laps.sample.step")),
            _ => None,
        };
        let project = if *event == EventKind::Meeting { None } else { project.clone().or(place) };
        Some(Self { kind: *event, key: String::new(), project, at: now, detail, commits: Vec::new(), sample: true })
    }
}

/// What a lap's events came to so far.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Brake {
    /// The events it has seen, whatever came of them, oldest first.
    pub keys: Vec<String>,
    #[serde(flatten)]
    pub count: Count,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Count {
    /// When an event last started it.
    pub last: u64,
    /// The day `runs` counts.
    pub day: String,
    pub runs: u32,
    /// The day the user was told that it is full.
    pub told: String,
}

/// A run whose commits are the laps' own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Open {
    pub run: String,
    pub path: String,
    pub at: u64,
    pub ended: Option<u64>,
}

/// What `lap-events.json` holds beside the jobs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub(super) struct Kept {
    pub brakes: BTreeMap<String, Brake>,
    /// The commits the laps' runs made, oldest first.
    pub own: Vec<String>,
    pub open: Vec<Open>,
    /// The cards the laps' sessions added to the board, by id, oldest first.
    pub cards: Vec<String>,
    /// The advisories last known of a project, by ecosystem: only what isn't in them is news.
    pub advisories: BTreeMap<String, BTreeMap<String, Vec<String>>>,
}

impl Kept {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }

    fn own(&mut self, commits: Vec<String>) -> bool {
        let known: HashSet<String> = self.own.iter().cloned().collect();
        let before = self.own.len();
        self.own.extend(commits.into_iter().filter(|commit| !known.contains(commit)));
        let changed = self.own.len() != before;
        let over = self.own.len().saturating_sub(OWN_MAX);
        self.own.drain(..over);
        changed
    }
}

/// An event a lap waits for: its kind and its project (none: every one).
type Want = (EventKind, Option<String>);

/// A main branch's refs, here and at its remote, each with the commit it is at.
type Tips = Vec<(String, String)>;

/// Where the sources leave what happened until the loop's next second. Its lock is a leaf: nothing
/// else is locked under it.
#[derive(Default)]
pub struct Door {
    wants: Vec<Want>,
    /// A run's commits are still to be told.
    open: bool,
    queue: Vec<Event>,
    /// Red runs, held until the commits of the runs before them are known.
    ci: Vec<Event>,
    /// Cards in To review whose session may still be at work, with the moment they got there.
    cards: Vec<(String, u64)>,
    /// Each project's main branch as it was last seen, with the stamps of its refs then.
    tips: HashMap<String, (Tips, Option<RefStamps>)>,
    commits_at: u64,
    scan_at: u64,
    /// When a scan of a project's ecosystem was last asked for.
    scanned: HashMap<(String, &'static str), u64>,
    meetings_at: u64,
    working: bool,
}

impl Door {
    fn wants(&self, kind: EventKind, project: Option<&str>) -> bool {
        self.wants.iter().any(|(wanted, of)| *wanted == kind && fits(of.as_deref(), project))
    }

    fn wants_any(&self, kind: EventKind) -> bool {
        self.wants.iter().any(|(wanted, _)| *wanted == kind)
    }

    /// The laps wait for these now. What no lap waits for any more is forgotten, so that a lap
    /// that waits for it later starts from what is there then.
    fn follow(&mut self, wants: Vec<Want>, open: bool) {
        self.open = open;
        if self.wants == wants {
            return;
        }
        self.wants = wants;
        let kept = std::mem::take(&mut self.tips);
        self.tips = kept.into_iter().filter(|(path, _)| self.wants(EventKind::Commit, Some(path))).collect();
        if !self.wants_any(EventKind::Card) {
            self.cards.clear();
        }
        if !self.wants_any(EventKind::Meeting) {
            self.meetings_at = 0;
        }
        if !self.wants_any(EventKind::Vulnerability) {
            self.scan_at = 0;
            self.scanned.clear();
        }
        self.commits_at = 0;
    }

    fn push(&mut self, event: Event) {
        let list = if event.kind == EventKind::Ci { &mut self.ci } else { &mut self.queue };
        if list.len() < QUEUE_MAX {
            list.push(event);
        }
    }
}

fn fits(wanted: Option<&str>, project: Option<&str>) -> bool {
    match (wanted, project) {
        (Some(wanted), Some(project)) => same_path(wanted, project),
        (Some(_), None) => false,
        (None, _) => true,
    }
}

/// One of the folders is the other or holds it: work in one is work in the other.
fn touches(a: &str, b: &str) -> bool {
    same_path(a, b) || Path::new(a).starts_with(b) || Path::new(b).starts_with(a)
}

/// `text` as one line of data: nothing in it can end the line it is on.
pub(super) fn data_line(text: &str) -> String {
    let plain: String = text.chars().map(|c| if c.is_control() || matches!(c, '\u{2028}' | '\u{2029}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}') { ' ' } else { c }).collect();
    plain.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect()
}

impl Laps {
    fn wants(&self) -> Vec<Want> {
        let mut wants: Vec<Want> = Vec::new();
        for lap in self.laps.iter().filter(|lap| waits(lap)) {
            if let When::Event { event, project, .. } = &lap.when {
                let want = (*event, project.clone());
                if !wants.contains(&want) {
                    wants.push(want);
                }
            }
        }
        wants
    }

    /// What the door is told each second.
    pub(super) fn waited(&self) -> (Vec<Want>, bool) {
        (self.wants(), !self.kept.open.is_empty())
    }

    /// Where a run works: its job's folder, and the project of the event it was started for, which
    /// its prompt names.
    fn grounds(&self, lap: &str, run: &str) -> Vec<String> {
        let place = self.lap(lap).map(|lap| lap.place.path().to_string());
        let project = self.runs.get(lap).and_then(|runs| runs.iter().find(|record| record.id == run)).and_then(|record| record.event.as_ref()?.project.clone());
        let project = project.filter(|project| place.as_deref().is_none_or(|place| !same_path(place, project)));
        place.into_iter().chain(project).collect()
    }

    /// The laps brought `event` about themselves.
    fn own_work(&self, event: &Event, now: u64) -> bool {
        let project = event.project.as_deref();
        let near = |path: &str| project.is_some_and(|project| touches(path, project));
        let beside = || {
            self.going.iter().any(|(lap, going)| self.grounds(lap, &going.run).iter().any(|path| near(path))) || self.worked.iter().any(|(path, ended)| now.saturating_sub(*ended) <= AFTERMATH_MS && near(path))
        };
        let made = |commit: &String| commit.len() >= 7 && self.kept.own.iter().any(|own| own.starts_with(commit.as_str()));
        match event.kind {
            EventKind::Server => beside(),
            EventKind::Commit => beside() || (!event.commits.is_empty() && event.commits.iter().all(made)),
            EventKind::Ci => event.commits.iter().any(made),
            // Its key begins with the card's id.
            EventKind::Card => event.key.split(' ').next().is_some_and(|id| self.kept.cards.iter().any(|card| card == id)),
            EventKind::Vulnerability | EventKind::Meeting => false,
        }
    }

    /// The day's runs of the job are used up.
    pub(super) fn day_full(&self, lap: &Lap, now: u64) -> bool {
        let When::Event { per_day: Some(most), .. } = lap.when else {
            return false;
        };
        self.kept.brakes.get(&lap.id).is_some_and(|brake| brake.count.day == when::date_of(now).0 && brake.count.runs >= most)
    }

    /// What happened, against each job that waits for it.
    pub(super) fn judge(&mut self, heard: Vec<Event>, second: &mut Second, now: u64) {
        self.worked.retain(|(_, ended)| now.saturating_sub(*ended) <= AFTERMATH_MS);
        // Told before any of them starts a run, which brought none of the others about.
        let heard: Vec<(Event, bool)> = heard
            .into_iter()
            .map(|event| {
                let own = self.own_work(&event, now);
                (event, own)
            })
            .collect();
        for (event, own) in heard {
            for index in 0..self.laps.len() {
                let lap = &self.laps[index];
                let When::Event { event: kind, project, gap_min, .. } = &lap.when else {
                    continue;
                };
                if !waits(lap) || *kind != event.kind || !fits(project.as_deref(), event.project.as_deref()) {
                    continue;
                }
                let (id, gap, overlap) = (lap.id.clone(), u64::from(*gap_min) * 60_000, lap.overlap);
                let full = self.day_full(lap, now);
                let brake = self.kept.brakes.entry(id.clone()).or_default();
                let mark = event.mark();
                if brake.keys.contains(&mark) {
                    continue;
                }
                brake.keys.push(mark);
                let over = brake.keys.len().saturating_sub(KEYS_MAX);
                brake.keys.drain(..over);
                let last = brake.count.last;
                second.jobs = true;

                if own {
                    self.held_back(&id, &event, Reason::OwnWork, second, now);
                } else if full {
                    self.day_over(index, &event, second, now);
                } else if self.held.contains_key(&id) || (last <= now && now - last < gap) {
                    self.held_back(&id, &event, Reason::Gap, second, now);
                } else if self.going.contains_key(&id) {
                    match overlap {
                        Overlap::Skip => self.held_back(&id, &event, Reason::Overlap, second, now),
                        Overlap::Wait => {
                            self.held.insert(id, Held { at: now, event: Some(event.clone()) });
                        }
                        Overlap::Stop => {
                            if let Some(going) = self.going.get(&id) {
                                *going.stop.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(Reason::Stopped);
                            }
                            self.held.insert(id, Held { at: now, event: Some(event.clone()) });
                        }
                    }
                } else if second.full() {
                    self.held.insert(id, Held { at: now, event: Some(event.clone()) });
                } else {
                    let planned = self.begin_event(index, event.clone(), now, now);
                    second.planned.push(planned);
                    second.records.push(id);
                }
            }
        }
    }

    /// The day's runs are used up: said once a day, in the list and to the user.
    pub(super) fn day_over(&mut self, index: usize, event: &Event, second: &mut Second, now: u64) {
        let id = self.laps[index].id.clone();
        let today = when::date_of(now).0;
        let count = &mut self.kept.brakes.entry(id.clone()).or_default().count;
        if count.told != today {
            count.told = today;
            self.held_back(&id, event, Reason::DayFull, second, now);
            second.day_full.push(self.laps[index].clone());
        }
    }

    /// An event that started nothing, in the job's list with its reason: of each reason the newest
    /// since its last run, so that they never push the runs themselves out of the list.
    pub(super) fn held_back(&mut self, id: &str, event: &Event, reason: Reason, second: &mut Second, now: u64) {
        if let Some(runs) = self.runs.get_mut(id) {
            let from = runs.iter().rposition(|run| run.result != Some(RunResult::Skipped)).map_or(0, |at| at + 1);
            if let Some(at) = runs[from..].iter().position(|run| run.reason == Some(reason) && run.event.is_some()) {
                runs.remove(from + at);
            }
        }
        self.skipped(id, now, reason, now);
        if let Some(run) = self.runs.get_mut(id).and_then(|runs| runs.last_mut()) {
            run.event = Some(event.on_run());
        }
        second.records.push(id.to_string());
        second.jobs = true;
    }

    /// `begin` for an event: its run bears it, and counts towards the gap and the day.
    pub(super) fn begin_event(&mut self, index: usize, event: Event, at: u64, now: u64) -> Planned {
        let id = self.laps[index].id.clone();
        let planned = self.begin(index, at, false, now);
        let count = &mut self.kept.brakes.entry(id.clone()).or_default().count;
        let before = count.clone();
        let today = when::date_of(now).0;
        if count.day != today {
            count.day = today;
            count.runs = 0;
        }
        count.runs += 1;
        count.last = now;
        if let Some(record) = self.record_mut(&id, &planned.run) {
            record.event = Some(event.on_run());
        }
        if let Some(going) = self.going.get_mut(&id) {
            going.event = Some(event.clone());
            if let Some(undo) = &mut going.undo {
                undo.count = Some(before);
                undo.held = Some(Held { at, event: Some(event) });
            }
        }
        planned
    }

    /// A run began: its commits are the laps' own, told once something waits for a commit or a red
    /// run. Whether that is to be written.
    pub(super) fn work_began(&mut self, planned: &Planned) -> bool {
        let told = self.laps.iter().any(|lap| matches!(lap.when, When::Event { event: EventKind::Commit | EventKind::Ci, .. }));
        let Some(going) = self.going.get(&planned.lap).filter(|going| told && going.run == planned.run) else {
            return false;
        };
        let at = going.started_at;
        let paths = self.grounds(&planned.lap, &planned.run);
        let told = !paths.is_empty();
        self.kept.open.extend(paths.into_iter().map(|path| Open { run: planned.run.clone(), path, at, ended: None }));
        told
    }

    /// The job's run is no longer going: what happens beside it for a while is still its doing.
    pub(super) fn work_ended(&mut self, lap: &str, run: &str, now: u64) {
        let paths = self.grounds(lap, run);
        self.worked.extend(paths.into_iter().map(|path| (path, now)));
        for open in self.kept.open.iter_mut().filter(|open| open.run == run) {
            open.ended = Some(now);
        }
    }

    /// What is kept of jobs that are gone, and of projects no job waits on, goes.
    pub(super) fn sweep_kept(&mut self) {
        let Self { kept, laps, .. } = self;
        kept.brakes.retain(|id, _| laps.iter().any(|lap| lap.id == *id));
        kept.advisories.retain(|path, _| {
            laps.iter().any(|lap| waits(lap) && matches!(&lap.when, When::Event { event: EventKind::Vulnerability, project, .. } if fits(project.as_deref(), Some(path))))
        });
    }
}

/// The job waits for its event now.
fn waits(lap: &Lap) -> bool {
    lap.is_event() && lap.on && lap.paused.is_none() && !lap.review && lap.foreign_agent.is_none()
}

/// The commits made on `path`'s branches from `from` to `to`.
fn commits_between(path: &str, from: u64, to: u64) -> Vec<String> {
    let mut command = crate::git::read_command(path);
    command.args(["rev-list", "--max-count=500"]).arg(format!("--max-age={}", from / 1000)).arg(format!("--min-age={}", to.div_ceil(1000))).args(["--branches", "HEAD"]);
    ids_of(command)
}

fn ids_of(mut command: std::process::Command) -> Vec<String> {
    let Ok(output) = process::output_within(&mut command, crate::git::LOOKUP_LIMIT) else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&output.stdout).lines().map(str::trim).filter(|id| is_commit(id)).map(str::to_string).collect()
}

fn is_commit(id: &str) -> bool {
    id.len() >= 40 && id.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The main branch of the repository at `path`, here and at its remote, with the commit each is at:
/// the one the remote names as its own, else `main`, else `master`. None where there is none.
fn main_branch(path: &str) -> Option<Vec<(String, String)>> {
    let read = |refs: &[String]| -> Option<Vec<(String, String, String)>> {
        let mut command = crate::git::read_command(path);
        command.args(["for-each-ref", "--format=%(refname)%09%(objectname)%09%(symref)"]).args(refs);
        let output = process::output_within(&mut command, crate::git::LOOKUP_LIMIT).ok().filter(|output| output.status.success())?;
        let text = String::from_utf8_lossy(&output.stdout).into_owned();
        Some(
            text.lines()
                .filter_map(|line| {
                    let mut parts = line.split('\t');
                    Some((parts.next()?.to_string(), parts.next()?.to_string(), parts.next().unwrap_or_default().to_string()))
                })
                .filter(|(_, id, _)| is_commit(id))
                .collect(),
        )
    };
    const REMOTE: &str = "refs/remotes/origin/";
    let both = |name: &str| [format!("refs/heads/{name}"), format!("{REMOTE}{name}")];
    let head = format!("{REMOTE}HEAD");
    let known: Vec<String> = [head.clone()].into_iter().chain(both("main")).chain(both("master")).collect();
    let refs = read(&known)?;
    let named = refs.iter().find(|(name, ..)| *name == head).and_then(|(_, _, to)| to.strip_prefix(REMOTE)).map(str::to_string);
    let of = |name: &str, refs: Vec<(String, String, String)>| -> Vec<(String, String)> {
        let wanted = both(name);
        refs.into_iter().filter(|(name, ..)| wanted.contains(name)).map(|(name, id, _)| (name, id)).collect()
    };
    let tips = match named.as_deref() {
        Some(name @ ("main" | "master")) => of(name, refs),
        Some(name) => of(name, read(&both(name))?),
        None => {
            let main = of("main", refs.clone());
            if main.is_empty() { of("master", refs) } else { main }
        }
    };
    (!tips.is_empty()).then_some(tips)
}

/// When each file a branch is written in was last changed, and its size; none for one that isn't there.
pub(super) type RefStamps = Vec<Option<(SystemTime, u64)>>;

/// The name of the branch `tips` are of.
fn branch_of(tips: &[(String, String)]) -> Option<&str> {
    let (name, _) = tips.first()?;
    name.strip_prefix("refs/heads/").or_else(|| name.strip_prefix("refs/remotes/origin/"))
}

/// The stamps of what tells `main_branch` its answer while that is `branch`: the same again, and Git
/// has nothing new to say. None where that can't be told: no repository found, refs kept another way
/// (reftable), or a file changed so lately that a second change could leave its stamp as it is.
pub(super) fn ref_stamps(path: &str, branch: &str, now: SystemTime) -> Option<RefStamps> {
    let dot = Path::new(path).ancestors().map(|dir| dir.join(".git")).find(|dot| dot.exists())?;
    let own = if dot.is_dir() {
        dot
    } else {
        // A worktree's or a submodule's: a file that names the folder.
        let text = fs::read_to_string(&dot).ok()?;
        dot.parent()?.join(text.strip_prefix("gitdir:")?.trim())
    };
    let common = match fs::read_to_string(own.join("commondir")) {
        Ok(text) => own.join(text.trim()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => own,
        Err(_) => return None,
    };
    if !common.join("refs").is_dir() || common.join("reftable").exists() {
        return None;
    }
    let mut files = vec!["packed-refs".to_string(), "refs/remotes/origin/HEAD".to_string()];
    files.extend(["main", "master", branch].iter().flat_map(|name| [format!("refs/heads/{name}"), format!("refs/remotes/origin/{name}")]));
    files
        .iter()
        .map(|file| match fs::metadata(common.join(file)) {
            Ok(meta) => {
                let at = meta.modified().ok()?;
                (now.duration_since(at).ok()? > Duration::from_secs(2)).then_some(Some((at, meta.len())))
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Some(None),
            Err(_) => None,
        })
        .collect()
}

/// The commits `now` has and `before` didn't, newest first.
fn commits_since(path: &str, before: &[(String, String)], now: &[(String, String)]) -> Vec<String> {
    let moved: Vec<&String> = now.iter().map(|(_, id)| id).filter(|id| !before.iter().any(|(_, old)| old == *id)).collect();
    if moved.is_empty() {
        return Vec::new();
    }
    let mut command = crate::git::read_command(path);
    command.args(["rev-list", "--max-count=500"]).args(moved).arg("--not").args(before.iter().map(|(_, id)| id));
    ids_of(command)
}

impl Core {
    pub(super) fn lap_door(&self) -> MutexGuard<'_, Door> {
        self.lap_door.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Something happened in `project`: kept for the loop's next second while a lap waits for it.
    fn lap_heard(&self, kind: EventKind, project: Option<&str>, key: String, detail: Option<String>, commits: Vec<String>) {
        let mut door = self.lap_door();
        if door.wants(kind, project) {
            door.push(Event { kind, key, project: project.map(str::to_string), at: now_ms(), detail, commits, sample: false });
        }
    }

    /// A project's dev server crashed; `started`: when it was started.
    pub(in crate::core) fn lap_server_crashed(&self, path: &str, started: Option<u64>) {
        self.lap_heard(EventKind::Server, Some(path), started.unwrap_or_else(now_ms).to_string(), None, Vec::new());
    }

    /// A CI run of a project's branch ended red.
    pub(in crate::core) fn lap_ci_failed(&self, path: &str, run: String, step: Option<String>, commit: Option<String>) {
        self.lap_heard(EventKind::Ci, Some(path), run, step, commit.into_iter().collect());
    }

    /// The card `id` reached To review (`Board::reviewed`). Its session may still be at work there
    /// (`board_note`), or be told cut by its limit and taken back (`CUT_LATE_MS`): the event is its
    /// turn's end, once the card has stood there that long (`lap_look`).
    pub(in crate::core) fn lap_card_reviewed(&self, id: &str) {
        if !self.lap_door().wants_any(EventKind::Card) {
            return;
        }
        let Some(moved_at) = self.board().cards.iter().find(|card| card.id == id && card.column == Column::Review).map(|card| card.moved_at) else {
            return;
        };
        let mut door = self.lap_door();
        door.cards.retain(|(card, _)| card != id);
        door.cards.push((id.to_string(), moved_at));
    }

    /// A lap's session added the card `id`: what comes of it is the laps' own work.
    pub(in crate::core) fn lap_card_added(&self, id: &str) {
        let there: HashSet<String> = self.board().cards.iter().map(|card| card.id.clone()).collect();
        let mut laps = self.laps();
        if laps.lock.is_none() || laps.quit {
            return;
        }
        let cards = &mut laps.kept.cards;
        cards.retain(|card| card != id && there.contains(card));
        cards.push(id.to_string());
        let over = cards.len().saturating_sub(CARDS_MAX);
        cards.drain(..over);
        laps.save();
    }

    /// A lap's run goes in `project` now.
    pub(in crate::core) fn lap_works_in(&self, project: &str) -> bool {
        let laps = self.laps();
        laps.going.iter().any(|(lap, going)| laps.grounds(lap, &going.run).iter().any(|path| touches(path, project)))
    }

    /// The packages of a project were scanned: those with an advisory the last scan didn't have are
    /// news. The first list after a lap began to wait is where it starts from.
    pub(in crate::core) fn lap_deps_scanned(&self, path: &str, ecosystem: &str, scan: &crate::deps::DepScan) {
        if !self.lap_door().wants(EventKind::Vulnerability, Some(path)) {
            return;
        }
        let Some(advisories) = scan.details.as_ref().and_then(|details| details.advisories.as_ref()) else {
            return;
        };
        if advisories.len() >= ADVISORIES_MAX {
            let mut laps = self.laps();
            let dropped = laps.kept.advisories.get_mut(path).is_some_and(|known| known.remove(ecosystem).is_some());
            if dropped && laps.lock.is_some() && !laps.quit {
                laps.save();
            }
            return;
        }
        let mut ids: Vec<String> = advisories.iter().map(|one| format!("{} {}", one.package, one.url.as_deref().or(one.title.as_deref()).unwrap_or_default())).collect();
        ids.sort();
        ids.dedup();
        let fresh: Vec<String> = {
            let mut laps = self.laps();
            if laps.lock.is_none() || laps.quit {
                return;
            }
            let known = laps.kept.advisories.entry(path.to_string()).or_default().insert(ecosystem.to_string(), ids.clone());
            if known.as_ref() != Some(&ids) {
                laps.save();
            }
            known.map(|known| ids.into_iter().filter(|id| !known.contains(id)).collect()).unwrap_or_default()
        };
        if !fresh.is_empty() {
            self.lap_heard(EventKind::Vulnerability, Some(path), format!("{ecosystem} {}", run::sha256_hex(&fresh.join("\n"))), None, Vec::new());
        }
    }

    /// What the loop's second takes in. Read before the laps are locked.
    pub(super) fn lap_events_taken(&self) -> Vec<Event> {
        std::mem::take(&mut self.lap_door().queue)
    }

    /// What the laps wait for, told to the door; nothing while another Pitwall runs them.
    pub(super) fn lap_events_follow(&self, wanted: Option<(Vec<Want>, bool)>) {
        let mut door = self.lap_door();
        match wanted {
            Some((wants, open)) => door.follow(wants, open),
            None => *door = Door { working: door.working, ..Door::default() },
        }
    }

    /// Before the loop's second: the cards whose session came to rest, the meetings that ended, and
    /// what has to be asked of Git or a package manager, on a thread of its own.
    pub(super) fn lap_look(self: &Arc<Self>, now: u64) {
        let (cards, meetings, work) = {
            let mut door = self.lap_door();
            if door.wants.is_empty() && !door.open {
                return;
            }
            let since = if door.wants_any(EventKind::Meeting) { std::mem::replace(&mut door.meetings_at, now) } else { 0 };
            let meetings = (since > 0 && now.saturating_sub(since) <= LOOK_GAP_MS).then_some(since);
            if door.wants_any(EventKind::Vulnerability) && door.scan_at == 0 {
                door.scan_at = now + SCAN_FIRST_MS;
            }
            let commits = (door.open || door.wants_any(EventKind::Commit)) && now >= door.commits_at;
            let scan = door.scan_at > 0 && now >= door.scan_at;
            let work = !door.working && (commits || scan || !door.ci.is_empty());
            door.working |= work;
            (door.cards.clone(), meetings, work.then_some(scan))
        };
        if !cards.is_empty() {
            self.lap_cards(cards, now);
        }
        if let Some(since) = meetings {
            self.lap_meetings(since, now);
        }
        if let Some(scan) = work {
            let core = Arc::clone(self);
            thread::spawn(move || {
                core.lap_events_work(now, scan);
                core.lap_door().working = false;
            });
        }
    }

    fn lap_cards(&self, cards: Vec<(String, u64)>, now: u64) {
        for (id, moved_at) in cards {
            let card = self.board().cards.iter().find(|card| card.id == id && card.column == Column::Review && card.moved_at == moved_at).cloned();
            let over = match &card {
                None => true,
                Some(_) if now.saturating_sub(moved_at) < CUT_LATE_MS => false,
                Some(card) => {
                    let quiet = |session: &str| {
                        let state = self.lock().scanned.iter().find(|state| state.id == session).cloned();
                        crate::core::board::stand(session, state.as_ref(), None, false) != crate::core::board::Stand::Busy
                    };
                    card.rested || card.session.as_deref().is_none_or(|session| now.saturating_sub(moved_at) > CARD_WAIT_MS && quiet(session))
                }
            };
            if !over {
                continue;
            }
            self.lap_door().cards.retain(|(of, _)| *of != id);
            if let Some(card) = card {
                self.lap_heard(EventKind::Card, Some(&card.path), format!("{id} {moved_at}"), Some(card.title), Vec::new());
            }
        }
    }

    fn lap_meetings(&self, since: u64, now: u64) {
        let ended: Vec<String> = {
            let inner = self.lock();
            if !inner.settings.integrations.calendar.on {
                return;
            }
            inner.meetings.iter().filter(|meeting| meeting.end > since && meeting.end <= now).map(|meeting| meeting.id.clone()).collect()
        };
        for id in ended {
            self.lap_heard(EventKind::Meeting, None, id, None, Vec::new());
        }
    }

    /// What is asked of Git and the package managers for the laps' events.
    pub(super) fn lap_events_work(self: &Arc<Self>, now: u64, scan: bool) {
        let red = std::mem::take(&mut self.lap_door().ci);
        self.lap_own_commits(now);
        let projects = {
            let mut door = self.lap_door();
            // The commits of every run before them are known now.
            door.queue.extend(red);
            let due = now >= door.commits_at;
            if due {
                door.commits_at = now + COMMITS_MS;
            }
            if due { door.wants.clone() } else { Vec::new() }
        };
        let listed = self.listed_paths();
        let waited = |kind: EventKind, wants: &[Want]| -> Vec<String> { listed.iter().filter(|path| wants.iter().any(|(wanted, of)| *wanted == kind && fits(of.as_deref(), Some(path)))).cloned().collect() };
        for path in waited(EventKind::Commit, &projects) {
            self.lap_commits(&path);
        }
        if scan {
            let wants = self.lap_door().wants.clone();
            let scanned = self.lap_scan(&waited(EventKind::Vulnerability, &wants), now);
            self.lap_door().scan_at = now + if scanned { SCAN_FIRST_MS } else { 10 * SCAN_FIRST_MS };
        }
    }

    /// The commits made during the laps' runs, kept so that neither they nor what they break start
    /// another. A run's are looked for until two minutes after it ended.
    fn lap_own_commits(&self, now: u64) {
        let open: Vec<Open> = {
            let mut laps = self.laps();
            if laps.lock.is_none() || laps.quit {
                return;
            }
            // One Pitwall never saw end: a crash, or its job deleted while it went.
            let going: HashSet<String> = laps.going.values().map(|going| going.run.clone()).collect();
            for open in laps.kept.open.iter_mut().filter(|open| open.ended.is_none() && !going.contains(&open.run)) {
                open.ended = Some(now.min(open.at + CUT_MS));
            }
            laps.kept.open.clone()
        };
        if open.is_empty() {
            return;
        }
        let made: Vec<String> = open.iter().flat_map(|open| commits_between(&open.path, open.at, open.ended.unwrap_or(now) + AFTERMATH_MS)).collect();
        let mut laps = self.laps();
        let mut changed = laps.kept.own(made);
        let before = laps.kept.open.len();
        laps.kept.open.retain(|kept| !open.iter().any(|open| open.run == kept.run && open.path == kept.path && open.ended.is_some_and(|ended| now > ended + AFTERMATH_MS)));
        changed |= laps.kept.open.len() != before;
        if changed && !laps.quit {
            laps.save();
        }
    }

    fn lap_commits(&self, path: &str) {
        // Git is asked only when the refs may have moved since it last was.
        let known = self.lap_door().tips.get(path).cloned();
        let branch = known.as_ref().and_then(|(tips, _)| branch_of(tips));
        let stamps = branch.and_then(|branch| ref_stamps(path, branch, SystemTime::now()));
        if stamps.is_some() && known.as_ref().is_some_and(|(_, last)| *last == stamps) {
            return;
        }
        let Some(tips) = main_branch(path) else {
            return;
        };
        // Read before Git was asked, and of the branch it named.
        let stamps = stamps.filter(|_| branch_of(&tips) == branch);
        let before = {
            let mut door = self.lap_door();
            // Nobody waits any more: the next to wait starts from what is there then.
            if !door.wants(EventKind::Commit, Some(path)) {
                return;
            }
            door.tips.insert(path.to_string(), (tips.clone(), stamps)).map(|(before, _)| before)
        };
        let Some(before) = before.filter(|before| *before != tips) else {
            return;
        };
        let commits = commits_since(path, &before, &tips);
        if let Some(newest) = commits.first().cloned() {
            self.lap_heard(EventKind::Commit, Some(path), newest, None, commits);
        }
    }

    /// Scans the first of `projects` whose packages weren't looked at for a day; whether one was.
    /// Only what can tell of advisories is scanned.
    fn lap_scan(self: &Arc<Self>, projects: &[String], now: u64) -> bool {
        for path in projects {
            let Some(dir) = self.work_dir(path) else {
                continue;
            };
            for ecosystem in crate::deps::ECOSYSTEMS {
                let id = ecosystem.id();
                if ecosystem.detect(&dir).is_none_or(|manager| ecosystem.scan_plan(&dir, manager).audit.is_none()) {
                    continue;
                }
                let known = self.laps().kept.advisories.get(path).is_some_and(|known| known.contains_key(id));
                let asked = self.lap_door().scanned.get(&(path.clone(), id)).copied().unwrap_or(0);
                // The last scan went well: the Garage's counts too, once there is a list to hold it against.
                let done = self.deps_scanned_at(path, id).filter(|at| known || (asked > 0 && *at >= asked));
                let (last, wait) = done.map_or((asked, SCAN_RETRY_MS), |at| (at, SCAN_MS));
                if now.saturating_sub(last) < wait {
                    continue;
                }
                self.lap_door().scanned.insert((path.clone(), id), now);
                if self.deps_scan(path, id).is_ok() {
                    return true;
                }
            }
        }
        false
    }

    /// The lines an event adds to its job's prompt: data, each on a line of its own.
    pub(super) fn lap_event_lines(&self, lap: &Lap, event: &Event) -> String {
        let mut lines = vec![t!(if event.sample { "core.laps.prompt.event.sample" } else { "core.laps.prompt.event" })];
        let mut line = |label: String, text: &str| lines.push(format!("{label}: {}", data_line(text)));
        line(t!("core.laps.prompt.event.name"), &t!(event.kind.happened()));
        if let Some(path) = &event.project {
            line(t!("core.laps.prompt.event.project"), &self.project_name(path));
            // A job that waits on another project than its own is told where that one is.
            if !same_path(path, lap.place.path()) {
                line(t!("core.laps.prompt.event.folder"), path);
            }
        }
        line(t!("core.laps.prompt.event.time"), &moment(event.at));
        if let Some(detail) = &event.detail {
            line(if event.kind == EventKind::Card { t!("core.laps.prompt.event.card") } else { t!("core.laps.prompt.event.step") }, detail);
        }
        lines.join("\n")
    }

    /// What a script is told of its event, in its environment: a fixed word and a moment, and the
    /// project's name when it holds nothing a shell reads.
    pub(super) fn lap_event_env(&self, event: &Event) -> Vec<(&'static str, String)> {
        let word = serde_json::to_value(event.kind).ok().and_then(|word| word.as_str().map(str::to_string)).unwrap_or_default();
        let mut env = vec![("PITWALL_EVENT", word), ("PITWALL_EVENT_TIME", moment(event.at))];
        let name = event.project.as_deref().map(|path| self.project_name(path));
        env.extend(name.filter(|name| !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || matches!(c, ' ' | '.' | '_' | '-'))).map(|name| ("PITWALL_EVENT_PROJECT", name)));
        env
    }

    /// The jobs whose day is full, each told once that day.
    pub(super) fn laps_told_full(&self, full: Vec<Lap>) {
        for lap in full {
            let path = lap.place.path().to_string();
            let name = match &lap.place {
                Place::Project { .. } => self.project_name(&path),
                Place::Folder { .. } => Path::new(&path).file_name().map_or_else(|| path.clone(), |name| name.to_string_lossy().into_owned()),
            };
            self.signal(Signal { kind: SignalKind::LapFull, path, name, detail: Some(lap.name), agent: Agent::default() });
        }
    }
}

/// `2026-12-24 17:28`, on this Mac's clock.
fn moment(at: u64) -> String {
    use chrono::TimeZone;
    i64::try_from(at).ok().and_then(|at| chrono::Local.timestamp_millis_opt(at).single()).map(|at| at.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default()
}
