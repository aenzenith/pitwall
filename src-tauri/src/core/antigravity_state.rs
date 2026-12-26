//! Where Antigravity's CLI (`agy`) stands in each project, as `codex_state.rs` is for Codex: its
//! watch followed or let go as it is turned on or off, Pitwall's hook in it (a plugin of its own,
//! put in and taken out through `agy plugin`), its running conversations, what its tab's OSC 7501
//! says of a dialog, its conversations' list and its models, asked of its CLI.
//!
//! While it is off nothing of it is read: no folder of it is looked into, no process looked for,
//! no command of it run; what its hook may still write into `antigravity-events/` is swept unread
//! once a day old.

use super::sessions::{lineage, terminal_app, Running};
use super::*;
use crate::antigravity::{HookWord, Tied};
use crate::antigravity_hooks::AntigravityHook;
use crate::antigravity_usage::Problem as UsageProblem;
use crate::claude::TurnKind;
use crate::process::ProcessInfo;
use crate::start::Start;

/// Its running conversations are read again at most this often, unless the hook told of one.
const READ_EVERY: Duration = Duration::from_secs(30);
/// A `blocked` its tab reported counts once it stood this long: `agy` reports one for a moment as
/// it starts (its sign-in check), before any conversation.
const WAIT_SETTLES: Duration = Duration::from_secs(1);
/// How long a list of its models is held.
pub(super) const MODELS_FOR: Duration = Duration::from_secs(60 * 60);

/// The conversations of `tied` whose `agy` runs, by id: the nearest `agy` at or above the hook's
/// parent. One `agy` holds one conversation at a time: of those tied to it, the one started last.
fn running_of(table: &HashMap<u32, ProcessInfo>, tied: &[Tied]) -> HashMap<String, Running> {
    let mut found: HashMap<String, Running> = HashMap::new();
    for tie in tied {
        let chain = lineage(table, tie.ppid);
        let Some(at) = chain.iter().position(|pid| table.get(pid).is_some_and(process::is_antigravity)) else {
            continue;
        };
        let lineage = chain[at..].to_vec();
        let running = Running {
            pid: lineage[0],
            entrypoint: Some("cli".to_string()),
            cwd: tie.cwd.clone(),
            started_at: tie.started,
            status: None,
            status_at: None,
            app: terminal_app(table, &lineage),
            lineage,
        };
        found.insert(tie.id.clone(), running);
    }
    let mut newest: HashMap<u32, Option<u64>> = HashMap::new();
    for running in found.values() {
        let top = newest.entry(running.pid).or_insert(running.started_at);
        *top = (*top).max(running.started_at);
    }
    found.retain(|_, running| newest.get(&running.pid).is_none_or(|top| running.started_at == *top));
    found
}

/// `agy`'s words that do one thing and end: a process of one of these holds no conversation.
const HOLDS_NONE: [&str; 7] = ["conversations", "help", "login", "mcp", "models", "plugin", "usage"];

/// Whether an `agy` of `table` may hold a conversation `running` doesn't list: one neither tied nor
/// started under a tied one, not ending with its tab (`gone`), nor one that only does one thing
/// (`HOLDS_NONE`; Pitwall runs some itself).
fn untied_agy(table: &HashMap<u32, ProcessInfo>, running: &HashMap<String, Running>, gone: &[u32]) -> bool {
    let accounted = |pid: &u32| gone.contains(pid) || running.values().any(|run| run.pid == *pid);
    let one_thing = |process: &ProcessInfo| {
        let rest = process.line.strip_prefix(process.program.as_str()).unwrap_or_default();
        rest.split_whitespace().next().is_some_and(|word| HOLDS_NONE.contains(&word))
    };
    table.iter().any(|(pid, process)| process::is_antigravity(process) && !one_thing(process) && !lineage(table, *pid).iter().any(accounted))
}

/// What `agy conversations list --limit 0` says: each conversation's id and whether a process may
/// hold it now (its status, the fourth column, columns two spaces apart: anything but `idle`); its
/// size, time and title are skipped.
fn conversations_in(text: &str) -> HashMap<String, bool> {
    text.lines()
        .filter_map(|line| {
            let mut cells = line.split("  ").map(str::trim).filter(|cell| !cell.is_empty());
            let id = cells.next().filter(|id| crate::start::is_uuid(id))?;
            let active = cells.nth(2) != Some("idle");
            Some((id.to_string(), active))
        })
        .collect()
}

