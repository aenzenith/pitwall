//! The files that name an agent: what is written of each, that it is read back whole, and what one
//! of a Pitwall before agents is read as.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use super::super::backup::BackupParts;
use super::super::board::{Column, Schedule};
use super::super::terminal::{HeldRest, HeldWait};
use super::super::*;
use super::world::{core_in, record, World, CLAUDE, CODEX, CODEX_CHAT, CODEX_SIDE};
use crate::accounts::MAIN;
use crate::chat::wire::ChatOutgoing;
use crate::spend::{SessionSpend, TokenTotals};
use crate::start::{ChatStart, CodexChatStart, CodexMode, CodexModel, Mode, Model, Start};

#[test]
fn every_file_names_the_agents_as_it_did() {
    let test = concat!(module_path!(), "::every_file_names_the_agents_as_it_did");
    record("files", test, include_str!("files.txt"), |world| {
        fill(world);
        tabs(world);
        written(world);
        read_back(world);
        before_agents(world);
    });
}

/// Pitwall's entries in each agent's own file. Elsewhere only the installed app puts them there.
#[cfg(target_os = "macos")]
#[test]
fn every_hook_runs_for_its_agent_as_it_did() {
    let test = concat!(module_path!(), "::every_hook_runs_for_its_agent_as_it_did");
    record("hooks", test, include_str!("hooks.txt"), |world| {
        world.core.install_claude_hook().unwrap();
        world.core.install_codex_hook().unwrap();
        for file in ["home/.claude/settings.json", "home/.codex/hooks.json"] {
            let text = read(world, file);
            world.write(file.split_once('/').unwrap().1, &text);
        }
    });
}

/// How long something has to come about.
const SOON: Duration = Duration::from_secs(20);

/// Both agents wherever an agent can be chosen: the settings, two projects, the board, the laps and
/// their runs, the day, Delta.
pub fn fill(world: &mut World) {
    let core = Arc::clone(&world.core);
    let garage = world.path("pits/garage");
    fs::create_dir_all(&garage).unwrap();
    core.add_project(&garage).unwrap();

    let mut settings = core.settings();
    settings.accounts.in_use = Some("side".into());
    settings.agents.of_mut(crate::agent::Agent::Codex).accounts.in_use = Some("codex-side".into());
    settings.radio.on = true;
    settings.agents.of_mut(crate::agent::Agent::Codex).radio = true;
    settings.terminal_start = Some("codex".into());
    settings.chat.codex_open = "chat".into();
    settings.chat.codex_mode = "auto".into();
    settings.assistant = serde_json::from_value(json!({ "on": true, "agent": "claude", "account": "side", "model": "sonnet", "codexModel": "gpt-6-luna" })).unwrap();
    core.set_settings(settings);
    let chosen = |path: &str, agent: Agent| ProjectSettings {
        agent: agent.into(),
        claude_model: Model::parse("opus"),
        claude_mode: Mode::Plan,
        codex_model: CodexModel::parse("gpt-6.1-terra"),
        codex_mode: CodexMode::ReadOnly,
        ..core.settings().project(path)
    };
    core.set_project_settings(&world.project, chosen(&world.project, Agent::Claude));
    core.set_project_settings(&garage, chosen(&garage, Agent::Codex));

    cards(world);
    laps(world);
    day(world);

    // Delta on Claude, then on Codex (each agent it runs as): its earlier session stays among its own.
    for agent in Agent::ALL.into_iter().filter(|agent| agent.caps().assistant) {
        let mut settings = core.settings();
        settings.assistant.agent = agent.id().into();
        settings.assistant.account = Some(if agent == Agent::Claude { "side" } else { "codex-side" }.into());
        core.set_settings(settings);
        let tab = core.assistant_send(ChatOutgoing::text("What waits for me?".into())).unwrap();
        let named = || core.chat_buffer(tab, 0).is_ok_and(|chat| chat.state != crate::chat::ChatState::Starting) && (agent == Agent::Claude || delta(world).contains("01a2464b-4c96-70e1-add1-e0ac7c1200ff"));
        assert!(process::wait_until(SOON, named), "Delta's {} session is in no record", agent.id());
        if agent == Agent::Claude {
            core.assistant_clear();
        }
    }
}

fn delta(world: &World) -> String {
    fs::read_to_string(world.root.join("config/assistant.json")).unwrap_or_default()
}

