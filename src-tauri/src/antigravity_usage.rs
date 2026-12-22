//! Antigravity's usage limits, for the Fuel page, the menu bar, the popover, the mini tower, the
//! alert and what waits for a refill: what `agy usage --json` says (`Core::antigravity_usage`),
//! which `agy` asks Google for itself. Pitwall asks nobody, reads no sign-in of `agy`'s and keeps
//! nothing: a reading is held in memory only, never written down or logged.
//!
//! It is asked as Claude's limits are (`usage::due`): by itself only once an Antigravity session
//! was at work after the last reading, or that reading is half an hour old, and never sooner after
//! the last ask than Settings' fuel interval; when Pitwall's window or the popover comes forward, a
//! minute after the last ask at the soonest; and as the Fuel page opens and from its button
//! (`usage::may_start`).
//!
//! Of the answer only `command.data.groups[]`, each group's `name` and each of its buckets' `id`,
//! `window`, `remaining_fraction` and `reset_time` are read; every other value (the descriptions,
//! the answer's text, its token counts) is skipped as it is read. A group's weekly bucket and its
//! 5-hour one are its week and its session: the group of Gemini models (else the first) as
//! `seven_day` and `five_hour`, as Claude's are named, so that every surface draws them as it draws
//! Claude's; another group's as `seven_day_g<n>` and `five_hour_g<n>`, its name as `agy` gives it.
//! A bucket of another window, or without a share, is left out rather than shown as one of them.

use std::sync::Mutex;

use serde::Deserialize;

use crate::usage::{self, parse_rfc3339, Attempt, Status, Usage, UsageState, Window};

/// A group's name as it is shown, at most.
const NAME_MAX: usize = 40;

#[derive(Deserialize)]
struct Answer {
    command: Option<Command>,
}

#[derive(Deserialize)]
struct Command {
    data: Option<Data>,
}

#[derive(Deserialize)]
struct Data {
    #[serde(default)]
    groups: Vec<Group>,
}

#[derive(Deserialize)]
struct Group {
    name: Option<String>,
    #[serde(default)]
    buckets: Vec<Bucket>,
}

#[derive(Deserialize)]
struct Bucket {
    id: Option<String>,
    window: Option<String>,
    remaining_fraction: Option<f64>,
    reset_time: Option<String>,
}

/// The two windows a bucket may be: `agy`'s `weekly`, and its 5-hour one (written as a paid plan
/// may name it, not seen yet: a free account has a weekly bucket alone).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Span {
    Session,
    Week,
}

fn span_of(window: &str) -> Option<Span> {
    let word: String = window.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_lowercase()).collect();
    match word.as_str() {
        "weekly" => Some(Span::Week),
        "5h" | "5hour" | "5hours" | "fivehour" | "fivehours" => Some(Span::Session),
        _ => None,
    }
}

/// The group of Gemini models, by its name or its buckets' ids (`gemini-weekly`).
fn gemini(group: &Group) -> bool {
    let named = group.name.as_deref().is_some_and(|name| name.to_ascii_lowercase().contains("gemini"));
    named || group.buckets.iter().any(|bucket| bucket.id.as_deref().is_some_and(|id| id.starts_with("gemini")))
}

/// A group's name on one line, cut; none when it has no words.
fn name_of(group: &Group) -> Option<String> {
    let name = group.name.as_deref()?.chars().map(|c| if c.is_control() { ' ' } else { c }).collect::<String>();
    let name: String = name.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(NAME_MAX).collect();
    (!name.is_empty()).then_some(name)
}

/// The limits `agy usage --json` printed (`text`: its output, what it wrote to its error stream
/// after it): the session first, then the week, of the group that leads, then the other groups'
/// in its order. None for an answer that isn't one, or names no limit.
pub fn usage_of(text: &str) -> Option<Usage> {
    let start = text.find('{')?;
    let answer = serde_json::Deserializer::from_str(&text[start..]).into_iter::<Answer>().next()?.ok()?;
    let groups = answer.command?.data?.groups;
    let lead = groups.iter().position(gemini).unwrap_or(0);
    let (mut session, mut week, mut rest): (Option<Window>, Option<Window>, Vec<Window>) = (None, None, Vec::new());
    for (at, group) in groups.iter().enumerate() {
        let name = name_of(group);
        for bucket in &group.buckets {
            let Some(span) = bucket.window.as_deref().and_then(span_of) else {
                continue;
            };
            let Some(left) = bucket.remaining_fraction.filter(|left| left.is_finite()) else {
                continue;
            };
            let used = (1.0 - left.clamp(0.0, 1.0)) * 100.0;
            let resets_at = bucket.reset_time.as_deref().and_then(parse_rfc3339);
            let stem = match span {
                Span::Session => "five_hour",
                Span::Week => "seven_day",
            };
            if at == lead {
                let slot = if span == Span::Session { &mut session } else { &mut week };
                slot.get_or_insert(Window { id: stem.to_string(), name: None, used, resets_at });
            } else {
                let id = format!("{stem}_g{}", at + 1);
                if !rest.iter().any(|window| window.id == id) {
                    rest.push(Window { id, name: name.clone(), used, resets_at });
                }
            }
        }
    }
    let windows: Vec<Window> = session.into_iter().chain(week).chain(rest).collect();
    (!windows.is_empty()).then_some(Usage { windows, extra: None })
}

