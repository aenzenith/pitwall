//! The night shift's rules, by a clock and readings of the tests' own.

use super::*;

const T: u64 = 1_790_000_000_000;
const HOUR: u64 = 60 * MINUTE_MS;

fn start(agent: Agent) -> Start {
    Start { agent, ..Start::default() }
}

fn item(card: &str, path: &str, agent: Agent) -> Item {
    Item::new(card.into(), path.into(), "print".into(), start(agent), false)
}

fn shift(items: Vec<Item>, rules: Rules) -> Shift {
    Shift { rules, starts: T, ends: T + 8 * HOUR, begun: false, stopping: false, ended: None, by_hand: false, told: false, seen: false, items, events: Vec::new(), weeks: BTreeMap::new(), shared: Vec::new(), last: T }
}

/// The cards of `shift` up next, every agent on with half its week left.
fn world(shift: &Shift) -> World {
    let mut world = World::default();
    for item in &shift.items {
        world.listed.insert(item.path.clone());
        world.codex.insert(item.path.clone(), start(Agent::Codex));
        world.cards.insert(item.card.clone(), Seen { path: item.path.clone(), print: "print".into(), column: Column::Queued, given: None, scheduled: false, session: false, worked: false, now: Now::Quiet { finished: false }, spent: None });
    }
    for agent in [Agent::Claude, Agent::Codex] {
        world.on.insert(agent);
        world.fuel.insert(agent, Reading { session: Some((20.0, Some(T + 2 * HOUR))), week: Some((50.0, Some(T + 72 * HOUR))) });
    }
    world
}

/// The cards given by one look, each told as given.
fn look(shift: &mut Shift, world: &mut World, now: u64) -> Vec<(String, Start)> {
    let acts = shift.step(world, now);
    let mut given = Vec::new();
    for act in acts {
        if let Act::Give { card, start, .. } = act {
            shift.gave(&card, Some(true), now);
            put(world, &card, Column::Claude, Now::Working, now);
            given.push((card, start));
        }
    }
    given
}

fn put(world: &mut World, card: &str, column: Column, now: Now, given: u64) {
    let seen = world.cards.get_mut(card).unwrap();
    (seen.column, seen.now, seen.session, seen.worked) = (column, now, true, true);
    seen.given = seen.given.or(Some(given));
}

/// Looks every five seconds from `from` to `to`; the cards given on the way.
fn pass(shift: &mut Shift, world: &mut World, from: u64, to: u64) -> Vec<String> {
    let mut given = Vec::new();
    let mut now = from;
    while now <= to {
        given.extend(look(shift, world, now).into_iter().map(|(card, _)| card));
        now += 5_000;
    }
    given
}

fn names(given: Vec<(String, Start)>) -> Vec<String> {
    given.into_iter().map(|(card, _)| card).collect()
}

/// What is spent in a night can't be taken back: no agent is given a card outside the hours, past
/// the share the user keeps, or with limits nobody can read.
#[test]
fn no_card_past_the_hours_the_kept_share_or_an_unread_limit() {
    let items = || vec![item("a", "/a", Agent::Claude), item("b", "/b", Agent::Codex)];
    let mut early = Shift { starts: T + HOUR, ..shift(items(), Rules::default()) };
    let mut seen = world(&early);
    assert!(look(&mut early, &mut seen, T + HOUR - 1).is_empty(), "before its hour");
    assert_eq!(names(look(&mut early, &mut seen, T + HOUR)), ["a", "b"]);

    let mut late = shift(items(), Rules::default());
    let mut seen = world(&late);
    assert!(look(&mut late, &mut seen, T + 8 * HOUR).is_empty(), "the hours are over");
    assert!(late.ended.is_some() && late.items.iter().all(|item| item.stage == Stage::Waiting));

    // Exactly at the share kept, and one agent's bars the other nothing.
    let mut kept = shift(items(), Rules { keep: 50, ..Rules::default() });
    let mut seen = world(&kept);
    seen.fuel.get_mut(&Agent::Codex).unwrap().week = Some((49.0, None));
    assert_eq!(names(look(&mut kept, &mut seen, T)), ["b"]);
    assert_eq!(kept.items[0].why, Some(Why::Share));

    let mut unread = shift(items(), Rules { codex: true, ..Rules::default() });
    let mut seen = world(&unread);
    seen.fuel.remove(&Agent::Claude);
    seen.fuel.remove(&Agent::Codex);
    assert!(look(&mut unread, &mut seen, T).is_empty());
    assert_eq!(unread.items[0].why, Some(Why::NoReading));
    assert!(unread.ended.is_none(), "a reading may still come");
}