/// Its models as `agy models` prints them, `slug<TAB>name`: the slugs that are one's shape alone.
pub(super) fn models_in(text: &str) -> Vec<(String, String)> {
    text.lines()
        .filter_map(|line| {
            let (slug, name) = line.split_once('\t')?;
            let slug = crate::start::Slug::parse(slug.trim())?;
            Some((slug.as_str().to_string(), name.trim().chars().take(80).collect()))
        })
        .collect()
}

/// Why its models couldn't be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ModelsProblem {
    /// `agy` isn't on the shell's PATH, or gave no answer.
    Missing,
    /// It answered, but listed none (signed out, offline).
    None,
}

/// How many conversations' modes are kept, and for how long.
const MODES_KEPT: usize = 500;
const MODES_FOR_MS: u64 = 90 * 24 * 60 * 60 * 1000;

impl Core {
    /// `antigravity-modes.json` beside the settings: the mode each conversation Pitwall started or
    /// opened again in another mode than `agy`'s own was in, by its id (`{ "<id>": { "mode",
    /// "at" } }`), readable by the user alone, this Mac's own and in no backup. `agy` keeps no
    /// conversation's mode (FACTS §10): every way Pitwall opens one again gives it this one again.
    fn modes_file(&self) -> PathBuf {
        self.cfg.settings_file.with_file_name("antigravity-modes.json")
    }

