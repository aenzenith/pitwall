//! The tab tools on real tabs (a login shell each, as the panel opens them): what a session may
//! close, write into or start again, and what it may never reach.

use super::*;
use crate::core::terminal::Launch;

/// The calling session: one Pitwall can tell, none of the laps'.
const CALLER: &str = "0b7f9a52-4a0e-4c38-9d1e-6f1f3c1c9a01";

fn wait_for(mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(20);
    while Instant::now() < deadline {
        if done() {
            return true;
        }
        thread::sleep(Duration::from_millis(50));
    }
    false
}

/// Each case is a tab the call must leave as it was: another project's, the laps' own, an
/// administrator's, a pinned one, one at work; a shell takes no message and no session is started
/// in a shell that runs a program. A call from a session Pitwall can't tell acts on nothing.
#[test]
fn a_tab_tool_reaches_only_the_tabs_it_may() {
    let pad = paddock(true);
    let (alpha, beta) = (pad.project("alpha"), pad.project("beta"));
    let mut settings = pad.core.settings();
    for tool in ["tab_open", "tab_close", "tab_send", "tab_wake", "tab_pin", "tab_rename"] {
        settings.radio.tools.insert(tool.into(), true);
    }
    pad.core.set_settings(settings);
    let core = &pad.core;
    let project = core.radio_project(&alpha).unwrap();
    let call = |tool: &str, session: Option<&str>, args: Value| core.radio_tab(Agent::Claude, &project, tool, session, &args).0;
    let open = |id: u64| core.lock().terminal_list.iter().any(|view| view.id == id);
    let shell = |path: &str| core.open_terminal(path, false, Some((80, 24))).unwrap().id;

    let idle = shell(&alpha);
    let pinned = shell(&alpha);
    core.pin_terminal(pinned, true);
    let admin = shell(&alpha);
    core.mark_elevated(admin);
    let busy = shell(&alpha);
    // A Claude tab whose agent ended there, its session seen, its shell running a program now.
    let ended = shell(&alpha);
    let other = shell(&beta);
    let laps = core.open_terminal_apart(&alpha, &Launch::Shell { shell: None, elevated: false }, "lap".into(), Some((80, 24)), None).unwrap().id;
    {
        let mut inner = core.lock();
        inner.terminal_list.iter_mut().find(|view| view.id == ended).unwrap().kind = "claude".into();
        inner.tab_seen.insert(ended, (Agent::Claude, "5c2d0d8e-2f5b-4d7e-9a43-1f2b3c4d5e6f".into()));
    }
    let all = [idle, pinned, admin, busy, ended, other, laps];
    assert!(wait_for(|| all.iter().all(|id| !core.terminal_buffer(*id).data.is_empty() && !core.terminal_busy(*id, &mut None))), "the shells never came to rest");
    for id in [busy, ended] {
        core.write_terminal(id, "sleep 30\r");
    }
    assert!(wait_for(|| core.terminal_busy(busy, &mut None) && core.terminal_busy(ended, &mut None)), "the programs never started");

    // The list holds this project's tabs alone.
    let listed = call("tab_list", Some(CALLER), json!({})).text;
    for id in [idle, pinned, admin, busy, ended] {
        assert!(listed.contains(&format!("- tab {id}:")), "tab {id} is missing from the list:\n{listed}");
    }
    for id in [other, laps] {
        assert!(!listed.contains(&format!("- tab {id}:")), "tab {id} is listed:\n{listed}");
    }

    // Nothing is written to a shell, nor any session started in one that runs a program.
    let before = core.terminal_buffer(idle).data;
    call("tab_send", Some(CALLER), json!({ "tabs": [idle, ended, other, laps], "text": "echo PITWALL-MARK" }));
    assert!(call("tab_wake", Some(CALLER), json!({ "tab": ended })).error);
    assert!(call("tab_wake", Some(CALLER), json!({ "tab": idle })).error);
    thread::sleep(Duration::from_millis(500));
    assert_eq!(core.terminal_buffer(idle).data, before, "a shell was written to");
    for id in [ended, other, laps] {
        let shown = core.terminal_buffer(id).data;
        assert!(!shown.contains("PITWALL-MARK") && !shown.contains("--resume"), "tab {id} was written to");
    }

    // No shell is opened, and the bounds hold before anything starts: four opens a minute, eight
    // of the radio's tabs standing in a project.
    let extra: Vec<u64> = (0..3).map(|_| shell(&alpha)).collect();
    let tabs = core.lock().terminal_list.len();
    assert!(call("tab_open", Some(CALLER), json!({ "kind": "shell" })).error);
    core.lock().radio.opens.insert(CALLER.into(), std::iter::repeat_n(Instant::now(), 4).collect());
    assert!(call("tab_open", Some(CALLER), json!({ "kind": "claude" })).error, "a fifth tab in a minute opened");
    core.lock().radio.opens.clear();
    for view in core.lock().terminal_list.iter_mut().filter(|view| view.path == alpha && !view.apart) {
        view.by = Some(Agent::Claude);
    }
    assert!(call("tab_open", Some(CALLER), json!({ "kind": "claude" })).error, "a ninth tab of the radio's opened");
    for view in core.lock().terminal_list.iter_mut() {
        view.by = None;
    }
    assert_eq!(core.lock().terminal_list.len(), tabs, "a tab was opened");
    for id in extra {
        core.close_terminal(id);
    }

    // Another project's tab, the laps' own and an administrator's take nothing.
    for id in [other, laps] {
        assert!(call("tab_pin", Some(CALLER), json!({ "tab": id })).error);
        assert!(call("tab_rename", Some(CALLER), json!({ "tab": id, "name": "taken" })).error);
    }
    assert!(call("tab_pin", Some(CALLER), json!({ "tab": admin })).error);
    assert!(core.lock().terminal_list.iter().all(|view| view.name != "taken" && (view.id == pinned || !view.pinned)));

    // A session Pitwall can't tell closes nothing.
    assert!(call("tab_close", None, json!({ "tabs": [idle] })).error);
    assert!(open(idle));

    // Of all asked, only the idle shell closes; the busy one with `force` alone.
    call("tab_close", Some(CALLER), json!({ "tabs": [other, laps, pinned, admin, busy, idle] }));
    assert!(wait_for(|| !open(idle)), "the idle shell stayed open");
    for id in [other, laps, pinned, admin, busy] {
        assert!(open(id), "tab {id} was closed");
    }
    call("tab_close", Some(CALLER), json!({ "tabs": [busy], "force": true }));
    assert!(wait_for(|| !open(busy)), "`force` left the busy shell open");

    for id in [pinned, admin, ended, other, laps] {
        core.close_terminal(id);
    }
}

