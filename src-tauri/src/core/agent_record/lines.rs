//! What every road starts Claude Code and Codex with: the line, the environment, what it is told
//! on its stdin.

use std::os::unix::process::CommandExt;

use serde_json::{json, Value};

use super::super::board::{Column, NewImage};
use super::super::radio::Caller;
use super::world::{core_in, record, World, ANTIGRAVITY, CLAUDE, CLAUDE_ENTRY, CODEX, CODEX_CHAT, CODEX_READ_ONLY, CODEX_SIDE};
use super::super::*;
use crate::accounts::login_end::LoginEnd;
use crate::chat::wire::ChatOutgoing;
use crate::chat::ChatState;
use crate::agent::antigravity::{AntigravityMode, AntigravityStart, Slug};
use crate::start::{ChatStart, CodexChatStart, Start};

/// The stand-ins a terminal tab starts: its shell, the agent, the shell that stays.
const TAB: usize = 3;
const MAIN: &str = crate::accounts::MAIN;
/// What would run, or read as an option, were it ever put into a line.
const PROMPT: &str = "--yolo $(touch pwned) `id` \"quoted\" it's\nand a second line; exit";
const PIXEL: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

const CLAUDE_MODELS: [Option<&str>; 5] = [None, Some("fable"), Some("opus"), Some("sonnet"), Some("haiku")];
const CLAUDE_MODES: [&str; 3] = ["normal", "plan", "acceptEdits"];
const CODEX_MODELS: [Option<&str>; 5] = [None, Some("gpt-6.1-sol"), Some("gpt-6.1-terra"), Some("gpt-6-astra"), Some("gpt-6-luna")];
const CODEX_MODES: [&str; 2] = ["normal", "readOnly"];

#[test]
fn every_road_starts_the_agents_as_it_did() {
    let test = concat!(module_path!(), "::every_road_starts_the_agents_as_it_did");
    record("lines", test, include_str!("lines.txt"), |world| {
        tabs(world);
        sessions_again(world);
        moves(world);
        cards(world);
        after_a_start(world);
        laps(world);
        mail(world);
        chats(world);
        delta(world);
        radio(world);
        clis(world);
    });
}

fn started(model: Option<&str>, mode: &str) -> String {
    format!("{}, {mode}", model.unwrap_or("no model"))
}

/// A tab of `agent` as "New Claude" and "New Codex" open it.
fn open(core: &Arc<Core>, path: &str, agent: Agent, start: Option<Start>, account: Option<&str>, prompt: Option<&str>, images: &[String]) -> u64 {
    let prompt = prompt.map(str::to_string);
    let opened = match agent {
        Agent::Claude => core.open_claude_terminal_with(path, start, None, account, prompt, images),
        Agent::Codex => core.open_codex_terminal_with(path, start, None, account, prompt, images),
        Agent::Antigravity => core.open_agent_terminal_with(path, Agent::Antigravity, start, None, account, prompt, images),
    };
    opened.unwrap().id
}

/// The account in use of each agent.
fn use_accounts(core: &Core, claude: Option<&str>, codex: Option<&str>) {
    let mut settings = core.settings();
    settings.accounts.in_use = claude.map(str::to_string);
    settings.agents.of_mut(crate::agent::Agent::Codex).accounts.in_use = codex.map(str::to_string);
    core.set_settings(settings);
}

