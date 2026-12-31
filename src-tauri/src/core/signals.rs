//! Everything worth telling the user goes through one door: a waiting Claude, a server that
//! crashed, a command that ended. `signal` decides what becomes of it on this Mac (banner, sound,
//! the list of what was missed) and hands it on to the phone's channel (`relay.rs`).
//!
//! In this order: a muted project is not heard of at all; an event Settings switched off shows no
//! banner (its sound is the Sounds page's, as ever); while it is quiet (a period the user
//! started, or the quiet hours) nothing shows and, when Settings says so, nothing sounds, and
//! what would have shown goes on the list of what was missed, a question or a permission aside
//! when those are let through. What quiet did not hold is offered to the phone, which has its own
//! list of events; what it takes is on the list too.
//!
//! Every sound the core plays starts here as well (`sound`), so quiet holds a server's and a
//! command's sounds with the rest.

use chrono::{DateTime, Days, Local, NaiveDate, NaiveTime, TimeDelta, TimeZone, Timelike};

use super::night::NightHeld;
use super::*;
use crate::deps::{CheckState, DepReport, ToolState};
use crate::settings::{Notifications, QuietPeriod, Sounds, LONG_TURN_MINUTES};

/// The list of what was missed holds this many, the newest.
const MISSED_MAX: usize = 20;
const HOUR_MS: u64 = 60 * 60 * 1000;
/// "Until tomorrow morning" ends then, unless the quiet hours say when the morning is.
const MORNING: u32 = 8 * 60;
/// Quiet hours that end later than this end no morning: theirs is a working day's.
const NOON: u32 = 12 * 60;
/// Before this hour the night isn't over: "tomorrow morning" is the morning that comes.
const NIGHT_ENDS: u32 = 4;
/// A banner that isn't Claude's says what it is about in its identifier:
/// `pitwall:signal:<kind>:<path>`, and after a unit separator the command's name. Claude's own
/// are the project's path, as they always were.
const BANNER: &str = "pitwall:signal:";
const DETAIL: char = '\u{1f}';
/// Another agent's turn says whose it is: `pitwall:agent:<agent>:<path>`. It opens as Claude's
/// does (`open_claude`), and a newer one of the same agent and project takes its place.
const AGENT_BANNER: &str = "pitwall:agent:";
/// The first run's test banner (`test_banner`); a click on it brings Pitwall's window up (lib.rs).
pub const TEST_BANNER: &str = "pitwall:signal:test";

/// What happened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum SignalKind {
    /// Claude asked the user something.
    ClaudeAsking,
    /// Claude waits for a permission; `detail` is the tool's name.
    ClaudePermission,
    /// Claude finished its turn.
    ClaudeFinished,
    /// Claude has been in one turn for a long time.
    ClaudeLongTurn,
    /// The project's dev server crashed.
    ServerCrashed,
    /// A command of the project ended well; `detail` is the command's name.
    CommandDone,
    /// A command of the project failed; `detail` is the command's name.
    CommandFailed,
    /// The Dependencies page found something to install, or a migration that waits.
    DepsWaiting,
    /// Claude's usage passed the alert's mark. About no project: `path` and `name` are empty.
    FuelHigh,
    /// A card went to the review column.
    CardReview,
    /// A lap's run ended well; `detail` is the job's name.
    LapDone,
    /// A lap's run failed, or the job paused itself after failures; `detail` is the job's name.
    LapFailed,
    /// A job that waits for an event ran as often today as it may; `detail` is the job's name. Told
    /// once a day, never to the phone.
    LapFull,
    /// A new version of Pitwall waits for the user where it isn't installed at a quit
    /// (`Core::update_waits`); `detail` is the version. About no project: `path` is empty, and it
    /// never leaves for the phone.
    Update,
    /// A branch's CI run ended red, or ended without starting a job (`hosts.rs`); `detail` is the
    /// run's label.
    RunFailed,
    /// A branch's CI run is green after a red one; `detail` is the run's label.
    RunGreen,
    /// A review was asked of the user; `detail` is the pull request's `#id`.
    ReviewAsked,
    /// The user's pull request was approved or merged; `detail` is its `#id`.
    PrDone,
    /// New mail came to Posta (`mail/`) that its notify setting tells of; `detail` is the
    /// sender's name (else address), `path` the project it is bound to (empty when none) and
    /// `name` that project's name, else "Posta". Its banner names the sender and the subject.
    MailNew,
    /// A message the user sent didn't go, or may not have (`mail/outbox.rs`): `detail` is its first
    /// recipient, `path` empty and `name` "Posta". Never to the phone.
    MailFailed,
    /// A new message in Google Chat (`gchat/`) that its notify setting tells of; `detail` is who
    /// wrote, `path` the project its chat is bound to (empty when none) and `name` that project's
    /// name, else "Google Chat". Its banner names who and where. Never to the phone.
    ChatMessage,
    /// An agent wants to write in Google Chat and waits for the user's yes (`gchat/ask.rs`);
    /// `detail` is the chat's name. Never to the phone.
    ChatAsked,
    /// Someone commented on the ClickUp task of a card (`clickup/news.rs`); `detail` is the card's
    /// title. Its banner names who wrote, never the words. Never to the phone.
    TaskComment,
    /// An agent put a canvas up for the user's decisions (`canvas.rs`); `detail` is its title. Never
    /// to the phone, which can't show it.
    CanvasReady,
    /// A paired phone acted through the phone app's door (`phone/`): a signed act, or a write
    /// grant opened. Always a banner, whatever Settings, quiet or the project's mute say, and never
    /// to the phone's channel; `detail` is the phone's name.
    PhoneActed,
    /// The night shift is over (`night.rs`): one notice in the morning, its numbers its banner's.
    /// About no project: `path` is empty.
    NightDone,
}

/// One thing worth telling the user, as its source saw it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signal {
    pub kind: SignalKind,
    /// The project's folder; empty when it is about no project.
    pub path: String,
    /// The project's name as listed.
    pub name: String,
    /// A permission's tool, a command's name: see `SignalKind`. Nothing else.
    pub detail: Option<String>,
    /// The agent it is about (whose session waits, worked long, used its limit); the default one for
    /// what is about no agent (a server, a command, a card, the Garage).
    pub agent: Agent,
}

/// The catalog key of a sentence that names `agent`: Claude's own key, as it always was; another
/// agent's the same key with its word after a dot (`core.notify.finished.codex`,
/// `Profile::told_by`). Languages bend a name ("Claude'a", "Codex'e"), so each agent's sentence is
/// written whole, never with the name as a parameter.
pub fn agent_key(agent: Agent, key: &str) -> String {
    match agent.profile().told_by {
        Some(word) => format!("{key}.{word}"),
        None => key.to_string(),
    }
}

impl SignalKind {
    /// Claude waits on the user with it: one of these is listed per project, the newest, and it
    /// goes once the turn is seen.
    fn waits(self) -> bool {
        matches!(self, Self::ClaudeAsking | Self::ClaudePermission | Self::ClaudeFinished)
    }

    /// A question or a permission: what quiet lets through when Settings says so.
    pub(super) fn asks(self) -> bool {
        matches!(self, Self::ClaudeAsking | Self::ClaudePermission)
    }

    /// Opening it brings a Claude session up, not Pitwall's window.
    pub fn is_claudes(self) -> bool {
        self.waits() || self == Self::ClaudeLongTurn
    }