/// Two agents in one folder write over each other: one card a project (a folder inside it counts),
/// none where the user's own agent is at work, and the next once the first is in review.
#[test]
fn one_agent_at_a_time_in_a_folder() {
    let mut night = shift(vec![item("a", "/a", Agent::Claude), item("a2", "/a/web", Agent::Codex), item("b", "/b", Agent::Codex)], Rules::default());
    let mut seen = world(&night);
    seen.busy.push("/b".into());
    assert_eq!(names(look(&mut night, &mut seen, T)), ["a"]);
    seen.busy.clear();
    assert_eq!(names(look(&mut night, &mut seen, T + 5_000)), ["b"], "the user's agent is done there");

    put(&mut seen, "b", Column::Review, Now::Quiet { finished: true }, T);
    put(&mut seen, "a", Column::Review, Now::Quiet { finished: true }, T);
    assert!(look(&mut night, &mut seen, T + 10_000).is_empty(), "its end may still turn out a limit's cut");
    // What its turn left in the background still writes there, whatever its agent does elsewhere.
    put(&mut seen, "a", Column::Review, Now::Behind, T);
    assert!(pass(&mut night, &mut seen, T + 15_000, T + 60_000).is_empty());
    assert!(!night.items[0].takes_agent() && night.ended.is_none());
    put(&mut seen, "a", Column::Review, Now::Quiet { finished: true }, T);
    assert_eq!(pass(&mut night, &mut seen, T + 65_000, T + 80_000), ["a2"]);
}

/// A project's cards go in their order, whatever agent each is for, its folder listed by a link or
/// not; one that ran too long is its project's last that night, done or not.
#[test]
fn a_projects_later_card_waits_for_the_ones_before_it() {
    let items = || vec![item("a", "/a", Agent::Claude), item("a2", "/link", Agent::Codex)];
    let linked = |shift: &Shift| World { real: HashMap::from([("/link".to_string(), "/a".into())]), ..world(shift) };
    let mut night = shift(items(), Rules::default());
    let mut seen = linked(&night);
    seen.fuel.get_mut(&Agent::Claude).unwrap().session = Some((100.0, Some(T + HOUR)));
    assert!(pass(&mut night, &mut seen, T, T + 60_000).is_empty());
    assert_eq!((night.items[1].why, night.ended), (Some(Why::Project), None));
    assert_eq!(pass(&mut night, &mut seen, T + HOUR, T + HOUR + 60_000), ["a"]);
    put(&mut seen, "a", Column::Review, Now::Quiet { finished: true }, T);
    assert_eq!(pass(&mut night, &mut seen, T + HOUR + 65_000, T + HOUR + 90_000), ["a2"]);

    let mut long = shift(items(), Rules::default());
    let mut seen = linked(&long);
    pass(&mut long, &mut seen, T, T + LONG_MS + 60_000);
    put(&mut seen, "a", Column::Review, Now::Quiet { finished: true }, T);
    assert!(pass(&mut long, &mut seen, T + LONG_MS + 65_000, T + LONG_MS + 120_000).is_empty());
    assert!(long.items[0].stage == Stage::Done && long.ended.is_some());

    // The first will never go: the shift doesn't stay up for the second.
    let mut never = shift(items(), Rules { keep: 60, ..Rules::default() });
    let mut seen = linked(&never);
    seen.fuel.get_mut(&Agent::Codex).unwrap().week = Some((10.0, None));
    assert!(pass(&mut never, &mut seen, T, T + 60_000).is_empty());
    assert!(never.ended.is_some());
}