/// Why an ask brought no reading: `agy` isn't signed in (`agy login --status` ended with 1), or
/// it couldn't be asked or said nothing readable (a code the window words: `agy`, `agyAnswer`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    SignedOut,
    Failed(&'static str),
}

/// How a reading is asked for.
#[derive(Debug, Clone, Copy)]
pub enum Ask {
    /// As nobody asked for it: only when there is something new to read (an Antigravity session at
    /// work after the last reading, `worked`, or a reading half an hour old), never sooner than
    /// `floor_ms` after the last ask.
    Due { floor_ms: i64, worked: Option<i64> },
    /// The Fuel page: at its opening and its button (`force`, a minute after the last ask at the
    /// soonest), else `every_ms` after it.
    Page { force: bool, every_ms: i64 },
}

/// Antigravity's limits as last read, and when they were last asked for.
#[derive(Default)]
pub struct AgyUsage {
    inner: Mutex<Inner>,
}

#[derive(Default)]
struct Inner {
    /// None before the first ask.
    state: Option<UsageState>,
    busy: bool,
    last: Option<Attempt>,
    /// Counts the times what was held was let go: an ask begun before never lands after.
    epoch: u64,
}

impl AgyUsage {
    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// The limits as last read; none before the first ask.
    pub fn state(&self) -> Option<UsageState> {
        self.lock().state.clone()
    }

    /// An ask begins at `now` (ms) when `how` allows it and none is under way: the reading says it
    /// is being read again, and what to hand `finish` is given back. Every ask counts as one that
    /// reached Google: `agy` is run whatever it finds.
    pub fn begin(&self, now: i64, how: Ask) -> Option<u64> {
        let mut inner = self.lock();
        if inner.busy {
            return None;
        }
        let read_at = inner.state.as_ref().and_then(|state| state.fetched_at);
        let go = match how {
            Ask::Due { floor_ms, worked } => usage::due(now, floor_ms, worked, inner.last, read_at, None),
            Ask::Page { force, every_ms } => usage::may_start(now, force, every_ms, inner.last, None),
        };
        if !go {
            return None;
        }
        inner.busy = true;
        inner.last = Some(Attempt { at: now, reached_api: true });
        let state = inner.state.get_or_insert_with(UsageState::loading);
        state.status = Status::Loading;
        state.error = None;
        Some(inner.epoch)
    }

    /// What the ask begun as `epoch` brought, at `now` (ms): a reading, else why there is none (the
    /// reading before kept, as Claude's is through a failure). False when what was held was let go
    /// meanwhile (`clear`): nothing is taken.
    pub fn finish(&self, epoch: u64, now: i64, said: Result<Usage, Problem>) -> bool {
        let mut inner = self.lock();
        if inner.epoch != epoch {
            return false;
        }
        inner.busy = false;
        let state = inner.state.get_or_insert_with(UsageState::loading);
        match said {
            Ok(usage) => {
                state.status = Status::Ready;
                state.usage = Some(usage);
                state.fetched_at = Some(now);
                state.error = None;
            }
            Err(Problem::SignedOut) => state.status = Status::SignedOut,
            Err(Problem::Failed(code)) => {
                state.status = Status::Error;
                state.error = Some(code.to_string());
            }
        }
        true
    }