    /// Bitbucket's or GitHub's (`hosts.rs`): its banner is worded by its source, its click opens
    /// the checkpoint's page.
    pub fn is_hosts(self) -> bool {
        matches!(self, Self::RunFailed | Self::RunGreen | Self::ReviewAsked | Self::PrDone)
    }

    /// A lap's run ended (`laps/`): its `detail` is the job's name, and its `path` may be a folder
    /// no listed project holds.
    pub fn is_laps(self) -> bool {
        matches!(self, Self::LapDone | Self::LapFailed | Self::LapFull)
    }

    /// As serde writes it: `server-crashed`.
    fn id(self) -> String {
        serde_json::to_value(self).ok().and_then(|id| id.as_str().map(str::to_string)).unwrap_or_default()
    }

    fn parse(id: &str) -> Option<Self> {
        serde_json::from_value(serde_json::Value::String(id.to_string())).ok()
    }
}

/// How long a quiet period the user starts lasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuietFor {
    Hour,
    /// Until tomorrow morning: the quiet hours' end when they are on and end in a morning, else 08:00.
    Morning,
    /// Until it is switched off.
    Open,
}

impl QuietFor {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "hour" => Some(Self::Hour),
            "morning" => Some(Self::Morning),
            "open" => Some(Self::Open),
            _ => None,
        }
    }
}

/// Quiet now: until when (`None`: until it is switched off), and whether the quiet hours or a
/// meeting under way made it so (`calendar.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuietView {
    pub until: Option<u64>,
    pub hours: bool,
    pub meeting: bool,
}

/// Something the user wasn't told while it was quiet, or was told on the phone: a line of the
/// popover's list. Kept while the app runs, never written down.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Missed {
    pub kind: SignalKind,
    pub path: String,
    pub name: String,
    /// What its banner names: a permission's tool, a command's name, the fuel alert's line.
    pub detail: Option<String>,
    pub at: u64,
    /// The agent it is about, as the signal had it: the line names it.
    pub agent: Agent,
}

/// A banner: what a click on it opens (`open_banner`), and its two lines.
struct Banner {
    id: String,
    title: String,
    body: String,
}

/// What becomes of a signal.
#[derive(Debug, Default, PartialEq, Eq)]
struct Verdict {
    banner: bool,
    /// The sound it plays, by id.
    sound: Option<String>,
    /// Held: it goes on the list of what was missed.
    missed: bool,
    /// The phone's channel is asked.
    relay: bool,
}

/// Each trouble told lately, and when (`trouble`).
pub(super) type Told = HashMap<(SignalKind, String, Option<String>), Instant>;

/// What each source of a project's dependencies said last (`deps_waiting`): an ecosystem's check
/// (`install`) or a migration tool's read (`migrate`), and whether something waited there.
pub(super) type DepsKnown = HashMap<String, HashMap<(&'static str, &'static str), bool>>;

fn is_muted(own: &Notifications, path: &str) -> bool {
    !path.is_empty() && own.muted.iter().any(|muted| same_path(muted, path))
}

pub(super) fn muted(inner: &Inner, path: &str) -> bool {
    is_muted(&inner.settings.notifications, path)
}

/// The decision itself. `quiet`: it is quiet now. `again`: this trouble was told a moment ago
/// (`trouble`), so it is only heard.
fn decide(settings: &Settings, signal: &Signal, quiet: bool, again: bool) -> Verdict {
    use SignalKind::*;

    // What a phone did is told whatever else is set: it is the user's to know (`phone/`).
    if signal.kind == PhoneActed {
        return Verdict { banner: true, sound: None, missed: false, relay: false };
    }
    let own = &settings.notifications;
    if is_muted(own, &signal.path) {
        return Verdict::default();
    }

    // Whether Settings wants a banner for it, and the sound the Sounds page gives it. Claude's
    // sounds come with its notifications.
    let sounds = &settings.sounds;
    let (on, sound) = match signal.kind {
        ClaudeAsking | ClaudePermission => (settings.notify, settings.notify.then_some(&sounds.claude_asking)),
        ClaudeFinished => (settings.notify, settings.notify.then_some(&sounds.claude_finished)),
        // One of Claude's: off with the rest of them.
        ClaudeLongTurn => (settings.notify && own.long_turn, None),
        ServerCrashed => (own.server_crashed, Some(&sounds.server_crashed)),
        CommandDone | CommandFailed => (own.command, Some(&sounds.command_done)),
        DepsWaiting => (own.deps, None),
        FuelHigh => (settings.fuel_alert, None),
        // Never a banner on the Mac: it is there for the phone's list.
        CardReview => (false, None),
        // Sent only when the job's own switches want a banner (`Lap::notify`); its sound is the
        // job's too, played by the laps through `sound`, so quiet holds it with the rest.
        LapDone | LapFailed | LapFull => (true, None),
        // Told once a version (`Core::update_waits`), with no switch of its own.
        Update => (true, None),
        // Each host's own boxes decided it before it came (`hosts.rs`); a red run and a review asked
        // sound as a crash and a command's end do.
        RunFailed => (true, Some(&sounds.server_crashed)),
        ReviewAsked => (true, Some(&sounds.command_done)),
        RunGreen | PrDone => (true, None),
        // Posta's notify setting decided it before it came (`mail/watch.rs`).
        MailNew => (true, Some(&sounds.mail_new)),
        // The same setting's "off" holds it (`mail/outbox.rs`).
        MailFailed => (true, None),
        // Google Chat's notify setting decided it before it came (`gchat/watch.rs`).
        ChatMessage => (true, Some(&sounds.chat_message)),
        // An agent stands still until the user answers.
        ChatAsked => (true, Some(&sounds.claude_asking)),
        CanvasReady => (own.canvas, None),
        // Settings › Integrations › ClickUp's own switch decided it before it came.
        TaskComment => (true, None),
        PhoneActed => (true, None),
        // The user started the shift: its one notice has no switch of its own.
        NightDone => (true, None),
    };
    let sound = sound.filter(|id| !id.is_empty());

    if again {
        return Verdict { sound: sound.filter(|_| !(quiet && own.sounds_too)).cloned(), ..Verdict::default() };
    }

    let held = quiet && !(signal.kind.asks() && own.questions_through);
    Verdict {
        banner: on && !held,
        sound: sound.filter(|_| !(held && own.sounds_too)).cloned(),
        // What quiet kept from showing is listed: an event Settings switched off, or one that
        // has no banner, was never going to show.
        missed: on && held,
        relay: !held,
    }
}

/// A trouble as `Told` keeps it. A server or a worker that keeps crashing comes back three times
/// in a few seconds: it is told once, and heard each time.
fn trouble(signal: &Signal) -> Option<(SignalKind, String, Option<String>)> {
    let kept = matches!(signal.kind, SignalKind::ServerCrashed | SignalKind::CommandFailed);
    kept.then(|| (signal.kind, signal.path.clone(), signal.detail.clone()))
}

fn banner_id(signal: &Signal) -> String {
    if signal.kind.is_claudes() {
        return match signal.agent.profile().told_by {
            Some(word) => format!("{AGENT_BANNER}{word}:{}", signal.path),
            None => signal.path.clone(),
        };
    }
    let mut id = format!("{BANNER}{}:{}", signal.kind.id(), signal.path);
    if let Some(detail) = &signal.detail {
        id.push(DETAIL);
        id.push_str(detail);
    }
    id
}