/// What a program in a tab says of itself over OSC 7501 is unsigned, and anything there may write
/// it: it reaches the tab's view through its holder, cut out of what the terminal shows, and nothing
/// goes by it. A Claude tab whose shell runs a program that claims to be an idle Claude still takes
/// no message and closes with `force` alone; once its shell holds the terminal again, what the
/// program said goes.
#[cfg(unix)]
#[test]
fn a_programs_word_in_a_tab_is_shown_and_opens_nothing() {
    let pad = paddock(true);
    let alpha = pad.project("alpha");
    let mut settings = pad.core.settings();
    for tool in ["tab_close", "tab_send"] {
        settings.radio.tools.insert(tool.into(), true);
    }
    pad.core.set_settings(settings);
    let core = &pad.core;
    let project = core.radio_project(&alpha).unwrap();
    let call = |tool: &str, args: Value| core.radio_tab(Agent::Claude, &project, tool, Some(CALLER), &args).0;
    let open = |id: u64| core.lock().terminal_list.iter().any(|view| view.id == id);
    let program = |id: u64| core.lock().terminal_list.iter().find(|view| view.id == id).and_then(|view| view.program.clone());

    let tab = core.open_terminal(&alpha, false, Some((80, 24))).unwrap().id;
    core.lock().terminal_list.iter_mut().find(|view| view.id == tab).unwrap().kind = "claude".into();
    assert!(wait_for(|| !core.terminal_buffer(tab).data.is_empty() && !core.terminal_busy(tab, &mut None)), "the shell never came to rest");
    // One job of its own that says it and goes on, as an agent's process holds the terminal.
    core.write_terminal(tab, "sh -c \"printf '\\033]7501;state=idle:app=claude-code:msg=eA==\\007'; sleep 30\"\r");
    assert!(wait_for(|| program(tab).is_some_and(|said| said.state == "idle" && said.agent == Agent::Claude)), "the report never reached the tab");
    assert!(!core.terminal_buffer(tab).data.contains("\x1b]7501"), "the report reached the terminal");
    assert!(core.terminal_busy(tab, &mut None));

    call("tab_send", json!({ "tabs": [tab], "text": "echo PITWALL-MARK" }));
    call("tab_close", json!({ "tabs": [tab] }));
    thread::sleep(Duration::from_millis(500));
    assert!(open(tab), "a program's word closed the tab");
    assert!(!core.terminal_buffer(tab).data.contains("PITWALL-MARK"), "a program's word let a message in");

    core.write_terminal(tab, "\x03");
    assert!(wait_for(|| program(tab).is_none()), "what the program said outlived it");
    core.close_terminal(tab);
}

