//! What a lap is, as `laps.json` keeps it and as the window gets it. These types are the
//! contract between the core and the Turlar page (`src/lib/laps.ts` mirrors them): every field
//! is camelCase on the wire, and a field a file doesn't have takes its default, so a file of an
//! older Pitwall still reads.

use serde::{Deserialize, Serialize};

use serde_json::Value;

use crate::agent::{Agent, AgentWord};
use crate::start::Start;

/// What a job does when its moment comes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum LapKind {
    /// Claude or Codex is given the prompt.
    #[default]
    Agent,
    /// The script runs first; its output goes into the prompt, and it may gate the agent.
    ScriptAgent,
    /// The script alone; no agent.
    Script,
}

impl LapKind {
    pub fn has_agent(self) -> bool {
        self != Self::Script
    }

    pub fn has_script(self) -> bool {
        self != Self::Agent
    }
}

/// Where a job runs: in a listed project's folder (its working folder for the script), or in a
/// folder the user picked. `path` is absolute, as the core resolved it when the job was saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Place {
    Project { path: String },
    Folder { path: String },
}

impl Place {
    pub fn path(&self) -> &str {
        match self {
            Self::Project { path } | Self::Folder { path } => path,
        }
    }
}

/// The script a job runs first: one of its project's saved commands, by id (never one marked
/// "ask first"), or a command line the user wrote in the dialog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Script {
    Command { id: String },
    Text { text: String },
}

/// When a job runs. Times of day are `HH:MM` on this Mac's clock; days are 1 (Monday) to 7
/// (Sunday), an empty list being every day.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum When {
    /// Once a day at `at`, on `days` ("Her gün"; "Hafta içi" is days 1–5).
    Daily {
        at: String,
        #[serde(default)]
        days: Vec<u8>,
    },
    /// Every `minutes`, from `from` to `to` (both `HH:MM`, none: the whole day), on `days`.
    Every {
        minutes: u32,
        #[serde(default)]
        from: Option<String>,
        #[serde(default)]
        to: Option<String>,
        #[serde(default)]
        days: Vec<u8>,
    },
    /// Once, at `at` (ms).
    Once { at: u64 },
    /// When the job's agent's quota refills (Claude's 5-hour session, else its week; Codex's
    /// 5-hour window, else its week), as its usage reading has it.
    Refill,
    /// A five-field cron expression (minute hour day-of-month month day-of-week).
    Cron { expr: String },
    /// When something happens (`events.rs`), at no moment that could be told before.
    Event {
        event: EventKind,
        /// The listed project it is waited for in; none: every one (a meeting is no project's).
        #[serde(default)]
        project: Option<String>,
        /// At most one run in this many minutes: 10, 60 or 1440.
        #[serde(default = "gap_default", rename = "gapMin")]
        gap_min: u32,
        /// At most this many runs a day; none: as many as come.
        #[serde(default = "per_day_default", rename = "perDay")]
        per_day: Option<u32>,
    },
}

fn gap_default() -> u32 {
    10
}

fn per_day_default() -> Option<u32> {
    Some(10)
}

/// What an event job waits for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EventKind {
    /// A card reached To review, its session at rest.
    Card,
    /// A project's dev server crashed.
    Server,
    /// The branch's CI run ended red.
    Ci,
    /// A commit came to the main branch.
    Commit,
    /// A scan found a vulnerable package the last one didn't.
    Vulnerability,
    /// A calendar's meeting ended (macOS).
    Meeting,
}

impl EventKind {
    /// What happened, as the catalogs say it.
    pub fn happened(self) -> &'static str {
        match self {
            Self::Card => "laps.event.card.past",
            Self::Server => "laps.event.server.past",
            Self::Ci => "laps.event.ci.past",
            Self::Commit => "laps.event.commit.past",
            Self::Vulnerability => "laps.event.vulnerability.past",
            Self::Meeting => "laps.event.meeting.past",
        }
    }
}

impl Default for When {
    fn default() -> Self {
        Self::Daily { at: "09:00".into(), days: Vec::new() }
    }
}