/// A card of each agent in each place one can be in.
fn cards(world: &mut World) {
    let core = Arc::clone(&world.core);
    let add = |world: &mut World, title: &str, by: Option<Agent>| -> String {
        let card = core.board_add_by(&world.project, title, "A note", &[], by).unwrap();
        world.call(&card.id, &format!("<card {title}>"));
        card.id
    };
    let codex = Start::chosen(Some("codex"), Some("gpt-6-astra"), Some("readOnly"));
    let claude = Start::chosen(None, Some("haiku"), Some("acceptEdits"));
    for (title, session, start) in [("with Claude", CLAUDE, claude), ("with Codex", CODEX, codex)] {
        let id = add(world, title, None);
        let mut board = core.board();
        let card = board.cards.iter_mut().find(|card| card.id == id).unwrap();
        (card.session, card.start, card.column) = (Some(session.into()), Some(start), Column::Review);
        (card.given_at, card.worked, card.ran, card.rested) = (Some(now_ms()), true, true, true);
    }
    for (title, start) in [("for Claude's refill", claude), ("for Codex's refill", codex)] {
        let id = add(world, title, None);
        let mut board = core.board();
        let card = board.cards.iter_mut().find(|card| card.id == id).unwrap();
        card.schedule = Some(Schedule { at: now_ms() + 3_600_000, refill: true, start, line: false });
    }
    // Added last, as each writes the board.
    add(world, "of Claude's radio", Some(Agent::Claude));
    add(world, "of Codex's radio", Some(Agent::Codex));
}

/// A job of each agent, one run of each.
fn laps(world: &mut World) {
    let core = Arc::clone(&world.core);
    let jobs = [("Claude's", json!({ "model": "opus", "mode": "plan" }), "side", Agent::Claude), ("Codex's", json!({ "agent": "codex", "codex": { "model": "gpt-6-astra", "mode": "readOnly" } }), "codex-side", Agent::Codex)];
    for (name, start, account, agent) in jobs {
        let job = json!({
            "id": "", "name": name, "kind": "agent", "place": { "kind": "project", "path": world.project }, "start": start, "account": account,
            "prompt": "Look at it", "when": { "kind": "once", "at": now_ms() + 86_400_000 }, "where": "background",
        });
        let lap = core.lap_save_radio(serde_json::from_value(job).unwrap(), &laps::RadioSave { agent, project: &world.project, held: false, from: None }).ok().unwrap();
        world.call(&lap.id, &format!("<{name} lap>"));
        core.lap_run_now(&lap.id).unwrap();
        assert!(process::wait_until(SOON, || core.lap_runs(&lap.id).iter().any(|run| run.ended_at.is_some())), "{name} run goes on");
        let run = core.lap_runs(&lap.id)[0].id.clone();
        world.call(&run, "<run>");
    }
}

/// What the day's file holds of each agent: a session's phases, its week, its tokens.
fn day(world: &mut World) {
    let core = &world.core;
    let session = |id: &str, agent: Agent, phase: SessionPhase| SessionState {
        id: id.into(),
        agent,
        path: world.project.clone(),
        folder: Some(world.project.clone()),
        title: Some(format!("A session of {}", agent.id())),
        phase,
        turn: None,
        since: None,
        hooked: true,
        ended: false,
        tool: None,
        subagents: 0,
        helping: 0,
        interrupted: false,
        background: None,
        turn_open: false,
    };
    for phase in [SessionPhase::Working, SessionPhase::Waiting, SessionPhase::Idle] {
        core.record_activity(&[session(CLAUDE, Agent::Claude, phase), session(CODEX, Agent::Codex, phase)], &[]);
        // Each phase lasts a moment.
        thread::sleep(Duration::from_millis(3));
    }
    let (_, _, date) = crate::clock::local_day(now_ms());
    for (agent, id, folder) in [(Agent::Claude, CLAUDE, crate::claude::encode_project_path(&world.project)), (Agent::Codex, CODEX, world.project.clone())] {
        core.record_week_of(agent, &WeekMark { t: now_ms(), used: 10.0, before: None, resets: Some(now_ms() as i64 + 86_400_000) });
        let spend = SessionSpend { tokens: TokenTotals { input: 700, output: 300, total: 1000, ..TokenTotals::default() }, cost_usd: 0.25, priced: true, models: vec!["a model".into()], folder };
        core.day_fuel_of(agent, DayFuel { date: date.clone(), tokens: 1000, week: Some(2.0), estimated: false, used: Some(12.0), undivided: false, sessions: HashMap::from([(id.to_string(), spend)]) });
    }
    core.flush_day_tokens();
}