/// A signal's banner; none for the fuel alert and a new version, which bring their own
/// (`fuel_high`, `update_waits`), and for a card in review, which has none. `paused`: a lap that
/// failed paused itself with it.
fn banner(signal: &Signal, paused: bool) -> Option<Banner> {
    use SignalKind::*;

    let detail = signal.detail.as_deref().unwrap_or_default();
    // A waiting turn and a long one name their agent, in its own sentence.
    let said = |key: &str| agent_key(signal.agent, key);
    let body = match signal.kind {
        ClaudeAsking => t!(&said("core.notify.asking")),
        ClaudePermission if signal.detail.is_some() => t!(&said("core.signal.permission"), tool = detail),
        ClaudePermission => t!(&said("core.notify.permission")),
        ClaudeFinished => t!(&said("core.notify.finished")),
        ClaudeLongTurn => t!(&said("core.signal.longTurn"), minutes = detail),
        ServerCrashed => t!("core.signal.serverCrashed"),
        CommandDone => t!("core.signal.commandDone", name = detail),
        CommandFailed => t!("core.signal.commandFailed", name = detail),
        DepsWaiting => t!("core.signal.deps"),
        FuelHigh | CardReview | Update => return None,
        // Worded by the checkpoint itself (`signal_with`), and by Posta (`signal_mail`).
        RunFailed | RunGreen | ReviewAsked | PrDone | MailNew | MailFailed | ChatMessage => return None,
        ChatAsked => t!(&said("core.signal.chatAsked"), chat = detail),
        // Worded with its canvas's own id (`signal_canvas`), and its card's (`signal_task`).
        CanvasReady | TaskComment => return None,
        // Worded by the phone's door (`signal_phone`).
        PhoneActed => return None,
        // Worded by the shift (`night_tell`).
        NightDone => return None,
        // The job's name; the project's (or the folder's) is the title.
        LapDone => t!("core.signal.lapDone", name = detail),
        LapFailed if paused => t!("core.signal.lapPaused", name = detail),
        LapFailed => t!("core.signal.lapFailed", name = detail),
        LapFull => t!("core.signal.lapFull", name = detail),
    };
    Some(Banner { id: banner_id(signal), title: signal.name.clone(), body })
}

/// A banner Claude's mark doesn't belong on: a server's, a command's, the Garage's, and another
/// agent's (its turns, its fuel alert).
pub fn plain_banner(id: &str) -> bool {
    id.starts_with(BANNER) || id.starts_with(AGENT_BANNER) || crate::fuel::alert_of(id).is_some_and(Agent::told_apart)
}

/// The kinds a project has a line of for each `detail`: a lap's job, a canvas, a task's card, who
/// wrote in a chat, whom a mail that didn't go was for.
fn lines_by_detail(kind: SignalKind) -> bool {
    kind.is_laps() || matches!(kind, SignalKind::MailFailed | SignalKind::CanvasReady | SignalKind::TaskComment | SignalKind::ChatMessage)
}

/// Puts `entry` first on the list: one per project and kind (the fuel alert one per agent, a
/// lap's one per job), of Claude's waiting turns one per project, the newest `MISSED_MAX` in all.
fn miss(list: &mut Vec<Missed>, entry: Missed) {
    let same = |known: &Missed| {
        known.kind == entry.kind && (known.kind != SignalKind::FuelHigh || known.agent == entry.agent) && (!lines_by_detail(known.kind) || known.detail == entry.detail)
    };
    list.retain(|known| !(same_path(&known.path, &entry.path) && (same(known) || (known.kind.waits() && entry.kind.waits()))));
    list.insert(0, entry);
    list.truncate(MISSED_MAX);
}

fn missed(signal: &Signal, banner: Option<&Banner>, at: u64) -> Missed {
    // The fuel alert has no detail of its own: its line is the banner's.
    let line = banner.filter(|_| signal.kind == SignalKind::FuelHigh).map(|banner| banner.title.clone());
    Missed { kind: signal.kind, path: signal.path.clone(), name: signal.name.clone(), detail: signal.detail.clone().or(line), at, agent: signal.agent }
}

/// The list as the snapshot gives it (`projects`: the listed ones and the projects folder, which
/// `root.rs` keeps as a place of its own): a line goes with a project that left the list, and bears
/// the name its project has now. What is no project's (the fuel alert, a lap of a folder no
/// listed project holds) stays as it is.
pub(super) fn listed<'a>(missed: &[Missed], projects: impl Iterator<Item = &'a ProjectView>) -> Vec<Missed> {
    let projects: Vec<&ProjectView> = projects.collect();
    let named = |entry: &Missed| {
        if entry.path.is_empty() {
            return Some(entry.clone());
        }
        let Some(project) = projects.iter().find(|project| same_path(&project.path, &entry.path)) else {
            return entry.kind.is_laps().then(|| entry.clone());
        };
        Some(Missed { name: project.name.clone(), ..entry.clone() })
    };
    missed.iter().filter_map(named).collect()
}

/* ---------- quiet: a period the user started, and the quiet hours ---------- */

fn local(ms: u64) -> Option<DateTime<Local>> {
    Local.timestamp_millis_opt(i64::try_from(ms).ok()?).single()
}

/// `HH:MM` as minutes into the day.
fn minutes(clock: &str) -> Option<u32> {
    let (hours, minutes) = clock.split_once(':')?;
    let (hours, minutes) = (hours.parse::<u32>().ok()?, minutes.parse::<u32>().ok()?);
    (hours < 24 && minutes < 60).then_some(hours * 60 + minutes)
}

/// The moment the local clock reads `minutes` into `day`; where the clocks skip it, an hour on.
fn clock_on(day: NaiveDate, minutes: u32) -> Option<u64> {
    let time = day.and_time(NaiveTime::from_hms_opt(minutes / 60, minutes % 60, 0)?);
    let moment = Local.from_local_datetime(&time).earliest().or_else(|| Local.from_local_datetime(&(time + TimeDelta::hours(1))).earliest())?;
    u64::try_from(moment.timestamp_millis()).ok()
}

/// The next moment after `now` at which the local clock reads `minutes` into the day.
pub(super) fn next_at(now: u64, minutes: u32) -> Option<u64> {
    let today = local(now)?.date_naive();
    (0..=1).find_map(|days| clock_on(today.checked_add_days(Days::new(days))?, minutes).filter(|at| *at > now))
}

/// The end of the quiet hours `now` falls in; none outside them, and with them off.
fn hours_end(own: &Notifications, now: u64) -> Option<u64> {
    let hours = &own.quiet_hours;
    if !hours.on {
        return None;
    }
    let (from, to) = (minutes(&hours.from)?, minutes(&hours.to)?);
    let time = local(now)?;
    let at = time.hour() * 60 + time.minute();
    // Over midnight when they end before they begin.
    let inside = if from <= to { from <= at && at < to } else { at >= from || at < to };
    if inside { next_at(now, to) } else { None }
}

/// Whether it is quiet at `now`: a period the user started that isn't over, else the quiet hours
/// (unless they were switched off by hand for this once).
pub(super) fn quiet_at(own: &Notifications, now: u64) -> Option<QuietView> {
    if let Some(period) = own.quiet {
        if period.until.is_none_or(|until| now < until) {
            return Some(QuietView { until: period.until, hours: false, meeting: false });
        }
    }
    // The cheap questions first: this is asked with every snapshot.
    if !own.quiet_hours.on || own.quiet_hours.off_until.is_some_and(|off| now < off) {
        return None;
    }
    hours_end(own, now).map(|until| QuietView { until: Some(until), hours: true, meeting: false })
}