    /// Antigravity turned off: what was held goes, and an ask under way lands nowhere. Whether
    /// anything was held.
    pub fn clear(&self) -> bool {
        let mut inner = self.lock();
        let had = inner.state.is_some();
        let epoch = inner.epoch + 1;
        *inner = Inner { epoch, ..Inner::default() };
        had
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a free account's `agy usage --json` printed (1.6.1, `docs/ajan-yoklama/agy`), with the
    /// answer's text and token counts around it.
    const FREE: &str = r#"{"conversation_id":"","status":"SUCCESS","response":"Gemini Models\tWeekly Limit Remaining\t74%\t2026-12-28T17:43:27Z","duration_seconds":0,"num_turns":0,"usage":{"input_tokens":0,"output_tokens":0,"thinking_tokens":0,"cache_read_tokens":0,"total_tokens":0},"command":{"name":"usage","data":{"description":"Within each group, models share a weekly limit.","groups":[{"name":"Gemini Models","description":"Models within this group: Gemini Helium, Gemini Hydrogen","buckets":[{"id":"gemini-weekly","name":"Weekly Limit Remaining","description":"You have used some of your weekly limit.","window":"weekly","remaining_fraction":0.75,"reset_time":"2026-12-28T17:43:27Z"}]}]}}}"#;

    /// Of a free account's answer, its one weekly bucket is the week, a quarter used; nothing else.
    #[test]
    fn a_free_accounts_week_is_read_and_nothing_else() {
        let usage = usage_of(FREE).expect("a reading");
        let reset = parse_rfc3339("2026-12-28T17:43:27Z");
        assert_eq!(usage.windows, [Window { id: "seven_day".into(), name: None, used: 25.0, resets_at: reset }]);
        // What it wrote to its error stream after its answer changes nothing.
        assert_eq!(usage_of(&format!("{FREE}\nwarning: a newer agy is out\n")), Some(usage));
    }

    /// The group of Gemini models leads wherever it stands; another group's limits keep its name, a
    /// bucket of a window that isn't one of the two is left out.
    #[test]
    fn the_gemini_group_leads_and_the_others_keep_their_names() {
        let answer = r#"{"command":{"data":{"groups":[
            {"name":"Claude Models","buckets":[{"id":"claude-weekly","window":"weekly","remaining_fraction":0.5,"reset_time":"2026-12-28T10:00:00Z"}]},
            {"name":"Gemini Models","buckets":[
                {"id":"gemini-monthly","window":"monthly","remaining_fraction":0.1},
                {"id":"gemini-weekly","window":"weekly","remaining_fraction":1,"reset_time":"2026-12-29T10:00:00Z"}]}]}}}"#;
        let windows = usage_of(answer).expect("a reading").windows;
        let ids: Vec<&str> = windows.iter().map(|window| window.id.as_str()).collect();
        assert_eq!(ids, ["seven_day", "seven_day_g1"]);
        assert_eq!((windows[0].used, windows[0].name.as_deref()), (0.0, None));
        assert_eq!((windows[1].used, windows[1].name.as_deref()), (50.0, Some("Claude Models")));
    }

    /// Signed out, `agy` prints a line and no JSON; an answer of another shape, cut short or naming
    /// no limit is no reading either, never a guess.
    #[test]
    fn no_answer_is_no_reading() {
        for text in [
            "",
            "Error: you are not signed in. Run `agy login`.\n",
            r#"{"command":{"data":{"groups":"Gemini"}}}"#,
            r#"{"command":{"data":{"groups":[{"name":"Gemini Models","buckets":[{"window":"weekly","remaining_fraction":"most"}]}]}}}"#,
            &FREE[..FREE.len() / 2],
            r#"{"command":{"data":{"groups":[]}}}"#,
            r#"{"status":"SUCCESS","response":"{}"}"#,
        ] {
            assert_eq!(usage_of(text), None, "{text}");
        }
    }

    /// Asked by itself only when an Antigravity session worked after the last reading or it is half
    /// an hour old, and never sooner than the floor after the last ask; the page's button a minute
    /// after it at the soonest; one ask at a time, and one begun before Antigravity was turned off
    /// lands nowhere.
    #[test]
    fn it_is_asked_at_claudes_pace() {
        const MIN: i64 = 60_000;
        let floor = 5 * MIN;
        let agy = AgyUsage::default();
        let due = |worked| Ask::Due { floor_ms: floor, worked };
        let t0 = 1_000 * MIN;

        let first = agy.begin(t0, due(None)).expect("the first reading");
        assert_eq!(agy.begin(t0 + 1, Ask::Page { force: true, every_ms: floor }), None, "one ask at a time");
        assert!(agy.finish(first, t0, usage_of(FREE).ok_or(Problem::Failed("agyAnswer"))));
        assert_eq!(agy.state().map(|state| state.status), Some(Status::Ready));

        assert_eq!(agy.begin(t0 + 10 * MIN, due(None)), None, "nothing new to read");
        assert_eq!(agy.begin(t0 + 4 * MIN, due(Some(t0 + 3 * MIN))), None, "under the floor");
        assert_eq!(agy.begin(t0 + 10 * MIN, due(Some(t0 - MIN))), None, "worked before the reading");
        let worked = agy.begin(t0 + 6 * MIN, due(Some(t0 + 3 * MIN))).expect("worked since");
        assert!(agy.finish(worked, t0 + 6 * MIN, Err(Problem::Failed("agy"))));
        let state = agy.state().expect("held");
        assert_eq!((state.status, state.error.as_deref(), state.usage.is_some()), (Status::Error, Some("agy"), true));

        assert_eq!(agy.begin(t0 + 6 * MIN + 30_000, Ask::Page { force: true, every_ms: floor }), None, "the button within a minute");
        let old = agy.begin(t0 + 40 * MIN, due(None)).expect("a reading half an hour old");
        assert!(agy.clear());
        assert!(!agy.finish(old, t0 + 40 * MIN, Err(Problem::SignedOut)), "an ask from before the switch");
        assert_eq!(agy.state(), None);
    }
}