/// A Codex turn asleep in Persistent mode (`clock.sleep`, up to 12 hours) writes nothing, and past
/// the working window the scan reads it idle, its turn still open: its tab stays at work, so
/// `tab_close` closes it only with `force`, `tab_wait` waits on and Delta isn't told it is done.
/// Once its turn is over (or its process gone) it is idle again.
#[test]
fn a_codex_turn_asleep_is_at_work_to_the_tab_tools() {
    use super::super::tab_tools::agent_stand;
    use crate::codex::HookWord;
    let read = |phase: SessionPhase, turn_open: bool| SessionState {
        id: "01a28002-6590-7e41-8c3e-f005e80bfe00".into(),
        agent: Agent::Codex,
        path: "/tmp/alpha".into(),
        folder: None,
        title: None,
        phase,
        turn: None,
        since: Some(now_ms() - 6 * 60_000),
        hooked: true,
        ended: false,
        tool: None,
        subagents: 0,
        helping: 0,
        interrupted: false,
        background: None,
        turn_open,
    };

    let asleep = read(SessionPhase::Idle, true);
    let (state, working, dialog) = agent_stand(Agent::Codex, Some(&asleep), None, asleep.since.map(HookWord::Working));
    assert!(working && !dialog, "{state}");
    assert!(state.starts_with("working since"), "{state}");
    let (state, working, _) = agent_stand(Agent::Codex, Some(&read(SessionPhase::Idle, false)), None, Some(HookWord::Idle));
    assert!(!working && state == "idle", "{state}");
    // The scan's word is the hook's of before: with none now (a turn it never told of, a process
    // it says nothing of) the tab is no more idle to these tools than it is to `tab_send`.
    let (state, working, _) = agent_stand(Agent::Codex, Some(&read(SessionPhase::Idle, false)), None, None);
    assert!(working, "{state}");
    // A turn over whose subagent went quiet: the hook's word is of that same end, the scan let the
    // subagent go, and the tab with it, or one whose `SubagentStop` never came would hold it for good.
    let over = SessionState { turn: Some(crate::claude::Turn { kind: crate::claude::TurnKind::Finished, at: 5_000 }), since: Some(5_000), helping: 1, ..read(SessionPhase::Waiting, false) };
    let (state, working, _) = agent_stand(Agent::Codex, Some(&over), None, Some(HookWord::Working(5_000)));
    assert!(!working, "{state}");
    // The same moment with no subagent left: a prompt right after that end, both of one tick of a
    // coarse clock. It is at work, not over.
    let (state, working, _) = agent_stand(Agent::Codex, Some(&SessionState { helping: 0, ..over }), None, Some(HookWord::Working(5_000)));
    assert!(working, "{state}");
}