fn tabs(world: &mut World) {
    let path = world.project.clone();
    world.part("A new tab");
    for (agent, models, modes) in [(Agent::Claude, CLAUDE_MODELS, &CLAUDE_MODES[..]), (Agent::Codex, CODEX_MODELS, &CODEX_MODES[..])] {
        for model in models {
            for mode in modes {
                let start = Start::chosen(Some(agent.id()), model, Some(mode));
                world.road(&format!("{}: {}", agent.id(), started(model, mode)), TAB, |core| open(core, &path, agent, Some(start), None, None, &[]));
            }
        }
    }
    for (agent, accounts) in [(Agent::Claude, &[MAIN, "side", "apart"][..]), (Agent::Codex, &[MAIN, "codex-side"][..])] {
        for account in accounts {
            world.road(&format!("{}: the account {account}", agent.id()), TAB, |core| open(core, &path, agent, None, Some(account), None, &[]));
        }
        let start = Start::chosen(Some(agent.id()), None, None);
        world.road(&format!("{}: a first prompt", agent.id()), TAB, |core| open(core, &path, agent, Some(start), None, Some(PROMPT), &[]));
        world.road(&format!("{}: a first prompt and an image", agent.id()), TAB, |core| open(core, &path, agent, Some(start), None, Some(PROMPT), &[PIXEL.into()]));
    }
    let start = Start::chosen(Some("antigravity"), None, None);
    world.road("antigravity: a first prompt", TAB, |core| open(core, &path, Agent::Antigravity, Some(start), None, Some(PROMPT), &[]));
    world.road("antigravity: a first prompt and an image", TAB, |core| open(core, &path, Agent::Antigravity, Some(start), None, Some(PROMPT), &[PIXEL.into()]));
    let start = Start::chosen(Some("antigravity"), Some("gemini-3.5-flash"), Some("plan"));
    world.road("antigravity: a model and a mode", TAB + 2, |core| open(core, &path, Agent::Antigravity, Some(start), None, None, &[]));
    world.road("a shell", 1, |core| core.open_terminal(&path, false, None).unwrap());

    use_accounts(&world.core, Some("side"), Some("codex-side"));
    for agent in Agent::ALL {
        world.road(&format!("{}: another account in use", agent.id()), TAB, |core| open(core, &path, agent, None, None, None, &[]));
    }
    world.road("a shell: another account in use", 1, |core| core.open_terminal(&path, false, None).unwrap());
    use_accounts(&world.core, None, None);

    let was = world.core.settings().project(&path);
    let own = ProjectSettings { claude_model: crate::start::Model::parse("opus"), claude_mode: crate::start::Mode::Plan, codex_model: crate::start::CodexModel::parse("gpt-6-luna"), codex_mode: crate::start::CodexMode::ReadOnly, ..was.clone() };
    world.core.set_project_settings(&path, own);
    for agent in Agent::ALL {
        world.road(&format!("{}: as its project says", agent.id()), TAB, |core| open(core, &path, agent, None, None, None, &[]));
    }
    world.core.set_project_settings(&path, was);
}

/// A card that says `session` was started read-only.
fn read_only_card(world: &World) -> String {
    let card = world.core.board_add(&world.project, "Read only", "", &[]).unwrap();
    let mut board = world.core.board();
    let held = board.cards.iter_mut().find(|held| held.id == card.id).unwrap();
    held.session = Some(CODEX_READ_ONLY.into());
    held.start = Some(Start::chosen(Some("codex"), None, Some("readOnly")));
    held.column = Column::Done;
    card.id
}

fn sessions_again(world: &mut World) {
    let path = world.project.clone();
    world.part("A session again");
    world.road("claude: from the history", TAB, |core| core.resume_claude(&path, CLAUDE));
    world.road("claude: from the phone", TAB, |core| core.resume_for_phone(&path, CLAUDE, Agent::Claude, None).unwrap());
    world.road("codex: from the history", TAB, |core| core.resume_codex(&path, CODEX));
    world.road("codex: from the phone", TAB, |core| core.resume_for_phone(&path, CODEX, Agent::Codex, None).unwrap());
    world.road("codex: kept in another account's home", TAB, |core| core.resume_codex(&path, CODEX_SIDE));
    // A click on one that ended: the Sessions page, the Overview.
    world.road("claude: clicked", TAB, |core| core.reveal_claude(&path, CLAUDE));
    world.road("codex: clicked", TAB, |core| core.reveal_claude(&path, CODEX));
    let mut settings = world.core.settings();
    settings.chat.open = "chat".into();
    world.core.set_settings(settings.clone());
    world.road("claude: clicked, where a click opens a chat", 1, |core| core.reveal_claude(&path, CLAUDE));
    settings.chat.open = "terminal".into();
    world.core.set_settings(settings);
    let card = read_only_card(world);
    world.road("codex: started read-only", TAB, |core| core.resume_codex(&path, CODEX_READ_ONLY));
    world.core.board_delete(&card);

    // The line typed at the prompt of a tab whose agent ended: no shell of its own.
    for (agent, session, mode) in [(Agent::Claude, CLAUDE, "normal"), (Agent::Codex, CODEX, "normal"), (Agent::Codex, CODEX, "readOnly")] {
        for account in [MAIN, if agent == Agent::Claude { "side" } else { "codex-side" }] {
            let tab = open(&world.core, &path, agent, Some(Start::chosen(Some(agent.id()), None, Some(mode))), Some(account), None, &[]);
            let title = format!("{}: woken in its tab, {mode}, the account {account}", agent.id());
            world.seen(&format!("{title}: the tab"), TAB);
            world.road(&title, 1, |core| assert!(core.wake_terminal(tab, agent, session)));
        }
    }
}

