//! What a board card took of its agent, counted as it goes and written down once it reaches
//! review: how long its session worked, its tokens, and its share of the week's limit where that is
//! known. Counts alone, with the agent, the project's folder and when: no title, no session, no
//! text. The night shift's plan guesses a card's time and spend from them (`night.rs`), by the
//! middle one of the last `LAST`, of the same project and agent, else of the agent's; with fewer
//! than `ENOUGH` it says nothing. Kept in `card-costs.json` beside the settings, readable by the
//! user alone and in no backup.

use std::path::PathBuf;

use serde::Deserialize;

use super::board::Column;
use super::restore::write_private;
use super::*;

const FILE: &str = "card-costs.json";
/// How many of a project's cards with an agent a guess looks at, and how many are kept.
const LAST: usize = 30;
/// Fewer than this say nothing.
const ENOUGH: usize = 5;
/// All that is kept, whatever the projects.
const KEPT: usize = 3000;
/// The tokens are read every half minute (`fuel.rs`): a card's count is closed this long after it
/// reached review, with its last answers in it.
const SETTLE_MS: u64 = 90_000;
/// A look further from the one before than this is a sleep, no work.
const STEP_MS: u64 = 15_000;
/// Only a card seen from its give on is counted: one Pitwall finds already at work isn't.
const FRESH_MS: u64 = 2 * 60_000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Cost {
    agent: Agent,
    path: String,
    at: u64,
    ms: u64,
    tokens: u64,
    /// Percent of the week's limit; none on a day whose share isn't split.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    share: Option<f64>,
}

/// A session's day as the day's tokens have it: the day, its tokens and its share.
#[derive(Debug, Clone, PartialEq)]
struct Today {
    date: String,
    tokens: u64,
    share: Option<f64>,
}

/// A card being counted.
struct Meter {
    card: String,
    given: u64,
    agent: Agent,
    path: String,
    ms: u64,
    /// What the days before today brought, and today's as last read.
    before: (u64, f64),
    today: Option<Today>,
    /// Today's when it was given: a session that goes on had some already.
    base: (u64, f64),
    /// A day's share wasn't known: the whole isn't.
    unsplit: bool,
    /// When it reached review; and whether it was written down.
    over: Option<u64>,
    filed: bool,
}

impl Meter {
    fn read(&mut self, today: Option<Today>) {
        let Some(today) = today else {
            return;
        };
        if self.today.as_ref().is_some_and(|last| last.date != today.date) {
            let (tokens, share) = self.spent_today();
            self.before = (self.before.0 + tokens, self.before.1 + share);
            self.base = (0, 0.0);
        }
        self.unsplit |= today.share.is_none();
        self.today = Some(today);
    }

    fn spent_today(&self) -> (u64, f64) {
        self.today.as_ref().map_or((0, 0.0), |today| (today.tokens.saturating_sub(self.base.0), (today.share.unwrap_or(0.0) - self.base.1).max(0.0)))
    }

    fn spent(&self) -> Spent {
        let (tokens, share) = self.spent_today();
        Spent { ms: self.ms, tokens: self.before.0 + tokens, share: (self.today.is_some() && !self.unsplit).then_some(self.before.1 + share) }
    }
}

/// What a card took so far.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Spent {
    pub ms: u64,
    pub tokens: u64,
    pub share: Option<f64>,
}

/// A guess for a card of a project with an agent; a part nothing is known of is none.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CardEstimate {
    pub path: String,
    pub agent: Agent,
    pub ms: Option<u64>,
    pub share: Option<f64>,
}

pub(super) struct CardCosts {
    file: PathBuf,
    costs: Vec<Cost>,
    meters: Vec<Meter>,
    last: u64,
}

/// A card as a look finds it.
struct Seen {
    id: String,
    given: u64,
    agent: Agent,
    path: String,
    column: Column,
    working: bool,
    today: Option<Today>,
}

impl CardCosts {
    pub(super) fn load(settings: &Path) -> Self {
        let file = settings.with_file_name(FILE);
        let costs: Vec<serde_json::Value> = crate::settings::read_or_set_aside(&file);
        Self { file, costs: costs.into_iter().filter_map(|cost| serde_json::from_value(cost).ok()).collect(), meters: Vec::new(), last: 0 }
    }