    fn read_modes(&self) -> serde_json::Map<String, serde_json::Value> {
        fs::read_to_string(self.modes_file()).ok().and_then(|text| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    /// The start conversation `session` is opened again with: its mode as written down; none for
    /// one in `agy`'s own.
    pub(super) fn antigravity_mode_of(&self, session: &str) -> Option<Start> {
        use crate::agent::antigravity::{AntigravityMode, AntigravityStart};
        let mode = self.read_modes().get(session)?.get("mode")?.as_str().and_then(AntigravityMode::parse).filter(|mode| *mode != AntigravityMode::Normal)?;
        let mut start = Start { agent: Agent::Antigravity, ..Start::default() };
        start.agent_starts.antigravity = AntigravityStart { model: None, mode };
        Some(start)
    }

    /// Writes down the mode conversation `session` runs in, from the start its tab was given; the
    /// oldest let go past `MODES_KEPT`, any past `MODES_FOR_MS`. One in `agy`'s own is taken out.
    pub(super) fn antigravity_note_mode(&self, session: &str, start: &Start) {
        use crate::agent::antigravity::AntigravityMode;
        let mode = start.agent_starts.antigravity.mode;
        if !crate::start::is_uuid(session) {
            return;
        }
        let now = crate::registry::now_ms();
        // Read, changed and written as one: a tab and a chat may both write.
        static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _writing = WRITING.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut modes = self.read_modes();
        if mode == AntigravityMode::Normal {
            if modes.remove(session).is_some() {
                let _ = super::restore::write_private(&self.modes_file(), &serde_json::Value::Object(modes).to_string());
            }
            return;
        }
        if modes.get(session).and_then(|kept| kept.get("mode")?.as_str()) == Some(mode.word()) {
            return;
        }
        modes.insert(session.to_string(), serde_json::json!({ "mode": mode.word(), "at": now }));
        let at = |value: &serde_json::Value| value.get("at").and_then(serde_json::Value::as_u64).unwrap_or(0);
        modes.retain(|_, value| now.saturating_sub(at(value)) < MODES_FOR_MS);
        while modes.len() > MODES_KEPT {
            let Some(oldest) = modes.iter().min_by_key(|(_, value)| at(value)).map(|(id, _)| id.clone()) else {
                break;
            };
            modes.remove(&oldest);
        }
        let _ = super::restore::write_private(&self.modes_file(), &serde_json::Value::Object(modes).to_string());
    }

    fn antigravity_hook(&self) -> AntigravityHook {
        AntigravityHook::new(&self.cfg.antigravity_home, &self.cfg.registry_dir)
    }

    /// The watch set to follow the listed projects while Antigravity is on, its hook's events
    /// taken; off, it forgets everything and its events are swept unread.
    pub(super) fn follow_antigravity(&self, paths: &[String]) {
        let on = self.agent_on(Agent::Antigravity);
        let legacy = self.claude.lock().map(|claude| claude.legacy_seen().to_vec()).unwrap_or_default();
        let (folders, alone) = self.agent_folders(paths);
        let events_dir = {
            let Ok(mut watch) = self.antigravity.lock() else {
                return;
            };
            watch.set_on(on);
            watch.set_legacy_seen(legacy);
            crate::agent::AgentWatch::set_listed(&mut *watch, &folders);
            crate::agent::AgentWatch::set_alone(&mut *watch, alone.as_deref());
            watch.events_dir().to_path_buf()
        };
        if on {
            self.antigravity_take_events();
            if let Ok(mut watch) = self.antigravity.lock() {
                crate::agent::AgentWatch::rescan(&mut *watch);
            }
        } else {
            crate::hooks::sweep_events(&events_dir);
            let mut cache = self.sessions_cache();
            cache.agy = None;
            cache.agy_at = None;
            cache.agy_held = None;
        }
        self.watch_antigravity();
        self.update_antigravity_hook_status();
    }

    pub(super) fn follow_antigravity_projects(&self, paths: &[String]) {
        if !self.agent_on(Agent::Antigravity) {
            return;
        }
        let (folders, alone) = self.agent_folders(paths);
        if let Ok(mut watch) = self.antigravity.lock() {
            crate::agent::AgentWatch::set_listed(&mut *watch, &folders);
            crate::agent::AgentWatch::set_alone(&mut *watch, alone.as_deref());
        }
    }

    /// Takes the hook's events in; the listed projects where a turn just ended.
    pub(super) fn antigravity_take_events(&self) -> Vec<String> {
        let ended = crate::antigravity::take_events(&self.antigravity);
        if self.antigravity.lock().is_ok_and(|mut watch| watch.take_moved()) {
            self.sessions_cache().agy_stale = true;
        }
        ended
    }

    /// Its conversations whose `agy` runs now, by id; none while it is off or nothing could be read.
    /// An Antigravity chat's conversation runs in its `agy acp` (`chats_running`), laid in as it
    /// stands now, not as the cache last read it.
    pub(super) fn antigravity_running(&self) -> Option<HashMap<String, Running>> {
        let mut running = self.antigravity_hooked()?;
        self.chats_running(Agent::Antigravity, &mut running);
        Some(running)
    }

    /// `antigravity_running` as its hook and the process table tell it.
    fn antigravity_hooked(&self) -> Option<HashMap<String, Running>> {
        if !self.agent_on(Agent::Antigravity) {
            return None;
        }
        {
            let cache = self.sessions_cache();
            if !cache.agy_stale && cache.agy_at.is_some_and(|at| at.elapsed() < READ_EVERY) {
                return cache.agy.clone();
            }
        }
        let tied = self.antigravity.lock().map(|watch| watch.tied()).unwrap_or_default();
        let table = process::process_table();
        let mut running = if tied.is_empty() { Some(HashMap::new()) } else { table.as_ref().map(|table| running_of(table, &tied)) };
        let gone = self.gone_shells();
        if let Some(running) = running.as_mut() {
            running.retain(|_, run| !run.lineage.iter().any(|pid| gone.contains(pid)));
            self.stand_in(Agent::Antigravity, running);
        }
        // Whether a conversation none of them is may still run (`Antigravity::look_at`).
        let held = table.as_ref().zip(running.as_ref()).map(|(table, running)| untied_agy(table, running, &gone));
        let mut cache = self.sessions_cache();
        cache.agy = running.clone();
        cache.agy_held = held;
        cache.agy_at = Some(Instant::now());
        cache.agy_stale = false;
        running
    }

    pub(super) fn antigravity_set_running(&self) {
        if !self.agent_on(Agent::Antigravity) {
            return;
        }
        let running = self.antigravity_running().map(|running| running.into_keys().collect());
        if let Ok(mut watch) = self.antigravity.lock() {
            watch.set_running(running);
        }
    }

    pub(super) fn antigravity_tied_ids(&self) -> HashSet<String> {
        self.antigravity.lock().map(|watch| watch.tied().into_iter().map(|tie| tie.id).collect()).unwrap_or_default()
    }

    pub(super) fn antigravity_hook_word(&self, id: &str) -> Option<HookWord> {
        if !self.agent_on(Agent::Antigravity) {
            return None;
        }
        self.antigravity.lock().ok()?.hook_word(id)
    }

    /// What it last said in conversation `id`, read from its transcript's end when asked.
    pub(super) fn antigravity_last_message(&self, id: &str) -> Option<String> {
        if !self.agent_on(Agent::Antigravity) {
            return None;
        }
        let file = self.antigravity.lock().ok()?.transcript(id)?;
        crate::antigravity::message_in(&file)
    }

    /// Its conversations, by id, and whether a process holds each now, as its CLI lists them; none
    /// while it is off or it didn't answer.
    pub(super) fn antigravity_conversations(&self) -> Option<HashMap<String, bool>> {
        if !self.agent_on(Agent::Antigravity) {
            return None;
        }
        let (code, text) = super::radio::register::agy("agy conversations list --limit 0 --sort age")?;
        (code == Some(0)).then(|| conversations_in(&text))
    }

    /// Its models, `agy models`, held an hour; why there are none.
    pub fn antigravity_models(&self) -> Result<Vec<(String, String)>, ModelsProblem> {
        if !self.agent_on(Agent::Antigravity) {
            return Err(ModelsProblem::Missing);
        }
        if let Some((at, models)) = self.sessions_cache().agy_models.clone() {
            if at.elapsed() < MODELS_FOR {
                return Ok(models);
            }
        }
        let (code, text) = super::radio::register::agy("agy models").ok_or(ModelsProblem::Missing)?;
        let models = models_in(&text);
        if code != Some(0) || models.is_empty() {
            return Err(if code.is_some_and(|code| code == 127) { ModelsProblem::Missing } else { ModelsProblem::None });
        }
        self.sessions_cache().agy_models = Some((Instant::now(), models.clone()));
        Ok(models)
    }

    /// Its limits as `agy usage --json` prints them, which `agy` asks Google for: only while it is
    /// on. Why an ask brought none is told apart by `agy login --status` alone (it ends with 1 while
    /// signed out); nothing of the sign-in is read.
    pub fn antigravity_usage(&self) -> Result<crate::usage::Usage, UsageProblem> {
        if !self.agent_on(Agent::Antigravity) {
            return Err(UsageProblem::Failed("agy"));
        }
        match super::radio::register::agy("agy usage --json") {
            Some((Some(0), text)) => crate::antigravity_usage::usage_of(&text).ok_or(UsageProblem::Failed("agyAnswer")),
            // Its exit code alone, both its streams thrown away unread, and only while Antigravity is
            // still on.
            Some((Some(code), _)) if code != 127 && self.agent_on(Agent::Antigravity) => match super::radio::register::agy_code("agy login --status") {
                Some(1) => Err(UsageProblem::SignedOut),
                _ => Err(UsageProblem::Failed("agy")),
            },
            _ => Err(UsageProblem::Failed("agy")),
        }
    }

    /// The latest moment an Antigravity session was at work, in ms: now while one works (its
    /// background too), else when the last one's model last ran: a finished turn's end, read or
    /// not, or when its wait on the user began. What `agy usage` is asked again after.
    pub fn antigravity_worked(&self) -> Option<i64> {
        let now = crate::registry::now_ms();
        let inner = self.lock();
        let at = inner
            .scanned
            .iter()
            .chain(&inner.lap_scanned)
            .filter(|session| session.agent == Agent::Antigravity)
            .filter_map(|session| match session.phase {
                SessionPhase::Working => Some(now),
                SessionPhase::Waiting => session.turn.map(|turn| turn.at).or(session.since),
                SessionPhase::Idle if session.background.is_some() || session.turn_open => Some(now),
                SessionPhase::Idle => session.since,
            })
            .max()?;
        i64::try_from(at).ok()
    }

    /// The hook's state into what the snapshot carries; true when it changed.
    pub(super) fn update_antigravity_hook_status(&self) -> bool {
        if !self.agent_on(Agent::Antigravity) {
            return false;
        }
        let status = self.antigravity_hook().status();
        let seen = agents::HookSeen { state: status.state, outdated: status.outdated };
        let mut inner = self.lock();
        let changed = inner.hook(Agent::Antigravity) != seen;
        inner.hooks.insert(Agent::Antigravity, seen);
        changed
    }

    /// Puts Pitwall's plugin into `agy` (`agy plugin install`), or brings it up to date.
    pub fn install_antigravity_hook(&self) -> Result<(), String> {
        let hook = self.antigravity_hook();
        hook.stage()?;
        let path = crate::hooks::shell_quote(&hook.staged().to_string_lossy());
        let result = match super::radio::register::agy(&format!("agy plugin install {path}")) {
            Some((Some(0), _)) => Ok(()),
            Some((_, text)) => Err(text.lines().rev().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default().chars().take(200).collect()),
            None => Err(t!("core.radio.cliSilent.antigravity")),
        };
        self.update_antigravity_hook_status();
        self.notify();
        result
    }

    /// Takes Pitwall's plugin out of `agy` (`agy plugin uninstall pitwall`), and its own files.
    pub fn uninstall_antigravity_hook(&self) -> Result<(), String> {
        let hook = self.antigravity_hook();
        let result = if hook.status().state == crate::agent::HookState::Missing {
            Ok(())
        } else {
            match super::radio::register::agy(&format!("agy plugin uninstall {}", crate::antigravity_hooks::PLUGIN)) {
                Some((Some(0), _)) => Ok(()),
                Some((_, text)) => Err(text.lines().rev().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default().chars().take(200).collect()),
                None => Err(t!("core.radio.cliSilent.antigravity")),
            }
        };
        if result.is_ok() {
            hook.forget();
        }
        self.update_antigravity_hook_status();
        self.notify();
        result
    }

    /// What tab `tab`'s `agy` said of itself over OSC 7501, for its conversation's state: the hook
    /// tells of no dialog nor of an Esc. A `blocked` counts once it stood `WAIT_SETTLES`.
    pub(super) fn antigravity_said(self: &Arc<Self>, tab: u64, state: &'static str, kind: Option<&'static str>) {
        let Some(session) = self.lock().tab_seen.get(&tab).filter(|(agent, _)| *agent == Agent::Antigravity).map(|(_, session)| session.clone()) else {
            return;
        };
        let at = crate::registry::now_ms();
        let changed = match state {
            "blocked" => {
                let wait = if kind == Some("question") { TurnKind::Asking } else { TurnKind::Permission };
                let core = Arc::clone(self);
                thread::spawn(move || {
                    thread::sleep(WAIT_SETTLES);
                    let still = core.lock().terminal_list.iter().find(|view| view.id == tab).and_then(|view| view.program.as_deref()).is_some_and(|said| said.state == "blocked" && said.kind == kind);
                    if still && core.antigravity.lock().is_ok_and(|mut watch| watch.set_wait(&session, Some(wait), at)) {
                        core.refresh_claude();
                    }
                });
                false
            }
            "idle" => self.antigravity.lock().is_ok_and(|mut watch| watch.set_cut(&session, at)),
            _ => self.antigravity.lock().is_ok_and(|mut watch| watch.set_wait(&session, None, at)),
        };
        if changed {
            self.refresh_claude();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only an `agy` that may hold a conversation keeps an untied one from having ended: not the
    /// tied one or its own children, one ending with its tab, or one Pitwall asks for the limits.
    #[test]
    fn only_an_untied_agy_may_hold_a_conversation() {
        let row = |parent: u32, line: &str| ProcessInfo { parent, line: line.to_string(), name: "agy".into(), program: "/opt/my bin/agy".into() };
        let table = |rows: &[(u32, u32, &str)]| -> HashMap<u32, ProcessInfo> { rows.iter().map(|(pid, parent, rest)| (*pid, row(*parent, &format!("/opt/my bin/agy{rest}")))).collect() };
        let tie = Tied { id: "a".into(), ppid: 20, cwd: None, started: None };
        let tied = table(&[(20, 1, " --no-server"), (21, 20, "")]);
        assert!(!untied_agy(&tied, &running_of(&tied, &[tie]), &[]));
        assert!(untied_agy(&tied, &HashMap::new(), &[]));
        assert!(!untied_agy(&tied, &HashMap::new(), &[20]));
        assert!(!untied_agy(&table(&[(30, 1, " usage --json")]), &HashMap::new(), &[]));
        assert!(untied_agy(&table(&[(30, 1, "")]), &HashMap::new(), &[]));
    }

    /// The day's file still has this morning's conversation after a restart, which the hook tells
    /// nothing of any more: with no `agy` left to hold it, it has ended; while one may, it can't be
    /// told. Drawn as open, it stood on the Overview all day.
    #[test]
    fn a_conversation_of_the_day_with_no_agy_left_has_ended() {
        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path().join("p").to_string_lossy().into_owned();
        let id = "6f1c2b0e-8a8e-4c9a-9a51-6f6f00000001";
        let core = Core::new(
            CoreConfig {
                registry_dir: tmp.path().join("registry"),
                claude_dir: tmp.path().join("claude").join("projects"),
                codex_home: tmp.path().join("codex"),
                antigravity_home: tmp.path().join("antigravity"),
                settings_file: tmp.path().join("config").join("settings.json"),
                claude_settings: tmp.path().join("claude").join("settings.json"),
                legacy_registries: Vec::new(),
                title: "Pitwall".into(),
            },
            Arc::new(|_| {}),
        );
        core.lock().found.insert(Agent::Antigravity);
        // Twenty minutes ago, or as the day began: both within the day the list is of.
        let now = crate::registry::now_ms();
        let (midnight, _, _) = crate::clock::local_day(now);
        let at = now.saturating_sub(20 * 60_000);
        let day = tmp.path().join("config").join("activity");
        fs::create_dir_all(&day).unwrap();
        let name = |ms: u64| crate::clock::day_name(ms);
        let line = |t: u64, state: &str| serde_json::json!({ "t": t, "path": project, "kind": "antigravity", "state": state, "session": id }).to_string();
        if at < midnight {
            return; // The day is younger than the conversation: nothing of it to list.
        }
        fs::write(day.join(format!("{}.jsonl", name(now))), format!("{}\n{}\n", line(at, "working"), line(at + 1_000, "idle"))).unwrap();

        let phase_while = |held: bool| {
            let mut cache = core.sessions_cache();
            (cache.agy, cache.agy_at, cache.agy_stale, cache.agy_held) = (Some(HashMap::new()), Some(Instant::now()), false, Some(held));
            drop(cache);
            let view = core.sessions_view(&HashMap::new());
            view.sessions.iter().find(|row| row.id == id).map(|row| (row.phase, row.running)).expect("a row of the day")
        };
        assert_eq!(phase_while(true), (super::super::sessions::RowPhase::Idle, None));
        assert_eq!(phase_while(false), (super::super::sessions::RowPhase::Ended, Some(false)));
    }

    /// Of its CLI's tables only an id of a UUID's shape and a slug of a model's are taken: a title
    /// or a name that reads like either is no row.
    #[test]
    fn its_lists_give_ids_and_slugs_alone() {
        let id = "6f1c2b0e-8a8e-4c9a-9a51-6f6f00000001";
        let list = format!("ID  SIZE  MODIFIED  STATUS  TITLE\n{id}  12 KB  1 min ago  active  fix the active bug\nnot-an-id  1 KB  now  active  x\n");
        assert_eq!(conversations_in(&list), HashMap::from([(id.to_string(), true)]));
        let idle = format!("{id}  12 KB  1 min ago  idle  an active title\n");
        assert_eq!(conversations_in(&idle), HashMap::from([(id.to_string(), false)]));
        let models = models_in("gemini-helium-low\tGemini Helium (Low)\nBad Slug\tx\n--model\ty\n");
        assert_eq!(models, [("gemini-helium-low".to_string(), "Gemini Helium (Low)".to_string())]);
    }
}
