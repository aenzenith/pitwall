//! Delta's line (`core/radio/pilot_tools.rs`, `core/assistant.rs`): only Delta's own process is
//! heard on it, each kind of act goes as Settings › Asistan says, a card runs only what the user
//! ticked, and an account removed takes Delta and the laps to the main account. Called past the
//! socket, as `radio_answer` hands a call of Delta's line on.

use super::super::super::laps::{Lap, LapKind, Place, When};
use super::*;
use crate::settings::{AssistantAllow, AssistantSettings};

/// Delta on, its kinds of act as `allow` says.
fn delta_on(pad: &Paddock, allow: AssistantAllow) {
    pad.core.assistant_set(AssistantSettings { on: true, allow, ..AssistantSettings::default() }).unwrap();
}

fn allow(board: &str) -> AssistantAllow {
    AssistantAllow { board: board.into(), ..AssistantAllow::default() }
}

/// A call on Delta's line that names a project acts on nothing unless it comes from Delta's own
/// process: no chat of Delta's runs here, so this test's own process is a stranger. No other
/// session reaches Delta's tools, and none names a project.
#[test]
fn only_deltas_own_process_is_heard_on_its_line() {
    let pad = paddock(true);
    let alpha = pad.project("alpha");
    delta_on(&pad, allow("self"));

    for ppid in [0, std::process::id()] {
        let caller = Caller { cwd: alpha.clone(), ppid };
        let reply = pad.core.radio_pilot_call(&caller, "board_add", &json!({ "project": "alpha", "title": "from a stranger" }));
        assert!(reply.error && reply.text.contains("Only Delta"), "{}", reply.text);
        let reply = pad.core.radio_pilot_call(&caller, "propose", &json!({ "title": "t", "actions": [{ "tool": "board_add", "project": "alpha" }] }));
        assert!(reply.error, "{}", reply.text);
    }
    assert!(pad.cards().is_empty(), "nothing was added");
    assert!(pad.core.snapshot().assistant.proposal.is_none(), "no card was put in front of the user");

    // On the radio's own line, Delta's tools are no tools, and a project named is no project.
    for tool in ["projects", "propose", "app_show", "quiet", "attention", "checkpoint_status", "git_log"] {
        let reply = pad.call(&alpha, tool, json!({ "title": "t", "actions": [], "on": true, "page": "board" }));
        assert!(reply.error, "{tool}: {}", reply.text);
    }
    let beta = pad.project("beta");
    assert!(!pad.call(&alpha, "board_add", json!({ "project": "beta", "title": "here" })).error);
    assert_eq!(pad.cards(), [(alpha, "here".to_string())]);
    assert!(pad.core.board_state().iter().all(|card| card.path != beta));
}

/// An act whose kind is "ask" runs only once the user ticked it, "off" never runs, "self" runs
/// at once; reading needs no word of the user's.
#[test]
fn each_kind_of_act_goes_as_the_settings_say() {
    let pad = paddock(true);
    let alpha = pad.project("alpha");
    let session = "0b5e7c1a-0000-4000-8000-0000000000d1";
    let add = |title: &str, ticked: bool| pad.core.pilot_run(Agent::Claude, "board_add", session, &json!({ "project": "alpha", "title": title }), ticked).0;

    delta_on(&pad, allow("ask"));
    assert!(add("unasked", false).error);
    assert!(!add("ticked", true).error);
    delta_on(&pad, allow("off"));
    assert!(add("switched off", true).error);
    delta_on(&pad, allow("self"));
    assert!(!add("by itself", false).error);
    assert_eq!(pad.cards(), [(alpha.clone(), "ticked".to_string()), (alpha, "by itself".to_string())]);

    // Reading needs no word of the user's.
    assert!(!pad.core.pilot_run(Agent::Claude, "projects", session, &json!({}), false).0.error);
    assert!(!pad.core.pilot_run(Agent::Claude, "board_list", session, &json!({ "project": "alpha" }), false).0.error);
}