/// Claude Code of every account is signed in, as it told.
fn sign_in(core: &Core) {
    let mut inner = core.lock();
    inner.agent_versions.insert(Agent::Claude, (Instant::now(), Some("2.1.400".into())));
    let dirs: Vec<(String, Option<String>)> = inner.settings.accounts.others.iter().map(|account| (account.id.clone(), Some(account.dir.clone()))).chain([(MAIN.to_string(), None)]).collect();
    for (id, dir) in dirs {
        inner.login_ends.insert(id, (Instant::now(), dir, LoginEnd { logged_in: Some(true), ends_at: None }));
    }
}

fn moves(world: &mut World) {
    let path = world.project.clone();
    let stay = world.root.join("stay");
    world.part("A session to another account");
    sign_in(&world.core);
    for (session, what) in [(CLAUDE, "one with a log"), ("9d0e1f2a-3b4c-4d5e-8f60-718293a4b5c6", "one with no turn yet")] {
        for (from, to) in [(MAIN, "side"), ("side", MAIN)] {
            fs::write(&stay, session).unwrap();
            let tab = open(&world.core, &path, Agent::Claude, Some(Start::chosen(None, Some("sonnet"), Some("plan"))), Some(from), None, &[]);
            let title = format!("claude: a terminal, {what}, {from} to {to}");
            world.seen(&format!("{title}: before"), 2);
            fs::remove_file(&stay).unwrap();
            // The shell the old tab stays with and the new tab start side by side.
            world.road_in_any_order(&title, TAB + 1, |core| core.terminal_move(tab, to).unwrap());
        }
    }
    for (from, to) in [(MAIN, "side"), ("side", MAIN)] {
        let chat = chat(&world.core, &path, ChatOpen { account: Some(from.into()), session: Some(CLAUDE.into()), ..ChatOpen::default() });
        let title = format!("claude: a chat, {from} to {to}");
        world.seen(&format!("{title}: before"), 1);
        ready(&world.core, chat);
        world.road(&title, 1, |core| core.tab_move(chat, to).unwrap());
    }
}

fn cards(world: &mut World) {
    let path = world.project.clone();
    world.part("A card");
    let card = |world: &World| world.core.board_add(&path, "update", "the note's\n\"words\" [Image #1]", &[NewImage { n: 1, data: PIXEL.into() }]).unwrap().id;
    let choices = [
        ("as its project says", Give::New, None),
        ("planned", Give::Plan, None),
        ("to Claude", Give::New, Some(Start::chosen(None, Some("haiku"), Some("acceptEdits")))),
        ("to Codex", Give::New, Some(Start::chosen(Some("codex"), None, None))),
        ("to Codex read-only", Give::New, Some(Start::chosen(Some("codex"), Some("gpt-6.1-terra"), Some("readOnly")))),
    ];
    for (what, give, start) in choices {
        let id = card(world);
        world.road(what, TAB, |core| core.board_give_with(&id, give, start, None).unwrap());
        world.core.board_delete(&id);
    }

    let was = world.core.settings().project(&path);
    world.core.set_project_settings(&path, ProjectSettings { agent: Agent::Codex.into(), codex_mode: crate::start::CodexMode::ReadOnly, ..was.clone() });
    for (what, give) in [("as its Codex project says", Give::New), ("planned in its Codex project", Give::Plan)] {
        let id = card(world);
        world.road(what, TAB, |core| core.board_give(&id, give, None).unwrap());
        world.core.board_delete(&id);
    }
    world.core.set_project_settings(&path, was);

    // The hook heard each end: no process of the machine's own has a say in it.
    let ended = |core: &Core, agent: Agent, session: &str| {
        let over = SessionState { id: session.into(), agent, path: path.clone(), folder: None, title: None, phase: SessionPhase::Idle, turn: None, since: None, hooked: true, ended: true, tool: None, subagents: 0, helping: 0, interrupted: false, background: None, turn_open: false };
        core.lock().scanned.push(over);
    };
    for (agent, session, mode) in [(Agent::Claude, CLAUDE, "plan"), (Agent::Codex, CODEX, "normal"), (Agent::Codex, CODEX_SIDE, "readOnly")] {
        let id = card(world);
        if let Some(held) = world.core.board().cards.iter_mut().find(|held| held.id == id) {
            held.session = Some(session.into());
            held.start = Some(Start::chosen(Some(agent.id()), None, Some(mode)));
            held.given_at = Some(now_ms());
        }
        ended(&world.core, agent, session);
        let name = world.named(session);
        world.road(&format!("going on with {name}, started in {mode}"), TAB, |core| core.board_give(&id, Give::Continue, None).unwrap());
        world.core.board_delete(&id);
    }

    let mut settings = world.core.settings();
    (settings.chat.open, settings.chat.codex_open, settings.chat.antigravity_open) = ("chat".into(), "chat".into(), "chat".into());
    world.core.set_settings(settings.clone());
    // Each agent that takes a card into a chat of its own.
    for agent in Agent::ALL.into_iter().filter(|agent| agent.caps().chat && agent.caps().follows()) {
        let id = card(world);
        let start = Start::chosen(Some(agent.id()), None, None);
        let title = format!("to a chat of {}", agent.id());
        let give = |core: &Arc<Core>| core.board_give_with(&id, Give::New, Some(start), None).unwrap();
        if agent == Agent::Claude { world.road(&title, 1, give) } else { world.turn(&title, give) };
        world.core.board_delete(&id);
    }
    (settings.chat.open, settings.chat.codex_open) = ("terminal".into(), "terminal".into());
    world.core.set_settings(settings);
}