/// The scan leaves out a session quiet for a while once its project was looked at. Claude Code's
/// own status and the Codex hook's latest word tell of it then: an idle one is idle, one asleep in
/// its turn or at work is never closed or taken for done, and an open dialog stays one even where
/// the scan reads it otherwise. One neither tells of is never taken for idle.
#[test]
fn a_session_the_scan_left_out_stands_as_its_agent_says() {
    use super::super::tab_tools::agent_stand;
    use crate::codex::HookWord;

    // (agent, Claude Code's status, the hook's word, at work, a dialog)
    let cases = [
        (Agent::Claude, Some("idle"), None, false, false),
        (Agent::Claude, Some("shell"), None, false, false),
        (Agent::Claude, Some("busy"), None, true, false),
        (Agent::Claude, Some("waiting"), None, false, true),
        (Agent::Claude, None, None, true, false),
        (Agent::Codex, None, Some(HookWord::Idle), false, false),
        (Agent::Codex, None, Some(HookWord::Working(1)), true, false),
        (Agent::Codex, None, Some(HookWord::Dialog), false, true),
        (Agent::Codex, None, None, true, false),
    ];
    for (agent, status, word, at_work, shows_dialog) in cases {
        let (state, working, dialog) = agent_stand(agent, None, status, word);
        assert_eq!((working, dialog), (at_work, shows_dialog), "{agent:?} {status:?} {word:?}: {state}");
    }
}

/// A session that gave Claude something to do and waits for it reads where that Claude stands now,
/// not as it stood when its sessions were last read or scanned: a wait that ends on the "idle" of
/// before the message takes the answer of the turn before for this one's, and `tab_close` would
/// cut the work just begun.
#[cfg(unix)]
#[test]
fn a_wait_right_after_a_message_sees_claude_at_work() {
    use crate::claude::{Turn, TurnKind};

    let pad = paddock(true);
    let alpha = pad.project("alpha");
    let sessions = pad.tmp.path().join("claude").join("sessions");
    fs::create_dir_all(&sessions).unwrap();
    let core = &pad.core;
    let project = core.radio_project(&alpha).unwrap();
    let session = "6a1f2b3c-4d5e-4f60-8a9b-0c1d2e3f4a5b";
    let tab = core.open_terminal(&alpha, false, Some((120, 24))).unwrap().id;
    core.lock().terminal_list.iter_mut().find(|view| view.id == tab).unwrap().kind = "claude".into();
    assert!(wait_for(|| !core.terminal_buffer(tab).data.is_empty() && !core.terminal_busy(tab, &mut None)), "the shell never came up");
    core.write_terminal(tab, "sh -c 'while :; do sleep 1; done' claude\r");
    let shell = core.terminal_shells().into_iter().find(|(_, id, _)| *id == tab).map(|(shell, ..)| shell).unwrap();
    let mut agent = None;
    assert!(
        wait_for(|| {
            agent = process::process_table().and_then(|table| table.iter().find(|(_, info)| info.parent == shell && info.line.starts_with("sh -c ") && info.line.ends_with(" claude")).map(|(pid, _)| *pid));
            agent.is_some()
        }),
        "the stand-in never ran"
    );
    let agent = agent.unwrap();
    let says = |status: &str| fs::write(sessions.join(format!("{agent}.json")), json!({ "pid": agent, "sessionId": session, "cwd": alpha, "status": status, "entrypoint": "cli" }).to_string()).unwrap();
    let call = |tool: &str, args: Value| core.radio_tab(Agent::Claude, &project, tool, Some(CALLER), &args).0.text;
    let over = || call("tab_wait", json!({ "tabs": [tab], "seconds": 1 })).starts_with("Now:");

    says("idle");
    assert!(over(), "an idle one is waited for");
    says("busy");
    let mut taken = vec![over()];
    // The scan still holds the turn before: over, or on a permission given since.
    for kind in [TurnKind::Finished, TurnKind::Permission] {
        core.lock().scanned = vec![SessionState {
            id: session.into(),
            agent: Agent::Claude,
            path: alpha.clone(),
            folder: None,
            title: None,
            phase: SessionPhase::Waiting,
            turn: Some(Turn { kind, at: now_ms() }),
            since: Some(now_ms()),
            hooked: true,
            ended: false,
            tool: None,
            subagents: 0,
            helping: 0,
            interrupted: false,
            background: None,
            turn_open: false,
        }];
        taken.push(over());
    }
    assert_eq!(taken, [false, false, false], "the wait ended while Claude worked (left out of the scan, over there, on a permission there)");
    call("tab_close", json!({ "tabs": [tab] }));
    assert!(core.lock().terminal_list.iter().any(|view| view.id == tab), "closed while at work");
    says("idle");
    assert!(over(), "done, it is waited for still");
    core.close_terminal(tab);
}