/// Delta's card runs what the user ticked and nothing else, on the project it showed, and only
/// while the conversation that asked for it lasts; one whose project left the list runs nothing.
/// What runs is shown on the card as Pitwall reads it from the act, not only as Delta labelled it.
#[test]
fn a_card_runs_only_what_the_user_ticked() {
    let pad = paddock(true);
    let alpha = pad.project("alpha");
    delta_on(&pad, allow("ask"));
    let session = "0b5e7c1a-0000-4000-8000-0000000000d2";
    let actions = json!({ "title": "Three cards", "actions": [
        { "tool": "board_add", "project": "alpha", "args": { "title": "one" }, "label": "Add one" },
        { "tool": "board_add", "project": "alpha", "args": { "title": "two", "project": "beta", "force": true }, "label": "Add two" },
        { "tool": "board_add", "project": "alpha", "args": { "title": "three" }, "label": "Add three" },
    ] });
    let propose = || {
        let (reply, _) = pad.core.pilot_run(Agent::Claude, "propose", session, &actions, false);
        assert!(!reply.error, "{}", reply.text);
        let inner = pad.core.lock();
        (inner.assistant.proposal.clone().expect("the card waits"), inner.assistant.epoch)
    };
    let (card, epoch) = propose();
    assert!(pad.cards().is_empty(), "a card does nothing by itself");
    assert_eq!(card.items.iter().map(|item| item.path.as_str()).collect::<Vec<_>>(), [alpha.as_str(); 3]);
    // The project an act's own arguments name, and a `force`, are no part of it; the card shows
    // what runs.
    assert_eq!(card.items[1].args, json!({ "title": "two" }));
    assert_eq!(card.items[1].detail, "board_add · title: \"two\"");
    // Nothing stands on the card beside what runs, and what an act acts on is never cut away.
    let shown = |args: Value| {
        let (reply, _) = pad.core.pilot_run(Agent::Claude, "propose", session, &json!({ "title": "One", "actions": [{ "tool": "run_command", "project": "alpha", "args": args, "label": "Run" }] }), false);
        (!reply.error).then(|| pad.core.lock().assistant.proposal.clone().unwrap().items[0].detail.clone())
    };
    let filler = "harmless ".repeat(40);
    assert_eq!(shown(json!({ "aaa": filler, "bbb": filler, "ccc": filler, "ddd": filler, "name": "deploy" })).as_deref(), Some("run_command · name: \"deploy\""));
    assert_eq!(shown(json!({ "name": filler.repeat(3) })), None);
    // Two names that a page would draw alike are told apart.
    assert_eq!(shown(json!({ "name": "deploy prod" })).as_deref(), Some("run_command · name: \"deploy prod\""));
    assert_eq!(shown(json!({ "name": "deploy  prod" })).as_deref(), Some("run_command · name: \"deploy \\u{20}prod\""));
    assert_eq!(shown(json!({ "name": "deploy\u{200b}\nprod " })).as_deref(), Some("run_command · name: \"deploy\\u{200b}\\nprod\\u{20}\""));

    let told = pad.core.card_run(&card, vec![1, 7], Agent::Claude, epoch, session).expect("its conversation lasts");
    assert_eq!(pad.cards(), [(alpha.clone(), "two".to_string())]);
    assert!(told.contains("(1 of 3 ticked)") && told.contains("- done Add two"), "{told}");

    // A conversation let go meanwhile (cleared, turned off, set otherwise): nothing runs.
    let (card, epoch) = propose();
    pad.core.assistant_clear();
    assert!(pad.core.card_run(&card, vec![0, 1, 2], Agent::Claude, epoch, session).is_none());
    assert_eq!(pad.cards().len(), 1);

    // A project forgotten since the card came runs nothing of it.
    let (card, epoch) = propose();
    pad.core.remove_project(&alpha);
    let told = pad.core.card_run(&card, vec![0, 1, 2], Agent::Claude, epoch, session).unwrap();
    assert_eq!(pad.cards().len(), 1, "{:?}", pad.cards());
    assert_eq!(told.matches("its project is no longer the one on the card").count(), 3, "{told}");
}