/// What a quit and an update's restart wrote down, opened again by the next start.
fn after_a_start(world: &mut World) {
    let tabs = [
        ("claude: the main account", json!({ "session": CLAUDE, "account": MAIN })),
        ("claude: another account", json!({ "session": CLAUDE, "account": "side" })),
        ("claude: its holder gone", json!({ "session": null, "held": { "id": "gone", "session": CLAUDE } })),
        ("claude: a chat", json!({ "session": CLAUDE, "kind": "chat" })),
        ("codex", json!({ "session": CODEX, "agent": "codex" })),
        ("codex: read-only, another account", json!({ "session": CODEX_SIDE, "agent": "codex", "account": "codex-side", "readOnly": true })),
        ("codex: its holder gone, read-only", json!({ "session": null, "agent": "codex", "readOnly": true, "held": { "id": "gone", "session": CODEX } })),
        ("codex: a chat", json!({ "session": CODEX_CHAT, "agent": "codex", "kind": "chat" })),
        ("a shell", json!({ "session": null })),
    ];
    // The project's chats no longer allowed: each goes on in a terminal.
    let barred = [tabs[3].clone(), tabs[7].clone()].map(|(what, tab)| (format!("{what}, chats no longer allowed"), tab, false));
    let tabs: Vec<(String, Value, bool)> = tabs.map(|(what, tab)| (what.to_string(), tab, true)).into_iter().chain(barred).collect();
    for (part, update) in [("After a quit", false), ("After an update's restart", true)] {
        world.part(part);
        for (what, tab, allowed) in &tabs {
            let count = match (tab["kind"].is_null(), tab["session"].is_null() && tab["held"].is_null()) {
                (false, _) if *allowed => 1,
                (_, true) => 1,
                _ => TAB,
            };
            let mut tab = tab.clone();
            let (file, record) = if update {
                tab.as_object_mut().unwrap().extend(json!({ "path": world.project, "name": "", "cut": false, "cols": 80, "rows": 24, "scrollback": "" }).as_object().unwrap().clone());
                ("restore.json", json!({ "v": 1, "at": now_ms(), "version": "9.9.9", "window": false, "servers": [], "commands": [], "tabs": [tab] }))
            } else {
                ("last-session.json", json!({ "v": 1, "at": now_ms(), "projects": [{ "path": world.project, "tabs": [tab] }] }))
            };
            fs::write(world.root.join("config").join(file), record.to_string()).unwrap();
            let next = core_in(&world.root, Arc::new(|_| {}));
            next.lock().settings.projects.get_mut(&world.project).expect("the project has settings").chat_trusted = *allowed;
            next.reattach_holders();
            if update {
                next.restore().expect("the record wasn't read");
            } else {
                next.resume_start(false);
                next.resume_restore(false);
            }
            let before = std::mem::replace(&mut world.core, next);
            world.road(what, count, |_| ());
            std::mem::replace(&mut world.core, before).dispose();
        }
    }
}