/// A tab of each kind, with a session of its own: at rest, so that no process stands for one.
pub fn tabs(world: &mut World) {
    let core = Arc::clone(&world.core);
    let project = world.project.clone();
    let claude = core.open_claude_terminal_with(&project, Some(Start::chosen(None, Some("opus"), Some("plan"))), None, Some("side"), None, &[]).unwrap().id;
    let codex = core.open_codex_terminal_with(&project, Some(Start::chosen(Some("codex"), None, Some("readOnly"))), None, Some("codex-side"), None, &[]).unwrap().id;
    let asks = core.open_codex_terminal_with(&project, Some(Start::chosen(Some("codex"), None, None)), None, Some(MAIN), None, &[]).unwrap().id;
    core.open_terminal(&project, false, None).unwrap();
    core.rename_terminal(claude, "Claude's tab");
    core.rename_terminal(codex, "Codex's tab");
    core.rename_terminal(asks, "Codex asks");
    core.pin_terminal(claude, true);
    for (tab, agent, session) in [(claude, Agent::Claude, CLAUDE), (codex, Agent::Codex, CODEX_SIDE)] {
        let shell = core.terminal_shells().into_iter().find(|(_, shell_of, _)| *shell_of == tab).unwrap().0;
        core.lock().tab_seen.insert(tab, (agent, session.to_string()));
        core.rest_back(tab, agent, session.into(), shell, HeldRest { cwd: Some(project.clone()), started_at: Some(now_ms()), since: now_ms() });
    }
    {
        let mut inner = core.lock();
        inner.tab_seen.insert(asks, (Agent::Codex, CODEX.to_string()));
        inner.tab_waits.insert(asks, HeldWait { thread: String::new(), tool: Some("exec_command".into()), since: now_ms() });
    }
    let chat = core.open_chat(&project, ChatOpen { account: Some("side".into()), start: Some(ChatStart::of(Some("haiku"), Some("plan"), Some("high"))), exact: true, ..ChatOpen::default() }).unwrap().id;
    let codex_chat = core
        .open_chat(&project, ChatOpen { agent: Agent::Codex, session: Some(CODEX_CHAT.into()), account: Some(MAIN.into()), codex: Some(CodexChatStart::of(Some("gpt-6.1-sol"), Some("readOnly"), Some("low"))), exact: true, ..ChatOpen::default() })
        .unwrap()
        .id;
    core.rename_terminal(codex_chat, "Codex's chat");
    for id in [chat, codex_chat] {
        assert!(process::wait_until(SOON, || core.chat_buffer(id, 0).is_ok_and(|chat| chat.state == crate::chat::ChatState::Idle)), "a chat never came up");
    }
    // One that sent nothing is in no record.
    core.chat_send(chat, ChatOutgoing::text("Look at it".into())).unwrap();
    for id in [claude, codex, asks, chat, codex_chat] {
        core.held_meta(id);
    }
}

/// What differs in `value` from `base`, a line each: the settings that have nothing to do with the
/// agents may come and go.
fn differs(value: &Value, base: &Value) -> BTreeMap<String, String> {
    fn walk(at: &str, value: Option<&Value>, base: Option<&Value>, out: &mut BTreeMap<String, String>) {
        // A moment is another on every run, and the version the settings were seen by on every release.
        let moment = |value: Option<&Value>| value.and_then(Value::as_u64).is_some_and(|value| value > 1_000_000_000_000);
        if value == base || at == "/seenVersion" || (moment(value) && moment(base)) {
            return;
        }
        match (value, base) {
            (Some(Value::Array(value)), Some(Value::Array(base))) if value.len() == base.len() => {
                for (n, (value, base)) in value.iter().zip(base).enumerate() {
                    walk(&format!("{at}/{n}"), Some(value), Some(base), out);
                }
            }
            (Some(Value::Object(value)), base) if base.is_none_or(Value::is_object) => {
                let empty = serde_json::Map::new();
                let base = base.and_then(Value::as_object).unwrap_or(&empty);
                for key in value.keys().chain(base.keys().filter(|key| !value.contains_key(*key))) {
                    walk(&format!("{at}/{key}"), value.get(key), base.get(key), out);
                }
            }
            (Some(value), _) => drop(out.insert(at.to_string(), value.to_string())),
            (None, _) => drop(out.insert(at.to_string(), "(not there)".into())),
        }
    }
    let mut out = BTreeMap::new();
    walk("", Some(value), Some(base), &mut out);
    out
}