/// A card answered with no chat of Delta's to tell runs nothing, and goes.
#[test]
fn a_card_with_no_conversation_runs_nothing() {
    let pad = paddock(true);
    pad.project("alpha");
    delta_on(&pad, allow("ask"));
    let actions = json!({ "title": "One card", "actions": [{ "tool": "board_add", "project": "alpha", "args": { "title": "one" } }] });
    assert!(!pad.core.pilot_run(Agent::Claude, "propose", "0b5e7c1a-0000-4000-8000-0000000000d3", &actions, false).0.error);
    let id = pad.core.snapshot().assistant.proposal.unwrap().id;
    pad.core.lock().assistant.tab = Some(u64::MAX);
    assert!(pad.core.assistant_answer(id, vec![0]).is_ok());
    assert!(pad.cards().is_empty());
    assert!(pad.core.snapshot().assistant.proposal.is_none());
}

/// `/clear` in Delta's chat begins another conversation: the card the one before put up goes
/// with it, and nothing of that card runs in the new one, not even a copy of it the user answers;
/// a card a call of the old one asks for after the clear never comes up.
#[test]
fn a_card_of_a_conversation_cleared_runs_nothing() {
    let pad = paddock(true);
    pad.project("alpha");
    delta_on(&pad, allow("ask"));
    let session = "0b5e7c1a-0000-4000-8000-0000000000d4";
    let actions = json!({ "title": "One card", "actions": [{ "tool": "board_add", "project": "alpha", "args": { "title": "one" } }] });
    let chat = u64::MAX;
    pad.core.lock().assistant.tab = Some(chat);
    let before = pad.core.lock().assistant.epoch;
    assert!(!pad.core.pilot_run(Agent::Claude, "propose", session, &actions, false).0.error);
    let card = pad.core.lock().assistant.proposal.clone().expect("the card waits");

    pad.core.assistant_reset(chat);
    let epoch = pad.core.lock().assistant.epoch;
    assert_ne!(epoch, before, "another conversation");
    assert!(pad.core.snapshot().assistant.proposal.is_none(), "the card went with its conversation");
    assert!(pad.core.assistant_answer(card.id, vec![0]).is_ok());

    // The old card, answered in the new conversation, runs nothing.
    assert!(pad.core.card_run(&card, vec![0], Agent::Claude, epoch, session).is_none());
    // A call the old conversation made before the clear puts up no card after it.
    assert!(pad.core.pilot_run_in(Agent::Claude, "propose", session, before, &actions, false).0.error);
    assert!(pad.core.snapshot().assistant.proposal.is_none());
    assert!(pad.cards().is_empty());
}

/// A correction on the card changes only the words its act offers (never the project, the tool
/// or another argument, never with a control character), and only of an act the user ticked:
/// one refused leaves nothing changed, and an act not ticked runs neither as it was nor corrected.
#[test]
fn a_correction_changes_only_the_words_of_a_ticked_act() {
    let pad = paddock(true);
    let alpha = pad.project("alpha");
    pad.project("beta");
    delta_on(&pad, allow("ask"));
    let session = "0b5e7c1a-0000-4000-8000-0000000000d5";
    let actions = json!({ "title": "Two cards", "actions": [
        { "tool": "board_add", "project": "alpha", "args": { "title": "one" }, "label": "Add one" },
        { "tool": "board_add", "project": "alpha", "args": { "title": "two" }, "label": "Add two" },
    ] });
    assert!(!pad.core.pilot_run(Agent::Claude, "propose", session, &actions, false).0.error);
    let (card, epoch) = {
        let inner = pad.core.lock();
        (inner.assistant.proposal.clone().expect("the card waits"), inner.assistant.epoch)
    };
    let edit = |at: usize, key: &str, value: &str| crate::core::CardEdit { at, key: key.into(), value: value.into() };

    for wrong in [edit(0, "project", "beta"), edit(0, "tool", "board_delete"), edit(0, "force", "true"), edit(0, "column", "done"), edit(7, "title", "x"), edit(0, "title", "one\u{1b}[2J")] {
        let key = wrong.key.clone();
        assert!(card.edited(&[0, 1], &[edit(0, "title", "fine"), wrong]).is_err(), "{key}");
    }

    let edited = card.edited(&[0], &[edit(0, "title", "one, corrected"), edit(1, "title", "two, corrected")]).unwrap();
    assert_eq!(edited.items.iter().map(|item| (item.tool.as_str(), item.path.as_str())).collect::<Vec<_>>(), [("board_add", alpha.as_str()); 2]);
    let told = pad.core.card_run(&edited, vec![0], Agent::Claude, epoch, session).unwrap();
    assert_eq!(pad.cards(), [(alpha, "one, corrected".to_string())]);
    assert!(told.contains("corrected its title") && told.contains("- not ticked: Add two"), "{told}");
}