/// Whether it is quiet at `now`, a meeting under way counted when Settings says so
/// (`calendar.rs`): a period the user started first, then whichever of the quiet hours and the
/// meeting lasts longer.
pub(super) fn quiet_now(inner: &Inner, now: u64) -> Option<QuietView> {
    let base = quiet_at(&inner.settings.notifications, now);
    if base.is_some_and(|view| !view.hours) {
        return base;
    }
    let Some(end) = super::calendar::meeting_quiet(inner, now) else {
        return base;
    };
    match base {
        Some(view) if view.until.is_none_or(|until| until >= end) => Some(view),
        _ => Some(QuietView { until: Some(end), hours: false, meeting: true }),
    }
}

/// When "until tomorrow morning" ends: at the quiet hours' end when they are on and end in a
/// morning, else at 08:00. Asked in the small hours it is the morning that comes, later in the
/// day the one after the night.
fn morning(own: &Notifications, now: u64) -> u64 {
    let wake = Some(&own.quiet_hours).filter(|hours| hours.on).and_then(|hours| minutes(&hours.to)).filter(|to| *to < NOON).unwrap_or(MORNING);
    let found = local(now).and_then(|time| {
        let today = time.date_naive();
        let coming = clock_on(today, wake).filter(|at| time.hour() < NIGHT_ENDS && *at > now);
        coming.or_else(|| clock_on(today.checked_add_days(Days::new(1))?, wake))
    });
    found.unwrap_or(now + 12 * HOUR_MS)
}

/* ---------- what the sources hand in ---------- */

/// A project's name as it is listed, for a path one of its sources gave.
pub(super) fn name_of(inner: &Inner, path: &str) -> String {
    inner.favourites.iter().find(|favourite| same_path(&favourite.path, path)).map(|favourite| favourite.name.clone()).unwrap_or_else(|| folder_name(path))
}

/// The sessions of listed projects that have been in one turn for as long as Settings ›
/// Notifications says (`Notifications::turn_minutes`, the same for every agent), each told once
/// for that turn, with those minutes as its `detail`. Only the hook tells when a turn began (a prompt sent, a question answered); a
/// session known from its log alone is never told of. The first scan after launch only takes
/// note, as it does of waiting turns.
/// So does the first scan of an agent that just came on (`fresh`), and what the night shift tells
/// of in the morning (`night`).
pub(super) fn long_turns(inner: &mut Inner, sessions: &[SessionState], first: bool, fresh: &[Agent], night: &NightHeld) -> Vec<Signal> {
    let now = now_ms();
    let minutes = inner.settings.notifications.turn_minutes();
    let after = u64::from(minutes) * 60 * 1000;
    let working = |session: &&SessionState| session.hooked && session.phase == SessionPhase::Working && !session.path.is_empty();
    let long: Vec<(&SessionState, u64)> =
        sessions.iter().filter(working).filter_map(|session| Some((session, session.since.filter(|since| now.saturating_sub(*since) >= after)?))).collect();

    // A turn that ended (the session's phase began anew) is forgotten, and what is listed of it
    // goes: the next one is told of again. A session that fell silent reads idle for a while, or
    // isn't scanned at all: by when it began, that is the same turn still.
    let over: Vec<&SessionState> = sessions.iter().filter(|session| inner.long_turns.get(&session.id).is_some_and(|since| session.since != Some(*since))).collect();
    for session in over {
        inner.long_turns.remove(&session.id);
        inner.missed.retain(|entry| !(entry.kind == SignalKind::ClaudeLongTurn && same_path(&entry.path, &session.path)));
    }

    let mut found = Vec::new();
    for (session, since) in long {
        if inner.long_turns.get(&session.id) == Some(&since) {
            continue;
        }
        inner.long_turns.insert(session.id.clone(), since);
        if first || fresh.contains(&session.agent) || night.holds(SignalKind::ClaudeLongTurn, &session.id) {
            continue;
        }
        found.push(Signal { kind: SignalKind::ClaudeLongTurn, path: session.path.clone(), name: name_of(inner, &session.path), detail: Some(minutes.to_string()), agent: session.agent });
    }
    found
}

/// Claude's waiting turns on the list of what was missed go once their project waits no more
/// (`waiting`: the projects that do, as just scanned): the turn was seen, here or in its window.
pub(super) fn turns_seen(inner: &mut Inner, waiting: &HashMap<String, Turn>) {
    inner.missed.retain(|entry| !entry.kind.waits() || waiting.contains_key(&entry.path));
}

/// The same for one project, looked at just now (`mark_seen`) or waiting anew (`tell`): the
/// long turn listed of it is over, or seen, with that. True when a line went.
pub(super) fn turn_seen(inner: &mut Inner, path: &str) -> bool {
    let before = inner.missed.len();
    inner.missed.retain(|entry| !(entry.kind.is_claudes() && same_path(&entry.path, path)));
    inner.missed.len() != before
}

impl Core {
    /// The one door.
    pub(super) fn signal(&self, signal: Signal) {
        self.signals(vec![signal]);
    }

    /// A signal whose banner's words its source gives (the checkpoint's, `hosts.rs`): titled with
    /// the project's name, under the door's own id.
    pub(super) fn signal_with(&self, signal: Signal, body: String) {
        let banner = Banner { id: banner_id(&signal), title: signal.name.clone(), body };
        self.tell(vec![(Some(banner), signal)], true);
    }

    /// New mail (`mail/watch.rs`): its banner's title the sender, its body the subject, its id the
    /// mail's own (`item`), so that a click opens it.
    pub(super) fn signal_mail(&self, signal: Signal, item: &str, title: String, body: String) {
        let id = format!("{BANNER}{}:{}{DETAIL}{item}", signal.kind.id(), signal.path);
        self.tell(vec![(Some(Banner { id, title, body }), signal)], true);
    }

    /// A message that didn't go (`mail/outbox.rs`): its banner's id the message's own (`nonce`),
    /// its words never the subject or the text. Never to the phone.
    pub(super) fn signal_mail_failed(&self, signal: Signal, nonce: &str, title: String, body: String) {
        let id = format!("{BANNER}{}:{}{DETAIL}{nonce}", signal.kind.id(), signal.path);
        self.tell(vec![(Some(Banner { id, title, body }), signal)], false);
    }

    /// A new Google Chat message (`gchat/watch.rs`): its banner's title who wrote and where, its
    /// body the words while Settings shows them, its id the chat's own (`space`), so that a click
    /// opens it. Never to the phone.
    pub(super) fn signal_gchat(&self, signal: Signal, space: &str, title: String, body: String) {
        let id = format!("{BANNER}{}:{}{DETAIL}{space}", signal.kind.id(), signal.path);
        self.tell(vec![(Some(Banner { id, title, body }), signal)], false);
    }

    /// A comment on card `card`'s task (`clickup/news.rs`): its banner's id is the card's, so that a
    /// click opens its task.
    pub(super) fn signal_task(&self, signal: Signal, card: &str, body: String) {
        let id = format!("{BANNER}{}:{}{DETAIL}{card}", signal.kind.id(), signal.path);
        self.tell(vec![(Some(Banner { id, title: signal.name.clone(), body }), signal)], false);
    }