    /// One look at the cards at `now`. True when a card's count was closed (`costs` changed).
    fn look(&mut self, seen: &[Seen], now: u64) -> bool {
        let step = now.saturating_sub(self.last).min(STEP_MS);
        self.last = now;
        // Given again, deleted, or taken back by hand: no count of a card's whole work.
        self.meters.retain(|meter| seen.iter().any(|card| card.id == meter.card && card.given == meter.given && card.column != Column::Queued));
        let mut closed = false;
        for card in seen {
            let Some(meter) = self.meters.iter_mut().find(|meter| meter.card == card.id) else {
                if card.column == Column::Claude && now.saturating_sub(card.given) <= FRESH_MS {
                    let base = card.today.as_ref().map_or((0, 0.0), |today| (today.tokens, today.share.unwrap_or(0.0)));
                    self.meters.push(Meter { card: card.id.clone(), given: card.given, agent: card.agent, path: card.path.clone(), ms: 0, before: (0, 0.0), today: card.today.clone(), base, unsplit: false, over: None, filed: false });
                }
                continue;
            };
            meter.read(card.today.clone());
            if card.column == Column::Claude {
                meter.over = None;
                if card.working {
                    meter.ms += step;
                }
                continue;
            }
            let over = *meter.over.get_or_insert(now);
            if !meter.filed && now.saturating_sub(over) >= SETTLE_MS {
                meter.filed = true;
                let spent = meter.spent();
                if spent.ms > 0 {
                    self.costs.push(Cost { agent: meter.agent, path: meter.path.clone(), at: now, ms: spent.ms, tokens: spent.tokens, share: spent.share });
                    closed = true;
                }
            }
        }
        if closed {
            self.prune();
        }
        closed
    }

    /// The newest `LAST` of each project and agent stay.
    fn prune(&mut self) {
        let mut held: HashMap<(Agent, String), usize> = HashMap::new();
        let mut kept: Vec<Cost> = Vec::new();
        for cost in std::mem::take(&mut self.costs).into_iter().rev() {
            let count = held.entry((cost.agent, cost.path.clone())).or_default();
            *count += 1;
            if *count <= LAST && kept.len() < KEPT {
                kept.push(cost);
            }
        }
        kept.reverse();
        self.costs = kept;
    }

    fn estimate(&self, path: &str, agent: Agent) -> CardEstimate {
        let of = |own: bool, part: fn(&Cost) -> Option<f64>| -> Option<f64> {
            let mut last: Vec<f64> = self.costs.iter().rev().filter(|cost| cost.agent == agent && (!own || cost.path == path)).take(LAST).filter_map(part).collect();
            if last.len() < ENOUGH {
                return None;
            }
            last.sort_by(f64::total_cmp);
            let middle = last.len() / 2;
            Some(if last.len().is_multiple_of(2) { (last[middle - 1] + last[middle]) / 2.0 } else { last[middle] })
        };
        let guess = |part: fn(&Cost) -> Option<f64>| of(true, part).or_else(|| of(false, part));
        CardEstimate { path: path.to_string(), agent, ms: guess(|cost| Some(cost.ms as f64)).map(|ms| ms as u64), share: guess(|cost| cost.share) }
    }
}

impl Core {
    fn card_costs(&self) -> MutexGuard<'_, CardCosts> {
        self.card_costs.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Every few seconds: the cards with an agent counted on, those in review closed.
    pub(super) fn costs_tick(&self, now: u64) {
        let mut cards: Vec<(Seen, Option<String>)> = self
            .board()
            .cards
            .iter()
            .filter(|card| card.foreign_agent.is_none())
            .filter_map(|card| Some((Seen { id: card.id.clone(), given: card.given_at?, agent: card.agent(), path: card.path.clone(), column: card.column, working: false, today: None }, card.session.clone())))
            .collect();
        if cards.iter().all(|(card, _)| card.column != Column::Claude) && self.card_costs().meters.is_empty() {
            return;
        }
        let working: HashSet<String> = self.lock().scanned.iter().filter(|state| state.phase == SessionPhase::Working || state.turn_open).map(|state| state.id.clone()).collect();
        for (card, session) in &mut cards {
            if let Some(session) = session {
                card.working = working.contains(session);
                card.today = self.day_of_session(card.agent, session).map(|(date, tokens, share)| Today { date, tokens, share });
            }
        }
        let seen: Vec<Seen> = cards.into_iter().map(|(card, _)| card).collect();
        let write = {
            let mut held = self.card_costs();
            held.look(&seen, now).then(|| (held.file.clone(), serde_json::to_string(&held.costs)))
        };
        if let Some((file, Ok(json))) = write {
            let _ = write_private(&file, &json);
        }
    }