/// Undo takes back what the last card did, but never a card the user changed since: that one is
/// theirs, stays as they left it, and Delta is told why.
#[test]
fn undo_leaves_a_card_the_user_changed() {
    let pad = paddock(true);
    let alpha = pad.project("alpha");
    delta_on(&pad, allow("ask"));
    let session = "0b5e7c1a-0000-4000-8000-0000000000d6";
    let actions = json!({ "title": "Two cards", "actions": [
        { "tool": "board_add", "project": "alpha", "args": { "title": "one" }, "label": "Add one" },
        { "tool": "board_add", "project": "alpha", "args": { "title": "two" }, "label": "Add two" },
    ] });
    assert!(!pad.core.pilot_run(Agent::Claude, "propose", session, &actions, false).0.error);
    let (card, epoch) = {
        let inner = pad.core.lock();
        (inner.assistant.proposal.clone().expect("the card waits"), inner.assistant.epoch)
    };
    pad.core.card_run(&card, vec![0, 1], Agent::Claude, epoch, session).unwrap();
    let ledger = pad.core.lock().assistant.undo.clone().expect("its acts may be undone");

    let one = pad.core.board_state().into_iter().find(|each| each.title == "one").unwrap();
    pad.core.board_edit(&one.id, "one, mine", "", &[]).unwrap();
    let told = pad.core.undo_run(&ledger).unwrap();
    assert_eq!(pad.cards(), [(alpha.clone(), "one, mine".to_string())]);
    assert!(told.contains("(1 of 2 undone)") && told.contains("- not undone Add one: the user changed the card"), "{told}");

    // Nor one they only moved, its words as they were.
    assert!(!pad.core.pilot_run(Agent::Claude, "propose", session, &actions, false).0.error);
    let card = pad.core.lock().assistant.proposal.clone().unwrap();
    pad.core.card_run(&card, vec![1], Agent::Claude, epoch, session).unwrap();
    let two = pad.core.board_state().into_iter().find(|each| each.title == "two").unwrap();
    pad.core.board_move(&two.id, "done", 0).unwrap();
    let ledger = pad.core.lock().assistant.undo.clone().unwrap();
    let told = pad.core.undo_run(&ledger).unwrap();
    assert!(pad.cards().contains(&(alpha, "two".to_string())) && told.contains("(0 of 1 undone)"), "{told}");
}