/// The same of a Codex: its hook's event of the turn just begun is still in its folder, or was
/// taken in by the watcher and the scan not made yet, and the scan holds the turn before, over.
#[cfg(unix)]
#[test]
fn a_wait_right_after_a_message_sees_codex_at_work() {
    let pad = paddock(true);
    pad.folder("codex");
    let core = &pad.core;
    core.look_for_agents();
    assert!(core.agent_on(Agent::Codex));
    let alpha = pad.project("alpha");
    core.claude.lock().unwrap().rescan();
    core.follow_codex(std::slice::from_ref(&alpha));
    let project = core.radio_project(&alpha).unwrap();
    let codex = Path::new(&pad.folder("bin")).join("codex");
    std::os::unix::fs::symlink("/bin/sh", &codex).unwrap();

    let tab = core.open_terminal(&alpha, false, Some((120, 24))).unwrap().id;
    core.lock().terminal_list.iter_mut().find(|view| view.id == tab).unwrap().kind = "codex".into();
    assert!(wait_for(|| !core.terminal_buffer(tab).data.is_empty() && !core.terminal_busy(tab, &mut None)), "the shell never came up");
    core.write_terminal(tab, &format!("'{}' -c 'while :; do sleep 1; done'\r", codex.display()));
    let shell = core.terminal_shells().into_iter().find(|(_, id, _)| *id == tab).map(|(shell, ..)| shell).unwrap();
    let mut agent = None;
    assert!(
        wait_for(|| {
            agent = process::process_table().and_then(|table| table.iter().find(|(_, info)| info.parent == shell && process::is_codex(info)).map(|(pid, _)| *pid));
            agent.is_some()
        }),
        "the stand-in never ran"
    );
    let agent = agent.unwrap();
    let events = core.codex.lock().unwrap().events_dir().to_path_buf();
    let heard = |event: &str| crate::hooks::write_event(&events, &format!("event={event}\nsession_id=6a1f2b3c-4d5e-4f60-8a9b-0c1d2e3f4a5c\nppid={agent}\ncwd={alpha}\n")).unwrap();
    let call = |tool: &str, args: Value| core.radio_tab(Agent::Claude, &project, tool, Some(CALLER), &args).0.text;
    let over = || call("tab_wait", json!({ "tabs": [tab], "seconds": 1 })).starts_with("Now:");

    for event in ["SessionStart", "UserPromptSubmit", "Stop"] {
        heard(event);
    }
    core.codex_take_events();
    core.refresh_claude();
    assert!(over(), "one whose turn is over is waited for");

    heard("UserPromptSubmit");
    let in_its_folder = over();
    heard("Stop");
    core.codex_take_events();
    core.refresh_claude();
    heard("UserPromptSubmit");
    core.codex_take_events();
    let not_scanned = over();
    assert_eq!((in_its_folder, not_scanned), (false, false), "taken for done while at work (its event in the folder, taken in but not scanned)");
    call("tab_close", json!({ "tabs": [tab] }));
    assert!(core.lock().terminal_list.iter().any(|view| view.id == tab), "closed while at work");
    heard("Stop");
    assert!(over(), "done, it is waited for still");
    core.close_terminal(tab);
}