/// What the script's end says about calling the agent (`Betik + ajan`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum ScriptGate {
    /// The agent is always called after the script.
    #[default]
    None,
    /// Only when the script failed (its exit code isn't 0): "Betik başarılı biterse ajanı çağırma".
    OnFailure,
    /// Only when the script printed something: "Betik boş çıkarsa ajanı çağırma".
    OnOutput,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Gate {
    pub script: ScriptGate,
    /// Skip when the folder's Git HEAD is the one the last run saw (a Git work tree only).
    pub git: bool,
    /// A result the same as the last run's is silent: told of nothing, grey.
    pub same_silent: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum FuelThen {
    #[default]
    Skip,
    Wait,
}

/// "<agent> haftalık %over üstündeyse atla / dolumu bekle".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FuelGuard {
    pub over: u8,
    #[serde(default)]
    pub then: FuelThen,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Missed {
    /// A moment missed (asleep, Pitwall closed) runs once on return, within `grace_min`.
    pub catch_up: bool,
    pub grace_min: u32,
}

impl Default for Missed {
    fn default() -> Self {
        Self { catch_up: true, grace_min: 120 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Overlap {
    /// The previous run still goes: this moment is skipped.
    #[default]
    Skip,
    /// It starts once the previous one ended, within the grace.
    Wait,
    /// The previous run is stopped, then this one starts.
    Stop,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum Where {
    /// In a Pitwall tab that doesn't take the view or the keyboard: it may ask for permissions.
    #[default]
    Tab,
    /// No tab: read-only tools alone, nothing can be asked.
    Background,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Retry {
    pub times: u8,
    pub every_min: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Notify {
    pub done: bool,
    pub failed: bool,
    pub sound: bool,
}

impl Default for Notify {
    fn default() -> Self {
        Self { done: false, failed: true, sound: false }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Ends {
    pub at: Option<u64>,
    pub after: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PausedBy {
    User,
    /// `pause_after` failures in a row.
    Failures,
}

/// A job, as `laps.json` keeps it. The fields after `ends` are the core's own: what the window
/// sends of them is ignored by `lap_save`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Lap {
    /// `l-<base36>`; empty in a new job the window sends.
    pub id: String,
    pub name: String,
    pub kind: LapKind,
    pub place: Place,
    /// The agent, model and mode (`start.rs`' lists); unused by a `script` job.
    pub start: Start,
    /// The account of the job's agent it runs with, by id; none: the one in use. This Mac's own.
    pub account: Option<String>,
    pub script: Option<Script>,
    pub prompt: String,
    pub when: When,
    /// Dates (`YYYY-MM-DD`) a moment is skipped on ("Yalnız bu gün"); dropped once past.
    pub days_off: Vec<String>,
    /// Weekdays taken out of `when` by "Bundan sonra her <gün>" in the calendar, so "geri aç" can
    /// put them back; one the user put back by editing `when` leaves this list.
    pub weekdays_off: Vec<u8>,
    /// The switch.
    pub on: bool,
    pub paused: Option<PausedBy>,
    pub gate: Gate,
    pub timeout_min: Option<u32>,
    /// Keep the computer awake while a run goes.
    pub awake: bool,
    pub fuel: Option<FuelGuard>,
    #[serde(rename = "where")]
    pub place_run: Where,
    pub missed: Missed,
    pub overlap: Overlap,
    /// "Süreklilik": the previous run's result goes into the prompt.
    pub carry: bool,
    pub retry: Option<Retry>,
    /// Pause after this many failures in a row; none: never.
    pub pause_after: Option<u32>,
    pub notify: Notify,
    /// Runs kept (records and script output).
    pub keep: u32,
    /// Where each run's result is written: a path template under the home folder with
    /// `{date}`, `{time}`, `{name}` (or `{tarih}`, `{saat}`, `{ad}`); none: nowhere.
    pub file: Option<String>,
    pub ends: Ends,

    /* ---------- the core's own ---------- */
    /// The next moment (ms), none while off, paused or ended.
    pub next_at: Option<u64>,
    /// The moments still to come that the user skipped (Bu seferi atla): none of them is the next
    /// one again, however often that is worked out anew. An older Pitwall skips the field.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub skips: Vec<u64>,
    /// Failures in a row; a run its usage limit cut neither counts nor clears them.
    pub streak: u32,
    /// Runs started on schedule so far (for `ends.after`).
    pub runs_done: u32,
    pub created_at: u64,
    /// The agent whose radio call added the job (`core/radio/lap_tools.rs`); none: the user made
    /// it, or changed it and saved it in the window since. Only such a job is changed or deleted
    /// over the radio; a pause, the switch or a save with nothing changed keeps it.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "crate::agent::known_or_none")]
    pub by: Option<Agent>,
    /// The job holds a script line an agent wrote over the radio that the user hasn't read yet: it
    /// stays paused until the user resumes it in the window (`Core::lap_pause`), which alone lets
    /// it go. A window save keeps it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub review: bool,
    /// The word of the agent a newer Pitwall gave the job to, one this version doesn't know
    /// (`Lap::of_file`): it has no moment and never runs, its start kept as it came, until the user
    /// picks an agent for it in its dialog (which sends the job without it). Never written into
    /// the file: its start says it there.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub foreign_agent: Option<String>,
    /// What of the job's file this version doesn't read, written back as it came.
    #[serde(skip)]
    pub kept: LapKept,
}

/// What of a job's file this version doesn't read (`Lap::of_file`): its start whole while it is a
/// newer Pitwall's agent's, else the later agents' models and modes of its start (`agentStarts`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LapKept {
    start: Option<Value>,
    starts: Option<Value>,
}

impl Lap {
    /// It waits for an event: kept in `lap-events.json`, which an older Pitwall leaves alone.
    pub fn is_event(&self) -> bool {
        matches!(self.when, When::Event { .. })
    }

    /// A job as `laps.json` or a backup has it (`serde_json`'s refusal for one that doesn't fit).
    /// One a newer Pitwall gave to an agent this version doesn't know (its start's `agent`,
    /// `agent::foreign`) keeps that start as it came and Claude's default here, has no moment and
    /// runs never (`Laps::next_moment`, `Core::lap_begin`).
    pub fn of_file(mut item: Value) -> serde_json::Result<Self> {
        let mut kept = LapKept::default();
        let mut foreign = None;
        if let Some(fields) = item.as_object_mut() {
            foreign = fields.get("start").and_then(|start| start.get("agent")).and_then(crate::agent::foreign).map(str::to_string);
            if foreign.is_some() {
                kept.start = fields.remove("start");
                fields.remove("nextAt");
            } else {
                kept.starts = fields.get("start").and_then(|start| start.get(crate::start::AGENT_STARTS)).cloned();
            }
            fields.remove("foreignAgent");
        }
        let mut lap: Self = serde_json::from_value(item)?;
        lap.foreign_agent = foreign;
        lap.kept = kept;
        Ok(lap)
    }

    /// The job as `laps.json` and a backup keep it: what `of_file` set aside put back where it
    /// was, and nothing that only the window is shown. A job that holds nothing set aside is
    /// written as it always was.
    pub fn to_file(&self) -> Value {
        let mut value = serde_json::to_value(self).unwrap_or(Value::Null);
        if let Some(fields) = value.as_object_mut() {
            fields.remove("foreignAgent");
            match (&self.foreign_agent, &self.kept.start, fields.get_mut("start")) {
                (Some(_), Some(start), _) => {
                    fields.insert("start".into(), start.clone());
                }
                (None, _, Some(Value::Object(start))) => {
                    crate::agent::antigravity::keep_later_starts(start, self.kept.starts.as_ref());
                }
                _ => {}
            }
        }
        value
    }

    /// A job the window or the radio sends back (`lap_store`) keeps what was set aside of `stored`:
    /// its newer Pitwall's agent while the job sent still names that agent, the later agents'
    /// models and modes always. Picking an agent in the dialog sends the job without that word: it
    /// is this version's from then on. A new job (`stored` none) names no such agent.
    pub fn keep_from(&mut self, stored: Option<&Lap>) {
        let foreign = stored.filter(|stored| self.foreign_agent.is_some() && self.foreign_agent == stored.foreign_agent);
        self.kept = LapKept { start: foreign.and_then(|stored| stored.kept.start.clone()), starts: stored.and_then(|stored| stored.kept.starts.clone()) };
        if foreign.is_none() {
            self.foreign_agent = None;
        }
    }
}

impl Default for Lap {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            kind: LapKind::Agent,
            place: Place::Folder { path: String::new() },
            start: Start::default(),
            account: None,
            script: None,
            prompt: String::new(),
            when: When::default(),
            days_off: Vec::new(),
            weekdays_off: Vec::new(),
            on: true,
            paused: None,
            gate: Gate::default(),
            timeout_min: None,
            awake: false,
            fuel: None,
            place_run: Where::Tab,
            missed: Missed::default(),
            overlap: Overlap::Skip,
            carry: false,
            retry: None,
            pause_after: Some(3),
            notify: Notify::default(),
            keep: 30,
            file: None,
            ends: Ends::default(),
            next_at: None,
            skips: Vec::new(),
            streak: 0,
            runs_done: 0,
            created_at: 0,
            by: None,
            review: false,
            foreign_agent: None,
            kept: LapKept::default(),
        }
    }
}

/// How a run ended. `None` on a run while it goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RunResult {
    Ok,
    Failed,
    /// Not run: a gate, a guard, a day off, the user's skip, a missed moment.
    Skipped,
    /// Ran, and its result was the same as the last one's.
    Silent,
    /// Cut by a quit or a crash; not counted as a failure.
    Cut,
}

/// Why a run ended as it did, in Pitwall's own words (`laps.reason.<code>` in the catalogs).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Reason {
    /// The script gate: the agent wasn't called.
    Gate,
    /// No commit since the last run.
    Git,
    /// The fuel guard.
    Fuel,
    /// The fuel guard had no reading of the account the job runs with.
    NoReading,
    /// The job's agent is off in Settings › Agents.
    AgentOff,
    /// A moment missed past its grace (asleep, Pitwall closed).
    Missed,
    /// The previous run still went.
    Overlap,
    /// A day off.
    DayOff,
    /// The user skipped this moment (Bu seferi atla).
    UserSkip,
    /// The saved command is marked "ask first".
    AskFirst,
    /// It ran past its time and was stopped.
    Timeout,
    /// The script or the agent's process ended with an error (`code`).
    Exit,
    /// The folder is gone, or no longer inside its project.
    NotFolder,
    /// The project is no longer listed.
    NotListed,
    /// The user stopped it.
    Stopped,
    /// Pitwall quit or crashed while it went.
    Quit,
    /// The script or the agent couldn't be started (`laps.json` unwritable, no shell, no CLI).
    NotStarted,
    /// The same event, sooner after the last run than the job's gap.
    Gap,
    /// The day's runs of an event job are used up.
    DayFull,
    /// The laps' own work brought the event about.
    OwnWork,
    /// Its agent's usage limit ran out and cut the turn.
    Limit,
}

/// The event a run was started by, or that started none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunEvent {
    pub kind: EventKind,
    #[serde(default)]
    pub project: Option<String>,
}

/// One run, as `lap-runs/<lap>.json` keeps it: no text of anyone's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct LapRun {
    /// `r-<base36>`.
    pub id: String,
    pub lap: String,
    /// The moment it was planned for (ms); a run started by hand: when it was asked for.
    pub due: u64,
    /// Started by the user (Şimdi çalıştır, Şimdi dene, Yeniden çalıştır), not by the schedule.
    pub by_hand: bool,
    pub started_at: u64,
    pub ended_at: Option<u64>,
    pub result: Option<RunResult>,
    pub reason: Option<Reason>,
    /// The script's exit code, or the background agent's.
    pub code: Option<i32>,
    /// The agent's session (a UUID), once known.
    pub session: Option<String>,
    /// The agent it ran, a newer Pitwall's word kept as it came (nothing here reads its session).
    pub agent: Option<AgentWord>,
    /// The account it ran with, by id; none: the main one.
    pub account: Option<String>,
    /// The terminal tab it runs in, while it does.
    pub tab: Option<u64>,
    /// The file its result was written to.
    pub file: Option<String>,
    /// SHA-256 (hex) of its result's text, for "same as before"; never the text.
    pub hash: Option<String>,
    /// The folder's Git HEAD when it ran, for the git gate.
    pub head: Option<String>,
    /// Tries so far (a retry is the same run).
    pub tries: u32,
    /// The script ran (its output is kept beside the record).
    pub script: bool,
    /// It ended done or failed, and its result wasn't opened since (`lap_read`): the page's orange
    /// dot. A run of a file written before there was this reads as read.
    pub unread: bool,
    /// None for a run of the clock, and in a file of an older Pitwall.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub event: Option<RunEvent>,
}

/* ---------- what the window gets ---------- */

/// A run's place in "Son 10" and the calendar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunMark {
    pub id: String,
    pub due: u64,
    pub result: Option<RunResult>,
    pub unread: bool,
}

impl LapRun {
    /// The agent whose session it ran, as this version reads it: Claude for a run that names none
    /// (every run before Codex), none for a newer Pitwall's agent, whose session nothing here reads.
    pub fn agent_known(&self) -> Option<Agent> {
        self.agent.as_ref().map_or(Some(Agent::Claude), AgentWord::known)
    }
}

/// What a job's run in progress is at.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LapRunning {
    pub run: String,
    pub started_at: u64,
    /// `script` | `agent` | `waiting` (for the refill or the previous run) | `retry`.
    pub phase: &'static str,
    pub tab: Option<u64>,
    /// A permission it waits on: the tool's name only.
    pub permission: Option<String>,
    /// It waits on a question (Claude's AskUserQuestion, an MCP server's form): the Overview's call
    /// answers it off its tab's screen, as a permission.
    pub asking: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LapView {
    #[serde(flatten)]
    pub lap: Lap,
    /// The listed project's name, for a project's job.
    pub project: Option<String>,
    /// The folder as shown: under the home folder as `~/…`.
    pub folder: String,
    /// The last ten runs, oldest first.
    pub last: Vec<RunMark>,
    pub running: Option<LapRunning>,
    /// The folder is a Git work tree (the git gate can be set).
    pub git: bool,
    /// No usage reading of the account its agent runs with yet: a refill job has no moment, and
    /// the fuel guard skips its runs.
    pub no_reading: bool,
    /// Its kept runs not read yet (any of them, not only the last ten): the tower's dot.
    pub unread: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LapsState {
    pub laps: Vec<LapView>,
    /// Jobs whose last run failed, or that paused themselves: the sidebar's count.
    pub failing: usize,
    /// The kept runs not read yet, of every job: the sidebar's orange dot.
    pub unread: usize,
    /// Another Pitwall holds the laps (`laps.lock`): nothing runs from this one.
    pub elsewhere: bool,
}

/// A run's result, read when the dialog opens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LapResult {
    pub run: LapRun,
    /// The command line the script ran, as it was then (a saved command may have changed since).
    pub command: Option<String>,
    /// The script's kept output, its last lines.
    pub script: Option<Vec<String>>,
    /// What the agent last said, read from its session's log now.
    pub message: Option<String>,
    /// The run had a session whose log is no longer there.
    pub gone: bool,
}

/// What a run's dialog shows in its terminal body (`Core::lap_terminal`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum LapTerminal {
    /// The terminal to show: a tab of the laps' own (`TerminalView::apart`), the run's or one its
    /// session was opened again in.
    Tab { id: u64 },
    /// Its agent runs in the background, read only: there is no terminal.
    Background,
    /// No agent yet: the run is in its script, or waits (the refill, the previous run, a retry).
    NotYet,
    /// Its session runs outside the laps' tabs (an editor, a terminal app, a panel tab the user
    /// opened it in): brought up there, nothing to show here.
    Elsewhere,
}

/// One day of the calendar popover's month.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CalendarDay {
    /// `YYYY-MM-DD`.
    pub date: String,
    /// The kept runs of that day, in their order.
    pub results: Vec<RunResult>,
    /// Moments still to come that day.
    pub planned: u32,
    /// A job has a day off on it.
    pub off: bool,
}

/// A job on one day of the popover.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DayRow {
    pub lap: String,
    pub name: String,
    /// Its moments that day still to come (ms), the first ones; `count` is all of them, `last`
    /// the last.
    pub at: Vec<u64>,
    pub count: u32,
    pub last: Option<u64>,
    /// Off that day: `day` ("Yalnız bu gün") or `weekday` ("Bundan sonra her <gün>").
    pub off: Option<&'static str>,
    /// The runs kept of that day.
    pub runs: Vec<RunMark>,
}

/// A folder picked for a job of no listed project (`lap_pick_folder`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PickedFolder {
    pub path: String,
    /// As shown: under the home folder as `~/…`.
    pub shown: String,
}