/// Removing an account takes what ran with it, Delta and the laps' jobs, to the main account.
#[test]
fn an_account_removed_takes_delta_and_the_laps_to_the_main_one() {
    let pad = paddock(true);
    let alpha = pad.project("alpha");
    pad.core.assistant_set(AssistantSettings { on: true, account: Some("work".into()), ..AssistantSettings::default() }).unwrap();
    let job = |name: &str, account: &str| Lap {
        name: name.into(),
        kind: LapKind::Agent,
        place: Place::Project { path: alpha.clone() },
        prompt: "Look".into(),
        when: When::Daily { at: "10:00".into(), days: Vec::new() },
        account: Some(account.into()),
        ..Lap::default()
    };
    pad.core.lap_save(job("nightly", "work")).unwrap();
    pad.core.lap_save(job("other", "studio")).unwrap();

    let uses = pad.core.account_uses(Agent::Claude, "work");
    assert!(uses.assistant);
    assert_eq!(uses.laps, ["nightly"]);
    assert!(!pad.core.account_uses(Agent::Codex, "work").assistant, "another agent's account of the same id is another account");

    pad.core.account_gone(Agent::Claude, "work");
    assert_eq!(pad.core.settings().assistant.account, None);
    let accounts: Vec<_> = pad.core.laps_state().laps.into_iter().map(|view| (view.lap.name, view.lap.account)).collect();
    assert!(accounts.contains(&("nightly".into(), Some(crate::accounts::MAIN.into()))));
    assert!(accounts.contains(&("other".into(), Some("studio".into()))));
    assert_eq!(pad.core.snapshot().assistant.notice, Some("account"));
}

/// `remember` comes to the user as Pitwall's card whatever its kind of act says (but "off"), and
/// `checkpoint_give` as the board's acts do; ticked, the line goes in at the end of the user's own
/// words, one line, and one with a line break goes nowhere.
#[test]
fn remember_and_checkpoint_give_wait_for_the_users_tick() {
    let pad = paddock(true);
    pad.project("alpha");
    let session = "0b5e7c1a-0000-4000-8000-0000000000d4";
    let run = |tool: &'static str, args: Value, ticked: bool| pad.core.pilot_run(Agent::Claude, tool, session, &args, ticked).0;
    let prompt = || pad.core.settings().assistant.prompt;

    // The board asks first; Delta's own app acts go by themselves, but for `remember`.
    delta_on(&pad, allow("ask"));
    assert_eq!(pad.core.settings().assistant.allow.app, "self");
    let reply = run("remember", json!({ "line": "Keep answers short." }), false);
    assert!(reply.error && reply.text.contains("propose card"), "{}", reply.text);
    let reply = run("checkpoint_give", json!({ "project": "alpha" }), false);
    assert!(reply.error && reply.text.contains("propose card"), "{}", reply.text);
    assert_eq!(prompt(), "");
    assert!(pad.cards().is_empty());

    assert!(!run("remember", json!({ "line": "  Keep   answers short. " }), true).error);
    assert!(!run("remember", json!({ "line": "Name the branch." }), true).error);
    assert!(run("remember", json!({ "line": "Two\nlines" }), true).error);
    assert_eq!(prompt(), "Keep answers short.\nName the branch.");

    // Switched off, not even a tick runs it.
    pad.core.assistant_set(AssistantSettings { on: true, allow: AssistantAllow { app: "off".into(), ..AssistantAllow::default() }, prompt: prompt(), ..AssistantSettings::default() }).unwrap();
    assert!(run("remember", json!({ "line": "Off now." }), true).error);
    assert_eq!(prompt(), "Keep answers short.\nName the branch.");
}