/// A session on the main account opens its own agent's tabs on the main account, not on the one
/// in use: a tab given no account takes the one in use, so the caller's main is named as such.
/// A tab of the other agent's, and a caller in no tab of Pitwall's, take the one in use.
#[test]
fn a_tab_the_radio_opens_runs_with_its_callers_account() {
    use super::super::tab_tools::caller_account;
    use crate::settings::ClaudeAccount;

    let pad = paddock(true);
    let alpha = pad.project("alpha");
    let side = pad.folder("claude-side");
    let core = &pad.core;
    let mut settings = core.settings();
    settings.accounts.others.push(ClaudeAccount { id: "5a1de".into(), name: "Side".into(), dir: side.clone(), shared: false, sync: false });
    settings.accounts.in_use = Some("5a1de".into());
    core.set_settings(settings);
    let accounts = core.settings().accounts;

    let id = core.open_terminal(&alpha, false, Some((80, 24))).unwrap().id;
    let view = |kind: &str, account: Option<&str>| {
        let mut inner = core.lock();
        let view = inner.terminal_list.iter_mut().find(|view| view.id == id).unwrap();
        view.kind = kind.into();
        view.account = account.map(str::to_string);
        view.clone()
    };

    // On the main account, its tabs run on it whatever is in use.
    for kind in ["claude", "chat", "shell"] {
        let own = view(kind, None);
        let account = caller_account(Agent::Claude, Agent::Claude, Some(&own));
        assert_eq!(account.as_deref(), Some(crate::accounts::MAIN), "a caller in a {kind} tab");
        assert!(crate::accounts::start_with(&accounts, account.as_deref()).unwrap().is_none(), "a caller in a {kind} tab got the account in use");
    }
    let own = view("codex", None);
    assert_eq!(caller_account(Agent::Codex, Agent::Codex, Some(&own)).as_deref(), Some(crate::accounts::MAIN));

    // On another account, on that one.
    let own = view("claude", Some("5a1de"));
    assert_eq!(caller_account(Agent::Claude, Agent::Claude, Some(&own)).as_deref(), Some("5a1de"));

    // Codex in a Claude account's shell runs on its main; a tab of the other agent's, or a caller
    // in none of Pitwall's tabs, takes the one in use.
    let own = view("shell", Some("5a1de"));
    assert_eq!(caller_account(Agent::Codex, Agent::Codex, Some(&own)).as_deref(), Some(crate::accounts::MAIN));
    assert_eq!(caller_account(Agent::Claude, Agent::Codex, Some(&own)), None);
    assert_eq!(caller_account(Agent::Claude, Agent::Claude, None), None);

    // A Codex chat runs on a Codex account of its own.
    let chat = crate::chat::ChatView { session: None, state: crate::chat::ChatState::Idle, title: None, remote: false, agent: Agent::Codex };
    let own = TerminalView { chat: Some(chat), ..view("chat", Some("c0dex")) };
    assert_eq!(caller_account(Agent::Codex, Agent::Codex, Some(&own)).as_deref(), Some("c0dex"));
    core.close_terminal(id);
}