    /// An agent put a canvas up (`canvas.rs`): its banner's body the title it gave, its id the
    /// canvas's own, so that a click opens it. Never called with a lock of the core's held.
    pub(super) fn signal_canvas(&self, signal: Signal, canvas: &str) {
        let id = format!("{BANNER}{}:{}{DETAIL}{canvas}", signal.kind.id(), signal.path);
        let body = t!("core.signal.canvas", title = signal.detail.as_deref().unwrap_or_default());
        let told = self.tell(vec![(Some(Banner { id, title: signal.name.clone(), body }), signal.clone())], false);
        // A paired phone may open it, so it may be woken for it as for what the channel tells
        // (no muted project's, nothing quiet holds). The channel never hears of it.
        if told.iter().any(|verdict| verdict.relay) {
            self.phone_wake(&signal);
        }
    }

    /// What a paired phone did (`phone/`): its banner's words given by the door, never to the
    /// phone's channel.
    pub(super) fn signal_phone(&self, signal: Signal, title: String, body: String) {
        let banner = Banner { id: banner_id(&signal), title, body };
        self.tell(vec![(Some(banner), signal)], false);
    }

    /// Several at once (the turns one scan found waiting): each on its own, one sound for the lot.
    /// Never called with `inner` or `laps` held: a lap's banner asks the laps first.
    pub(super) fn signals(&self, batch: Vec<Signal>) {
        self.tell(batch.into_iter().map(|signal| (self.banner_of(&signal), signal)).collect(), true);
    }

    /// `banner`, with what only the laps know: whether the job that failed paused itself
    /// (`lap_paused_now`, which takes the laps' lock alone).
    fn banner_of(&self, signal: &Signal) -> Option<Banner> {
        let paused = signal.kind == SignalKind::LapFailed && signal.detail.as_deref().is_some_and(|name| self.lap_paused_now(&signal.path, name));
        banner(signal, paused)
    }

    /// `agent`'s usage passed the alert's mark (`fuel.rs`, which words the banner and names it
    /// `id`: a click on it opens the Fuel page). `again`: the door had this one before, while the
    /// alert was off, so the phone isn't asked a second time. True when the user was told of it,
    /// by its banner or on the list.
    pub fn fuel_high(&self, agent: Agent, id: &str, title: String, body: String, again: bool) -> bool {
        let signal = Signal { kind: SignalKind::FuelHigh, path: String::new(), name: String::new(), detail: None, agent };
        let told = self.tell(vec![(Some(Banner { id: id.to_string(), title, body }), signal)], !again);
        told.iter().any(|verdict| verdict.banner || verdict.missed)
    }

    /// A new version of Pitwall waits where nothing installs it by itself (`update.rs`):
    /// downloaded, or to be fetched by hand (`available`). Told once a version, ever: the version
    /// told is kept in the settings. Its banner opens the window with the update's dialog, quiet
    /// holds it on the list of what was missed, and nothing of it goes to the phone.
    pub fn update_waits(&self, version: &str, available: bool) {
        {
            let mut inner = self.lock();
            if inner.settings.update_told.as_deref() == Some(version) {
                return;
            }
            inner.settings.update_told = Some(version.to_string());
        }
        self.save_settings();

        let signal = Signal { kind: SignalKind::Update, path: String::new(), name: "Pitwall".into(), detail: Some(version.to_string()), agent: Agent::default() };
        let (title, body) = if available {
            (t!("update.dialog.available", version = version), t!("core.signal.updateAvailable"))
        } else {
            (t!("update.dialog.ready", version = version), t!("core.signal.updateReady"))
        };
        self.tell(vec![(Some(Banner { id: banner_id(&signal), title, body }), signal)], false);
    }

    /// A banner the user asked for (the first run's "Send a test"), so nothing holds it: not
    /// quiet, not an event's switch. A banner only: no sound, nothing listed, nothing to the phone.
    pub fn test_banner(&self) {
        self.emit(CoreEvent::Notify { path: TEST_BANNER.to_string(), title: "Pitwall".into(), body: t!("core.notify.test") });
    }

    /// `phone`: its channel is asked. What became of each comes back.
    fn tell(&self, batch: Vec<(Option<Banner>, Signal)>, phone: bool) -> Vec<Verdict> {
        if batch.is_empty() {
            return Vec::new();
        }
        let now = now_ms();

        // Decided under the lock, done once it is let go.
        let (verdicts, mut listed) = {
            let mut inner = self.lock();
            let inner = &mut *inner;
            let quiet = quiet_now(inner, now).is_some();
            let mut listed = false;
            let verdicts: Vec<Verdict> = batch
                .iter()
                .map(|(banner, signal)| {
                    let trouble = trouble(signal);
                    let again = trouble.as_ref().is_some_and(|trouble| inner.told.get(trouble).is_some_and(|at| at.elapsed() < STABLE));
                    let verdict = decide(&inner.settings, signal, quiet, again);
                    // Told is what was shown: a crash quiet held leaves the next one its banner.
                    if let (true, Some(trouble)) = (verdict.banner, trouble) {
                        inner.told.retain(|_, at| at.elapsed() < STABLE);
                        inner.told.insert(trouble, Instant::now());
                    }
                    // A newer turn of Claude's takes the place of the one that was held.
                    if signal.kind.waits() {
                        listed |= turn_seen(inner, &signal.path);
                    }
                    if verdict.missed {
                        miss(&mut inner.missed, missed(signal, banner.as_ref(), now));
                        listed = true;
                    }
                    verdict
                })
                .collect();
            (verdicts, listed)
        };

        let mut sound: Option<&String> = None;
        let mut handed: Vec<Missed> = Vec::new();
        for ((banner, signal), verdict) in batch.iter().zip(&verdicts) {
            if let (true, Some(banner)) = (verdict.banner, banner) {
                self.emit(CoreEvent::Notify { path: banner.id.clone(), title: banner.title.clone(), body: banner.body.clone() });
            }
            // One sound for the lot; a question outranks the rest.
            if let Some(id) = &verdict.sound {
                if sound.is_none() || signal.kind.asks() {
                    sound = Some(id);
                }
            }
            // The phone has its own list of events: it is asked whatever this Mac shows.
            if phone && verdict.relay && self.relay(signal, || missed(signal, banner.as_ref(), now)) {
                handed.push(missed(signal, banner.as_ref(), now));
            }
            // A paired phone's own list of events, as the channel's: its wake (`phone/push.rs`).
            if phone && verdict.relay {
                self.phone_wake(signal);
            }
        }
        if let Some(id) = sound {
            self.emit(CoreEvent::Sound(id.clone()));
        }

        // Told on the phone: the user is away, and finds it on the list when back.
        if !handed.is_empty() {
            let mut inner = self.lock();
            for entry in handed {
                miss(&mut inner.missed, entry);
            }
            listed = true;
        }
        if listed {
            self.notify();
        }
        verdicts
    }

    /// What went to the phone since the last look, once the desktop had told that the user is away
    /// (`relay`): on the list too, as what went at once is.
    #[cfg(target_os = "linux")]
    pub(super) fn relayed(&self) {
        let told = self.relay_told();
        if told.is_empty() {
            return;
        }
        {
            let mut inner = self.lock();
            for entry in told {
                miss(&mut inner.missed, entry);
            }
        }
        self.notify();
    }

    /// A sound that is no signal's own (servers that came up, in `paths`), once for them all:
    /// nothing for muted projects, nor while quiet holds the sounds too.
    pub(super) fn sound(&self, paths: &[&str], which: impl Fn(&Sounds) -> &String) {
        let id = {
            let inner = self.lock();
            let own = &inner.settings.notifications;
            let id = which(&inner.settings.sounds);
            if id.is_empty() || paths.iter().all(|path| is_muted(own, path)) || (own.sounds_too && quiet_now(&inner, now_ms()).is_some()) {
                return;
            }
            id.clone()
        };
        self.emit(CoreEvent::Sound(id));
    }