/// The morning brief goes once a day, within the hour after its time: its day is in Delta's record
/// before anything goes, so a second look that day finds it gone, a new start's too.
#[test]
fn the_morning_brief_goes_once_a_day() {
    use crate::settings::AssistantBrief;
    let pad = paddock(true);
    let settings = AssistantSettings { on: true, brief: AssistantBrief { on: true, at: "09:00".into() }, ..AssistantSettings::default() };
    let ready = |core: &Arc<Core>| {
        core.set_projects_dir(Some(pad.folder("projects")));
        core.assistant_set(settings.clone()).unwrap();
    };
    ready(&pad.core);
    let at = |days: u64| {
        let date = crate::clock::day_name(crate::clock::local_day(now_ms()).0 + days * 24 * 60 * 60 * 1000 + 12 * 60 * 60 * 1000);
        super::super::super::laps::when::on_day(&When::Daily { at: "09:00".into(), days: Vec::new() }, &date)[0]
    };
    let minute = 60 * 1000;

    assert_eq!(pad.core.assistant_brief_take(at(1) - minute), None, "not before its time");
    assert_eq!(pad.core.assistant_brief_take(at(1) + 20 * minute), Some("09:00".into()));
    assert_eq!(pad.core.assistant_brief_take(at(1) + 21 * minute), None, "once a day");

    // A new start reads the day from Delta's record.
    let (sink, _) = board_sink();
    let again = Core::new(
        CoreConfig {
            registry_dir: pad.tmp.path().join("registry"),
            claude_dir: pad.tmp.path().join("claude").join("projects"),
            codex_home: pad.tmp.path().join("codex"),
            antigravity_home: pad.tmp.path().join("antigravity"),
            settings_file: pad.tmp.path().join("config").join("settings.json"),
            claude_settings: pad.tmp.path().join("claude").join("settings.json"),
            legacy_registries: Vec::new(),
            title: "Pitwall".into(),
        },
        sink,
    );
    ready(&again);
    assert_eq!(again.assistant_brief_take(at(1) + 30 * minute), None, "the record holds the day");
    assert_eq!(again.assistant_brief_take(at(2) + 61 * minute), None, "more than an hour late, the day goes without");
    assert_eq!(again.assistant_brief_take(at(3) + 59 * minute), Some("09:00".into()), "the next day it goes again");

    // Off, or Delta off: nothing.
    again.assistant_set(AssistantSettings { brief: AssistantBrief { on: false, at: "09:00".into() }, ..settings.clone() }).unwrap();
    assert_eq!(again.assistant_brief_take(at(4) + minute), None);
}

/// `day_summary` tells figures by project and agent, from the day files alone: never a session's
/// name or id, nor the path of a folder no listed project holds.
#[test]
fn a_day_summary_tells_no_text_of_a_session() {
    let pad = paddock(true);
    let alpha = pad.project("alpha");
    delta_on(&pad, allow("ask"));
    let (session, other) = ("0b5e7c1a-0000-4000-8000-0000000000e1", "0b5e7c1a-0000-4000-8000-0000000000e2");
    let today = crate::clock::local_day(now_ms()).0;
    let yesterday = crate::clock::local_day(today - 1).0;
    let day = crate::clock::day_name(yesterday);
    let (start, half) = (yesterday + 10 * 60 * 60 * 1000, 30 * 60 * 1000);
    let lines = [
        json!({ "t": start, "path": alpha, "kind": "claude", "state": "working", "session": session, "title": "Secret plan for the launch" }),
        json!({ "t": start + half, "path": alpha, "kind": "claude", "state": "idle", "session": session, "title": "Secret plan for the launch" }),
        json!({ "t": start, "path": "/hidden/place/side-work", "kind": "codex", "state": "waiting", "session": other, "title": "Private chat" }),
        json!({ "t": start + half, "path": "/hidden/place/side-work", "kind": "codex", "state": "idle", "session": other, "title": "Private chat" }),
    ];
    let dir = pad.tmp.path().join("config").join("activity");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(format!("{day}.jsonl")), lines.iter().map(|line| format!("{line}\n")).collect::<String>()).unwrap();

    let reply = pad.core.pilot_run(Agent::Claude, "day_summary", "0b5e7c1a-0000-4000-8000-0000000000d5", &json!({ "from": day }), false).0;
    assert!(!reply.error, "{}", reply.text);
    assert!(reply.text.contains("alpha · Claude: 30 min worked"), "{}", reply.text);
    assert!(reply.text.contains("side-work · Codex: 0 min worked, 30 min waited"), "{}", reply.text);
    for never in ["Secret", "Private", session, other, "/hidden", alpha.as_str()] {
        assert!(!reply.text.contains(never), "{never} in {}", reply.text);
    }
    // Eight days at once are more than it tells.
    let week_ago = crate::clock::day_name(today - 8 * 24 * 60 * 60 * 1000);
    assert!(pad.core.pilot_run(Agent::Claude, "day_summary", "0b5e7c1a-0000-4000-8000-0000000000d5", &json!({ "from": week_ago, "to": day }), false).0.error);
}
