//! The Today page's tokens: what Claude Code used in the day, per project, and the share of the
//! week's limit it took. `fuel.rs` hands over each look at the logs (`DayFuel`); the core splits
//! it by project and writes it into the day's file every few minutes and at a quit, so a day
//! gone by still shows it (`activity.rs`). Only counts are written: tokens and shares, never a
//! session's text. Codex's tokens are held and written beside Claude's (`codexSpend`), the same
//! way. Each agent's share is of its main account's week. On a day another account of the agent
//! was at work too, the tokens are no longer that account's alone: the day's share is told all the
//! same, as its limit's readings have it, but it isn't split by project (`DayFuel::undivided`).

use std::collections::BTreeMap;

use super::activity::{day_bounds, SpendRecord, WeekMark};
use super::*;
use crate::claude::encode_project_path;
use crate::spend::SessionSpend;

/// How often the day's tokens are written down while they change.
pub(super) const WRITE_EVERY: u64 = 5 * 60 * 1000;
/// Past this much of the day's use for each of its share measured, the share is less than sure
/// (`DayFuel::estimated`).
const ESTIMATED: f64 = 1.02;
/// Past this much, too little of the day was measured to tell its share: the limit is read in
/// whole percents, and a point or two measured late in the day would be scaled up many times.
const UNTOLD: f64 = 1.25;

/// One look at the day's tokens, from `fuel.rs`.
#[derive(Debug, Clone, PartialEq)]
pub struct DayFuel {
    /// `YYYY-MM-DD`, local.
    pub date: String,
    pub tokens: u64,
    /// The share of the week's limit the day took, in percent; none before the limit was read
    /// that day, and when all of the day's use came before that reading.
    pub week: Option<f64>,
    /// The limit was first read after the day's first use: that part of `week` was worked out from
    /// the tokens, or is missing from it on an `undivided` day.
    pub estimated: bool,
    /// The week's limit used, as last read.
    pub used: Option<f64>,
    /// Another account of the agent than the one `week` is of was at work too: whose tokens are
    /// whose isn't known, so the projects get no share of it.
    pub undivided: bool,
    /// The day's use per session id. A Claude session's `folder` is the folder under
    /// `~/.claude/projects` its logs are in; a Codex session's is the folder it ran in.
    pub sessions: HashMap<String, SessionSpend>,
}

/// The day's tokens in all projects, on the Today page.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DaySpend {
    pub tokens: u64,
    pub week: Option<f64>,
    pub estimated: bool,
    /// Known to be a day another account of the agent was at work in (`DayFuel::undivided`), which
    /// is why no project has a part of `week`. A day an older Pitwall wrote doesn't say.
    pub undivided: bool,
    /// The day's count as it stood through the day, `[t, tokens]` (ms, the day's tokens until
    /// then), oldest first: each time it was written down (every few minutes while it changed),
    /// and today's last look after them. Counts and times only, for the Fuel page's hours; what
    /// was used while Pitwall was closed is in the first count after it.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub samples: Vec<(u64, u64)>,
}

/// One project's part of them.
#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectSpend {
    pub tokens: u64,
    pub week: Option<f64>,
    /// Its API-equivalent cost in USD, of the models that have a price; none when none has, or
    /// for a day written down before it was kept.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cost: Option<f64>,
}

/// The last look at the day's tokens and what was last written down of them.
#[derive(Default)]
pub(super) struct DayTokens {
    latest: Option<(u64, DayFuel)>,
    written: Option<Written>,
}

struct Written {
    date: String,
    at: u64,
    tokens: u64,
    week: Option<f64>,
    undivided: bool,
}

impl Written {
    fn of(fuel: &DayFuel, at: u64) -> Self {
        Self { date: fuel.date.clone(), at, tokens: fuel.tokens, week: fuel.week, undivided: fuel.undivided }
    }
}

impl DayTokens {
    fn wrote(&self, fuel: &DayFuel) -> bool {
        self.written
            .as_ref()
            .is_some_and(|written| written.date == fuel.date && written.tokens == fuel.tokens && written.week == fuel.week && written.undivided == fuel.undivided)
    }
}

impl Core {
    fn day_tokens(&self, agent: Agent) -> MutexGuard<'_, DayTokens> {
        let held = match agent {
            Agent::Claude => &self.day_tokens,
            Agent::Codex => &self.codex_day_tokens,
        };
        held.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Each look at the logs. What changed is written down once the last write is a few minutes
    /// back; when the day turned, the day before's last look first, into its own day.
    pub fn day_fuel(&self, fuel: DayFuel) {
        self.day_fuel_of(Agent::Claude, fuel);
    }