fn laps(world: &mut World) {
    world.part("A lap");
    let jobs = [
        (Agent::Claude, json!({}), None),
        (Agent::Claude, json!({ "model": "opus", "mode": "plan" }), Some("side")),
        (Agent::Codex, json!({ "agent": "codex" }), None),
        (Agent::Codex, json!({ "agent": "codex", "codex": { "model": "gpt-6-astra", "mode": "readOnly" } }), Some("codex-side")),
    ];
    let mut kept = Vec::new();
    for (place, count) in [("tab", TAB), ("background", 1)] {
        for (agent, start, account) in &jobs {
            let job = json!({
                "id": "", "name": "A lap", "kind": "agent", "place": { "kind": "project", "path": world.project }, "start": start, "account": account,
                "prompt": PROMPT, "when": { "kind": "once", "at": now_ms() + 86_400_000 }, "where": place,
            });
            let lap = world.core.lap_save(serde_json::from_value(job).unwrap()).unwrap();
            let title = format!("{}: in {place}, the account {}", agent.id(), account.unwrap_or("in use"));
            world.road(&title, count, |core| core.lap_run_now(&lap.id).unwrap());
            let _ = world.core.lap_stop(&lap.id);
            let core = Arc::clone(&world.core);
            assert!(process::wait_until(Duration::from_secs(20), || core.lap_runs(&lap.id).iter().all(|run| run.ended_at.is_some())), "the lap goes on");
            world.close();
            kept.push((title, lap.id, agent, account.is_some()));
        }
    }

    // Each run's session opened again from its result, as the next Pitwall finds it kept.
    world.core.dispose();
    for (_, lap, agent, side) in &kept {
        let file = world.root.join(format!("config/lap-runs/{lap}.json"));
        let mut runs: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        let session = match (agent, side) {
            (Agent::Claude, _) => CLAUDE,
            (Agent::Codex, false) => CODEX,
            (Agent::Codex, true) => CODEX_SIDE,
            (Agent::Antigravity, _) => unreachable!("Antigravity runs no lap job here"),
        };
        runs.as_array_mut().unwrap_or_else(|| panic!("{file:?}"))[0]["session"] = json!(session);
        fs::write(&file, runs.to_string()).unwrap();
    }
    world.core = core_in(&world.root, Arc::new(|_| {}));
    sign_in(&world.core);
    world.core.laps_test_due(now_ms());
    for (title, lap, _, _) in kept {
        let run = world.core.lap_runs(&lap)[0].id.clone();
        world.road(&format!("{title}: its session from the result"), TAB, |core| core.lap_terminal(&run, None).unwrap());
        world.core.lap_delete(&lap).unwrap();
    }
}

fn mail(world: &mut World) {
    world.part("A reply drafted for a mail");
    let path = world.project.clone();
    let was = world.core.settings().project(&path);
    world.road("in a project", 1, |core| core.mail_agent_ask(Some(&path), PROMPT).unwrap());
    world.core.set_project_settings(&path, ProjectSettings { agent: Agent::Codex.into(), codex_model: crate::start::CodexModel::parse("gpt-6-luna"), ..was.clone() });
    world.road("in a Codex project", 1, |core| core.mail_agent_ask(Some(&path), PROMPT).unwrap());
    world.core.set_project_settings(&path, was);
    world.road("in none", 1, |core| core.mail_agent_ask(None, PROMPT).unwrap());
    world.core.agent_set_on(Agent::Claude, false).unwrap();
    world.road("in none, Claude off", 1, |core| core.mail_agent_ask(None, PROMPT).unwrap());
    world.core.agent_set_on(Agent::Claude, true).unwrap();
}

/// A chat opened as the window opens it; its tab.
fn chat(core: &Arc<Core>, path: &str, open: ChatOpen) -> u64 {
    core.open_chat(path, open).unwrap().id
}

/// Chat `id`'s process answered what it was asked as it started.
fn ready(core: &Core, id: u64) {
    assert!(process::wait_until(Duration::from_secs(20), || core.chat_buffer(id, 0).is_ok_and(|chat| chat.state == ChatState::Idle)), "the chat never came up");
}