/// `settings` (a settings file's, or a backup's projects') as it differs from one nobody chose
/// anything in.
fn settings_of(settings: &Value, at: &str) -> String {
    let mut base = serde_json::to_value(Settings::default()).unwrap();
    let projects: serde_json::Map<String, Value> = settings[at].as_object().into_iter().flatten().map(|(path, _)| (path.clone(), serde_json::to_value(ProjectSettings::default()).unwrap())).collect();
    base["projects"] = Value::Object(projects);
    let differs = if at == "projects" { differs(settings, &base) } else { differs(&settings[at], &base["projects"]) };
    differs.into_iter().map(|(at, value)| format!("{at} = {value}\n")).collect()
}

fn read(world: &World, file: &str) -> String {
    fs::read_to_string(world.root.join(file)).unwrap_or_else(|error| panic!("{file}: {error}"))
}

fn parsed(world: &World, file: &str) -> Value {
    serde_json::from_str(&read(world, file)).unwrap()
}

/// The files beside the settings whose names are another on every run, by the folder they are in.
fn inside(world: &World, dir: &str, ending: &str) -> Vec<String> {
    let mut files: Vec<String> = fs::read_dir(world.root.join(dir)).unwrap().flatten().map(|entry| format!("{dir}/{}", entry.file_name().to_string_lossy())).filter(|file| file.ends_with(ending)).collect();
    files.sort();
    files
}

fn written(world: &mut World) {
    world.part("Written");
    let settings = settings_of(&parsed(world, "config/settings.json"), "projects");
    world.write("settings.json, where it isn't the default", &settings);
    for file in ["config/agents.json", "config/board.json", "config/laps.json", "config/assistant.json"] {
        let text = read(world, file).replace("},{", "},\n{");
        world.write(file.split_once('/').unwrap().1, &text);
    }
    for file in inside(world, "config/lap-runs", ".json") {
        let text = read(world, &file);
        let title = world.named(file.trim_start_matches("config/"));
        world.write(&title, &text);
    }
    // The sessions of the laps and of Delta, for the VS Code extension: the lock first, as a tick
    // takes it.
    world.core.laps_test_due(now_ms());
    world.core.publish_apart();
    let text = read(world, "home/.pitwall/apart-sessions.json");
    world.write(".pitwall/apart-sessions.json", &text);
    for file in inside(world, "config/activity", ".jsonl") {
        let text = read(world, &file);
        world.write("the day's file", &text);
    }

    // Each tab's and chat's holder, by the name of the tab: what it was told of it.
    let holders = || -> BTreeMap<String, Value> {
        pitwall_hold::meta::list(&world.root.join("config/hold")).into_iter().map(|meta| (format!("{} {}", meta.tab["kind"].as_str().unwrap_or("?"), meta.tab["name"].as_str().unwrap_or("?")), meta.tab)).collect()
    };
    let told = || {
        let holders = holders();
        holders.values().filter(|tab| !tab["rest"].is_null()).count() == 2 && holders.values().any(|tab| !tab["wait"].is_null()) && holders.len() == 7
    };
    assert!(process::wait_until(SOON, told), "a holder was told nothing: {:?}", holders());
    for (name, mut tab) in holders() {
        if let Some(token) = tab.get_mut("reportToken") {
            assert_eq!(token.as_str().map(str::len), Some(32));
            *token = json!("<the tab's own>");
        }
        world.write(&format!("the holder of {name}"), &tab.to_string());
    }

    for meta in pitwall_hold::meta::list(&world.root.join("config/hold")) {
        world.call(&meta.id, "<holder>");
    }
    for (what, keep) in [("the sessions ending", false), ("the sessions running on", true)] {
        if keep {
            world.core.keep_sessions_at_quit();
        } else {
            world.core.end_sessions_at_quit();
        }
        world.core.save_last_session();
        world.core.save_restore("9.9.9", true).unwrap();
        for (title, file) in [("last-session.json", "config/last-session.json"), ("restore.json", "config/restore.json")] {
            let mut record = parsed(world, file);
            for tab in record.get_mut("tabs").and_then(Value::as_array_mut).into_iter().flatten() {
                tab["scrollback"] = json!("");
            }
            let text = record.to_string().replace("},{", "},\n{");
            world.write(&format!("{title}, {what}"), &text);
        }
    }
    world.core.end_sessions_at_quit();

    let file = world.root.join("backup.json");
    world.core.backup_write(&file, BackupParts { settings: true, projects: true, board: true, activity: true, laps: true }).unwrap();
    let backup = parsed(world, "backup.json");
    let keys: Vec<&String> = backup["settings"].as_object().unwrap().keys().filter(|key| ["agent", "claude", "codex", "account", "assistant"].iter().any(|word| key.to_lowercase().contains(word))).collect();
    let text = format!(
        "{}settings that name an agent: {keys:?}\ncards: {}\nlaps: {}\ndays: {}",
        settings_of(&backup["projects"], "settings"),
        backup["board"]["cards"].to_string().replace("},{", "},\n{"),
        backup["laps"].to_string().replace("},{", "},\n{"),
        backup["activity"].as_object().unwrap().values().filter_map(Value::as_str).collect::<String>()
    );
    world.write("a backup", &text);
}