    /// The project `from` is the folder `to` now (`rehome_project`): what its cards took goes with it.
    pub(super) fn card_costs_rehome(&self, from: &str, to: &str) {
        let (file, json) = {
            let mut held = self.card_costs();
            let CardCosts { file, costs, meters, .. } = &mut *held;
            let mut moved = false;
            for path in costs.iter_mut().map(|cost| &mut cost.path).chain(meters.iter_mut().map(|meter| &mut meter.path)).filter(|path| same_path(path, from)) {
                *path = to.to_string();
                moved = true;
            }
            if !moved {
                return;
            }
            (file.clone(), serde_json::to_string(costs))
        };
        if let Ok(json) = json {
            let _ = write_private(&file, &json);
        }
    }

    /// What `card` took so far, while it is counted.
    pub(super) fn card_spent(&self, card: &str) -> Option<Spent> {
        self.card_costs().meters.iter().find(|meter| meter.card == card).map(Meter::spent)
    }

    /// A guess for each of `cards` (its project and an agent).
    pub(super) fn card_estimates(&self, cards: &[(String, Agent)]) -> Vec<CardEstimate> {
        let held = self.card_costs();
        cards.iter().map(|(path, agent)| held.estimate(path, *agent)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(column: Column, tokens: u64, date: &str) -> Vec<Seen> {
        vec![Seen { id: "a".into(), given: 1_000, agent: Agent::Claude, path: "/p".into(), column, working: column == Column::Claude, today: Some(Today { date: date.into(), tokens, share: Some(tokens as f64 / 100.0) }) }]
    }

    /// The counts are the only copy, and a wrong one is never seen: a card is written down once,
    /// with both days of a night in it, and too few say nothing.
    #[test]
    fn a_card_over_midnight_is_counted_whole_and_once() {
        let tmp = tempfile::tempdir().unwrap();
        let mut costs = CardCosts::load(&tmp.path().join("settings.json"));
        costs.last = 1_000;
        costs.look(&[Seen { today: None, ..seen(Column::Claude, 0, "").remove(0) }], 1_000);
        costs.look(&seen(Column::Claude, 300, "2026-12-24"), 11_000);
        costs.look(&seen(Column::Claude, 50, "2026-12-25"), 21_000);
        // The Mac slept through hours of it: no work.
        costs.look(&seen(Column::Claude, 50, "2026-12-25"), 9_000_000);
        costs.look(&seen(Column::Review, 60, "2026-12-25"), 9_001_000);
        assert!(costs.costs.is_empty(), "its last answers aren't read yet");
        for at in [9_100_000, 9_300_000] {
            costs.look(&seen(Column::Review, 70, "2026-12-25"), at);
        }
        assert_eq!(costs.costs.len(), 1);
        assert_eq!((costs.costs[0].ms, costs.costs[0].tokens, costs.costs[0].share), (35_000, 370, Some(3.7)));

        assert_eq!(costs.estimate("/p", Agent::Claude).ms, None);
        for ms in [10, 20, 40, 50] {
            costs.costs.push(Cost { agent: Agent::Claude, path: "/other".into(), at: 1, ms, tokens: 1, share: None });
        }
        let guess = costs.estimate("/p", Agent::Claude);
        assert_eq!((guess.ms, guess.share), (Some(40), None));
        assert_eq!(costs.estimate("/p", Agent::Codex).ms, None);
    }
}