/// A card that waits on the user holds its project until morning, answered or not, and never the
/// others; a dialog of a few seconds holds nothing.
#[test]
fn a_card_that_asks_ends_its_projects_night() {
    let mut night = shift(vec![item("a", "/a", Agent::Claude), item("a2", "/a", Agent::Claude), item("c", "/c", Agent::Claude)], Rules::default());
    let mut seen = world(&night);
    assert_eq!(names(look(&mut night, &mut seen, T)), ["a"]);
    let asks = Now::Asking { ask: Ask::Permission, tool: Some("Bash".into()), since: T + 5_000 };
    put(&mut seen, "a", Column::Claude, asks, T);
    assert!(pass(&mut night, &mut seen, T + 5_000, T + 115_000).is_empty());
    assert_eq!(pass(&mut night, &mut seen, T + 120_000, T + 130_000), ["c"]);
    assert_eq!((night.items[0].ask, night.items[0].tool.as_deref(), night.items[0].held), (Some(Ask::Permission), Some("Bash"), true));

    // Answered at night: it goes on and ends, and its project is let be all the same.
    put(&mut seen, "a", Column::Claude, Now::Working, T);
    look(&mut night, &mut seen, T + 200_000);
    put(&mut seen, "a", Column::Review, Now::Quiet { finished: true }, T);
    put(&mut seen, "c", Column::Review, Now::Quiet { finished: true }, T);
    assert!(pass(&mut night, &mut seen, T + 205_000, T + 300_000).is_empty());
    assert!(night.ended.is_some(), "nothing more may be given tonight");
    assert_eq!(night.items.iter().map(|item| item.stage).collect::<Vec<_>>(), [Stage::Done, Stage::Waiting, Stage::Done]);

    // Told to wait for the user, the whole shift waits.
    let mut waits = shift(vec![item("a", "/a", Agent::Claude), item("c", "/c", Agent::Claude)], Rules { move_on: false, ..Rules::default() });
    let mut seen = world(&waits);
    look(&mut waits, &mut seen, T);
    put(&mut seen, "a", Column::Claude, Now::Asking { ask: Ask::Question, tool: None, since: T }, T);
    assert!(pass(&mut waits, &mut seen, T + 5_000, T + 400_000).is_empty());
}

/// A card its limit cut isn't done: nothing of its agent's is given till it went on, it is told to
/// go on once, and Codex takes a card of Claude's only when the user said so.
#[test]
fn a_cut_card_is_not_done_and_is_told_to_go_on() {
    let items = || vec![item("a", "/a", Agent::Claude), item("b", "/b", Agent::Claude)];
    let cut = |goes: bool| Now::Cut { at: T + 60_000, resets: Some(T + HOUR), goes };
    let mut night = shift(items(), Rules::default());
    let mut seen = world(&night);
    look(&mut night, &mut seen, T);
    // Told in review a moment late, as the board may have it.
    put(&mut seen, "a", Column::Review, Now::Quiet { finished: true }, T);
    look(&mut night, &mut seen, T + 60_000);
    put(&mut seen, "a", Column::Claude, cut(false), T);
    assert_eq!(night.step(&seen, T + 65_000), [Act::GoOn { card: "a".into() }]);
    put(&mut seen, "a", Column::Claude, cut(true), T);
    assert!(pass(&mut night, &mut seen, T + 70_000, T + 100_000).is_empty());
    assert_eq!((night.items[0].stage, night.items[1].why, night.items[1].until), (Stage::Running, Some(Why::Refill), Some(T + HOUR)));
    // Let go by hand: it isn't told again.
    put(&mut seen, "a", Column::Claude, cut(false), T);
    let mut slept = night.clone();
    assert!(night.step(&seen, T + 105_000).is_empty());
    // The Mac slept through its refill, and what waited to be said was dropped: once more, no
    // waiting on the user for it.
    assert_eq!(slept.step(&seen, T + 3 * HOUR), [Act::GoOn { card: "a".into() }]);
    let told = slept.items[0].cut.as_mut().unwrap();
    assert!(told.told_at == T + 3 * HOUR && std::mem::take(&mut told.anew));
    assert!(slept.step(&seen, T + 3 * HOUR + 5_000).is_empty());
    assert!(slept.items[0].ask.is_none());
    assert!(!slept.step(&seen, T + 4 * HOUR).contains(&Act::GoOn { card: "a".into() }), "a later sleep tells it nothing");

    let mut hands = shift(items(), Rules { codex: true, ..Rules::default() });
    let mut seen = world(&hands);
    look(&mut hands, &mut seen, T);
    put(&mut seen, "a", Column::Claude, cut(true), T);
    let given = look(&mut hands, &mut seen, T + 65_000);
    assert_eq!((given[0].0.as_str(), given[0].1.agent, hands.items[0].start.agent), ("b", Agent::Codex, Agent::Claude), "only the card not given yet");
}