fn chats(world: &mut World) {
    let path = world.project.clone();
    world.part("A chat");
    let said = || Some(ChatOutgoing::text("Look at it".into()));
    let claude = |model: Option<&str>, mode: Option<&str>, effort: Option<&str>| ChatOpen { start: Some(ChatStart::of(model, mode, effort)), exact: true, ..ChatOpen::default() };
    let codex = |model: Option<&str>, mode: Option<&str>, effort: Option<&str>| ChatOpen { agent: Agent::Codex, codex: Some(CodexChatStart::of(model, mode, effort)), exact: true, prompt: said(), ..ChatOpen::default() };
    let mut roads: Vec<(String, ChatOpen)> = vec![("claude: as it starts by itself".into(), ChatOpen::default()), ("codex: as it starts by itself".into(), ChatOpen { agent: Agent::Codex, prompt: said(), ..ChatOpen::default() })];
    for model in CLAUDE_MODELS {
        roads.push((format!("claude: {}", started(model, "default")), claude(model, Some("default"), None)));
    }
    for mode in ["acceptEdits", "plan", "auto", "dontAsk", "bypassPermissions"] {
        roads.push((format!("claude: {}", started(None, mode)), claude(None, Some(mode), None)));
    }
    for effort in ["low", "medium", "high", "xhigh", "max"] {
        roads.push((format!("claude: {effort} effort"), claude(None, None, Some(effort))));
    }
    for model in CODEX_MODELS {
        roads.push((format!("codex: {}", started(model, "default")), codex(model, Some("default"), None)));
    }
    for mode in ["readOnly", "auto", "plan", "fullAccess"] {
        roads.push((format!("codex: {}", started(None, mode)), codex(None, Some(mode), None)));
    }
    for effort in ["low", "xhigh"] {
        roads.push((format!("codex: {effort} effort"), codex(None, None, Some(effort))));
    }
    roads.extend([
        ("claude: the account side".to_string(), ChatOpen { account: Some("side".into()), ..ChatOpen::default() }),
        ("claude: the account apart".into(), ChatOpen { account: Some("apart".into()), ..ChatOpen::default() }),
        ("claude: in a worktree".into(), ChatOpen { worktree: true, ..ChatOpen::default() }),
        ("claude: going on".into(), ChatOpen { session: Some(CLAUDE.into()), ..ChatOpen::default() }),
        ("claude: a fork".into(), ChatOpen { fork: Some((CLAUDE.into(), None)), ..ChatOpen::default() }),
        ("claude: a fork cut at an entry".into(), ChatOpen { fork: Some((CLAUDE.into(), Some(CLAUDE_ENTRY.into()))), ..ChatOpen::default() }),
        ("codex: the account codex-side".into(), ChatOpen { agent: Agent::Codex, account: Some("codex-side".into()), prompt: said(), ..ChatOpen::default() }),
        ("codex: going on".into(), ChatOpen { agent: Agent::Codex, session: Some(CODEX_CHAT.into()), prompt: said(), ..ChatOpen::default() }),
    ]);
    let antigravity = |model: Option<&str>, mode: AntigravityMode| ChatOpen { agent: Agent::Antigravity, antigravity: Some(AntigravityStart { model: model.and_then(Slug::parse), mode }), exact: true, prompt: said(), ..ChatOpen::default() };
    roads.extend([
        ("antigravity: as it starts by itself".to_string(), ChatOpen { agent: Agent::Antigravity, prompt: said(), ..ChatOpen::default() }),
        ("antigravity: asks before each step".into(), antigravity(None, AntigravityMode::Asks)),
        ("antigravity: planning first, with a model".into(), antigravity(Some("gemini-3.5-flash"), AntigravityMode::Plan)),
        ("antigravity: going on".into(), ChatOpen { agent: Agent::Antigravity, session: Some(ANTIGRAVITY.into()), prompt: said(), ..ChatOpen::default() }),
    ]);
    for (title, open) in roads {
        // An Antigravity chat asks `agy` for its models before a model is given, and for its
        // conversations twice before one goes on, as it is opened and right before it is loaded
        // (each through the user's shell).
        let asked = match open.agent {
            Agent::Antigravity if open.session.is_some() => 4,
            Agent::Antigravity if open.antigravity.is_some_and(|start| start.model.is_some()) => 2,
            _ => 0,
        };
        match open.agent {
            Agent::Claude => world.road(&title, 1, |core| chat(core, &path, open)),
            Agent::Codex | Agent::Antigravity => world.turns(&title, 1 + asked, |core| chat(core, &path, open)),
        };
    }

    let mut settings = world.core.settings();
    (settings.chat.mode, settings.chat.suggestions, settings.chat.hook_rows, settings.chat.continue_interrupted) = ("default".into(), false, true, true);
    let was = std::mem::replace(&mut settings.chat, world.core.settings().chat);
    let usual = std::mem::replace(&mut settings.chat, was);
    world.core.set_settings(settings.clone());
    world.road("claude: hook rows, no suggestions, a cut turn going on", 1, |core| chat(core, &path, ChatOpen::default()));
    settings.chat = usual;
    world.core.set_settings(settings);

    world.part("A chat going on in a terminal");
    let roads = [
        ("claude: one with a log", ChatOpen { session: Some(CLAUDE.into()), account: Some("side".into()), ..ChatOpen::default() }),
        ("claude: one with no turn yet", claude(Some("opus"), Some("plan"), None)),
        ("codex: one that writes", ChatOpen { prompt: None, ..codex(Some("gpt-6.1-sol"), Some("auto"), None) }),
        ("codex: one that reads alone", ChatOpen { prompt: None, ..codex(None, Some("readOnly"), None) }),
        ("codex: going on", ChatOpen { agent: Agent::Codex, session: Some(CODEX_CHAT.into()), ..ChatOpen::default() }),
        ("antigravity: going on, planning first", ChatOpen { agent: Agent::Antigravity, session: Some(ANTIGRAVITY.into()), antigravity: Some(AntigravityStart { model: None, mode: AntigravityMode::Plan }), exact: true, ..ChatOpen::default() }),
    ];
    for (title, open) in roads {
        // Of an Antigravity conversation, its CLI's list is read first (`agy conversations list`):
        // by the chat twice, as it opens and before it loads, by the terminal once.
        let asked = if open.agent == Agent::Antigravity { 2 } else { 0 };
        let id = chat(&world.core, &path, open);
        ready(&world.core, id);
        world.seen(&format!("{title}: the chat"), 1 + 2 * asked);
        world.road(title, TAB + asked, |core| core.chat_to_terminal(id).unwrap());
    }
}