    /// `day_fuel` of `agent`'s tokens: Codex's from each look at its rollouts (`codex_spend.rs`).
    pub fn day_fuel_of(&self, agent: Agent, mut fuel: DayFuel) {
        let now = now_ms();
        fuel.undivided = fuel.undivided || self.met_undivided(agent, &fuel.date);
        let (turned, due) = {
            let mut held = self.day_tokens(agent);
            let turned = held.latest.take().filter(|(_, last)| last.date != fuel.date && !held.wrote(last));
            let due = fuel.tokens > 0
                && !held.wrote(&fuel)
                && held.written.as_ref().is_none_or(|written| written.date != fuel.date || now >= written.at + WRITE_EVERY);
            if due {
                held.written = Some(Written::of(&fuel, now));
            }
            held.latest = Some((now, fuel.clone()));
            (turned, due.then_some(fuel))
        };

        if let Some((at, last)) = turned {
            self.write_tokens(agent, at, &last);
        }
        if let Some(fuel) = due {
            self.write_tokens(agent, now, &fuel);
        }
    }

    /// Whether another account of `agent` was already met at work in the day `date`: at the look
    /// before, else, at the first one since a start, in the day's file. An account taken off the
    /// list since has its tokens in the day's count all the same, so the day stays unsplit.
    fn met_undivided(&self, agent: Agent, date: &str) -> bool {
        let before = self.day_tokens(agent).latest.as_ref().filter(|(_, last)| last.date == date).map(|(_, last)| last.undivided);
        before.unwrap_or_else(|| self.week_undivided(agent, date))
    }

    /// At a quit: the last look of each agent, if it isn't written down yet.
    pub(super) fn flush_day_tokens(&self) {
        for agent in Agent::ALL {
            self.flush_day_tokens_of(agent);
        }
    }

    /// Codex turned off: what was last looked at of its tokens is written down, then let go.
    pub fn codex_day_off(&self) {
        self.flush_day_tokens_of(Agent::Codex);
        *self.day_tokens(Agent::Codex) = DayTokens::default();
    }

    fn flush_day_tokens_of(&self, agent: Agent) {
        let last = {
            let mut held = self.day_tokens(agent);
            let last = held.latest.take().filter(|(_, fuel)| fuel.tokens > 0 && !held.wrote(fuel));
            if let Some((at, fuel)) = &last {
                held.written = Some(Written::of(fuel, *at));
            }
            last
        };
        if let Some((at, fuel)) = last {
            self.write_tokens(agent, at, &fuel);
        }
    }

    /// The day's tokens as they stood at `at`, split by project, into their own day's file.
    fn write_tokens(&self, agent: Agent, at: u64, fuel: &DayFuel) {
        let Some((start, end)) = day_bounds(&fuel.date) else {
            return;
        };
        // A look just before midnight may be handed over just after it.
        let at = at.clamp(start, end - 1);
        let owners: HashMap<String, String> = self.sessions_on(start, at).into_iter().map(|(id, day)| (id, day.path)).collect();
        let parts = split(agent, fuel, &owners, &self.listed_paths());

        let record = SpendRecord {
            tokens: fuel.tokens,
            week: fuel.week.map(round),
            estimated: fuel.estimated,
            used: fuel.used,
            undivided: fuel.undivided,
            costs: parts.iter().filter_map(|(path, part)| Some((path.clone(), (part.cost? * 10_000.0).round() / 10_000.0))).collect(),
            projects: parts.into_iter().map(|(path, part)| (path, (part.tokens, part.week.map(round)))).collect(),
        };
        match agent {
            Agent::Claude => self.record_spend(at, &record),
            _ => self.record_spend_of(agent, at, &record),
        }
    }

    /// Today's tokens as the logs were last looked at, if that look is of `date`: in all, and per
    /// project path, the look's time and count its one sample. `owners`: the project each session
    /// of the day's file was written down under; `listed`: the listed projects' paths.
    pub(super) fn tokens_today(&self, date: &str, owners: &HashMap<String, String>, listed: &[String]) -> (Option<DaySpend>, BTreeMap<String, ProjectSpend>) {
        self.held_today(Agent::Claude, date, owners, listed)
    }

    fn held_today(&self, agent: Agent, date: &str, owners: &HashMap<String, String>, listed: &[String]) -> (Option<DaySpend>, BTreeMap<String, ProjectSpend>) {
        let held = self.day_tokens(agent);
        let Some((at, fuel)) = held.latest.as_ref().filter(|(_, fuel)| fuel.date == date && (agent.is_claude() || fuel.tokens > 0)) else {
            return (None, BTreeMap::new());
        };
        let spend = DaySpend { tokens: fuel.tokens, week: fuel.week, estimated: fuel.estimated, undivided: fuel.undivided, samples: vec![(*at, fuel.tokens)] };
        (Some(spend), split(agent, fuel, owners, listed))
    }