    /// A project's name as it is listed.
    pub(super) fn project_name(&self, path: &str) -> String {
        name_of(&self.lock(), path)
    }

    /// From the Garage's reports (`dependencies.rs`): a project that newly has something to
    /// install, or a migration that newly waits, is told of once. What a check or a migration
    /// tool says the first time it is read is only noted, so a start tells of nothing that was
    /// there before it.
    pub(super) fn deps_waiting(&self, reports: &[DepReport]) {
        let found: Vec<Signal> = {
            let mut inner = self.lock();
            let inner = &mut *inner;
            inner.deps_known.retain(|path, _| reports.iter().any(|report| &report.path == path));

            let mut found = Vec::new();
            for report in reports {
                let known = inner.deps_known.entry(report.path.clone()).or_default();
                let mut fresh = false;
                let mut note = |source: (&'static str, &'static str), waits: bool| fresh |= known.insert(source, waits) == Some(false) && waits;

                for check in report.checks.iter().filter(|check| check.state != CheckState::Unknown) {
                    note(("install", check.ecosystem), check.state == CheckState::Install && check.tool == ToolState::Ok);
                }
                // A read that failed keeps the list from before: it says nothing new.
                for read in report.migrations.iter().filter(|read| read.at > 0 && !read.running && read.error.is_none()) {
                    note(("migrate", read.tool), !read.pending.is_empty());
                }
                if fresh {
                    found.push(Signal { kind: SignalKind::DepsWaiting, path: report.path.clone(), name: name_of(inner, &report.path), detail: None, agent: Agent::default() });
                }
            }
            found
        };
        self.signals(found);
    }

    /* ---------- quiet, muted projects and the event switches ---------- */

    fn change_notifications(&self, change: impl FnOnce(&mut Notifications)) {
        change(&mut self.lock().settings.notifications);
        self.save_settings();
        self.notify();
    }

    /// Quiet from now on, for `span`. The quiet hours count again after it.
    pub fn quiet_start(&self, span: QuietFor) {
        let now = now_ms();
        self.change_notifications(|own| {
            let until = match span {
                QuietFor::Hour => Some(now + HOUR_MS),
                QuietFor::Morning => Some(morning(own, now)),
                QuietFor::Open => None,
            };
            own.quiet = Some(QuietPeriod { until });
            own.quiet_hours.off_until = None;
        });
    }

    /// Quiet is over: the period the user started, and the quiet hours under way for this once.
    /// What was missed stays listed.
    pub fn quiet_end(&self) {
        let now = now_ms();
        super::calendar::meeting_quiet_off(&mut self.lock(), now);
        self.change_notifications(|own| {
            own.quiet = None;
            own.quiet_hours.off_until = hours_end(own, now);
        });
    }

    /// One of quiet's two options: `questions` (questions and permissions still come through) or
    /// `sounds` (the sounds are held too).
    pub fn set_quiet_option(&self, option: &str, on: bool) -> Result<(), String> {
        if !matches!(option, "questions" | "sounds") {
            return Err(format!("unknown option: {option}"));
        }
        self.change_notifications(|own| match option {
            "questions" => own.questions_through = on,
            _ => own.sounds_too = on,
        });
        Ok(())
    }

    /// The quiet hours: on or off, from when to when (`HH:MM`). Changed, they count from now on,
    /// whatever was switched off by hand.
    pub fn set_quiet_hours(&self, on: bool, from: &str, to: &str) -> Result<(), String> {
        if let Some(wrong) = [from, to].into_iter().find(|clock| minutes(clock).is_none()) {
            return Err(format!("not a time: {wrong}"));
        }
        self.change_notifications(|own| {
            own.quiet_hours.on = on;
            own.quiet_hours.from = from.to_string();
            own.quiet_hours.to = to.to_string();
            own.quiet_hours.off_until = None;
        });
        Ok(())
    }

    /// Whether an event shows a banner: `claude` (Claude waits: `Settings::notify`),
    /// `serverCrashed`, `command`, `longTurn`, `deps` or `fuel` (the fuel alert:
    /// `Settings::fuel_alert`).
    pub fn set_notification(&self, event: &str, on: bool) -> Result<(), String> {
        {
            let mut inner = self.lock();
            let settings = &mut inner.settings;
            match event {
                "claude" => settings.notify = on,
                "serverCrashed" => settings.notifications.server_crashed = on,
                "command" => settings.notifications.command = on,
                "longTurn" => settings.notifications.long_turn = on,
                "deps" => settings.notifications.deps = on,
                "canvas" => settings.notifications.canvas = on,
                "fuel" => settings.fuel_alert = on,
                _ => return Err(format!("unknown event: {event}")),
            }
        }
        self.save_settings();
        self.notify();
        Ok(())
    }

    /// How long a turn runs before it is told of, in minutes: one of those Settings offers
    /// (`LONG_TURN_MINUTES`). A turn told of already isn't told again for it.
    pub fn set_long_turn_minutes(&self, minutes: u32) -> Result<(), String> {
        if !LONG_TURN_MINUTES.contains(&minutes) {
            return Err(format!("unknown length of a turn: {minutes}"));
        }
        self.change_notifications(|own| own.long_turn_minutes = minutes);
        Ok(())
    }

    /// A muted project is told of nothing; what was listed of it goes too.
    pub fn mute_project(&self, path: &str, muted: bool) {
        {
            let mut inner = self.lock();
            let path = super::snapshot::listed_path(&inner, path);
            let own = &mut inner.settings.notifications;
            own.muted.retain(|known| !same_path(known, &path));
            if muted {
                own.muted.push(path.clone());
                inner.missed.retain(|entry| !same_path(&entry.path, &path));
            }
        }
        self.save_settings();
        self.notify();
    }

    /* ---------- what was missed, and what a click opens ---------- */

    /// A line of the list is opened: what a click on its banner would bring up, and the line goes.
    /// `agent`: whose line it is (the fuel alert has one per agent); `detail`: which one, of the
    /// kinds that have a line for each (`lines_by_detail`).
    pub fn missed_open(self: &Arc<Self>, path: &str, kind: SignalKind, agent: Agent, detail: Option<&str>) {
        let entry = {
            let mut inner = self.lock();
            let at = inner.missed.iter().position(|entry| entry.kind == kind && entry.path == path && entry.agent == agent && (!lines_by_detail(kind) || entry.detail.as_deref() == detail));
            at.map(|at| inner.missed.remove(at))
        };
        let Some(entry) = entry else {
            return;
        };
        self.notify();
        // A mail's line names its sender, a chat's who wrote, which opens nothing: the page comes up.
        let detail = entry.detail.as_deref().filter(|_| !matches!(entry.kind, SignalKind::MailNew | SignalKind::MailFailed | SignalKind::ChatMessage | SignalKind::TaskComment));
        self.open_signal(entry.kind, &entry.path, detail, entry.agent);
    }

    pub fn missed_clear(&self) {
        self.lock().missed.clear();
        self.notify();
    }