fn delta(world: &mut World) {
    world.part("Delta");
    let roads = [
        ("claude", json!({ "agent": "claude" })),
        ("claude: a model and another account", json!({ "agent": "claude", "model": "sonnet", "account": "side" })),
        ("codex", json!({ "agent": "codex" })),
        ("codex: a model and another account", json!({ "agent": "codex", "codexModel": "gpt-6.1-terra", "account": "codex-side" })),
    ];
    for (title, choice) in roads {
        let mut settings = world.core.settings();
        let mut set = choice;
        set["on"] = json!(true);
        settings.assistant = serde_json::from_value(set).unwrap();
        world.core.set_settings(settings);
        let ask = |core: &Arc<Core>| core.assistant_send(ChatOutgoing::text("What waits for me?".into())).unwrap();
        if title.starts_with("codex") { world.turn(title, ask) } else { world.road(title, 1, ask) };
        world.core.assistant_clear();
    }
    let mut settings = world.core.settings();
    settings.assistant.on = false;
    world.core.set_settings(settings);
}

/// A session of Claude's that calls from the project, in a process by its agent's name.
fn radio(world: &mut World) {
    world.part("The radio's tab_open");
    let path = world.project.clone();
    let mut settings = world.core.settings();
    settings.radio.on = true;
    settings.radio.tools.insert("tab_open".into(), true);
    world.core.set_settings(settings);
    let calls = fs::canonicalize(&path).unwrap().to_string_lossy().into_owned();
    let mut agent = std::process::Command::new("/bin/sleep").arg0("claude").arg("250").spawn().unwrap();
    let pid = agent.id();
    assert!(process::wait_until(Duration::from_secs(5), || process::seen_with(pid, "claude")), "no process stands for Claude");
    let listed = world.root.join(format!("home/.claude/sessions/{pid}.json"));
    fs::write(&listed, json!({ "pid": pid, "sessionId": "5e6f7a8b-9c0d-4e1f-a2b3-c4d5e6f7a8b9", "cwd": path, "status": "busy", "entrypoint": "cli" }).to_string()).unwrap();
    world.core.read_running();
    let roads = [
        (json!({ "kind": "claude" }), TAB),
        (json!({ "kind": "claude", "model": "opus", "mode": "plan", "account": "side", "prompt": PROMPT }), TAB),
        (json!({ "kind": "codex" }), TAB),
        (json!({ "kind": "codex", "model": "gpt-6-luna", "mode": "readOnly", "account": "codex-side", "prompt": PROMPT }), TAB),
        (json!({ "kind": "chat", "model": "haiku", "mode": "plan" }), 1),
        (json!({ "kind": "codex-chat", "mode": "readOnly", "prompt": "Look at it" }), 1),
        (json!({ "kind": "antigravity-chat", "mode": "plan", "prompt": "Look at it" }), 1),
    ];
    for (args, count) in roads {
        let title = args.to_string();
        let call = |core: &Arc<Core>| {
            core.lock().radio.opens.clear();
            let reply = core.radio_call(&Caller { cwd: calls.clone(), ppid: pid }, "tab_open", &args);
            assert!(!reply.error, "{}", reply.text);
        };
        if args["kind"] == "codex-chat" || args["kind"] == "antigravity-chat" { world.turn(&title, call) } else { world.road(&title, count, call) };
    }
    fs::remove_file(listed).unwrap();
    agent.kill().unwrap();
    agent.wait().unwrap();
}