/// No card starts wider than its plan showed: the very start goes, and a plan handed to Codex may
/// write no more than it did.
#[test]
fn a_card_starts_no_wider_than_shown() {
    let shown = Start { mode: Mode::Plan, ..start(Agent::Claude) };
    let mut night = shift(vec![Item::new("a".into(), "/a".into(), "print".into(), shown, false)], Rules::default());
    let mut seen = world(&night);
    assert_eq!(look(&mut night, &mut seen, T), [("a".to_string(), shown)]);

    let mut hands = shift(vec![Item::new("a".into(), "/a".into(), "print".into(), shown, false)], Rules { codex: true, ..Rules::default() });
    let mut seen = world(&hands);
    seen.fuel.get_mut(&Agent::Claude).unwrap().session = Some((100.0, Some(T + HOUR)));
    let given = look(&mut hands, &mut seen, T);
    assert_eq!((given[0].1.agent, given[0].1.codex.mode), (Agent::Codex, CodexMode::ReadOnly));
}

/// After a crash nothing goes twice: a card written down as on its way is never given again, and
/// one found at work is followed. What the user changed by hand leaves the shift.
#[test]
fn a_restart_gives_nothing_twice() {
    let tmp = tempfile::tempdir().unwrap();
    let settings = tmp.path().join("settings.json");
    let mut night = Night::load(&settings);
    let mut ran = shift(vec![item("a", "/a", Agent::Claude), item("b", "/b", Agent::Codex), item("c", "/c", Agent::Claude)], Rules::default());
    let mut seen = world(&ran);
    assert_eq!(ran.step(&seen, T).len(), 2);
    night.shift = Some(ran);
    assert!(night.save(T));

    let mut again = Night::load(&settings).shift.unwrap();
    put(&mut seen, "b", Column::Review, Now::Working, T);
    assert_eq!(names(look(&mut again, &mut seen, T + 10 * MINUTE_MS)), ["c"]);
    assert_eq!((again.items[0].stage, again.items[0].why, again.items[1].stage), (Stage::Back, Some(Why::Crash), Stage::Running));
    // Its session went with Pitwall and nothing says it finished.
    put(&mut seen, "b", Column::Review, Now::Quiet { finished: false }, T);
    again.items[1].found = true;
    pass(&mut again, &mut seen, T + 11 * MINUTE_MS, T + 13 * MINUTE_MS);
    assert_eq!((again.items[1].stage, again.items[1].half), (Stage::Done, true));

    let mut edited = shift(vec![item("a", "/a", Agent::Claude), item("b", "/b", Agent::Claude), item("c", "/c", Agent::Claude)], Rules::default());
    let mut seen = world(&edited);
    seen.cards.get_mut("a").unwrap().print = "other words".into();
    seen.cards.get_mut("b").unwrap().column = Column::Claude;
    assert_eq!(names(look(&mut edited, &mut seen, T)), ["c"]);
    assert_eq!(edited.items.len(), 1);
}