/// `tab_open`'s `account` opens nothing with an account it can't work with: none of that name, its
/// folder gone, a Claude sign-in that ended or a Codex account never signed in. What it says names
/// accounts by their names alone, never a folder. A name in another letter case, or `main`, is taken.
#[test]
fn tab_open_refuses_an_account_it_cant_open_with() {
    use crate::accounts::login_end::LoginEnd;
    use crate::settings::ClaudeAccount;

    let pad = paddock(true);
    let alpha = pad.project("alpha");
    let (personal, codex_side) = (pad.folder("claude-personal"), pad.folder("codex-side"));
    let gone = pad.tmp.path().join("claude-gone").to_string_lossy().into_owned();
    fs::create_dir_all(pad.tmp.path().join("codex")).unwrap();
    let core = &pad.core;
    assert!(core.look_for_agents());
    let mut settings = core.settings();
    settings.radio.tools.insert("tab_open".into(), true);
    let account = |id: &str, name: &str, dir: &str| ClaudeAccount { id: id.into(), name: name.into(), dir: dir.into(), shared: false, sync: false };
    settings.accounts.others = vec![account("b17e", "Bireysel", &personal), account("90e0", "Old", &gone)];
    settings.agents.of_mut(crate::agent::Agent::Codex).accounts.others = vec![account("c0de", "Side", &codex_side)];
    core.set_settings(settings);
    let project = core.radio_project(&alpha).unwrap();
    let call = |args: Value| core.radio_tab(Agent::Claude, &project, "tab_open", Some(CALLER), &args).0;

    // Claude Code says when a sign-in ends: Pitwall asks it, and keeps what it said.
    let now = now_ms() as i64;
    let said = |logged_in: bool, ends_at: i64| {
        let mut inner = core.lock();
        inner.found.insert(Agent::Claude);
        inner.agent_versions.insert(Agent::Claude, (Instant::now(), Some("2.1.400".into())));
        inner.login_ends.insert("b17e".into(), (Instant::now(), Some(personal.clone()), LoginEnd { logged_in: Some(logged_in), ends_at: Some(ends_at) }));
    };

    let tabs = core.lock().terminal_list.len();
    type Case<'a> = (&'a str, Value, &'a str, Option<(bool, i64)>);
    let cases: [Case; 5] = [
        ("no such name", json!({ "kind": "claude", "account": "nobody" }), "no account named", None),
        ("its folder gone", json!({ "kind": "chat", "account": "Old" }), "isn't there any more", None),
        ("its sign-in ended", json!({ "kind": "claude", "account": "Bireysel" }), "ended on", Some((true, now - 60_000))),
        ("signed out", json!({ "kind": "chat", "account": "Bireysel" }), "isn't signed in", Some((false, now + 86_400_000))),
        ("Codex never signed in", json!({ "kind": "codex", "account": "Side" }), "isn't signed in", None),
    ];
    let root = pad.tmp.path().to_string_lossy().into_owned();
    for (case, args, says, sign_in) in cases {
        if let Some((logged_in, ends_at)) = sign_in {
            said(logged_in, ends_at);
        }
        let reply = call(args);
        assert!(reply.error, "{case}: opened");
        assert!(reply.text.contains(says), "{case}: {}", reply.text);
        assert!(reply.text.contains("Bireysel") && reply.text.contains("Side") && reply.text.contains("main"), "{case}: names no accounts: {}", reply.text);
        assert!(!reply.text.contains(&root) && !reply.text.contains("claude-") && !reply.text.contains("codex-side"), "{case}: told a folder: {}", reply.text);
    }
    assert_eq!(core.lock().terminal_list.len(), tabs, "a tab was opened");

    // Taken: the main one by `main`, another by its name in any letter case.
    said(true, now + 86_400_000);
    assert_eq!(core.tab_account(Agent::Claude, "MAIN").as_deref(), Ok(crate::accounts::MAIN));
    assert_eq!(core.tab_account(Agent::Claude, "bireysel").as_deref(), Ok("b17e"));
    fs::write(Path::new(&codex_side).join("auth.json"), "{}").unwrap();
    assert_eq!(core.tab_account(Agent::Codex, "side").as_deref(), Ok("c0de"));
    fs::write(pad.tmp.path().join("codex").join("auth.json"), "{}").unwrap();
    assert_eq!(core.tab_account(Agent::Codex, "main").as_deref(), Ok(crate::accounts::MAIN));
}