/// The agents' own commands Pitwall asks: versions, the radio's entry, the MCP servers of an
/// account, its sign-in.
fn clis(world: &mut World) {
    world.part("The agents' own commands");
    for agent in Agent::ALL {
        world.core.lock().agent_versions.clear();
        world.road(&format!("{}: its version", agent.id()), 2, |core| core.agent_version(agent));
    }
    // Each in the shell: the main account, then the others, as the radio names them.
    world.road("claude: the radio on", 6, |core| core.radio_set(true).unwrap().status);
    world.road("codex: the radio on", 4, |core| core.codex_radio_set(true).unwrap().status);
    world.road("codex: whether it runs the hook", 1, |core| core.check_codex_hook().unwrap());
    for account in [MAIN, "side"] {
        let chat = chat(&world.core, &world.project.clone(), ChatOpen { account: Some(account.into()), ..ChatOpen::default() });
        ready(&world.core, chat);
        world.seen(&format!("claude: a chat of the account {account}"), 1);
        // The stand-in names no plugin: what it was asked is what counts.
        world.road(&format!("claude: the plugins of the account {account}"), 1, |core| drop(core.plugins_installed(chat)));
    }
    let home = world.root.join("home");
    // `uninstall::clean` follows the app's own `CODEX_HOME`, which is the main one here.
    let settings = world.root.join("config/settings.json");
    world.road("an uninstall", 10, |_| uninstall::clean(&home, Some(&settings)));
    world.road("claude: the radio off", 6, |core| core.radio_set(false).unwrap().status);
    world.road("codex: the radio off", 4, |core| core.codex_radio_set(false).unwrap().status);

    let servers = json!({ "mcpServers": { "docs": { "type": "stdio", "command": "docs-server", "args": ["--stdio"] } } });
    fs::write(home.join(".claude.json"), servers.to_string()).unwrap();
    let listed = vec![world.project.clone()];
    let (claude, codex) = (world.path("home/.claude-side"), world.path("home/.codex-side"));
    world.road("claude: an account's MCP servers", 1, |_| crate::accounts::sync::sync(&home, &claude, &listed).map(|_| ()).unwrap());
    world.road("codex: an account's MCP servers", 3, |_| crate::accounts::codex_sync::sync(&home, &codex).map(|_| ()).unwrap());

    for (title, dir) in [("the main account", None), ("the account side", Some(claude.as_str()))] {
        world.road(&format!("claude: when the sign-in of {title} ends"), 1, |_| crate::accounts::login_end::ask(dir).unwrap());
    }
    type SignIn<'a> = Box<dyn Fn(std::sync::mpsc::Sender<()>) -> Result<(), String> + 'a>;
    let roads: [(&str, SignIn); 3] = [
        ("claude: the sign-in of an account", Box::new(|over| crate::accounts::login::start(&claude, |_| {}, move |_| over.send(()).unwrap()))),
        ("claude: the main account's sign-in again", Box::new(|over| crate::accounts::login::renew(None, |_| {}, move |_| over.send(()).unwrap()))),
        ("codex: the sign-in of an account", Box::new(|over| crate::accounts::login::start_codex(&codex, |_| {}, |_| {}, move |_| over.send(()).unwrap()))),
    ];
    for (title, sign_in) in &roads {
        world.road(title, 1, |_| {
            let (over, ended) = std::sync::mpsc::channel();
            sign_in(over).unwrap();
            ended.recv_timeout(Duration::from_secs(20)).expect("the sign-in never ended");
            process::wait_until(Duration::from_secs(5), || !crate::accounts::login::busy());
        });
    }
}