/// An agent that never comes up gives its card back; the hours a Mac sleeps are none of its ten
/// minutes, nor of the three hours a card may run.
#[test]
fn sleep_is_no_time_and_an_agent_that_never_came_gives_its_card_back() {
    let mut night = shift(vec![item("a", "/a", Agent::Claude), item("b", "/b", Agent::Claude)], Rules::default());
    let mut seen = world(&night);
    look(&mut night, &mut seen, T);
    let card = seen.cards.get_mut("a").unwrap();
    (card.now, card.session, card.worked) = (Now::Quiet { finished: false }, false, false);
    // The clock jumps two hours, then back one.
    assert!(night.step(&seen, T + 2 * HOUR).is_empty());
    assert!(night.step(&seen, T + HOUR).is_empty());
    let mut acts = Vec::new();
    for at in 1..130 {
        acts.extend(night.step(&seen, T + HOUR + at * 5_000));
    }
    assert!(acts.contains(&Act::Back { card: "a".into() }));
    let mut runs = night.clone();
    night.came_back("a", true, T + 2 * HOUR);
    assert_eq!(names(look(&mut night, &mut seen, T + 2 * HOUR)), ["b"]);
    assert_eq!(night.items[0].stage, Stage::Back);

    // An agent runs in its tab all the same: the card stays there and waits for the user.
    runs.came_back("a", false, T + 2 * HOUR);
    assert!(!runs.step(&seen, T + 2 * HOUR).contains(&Act::Back { card: "a".into() }));
    assert_eq!((runs.items[0].stage, runs.items[0].ask, runs.items[0].held), (Stage::Running, Some(Ask::Idle), true));
}

/// The hours are the clock's, over midnight and over the night the clocks move: a shift set within
/// them starts at once, one set before them at their start, and it ends at the hour set.
#[test]
fn the_hours_follow_the_clock() {
    use chrono::{Local, TimeZone, Timelike};
    let at = |month, day, hour| Local.with_ymd_and_hms(2026, month, day, hour, 30, 0).earliest().unwrap().timestamp_millis() as u64;
    let clock = |ms: u64| Local.timestamp_millis_opt(ms as i64).unwrap().hour();
    let rules = Rules::default();
    for (month, day) in [(12, 24), (3, 28), (10, 24), (3, 7), (10, 31)] {
        let evening = at(month, day, 20);
        let (starts, ends) = rules.hours(evening).unwrap();
        assert_eq!((clock(starts), clock(ends)), (23, 7));
        assert!(starts > evening && ends > starts && ends - starts <= 9 * HOUR);
        let inside = at(month, day, 23);
        let (starts, ends) = rules.hours(inside).unwrap();
        assert_eq!((starts, clock(ends)), (inside, 7));
    }
    assert!(!Rules { from: 60, to: 60, ..rules }.fits());
}

/// The hours a card waits for its limit's refill are no work of its: counted, they made it a long
/// one, and its agent was given a second card beside it at the refill. One whose tab is gone can't
/// go on: it waits on the user, and its agent goes on with the next.
#[test]
fn a_cut_cards_wait_is_no_work_and_one_without_a_tab_frees_its_agent() {
    for (goes, next) in [(true, Vec::<String>::new()), (false, vec!["b".to_string()])] {
        let mut night = shift(vec![item("a", "/a", Agent::Claude), item("b", "/b", Agent::Claude)], Rules::default());
        let mut seen = world(&night);
        assert_eq!(pass(&mut night, &mut seen, T, T + 30 * MINUTE_MS), ["a"]);
        let resets = T + 30 * MINUTE_MS + if goes { 4 * HOUR } else { 10 * MINUTE_MS };
        put(&mut seen, "a", Column::Claude, Now::Cut { at: T + 30 * MINUTE_MS, resets: Some(resets), goes }, T);
        assert_eq!(pass(&mut night, &mut seen, T + 30 * MINUTE_MS, T + 2 * HOUR), next, "{goes}");
        assert!(!night.items[0].long);
        if goes {
            assert_eq!(pass(&mut night, &mut seen, T + 2 * HOUR, resets - 5_000), next);
            assert!(!night.items[0].long && night.items[0].takes_agent());
        }
    }
}