/// Another Pitwall reads what this one wrote, and writes the same.
fn read_back(world: &mut World) {
    world.core.dispose();
    const FILES: [&str; 3] = ["config/settings.json", "config/agents.json", "config/laps.json"];
    let before: Vec<Value> = FILES.iter().map(|file| parsed(world, file)).collect();
    let board = world.core.board_state();
    let next = core_in(&world.root, Arc::new(|_| {}));
    next.set_settings(next.settings());
    let laps: Vec<String> = next.laps_state().laps.into_iter().map(|view| view.lap.id).collect();
    for id in &laps {
        next.lap_skip_next(id).unwrap();
    }
    world.core = next;
    for (file, before) in FILES.iter().zip(before) {
        let after = parsed(world, file);
        let told: String = differs(&after, &before).into_iter().map(|(at, value)| format!("{at} = {value}\n")).collect();
        world.write(&format!("{file} read and written again, where it differs"), &told);
    }
    let read = serde_json::to_value(world.core.board_state()).unwrap();
    let told: String = differs(&read, &serde_json::to_value(board).unwrap()).into_iter().map(|(at, value)| format!("{at} = {value}\n")).collect();
    world.write("the board read again, where it differs", &told);
}

/// `value` as a Pitwall before agents had it: nothing names one.
fn older(value: &mut Value) {
    const SINCE: [&str; 9] = ["agent", "agents", "by", "codex", "codexModel", "codexMode", "account", "accounts", "assistant"];
    match value {
        Value::Object(fields) => {
            fields.retain(|key, _| !SINCE.contains(&key.as_str()));
            fields.values_mut().for_each(older);
        }
        Value::Array(values) => values.iter_mut().for_each(older),
        _ => {}
    }
}

/// The same files as a Pitwall before agents wrote them: each names none, and is Claude's.
fn before_agents(world: &mut World) {
    world.part("Read from a Pitwall before agents");
    world.core.dispose();
    fs::remove_file(world.root.join("config/agents.json")).unwrap();
    let mut files = vec!["config/settings.json".to_string(), "config/board.json".into(), "config/laps.json".into()];
    files.extend(inside(world, "config/lap-runs", ".json"));
    for file in &files {
        let mut value = parsed(world, file);
        older(&mut value);
        fs::write(world.root.join(file), value.to_string()).unwrap();
    }
    world.core = core_in(&world.root, Arc::new(|_| {}));
    let core = Arc::clone(&world.core);

    let settings = settings_of(&serde_json::to_value(core.settings()).unwrap(), "projects");
    world.write("settings.json", &settings);
    let on: Vec<String> = Agent::ALL.into_iter().map(|agent| format!("{}: {}", agent.id(), core.agent_on(agent))).collect();
    world.write("the agents that are on", &on.join("\n"));
    let cards: Vec<String> = core.board_state().iter().map(|card| format!("{}: {}, start {}, schedule {}, by {:?}", card.title, card.agent().id(), json!(card.start), json!(card.schedule), card.by)).collect();
    world.write("board.json", &cards.join("\n"));
    let laps = core.laps_state().laps;
    let told: Vec<String> = laps.iter().map(|view| format!("{}: start {}, account {:?}, by {:?}", view.lap.id, json!(view.lap.start), view.lap.account, view.lap.by)).collect();
    world.write("laps.json", &told.join("\n"));
    for run in laps.iter().flat_map(|view| core.lap_runs(&view.lap.id)) {
        world.call(&run.id, "<run>");
    }
    let runs: Vec<String> = laps.iter().flat_map(|view| core.lap_runs(&view.lap.id)).map(|run| format!("{}: {}", run.lap, json!(run))).collect();
    world.write("lap-runs", &runs.join("\n"));
}