    /// A click on a banner, by its identifier: Claude's are their project's path (its waiting
    /// session comes up where it runs: `open_claude`), another agent's that path after whose it
    /// is, the others say what they are about.
    pub fn open_banner(self: &Arc<Self>, id: &str) {
        if let Some(rest) = id.strip_prefix(AGENT_BANNER) {
            if let Some((agent, path)) = rest.split_once(':') {
                self.open_waiting(path, Some(Agent::parse(agent).unwrap_or_default()));
            }
            return;
        }
        let about = id.strip_prefix(BANNER).and_then(|rest| rest.split_once(':')).and_then(|(kind, rest)| Some((SignalKind::parse(kind)?, rest)));
        // Claude's own: its waiting session, never another agent's in the same project.
        let Some((kind, rest)) = about else {
            return self.open_waiting(id, Some(Agent::Claude));
        };
        let (path, detail) = match rest.split_once(DETAIL) {
            Some((path, detail)) => (path, Some(detail)),
            None => (rest, None),
        };
        self.open_signal(kind, path, detail, Agent::default());
    }

    /// What a signal brings up: Claude's, the session where it runs; a server's or a command's,
    /// the project in Pitwall's window (the command's output with it); the rest, their page.
    /// `agent`: whose session it is about (an agent's signals); the others are Claude's.
    fn open_signal(self: &Arc<Self>, kind: SignalKind, path: &str, detail: Option<&str>, agent: Agent) {
        use SignalKind::*;

        match kind {
            ClaudeAsking | ClaudePermission | ClaudeFinished => self.open_waiting(path, Some(agent)),
            ClaudeLongTurn => {
                let working = self.lock().claude_sessions.get(path).and_then(|sessions| sessions.iter().find(|session| session.phase == SessionPhase::Working && session.agent == agent).map(|session| session.id.clone()));
                match working {
                    Some(session) => self.reveal_claude(path, &session),
                    None => self.open_waiting(path, Some(agent)),
                }
            }
            ServerCrashed => self.emit(CoreEvent::RevealProject { path: path.to_string(), job: None }),
            CommandDone | CommandFailed => {
                let job = self.lock().settings.project(path).commands.into_iter().find(|command| Some(command.name.as_str()) == detail).map(|command| command.id);
                self.emit(CoreEvent::RevealProject { path: path.to_string(), job });
            }
            DepsWaiting => self.emit(CoreEvent::RevealPage("deps")),
            // On the page's part of the agent whose fuel it is.
            FuelHigh => self.emit(CoreEvent::RevealFuel(agent)),
            CardReview => self.emit(CoreEvent::RevealPage("board")),
            LapDone | LapFailed | LapFull => self.emit(CoreEvent::RevealPage("laps")),
            // The window, with the update's dialog over it.
            Update => self.emit(CoreEvent::RevealPage("update")),
            RunFailed | RunGreen | ReviewAsked | PrDone => self.emit(CoreEvent::RevealCheckpoint(path.to_string())),
            // Its banner's detail is the mail's id.
            MailNew => self.emit(CoreEvent::RevealMail(detail.map(str::to_string))),
            // The page, where the message waits in its composer again.
            MailFailed => self.emit(CoreEvent::RevealMail(None)),
            // Its banner's detail is the chat's own name at Google.
            ChatMessage => self.emit(CoreEvent::RevealGChat(detail.map(str::to_string))),
            // The window, where its card stands over any page.
            ChatAsked => self.emit(CoreEvent::RevealPage("gchat-asks")),
            // Its banner's detail is the canvas's id; a missed line's, its title, which finds none.
            CanvasReady => self.emit(CoreEvent::RevealCanvas(detail.and_then(|detail| self.canvas_named(path, detail)))),
            // Its banner's detail is the card's id; a missed line's opens the board.
            TaskComment => self.emit(CoreEvent::RevealTask(detail.map(str::to_string))),
            // Settings › Telefon, where the phone is seen and cut off.
            PhoneActed => self.emit(CoreEvent::RevealPage("phone")),
            // The window, with the shift's summary over it.
            NightDone => self.emit(CoreEvent::RevealPage("night")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KINDS: [SignalKind; 25] = [
        SignalKind::MailFailed,
        SignalKind::ChatMessage,
        SignalKind::ChatAsked,
        SignalKind::TaskComment,
        SignalKind::NightDone,
        SignalKind::CanvasReady,
        SignalKind::ClaudeAsking,
        SignalKind::ClaudePermission,
        SignalKind::ClaudeFinished,
        SignalKind::ClaudeLongTurn,
        SignalKind::ServerCrashed,
        SignalKind::CommandDone,
        SignalKind::CommandFailed,
        SignalKind::DepsWaiting,
        SignalKind::FuelHigh,
        SignalKind::CardReview,
        SignalKind::LapDone,
        SignalKind::LapFailed,
        SignalKind::LapFull,
        SignalKind::Update,
        SignalKind::RunFailed,
        SignalKind::RunGreen,
        SignalKind::ReviewAsked,
        SignalKind::PrDone,
        SignalKind::MailNew,
    ];

    fn about(kind: SignalKind, path: &str) -> Signal {
        Signal { kind, path: path.into(), name: "paddock".into(), detail: None, agent: Agent::Claude }
    }

    /// The door's decision, case by case. What a muted project and a quiet period hold never
    /// shows, sounds or leaves for the phone; a question passes quiet only while Settings lets it.
    #[test]
    fn a_muted_project_and_quiet_hold_what_they_must() {
        // Every event on and with a sound of its own, `/muted` muted.
        let all_on = || {
            let mut settings = Settings::default();
            settings.sounds.command_done = "chime".into();
            settings.notifications.command = true;
            settings.notifications.deps = true;
            settings.notifications.muted = vec!["/muted".into()];
            settings
        };
        let told = |banner: bool, sound: Option<&str>, missed: bool, relay: bool| Verdict { banner, sound: sound.map(str::to_string), missed, relay };
        let nothing = Verdict::default;

        // A muted project: nothing of any kind, quiet or not.
        for kind in KINDS {
            for quiet in [false, true] {
                assert_eq!(decide(&all_on(), &about(kind, "/muted"), quiet, false), nothing(), "muted, {kind:?}, quiet {quiet}");
            }
        }

        type Change = fn(&mut Settings);
        let as_set: Change = |_| {};
        let cases: Vec<(&str, Change, SignalKind, bool, bool, Verdict)> = vec![
            ("a finished turn", as_set, SignalKind::ClaudeFinished, false, false, told(true, Some("boxbox"), false, true)),
            ("a crash", as_set, SignalKind::ServerCrashed, false, false, told(true, Some("yellowflag"), false, true)),
            ("a card in review is the phone's alone", as_set, SignalKind::CardReview, false, false, told(false, None, false, true)),
            // A lap's banner is the job's to want; its sound is the job's own, played apart.
            ("a lap", as_set, SignalKind::LapFailed, false, false, told(true, None, false, true)),
            // Quiet holds the banner, the sound and the phone, and lists it.
            ("quiet: a finished turn", as_set, SignalKind::ClaudeFinished, true, false, told(false, None, true, false)),
            ("quiet: a crash", as_set, SignalKind::ServerCrashed, true, false, told(false, None, true, false)),
            ("quiet: a command", as_set, SignalKind::CommandFailed, true, false, told(false, None, true, false)),
            ("quiet: a long turn", as_set, SignalKind::ClaudeLongTurn, true, false, told(false, None, true, false)),
            ("quiet: the fuel alert", as_set, SignalKind::FuelHigh, true, false, told(false, None, true, false)),
            ("quiet: a lap", as_set, SignalKind::LapDone, true, false, told(false, None, true, false)),
            // It has no banner for quiet to hold: nothing to list.
            ("quiet: a card in review", as_set, SignalKind::CardReview, true, false, nothing()),
            // A question and a permission pass, while Settings lets them.
            ("quiet: a question passes", as_set, SignalKind::ClaudeAsking, true, false, told(true, Some("limiter"), false, true)),
            ("quiet: a permission passes", as_set, SignalKind::ClaudePermission, true, false, told(true, Some("limiter"), false, true)),
            ("quiet: a question is held", |s| s.notifications.questions_through = false, SignalKind::ClaudeAsking, true, false, told(false, None, true, false)),
            ("quiet: a permission is held", |s| s.notifications.questions_through = false, SignalKind::ClaudePermission, true, false, told(false, None, true, false)),
            // Only the banner is held when the sounds are not.
            ("quiet, sounds not held", |s| s.notifications.sounds_too = false, SignalKind::ServerCrashed, true, false, told(false, Some("yellowflag"), true, false)),
            // Switched off in Settings: no banner, its sound as the Sounds page says, the phone asked.
            ("crash banners off", |s| s.notifications.server_crashed = false, SignalKind::ServerCrashed, false, false, told(false, Some("yellowflag"), false, true)),
            ("crash banners off, quiet: not listed either", |s| s.notifications.server_crashed = false, SignalKind::ServerCrashed, true, false, nothing()),
            ("Claude's off: its sounds too", |s| s.notify = false, SignalKind::ClaudeFinished, false, false, told(false, None, false, true)),
            ("Claude's off: a long turn is one of its", |s| s.notify = false, SignalKind::ClaudeLongTurn, false, false, told(false, None, false, true)),
            ("the fuel alert off", |s| s.fuel_alert = false, SignalKind::FuelHigh, false, false, told(false, None, false, true)),
            // The same crash again within the minute is only heard.
            ("a crash told a moment ago", as_set, SignalKind::ServerCrashed, false, true, told(false, Some("yellowflag"), false, false)),
            ("a crash told a moment ago, quiet", as_set, SignalKind::ServerCrashed, true, true, nothing()),
        ];

        for (name, change, kind, quiet, again, expected) in cases {
            let mut settings = all_on();
            change(&mut settings);
            assert_eq!(decide(&settings, &about(kind, "/paddock"), quiet, again), expected, "{name}");
        }
    }

    fn core_with(tmp: &Path, sink: Sink) -> Arc<Core> {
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
            sink,
        )
    }

    /// The door does as it decided: while it is quiet and for a muted project no banner and no
    /// sound leave the core, whatever the source, and what quiet held is listed until it is over
    /// and looked at. Quiet outlives a restart.
    #[test]
    fn nothing_leaves_the_door_while_quiet_or_for_a_muted_project() {
        let tmp = tempfile::tempdir().unwrap();
        let heard: Arc<Mutex<Vec<String>>> = Arc::default();
        let sink = |heard: &Arc<Mutex<Vec<String>>>| -> Sink {
            let heard = Arc::clone(heard);
            Arc::new(move |event| match event {
                CoreEvent::Notify { path, .. } => heard.lock().unwrap().push(format!("banner {path}")),
                CoreEvent::Sound(id) => heard.lock().unwrap().push(format!("sound {id}")),
                _ => {}
            })
        };
        let take = || std::mem::take(&mut *heard.lock().unwrap());
        let core = core_with(tmp.path(), sink(&heard));
        // Listed: what was missed of a project is shown while it is.
        core.set_favourite("/paddock", true);
        core.set_favourite("/garage", true);

        core.signal(about(SignalKind::ClaudeFinished, "/paddock"));
        assert_eq!(take(), ["banner /paddock", "sound boxbox"]);

        core.mute_project("/paddock", true);
        for kind in KINDS {
            core.signal(about(kind, "/paddock"));
        }
        core.sound(&["/paddock"], |sounds| &sounds.claude_finished);
        assert_eq!(take(), [] as [&str; 0], "a muted project");
        assert!(core.snapshot().missed.is_empty());
        core.mute_project("/paddock", false);

        core.quiet_start(QuietFor::Open);
        core.signals(vec![about(SignalKind::ClaudeFinished, "/paddock"), about(SignalKind::ServerCrashed, "/garage")]);
        core.fuel_high(Agent::Claude, "pitwall:fuel", "92% used".into(), String::new(), false);
        core.sound(&["/garage"], |sounds| &sounds.claude_finished);
        assert_eq!(take(), [] as [&str; 0], "quiet");
        let missed: Vec<(SignalKind, String)> = core.snapshot().missed.into_iter().map(|entry| (entry.kind, entry.path)).collect();
        assert_eq!(missed, [(SignalKind::FuelHigh, String::new()), (SignalKind::ServerCrashed, "/garage".into()), (SignalKind::ClaudeFinished, "/paddock".into())]);

        // Started again: still quiet, as the settings file says.
        drop(core);
        let core = core_with(tmp.path(), sink(&heard));
        assert_eq!(core.snapshot().quiet, Some(QuietView { until: None, hours: false, meeting: false }));
        core.signal(about(SignalKind::ServerCrashed, "/garage"));
        assert_eq!(take(), [] as [&str; 0], "quiet after a restart");

        core.quiet_end();
        core.signal(about(SignalKind::ClaudeFinished, "/paddock"));
        assert_eq!(take(), ["banner /paddock", "sound boxbox"]);
    }

    /// A meeting under way is quiet only once the user turned "Toplantıda sessiz" on, until the
    /// meeting's end; quiet ended by hand stays ended for that meeting. Its link never reaches a
    /// window.
    #[test]
    fn a_meeting_is_quiet_only_when_the_user_asked() {
        let tmp = tempfile::tempdir().unwrap();
        let heard: Arc<Mutex<Vec<String>>> = Arc::default();
        let sink: Sink = {
            let heard = Arc::clone(&heard);
            Arc::new(move |event| {
                if let CoreEvent::Notify { path, .. } = event {
                    heard.lock().unwrap().push(format!("banner {path}"));
                }
            })
        };
        let core = core_with(tmp.path(), sink);
        core.set_favourite("/paddock", true);
        let now = now_ms();
        let meeting = crate::calendar::Meeting {
            id: "m1".into(),
            title: "Weekly plan".into(),
            start: now - 60_000,
            end: now + 600_000,
            calendar: "Work".into(),
            service: crate::calendar::Service::Meet,
            link: "https://meet.google.com/abc-defg-hij".into(),
        };
        {
            let mut inner = core.lock();
            inner.settings.integrations.calendar.on = true;
            inner.meetings = vec![meeting.clone()];
        }
        assert_eq!(core.snapshot().quiet, None, "off until the user turns it on");
        core.signal(about(SignalKind::ClaudeFinished, "/paddock"));
        assert_eq!(std::mem::take(&mut *heard.lock().unwrap()), ["banner /paddock"]);

        core.calendar_option("quiet", true).unwrap();
        assert_eq!(core.snapshot().quiet, Some(QuietView { until: Some(meeting.end), hours: false, meeting: true }));
        core.signal(about(SignalKind::ClaudeFinished, "/paddock"));
        assert!(heard.lock().unwrap().is_empty(), "quiet in the meeting");
        let shown = serde_json::to_string(&core.snapshot().meetings).unwrap();
        assert!(shown.contains("Weekly plan") && !shown.contains("meet.google.com"), "{shown}");

        core.quiet_end();
        assert_eq!(core.snapshot().quiet, None, "ended by hand for this meeting");
        core.signal(about(SignalKind::ClaudeFinished, "/paddock"));
        assert_eq!(std::mem::take(&mut *heard.lock().unwrap()), ["banner /paddock"]);
    }
}