    /// `tokens_today` of `agent`'s tokens: Claude's as above; Codex's as its rollouts were last
    /// looked at (`codex_spend.rs`), none while it wasn't looked at today; either's none while it
    /// is off.
    pub(super) fn tokens_today_of(&self, agent: Agent, date: &str, owners: &HashMap<String, String>, listed: &[String]) -> (Option<DaySpend>, BTreeMap<String, ProjectSpend>) {
        match agent {
            _ if !self.agent_on(agent) => (None, BTreeMap::new()),
            Agent::Claude => self.tokens_today(date, owners, listed),
            Agent::Codex => self.held_today(agent, date, owners, listed),
        }
    }
}

/// Each session's tokens to its project: the one the day's file has it under, else the listed
/// project whose folder its logs are in (Codex: the innermost listed project holding the folder it
/// ran in), else the projects not listed (an empty path). A project's share of the week is the
/// day's, in the part of the day's cost it had (of its tokens when no model used has a price);
/// none on a day whose share isn't split (`DayFuel::undivided`).
fn split(agent: Agent, fuel: &DayFuel, owners: &HashMap<String, String>, listed: &[String]) -> BTreeMap<String, ProjectSpend> {
    let folders: Vec<(String, &String)> = listed.iter().map(|path| (encode_project_path(path), path)).collect();
    let project_of = |folder: &str| -> Option<String> {
        if agent.is_claude() {
            return folders.iter().find(|(encoded, _)| encoded == folder).map(|(_, path)| (*path).clone());
        }
        let folder = Path::new(folder);
        listed.iter().filter(|path| !path.is_empty() && folder.starts_with(path)).max_by_key(|path| path.len()).cloned()
    };
    let priced = fuel.sessions.values().any(|session| session.cost_usd > 0.0);
    let weight = |session: &SessionSpend| if priced { session.cost_usd } else { session.tokens.total as f64 };
    let whole: f64 = fuel.sessions.values().map(weight).sum();

    let mut parts: BTreeMap<String, (u64, f64, f64)> = BTreeMap::new();
    for (id, session) in &fuel.sessions {
        let path = owners
            .get(id)
            .filter(|path| !path.is_empty())
            .cloned()
            .or_else(|| project_of(&session.folder))
            .unwrap_or_default();
        let part = parts.entry(path).or_default();
        part.0 += session.tokens.total;
        part.1 += weight(session);
        part.2 += session.cost_usd;
    }

    parts
        .into_iter()
        .filter(|(_, (tokens, _, _))| *tokens > 0)
        .map(|(path, (tokens, part, cost))| {
            let week = fuel.week.filter(|_| !fuel.undivided).map(|week| if whole > 0.0 { week * part / whole } else { 0.0 });
            (path, ProjectSpend { tokens, week, cost: priced.then_some(cost) })
        })
        .collect()
}

/// The share of the week's limit a day took, in percent, and whether it is less than sure: the
/// limit's own readings, from the day's marks to the last one (`last`). No tokens are needed for
/// that but to tell the use before the first mark, which no reading covers: of the day's use
/// (`all`, a cost or a count of tokens), `after` came after that mark. A small part before it is
/// added at the rate after it; with more than that before it (`UNTOLD`) the share isn't known.
///
/// On a day another account was at work too (`undivided`), how much of the use before the mark was
/// this account's isn't known: the share is what was measured from the mark on, never scaled by
/// the other's use nor hidden for it, and none only when nothing at all came after the mark.
pub fn week_share(marks: &[WeekMark], last: f64, all: f64, after: f64, undivided: bool) -> (Option<f64>, bool) {
    if marks.is_empty() {
        return (None, false);
    }
    let measured = spent(marks, last);
    if all <= 0.0 {
        return (Some(measured), false);
    }
    if undivided {
        let told = after > 0.0 || measured > 0.0;
        return (told.then_some(measured), told && after * ESTIMATED < all);
    }
    if after <= 0.0 || all / after > UNTOLD {
        return (None, false);
    }
    let factor = all / after;
    (Some(measured * factor), factor > ESTIMATED)
}

/// What the week's limit took in a day, in percent: each stretch from its mark to what the next
/// one says it had used before the refill, the last one to `last`. A stretch the week refilled
/// before counts from nothing, since what its mark read was used after the refill.
fn spent(marks: &[WeekMark], last: f64) -> f64 {
    marks
        .iter()
        .enumerate()
        .map(|(at, mark)| {
            let end = marks.get(at + 1).and_then(|next| next.before).unwrap_or(last);
            let from = if at > 0 && refilled(&marks[at - 1], mark) { 0.0 } else { mark.used };
            (end - from).max(0.0)
        })
        .sum()
}

/// Whether the week surely refilled between two marks: the limit's use went down, or the moment
/// `earlier` named for its refill had passed. A refill only put off leaves the week going on.
fn refilled(earlier: &WeekMark, mark: &WeekMark) -> bool {
    mark.before.is_some_and(|before| mark.used < before) || earlier.resets.is_some_and(|at| at <= mark.t as i64)
}

/// Two decimals are plenty for a share of the week.
fn round(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}
