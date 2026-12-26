//! Where Codex stands in each project, as `claude_state.rs` is for Claude: its watch followed or
//! let go as Codex is turned on or off, Pitwall's hook in it and its running sessions. CX1's file.
//!
//! While Codex is off nothing of it is read: no folder of Codex's is listed, no file opened or
//! watched, no process looked for; what its hook may still write into `codex-events/` is swept
//! unread once a day old.

use super::*;
use super::antigravity_state::MODELS_FOR;
use super::sessions::{lineage, terminal_app, Running};
use crate::codex::{HookWord, Tied};
use crate::codex_hooks::{CodexHook, CodexHookStatus};
use crate::process::ProcessInfo;
use crate::start::{CodexModel, Start};

/// Codex's running sessions are read again at most this often, unless the hook told of one
/// starting or ending.
const CODEX_READ_EVERY: Duration = Duration::from_secs(30);

/// The sessions of `tied` whose Codex process runs, by thread id: the nearest of the hook's
/// parent and its parents that is a `codex` process. Under `--no-daemon` that is the session's
/// own TUI, whose parents reach the terminal it runs in; else the shared daemon, whose don't.
fn running_of(table: &HashMap<u32, ProcessInfo>, tied: &[Tied]) -> HashMap<String, Running> {
    let mut found = HashMap::new();
    for tie in tied {
        let chain = lineage(table, tie.ppid);
        let Some(at) = chain.iter().position(|pid| table.get(pid).is_some_and(process::is_codex)) else {
            continue;
        };
        let lineage = chain[at..].to_vec();
        let running = Running {
            pid: lineage[0],
            entrypoint: Some(if tie.vscode { "codex-vscode" } else { "cli" }.to_string()),
            cwd: tie.cwd.clone(),
            started_at: tie.started,
            status: None,
            status_at: None,
            app: terminal_app(table, &lineage),
            lineage,
        };
        found.insert(tie.id.clone(), running);
    }
    // A Codex process that isn't the shared server (`codex app-server`, as `is_codex_daemon` in
    // the radio tells it) shows one thread at a time: of those tied to it, the one started last
    // (a `/clear`, `/new` or `/resume` starts its thread anew; the one it left tells no end), and
    // any whose turn is under way, which `/new` and `/resume` leave running (Codex 0.180.0 on).
    let serves_many = |pid: u32| table.get(&pid).is_some_and(|process| process.line.split_whitespace().any(|word| word == "app-server"));
    let mut newest: HashMap<u32, Option<u64>> = HashMap::new();
    for running in found.values().filter(|running| !serves_many(running.pid)) {
        let top = newest.entry(running.pid).or_insert(running.started_at);
        *top = (*top).max(running.started_at);
    }
    let open: HashSet<&str> = tied.iter().filter(|tie| tie.open).map(|tie| tie.id.as_str()).collect();
    found.retain(|id, running| open.contains(id.as_str()) || newest.get(&running.pid).is_none_or(|top| running.started_at == *top));
    found
}

/// The other sessions of `running` that `session`'s process runs: turns a `/new` left behind.
pub(super) fn beside<'a>(running: &'a HashMap<String, Running>, session: &'a str) -> impl Iterator<Item = &'a String> {
    let pid = running.get(session).map(|run| run.pid);
    running.iter().filter(move |(id, run)| id.as_str() != session && Some(run.pid) == pid).map(|(id, _)| id)
}

/// The `codex` process that runs in a tab whose shell is `shell`: the nearest to the shell of
/// those under it (Codex's TUI, as the hook's parent names it; what it starts is under it), the
/// lowest pid should two be there; none when no `codex` runs under it.
fn codex_under(table: &HashMap<u32, ProcessInfo>, shell: u32) -> Option<u32> {
    let mut found: Vec<u32> = table
        .iter()
        .filter(|(_, process)| process::is_codex(process))
        .map(|(pid, _)| *pid)
        .filter(|pid| {
            let chain = lineage(table, *pid);
            chain.iter().position(|at| *at == shell).is_some_and(|at| !chain[..at].iter().skip(1).any(|pid| table.get(pid).is_some_and(process::is_codex)))
        })
        .collect();
    found.sort_unstable();
    found.first().copied()
}

impl Core {
    /// Pitwall's hook in Codex's own home (`CoreConfig::codex_home`).
    fn codex_hook(&self) -> &CodexHook {
        self.codex_hook.get_or_init(|| CodexHook::new(&self.cfg.codex_home, &self.cfg.registry_dir))
    }

    /// Codex's watch follows the listed projects while Codex is on, and nothing at all while it is
    /// off (`agent_on`): no folder of it is looked into, no file watched.
    pub(super) fn follow_agents(&self) {
        let paths = self.listed_paths();
        self.follow_claude(&paths);
        self.follow_codex(&paths);
        self.follow_antigravity(&paths);
        self.watch_paths(&paths);
        self.update_codex_hook_status();
        self.refresh_claude();
    }

    /// The Codex watch set to the homes followed now (none while Codex is off), read once more
    /// and its hook's events taken; its folders watched, or let go.
    pub(super) fn follow_codex(&self, paths: &[String]) {
        let homes = self.codex_homes();
        let legacy = self.claude.lock().map(|claude| claude.legacy_seen().to_vec()).unwrap_or_default();
        let on = !homes.is_empty();
        let (folders, alone) = self.agent_folders(paths);
        let events_dir = {
            let Ok(mut codex) = self.codex.lock() else {
                return;
            };
            codex.set_homes(homes);
            codex.set_legacy_seen(legacy);
            crate::agent::AgentWatch::set_listed(&mut *codex, &folders);
            crate::agent::AgentWatch::set_alone(&mut *codex, alone.as_deref());
            codex.events_dir().to_path_buf()
        };
        if on {
            // The events first: the rollouts of the sessions they tell of are looked for then.
            self.codex_take_events();
            if let Ok(mut codex) = self.codex.lock() {
                crate::agent::AgentWatch::rescan(&mut *codex);
            }
        } else {
            crate::hooks::sweep_events(&events_dir);
            let mut cache = self.sessions_cache();
            cache.codex = None;
            cache.codex_at = None;
            cache.codex_held = None;
        }
        self.watch_codex();
    }

    /// The listed projects changed: Codex's watch follows them too, while Codex is on.
    pub(super) fn follow_codex_projects(&self, paths: &[String]) {
        if !self.agent_on(Agent::Codex) {
            return;
        }
        let (folders, alone) = self.agent_folders(paths);
        if let Ok(mut codex) = self.codex.lock() {
            let moved = crate::agent::AgentWatch::set_listed(&mut *codex, &folders) | crate::agent::AgentWatch::set_alone(&mut *codex, alone.as_deref());
            if moved && crate::agent::AgentWatch::ready(&*codex) {
                crate::agent::AgentWatch::rescan(&mut *codex);
            }
        }
    }

    /// Codex's evaluation merged into Claude's (`ScanResult::merge`), while Codex is on and its
    /// watch has read once. Called with the `claude` watch locked; locks `codex`, then `inner`.
    /// The agents it merged.
    pub(super) fn merge_agents(&self, scan: &mut crate::claude::ScanResult) -> Vec<Agent> {
        let mut merged = Vec::new();
        let Ok(mut codex) = self.codex.lock() else {
            return merged;
        };
        let Ok(mut antigravity) = self.antigravity.lock() else {
            return merged;
        };
        let watches: [&mut dyn crate::agent::AgentWatch; 2] = [&mut *codex, &mut *antigravity];
        for watch in watches {
            if self.agent_on(watch.agent()) && watch.ready() {
                scan.merge(watch.evaluate());
                merged.push(watch.agent());
            }
        }
        merged
    }

    /// A Codex tab a holder kept (`terminal_back`): Codex session `session` runs on in it, tied
    /// again to the `codex` process under the tab's shell `shell` (`CodexWatch::tie_back`), as the
    /// hook had tied it for the Pitwall before this one, which took its events. Else, until the
    /// hook's next event, nothing tells that it runs here: a click on it would open it a second
    /// time (`reveal_codex_as`), and its process would hold every other session back
    /// (`codex_runs_unseen`). A permission request its holder kept open (`wait`) waits on as the
    /// hook told it. Nothing while Codex is off, or when no `codex` runs in the tab.
    pub(super) fn codex_tie_back(&self, session: &str, shell: u32, path: &str, wait: Option<super::terminal::HeldWait>) {
        if !self.agent_on(Agent::Codex) {
            return;
        }
        let Some(pid) = process::process_table().and_then(|table| codex_under(&table, shell)) else {
            return;
        };
        if let Ok(mut codex) = self.codex.lock() {
            codex.tie_back(session, pid, path, wait.map(|wait| (wait.thread, wait.tool, wait.since)));
        }
        self.sessions_cache().codex_stale = true;
    }

    /// Codex's sessions whose process runs now, by session id, as `running_cached` has Claude's:
    /// its pid and parents (for a radio call's caller, a card's session, a tab), its folder, when
    /// it started. None while Codex is off or nothing could be read. Only the sessions the hook
    /// told of, with its parent, can be told: a session without the hook isn't in it, which says
    /// nothing of whether it runs.
    pub(super) fn codex_running(&self) -> Option<HashMap<String, Running>> {
        if !self.agent_on(Agent::Codex) {
            return None;
        }
        {
            let cache = self.sessions_cache();
            let due = cache.codex_stale || cache.codex_at.is_none_or(|at| at.elapsed() >= CODEX_READ_EVERY);
            if !due {
                return cache.codex.clone();
            }
        }

        let tied = self.codex.lock().map(|codex| codex.tied()).unwrap_or_default();
        let table = process::process_table();
        let mut running = if tied.is_empty() { Some(HashMap::new()) } else { table.as_ref().map(|table| running_of(table, &tied)) };
        // One under the shell of a tab that just went is ending with it: it runs no more.
        let gone = self.gone_shells();
        if let Some(running) = running.as_mut().filter(|_| !gone.is_empty()) {
            running.retain(|_, run| !run.lineage.iter().any(|pid| gone.contains(pid)));
        }
        // A tab's session that rests stands as its idle process did (`rest.rs`).
        if let Some(running) = running.as_mut() {
            self.stand_in(Agent::Codex, running);
            // So does a Codex chat's thread: its app server is the tab's (`codex_chats`).
            self.codex_chats(running);
        }
        // Whether a session none of them is may still run, as a click asks it (`codex_liveness`).
        let held = table.as_ref().zip(running.as_ref()).map(|(table, running)| (super::reveal::untied_codex(table, running, true), super::reveal::untied_codex(table, running, false)));

        let mut cache = self.sessions_cache();
        cache.codex = running.clone();
        cache.codex_held = held;
        cache.codex_at = Some(Instant::now());
        cache.codex_stale = false;
        running
    }

    /// The Codex sessions the hook tied to a process since Codex's watch began following them
    /// (this run, Codex on): only these tell by their absence from `codex_running` that they
    /// ended (the board's `stand`). One lost sight of (a restart, Codex off and on) tells nothing.
    pub(super) fn codex_tied_ids(&self) -> HashSet<String> {
        self.codex.lock().map(|codex| codex.tied().into_iter().map(|tie| tie.id).collect()).unwrap_or_default()
    }

    /// Takes the Codex hook's events in (`codex::take_events`); a session that started or ended
    /// has its process looked for again. Returns the listed projects where a turn just ended.
    pub(super) fn codex_take_events(&self) -> Vec<String> {
        let ended = crate::codex::take_events(&self.codex);
        if self.codex.lock().is_ok_and(|mut codex| codex.take_moved()) {
            self.sessions_cache().codex_stale = true;
        }
        ended
    }

    /// Tells the Codex watch which of its sessions' processes run (`codex_running`), before it is
    /// evaluated. Never with a watch locked: it may read the process table.
    pub(super) fn codex_set_running(&self) {
        if !self.agent_on(Agent::Codex) {
            return;
        }
        let running = self.codex_running().map(|running| running.into_keys().collect());
        if let Ok(mut codex) = self.codex.lock() {
            codex.set_running(running);
        }
    }

    /// When the earliest permission request still open in Codex's sessions of the project at
    /// `path` opened (`mark_seen`); none while Codex is off.
    pub(super) fn codex_open_prompt(&self, path: &str) -> Option<u64> {
        if !self.agent_on(Agent::Codex) {
            return None;
        }
        self.codex.lock().ok()?.open_prompt(path)
    }

    /// Where the hook's latest word leaves Codex's session `id`, whatever the scan left out
    /// (`CodexWatch::hook_word`); none while Codex is off.
    pub(super) fn codex_hook_word(&self, id: &str) -> Option<HookWord> {
        if !self.agent_on(Agent::Codex) {
            return None;
        }
        self.codex.lock().ok()?.hook_word(id)
    }

    /// What Codex last said in session `id`, read from the end of its rollout when asked; none
    /// while Codex is off.
    pub(super) fn codex_last_message(&self, id: &str) -> Option<String> {
        if !self.agent_on(Agent::Codex) {
            return None;
        }
        let known = self.codex.lock().ok().and_then(|codex| codex.rollout_of(id));
        if let Some(file) = known {
            return crate::codex::message_in(&file);
        }
        self.codex_homes().iter().find_map(|home| crate::codex::last_message(home, id))
    }

    /// Codex's homes to put the hook in or take it out of, at the user's word: Codex's own and
    /// every added account's that is there, whether Codex is on or not (taken out while it is off,
    /// it leaves none behind in an account's home).
    fn codex_hook_homes(&self) -> Vec<PathBuf> {
        let others = self.accounts_of(Agent::Codex).others.into_iter().map(|account| PathBuf::from(account.dir)).filter(|dir| dir.is_dir());
        std::iter::once(self.cfg.codex_home.clone()).chain(others).collect()
    }

    /// Installs Pitwall's hook into Codex's `hooks.json` (never `config.toml`, never a trust of
    /// its own: Codex runs it once the user trusted it in `/hooks`), or brings an older one up to
    /// date; in every Codex account's home too.
    pub fn install_codex_hook(&self) -> Result<(), String> {
        let mut result = Ok(());
        for home in self.codex_hook_homes() {
            let done = if home == self.cfg.codex_home { self.codex_hook().install() } else { CodexHook::new(&home, &self.cfg.registry_dir).install() };
            if result.is_ok() {
                result = done;
            }
        }
        self.update_codex_hook_status();
        self.notify();
        result
    }

    /// Codex's models for the account whose folder is `home` (none: the main one), id and name, as
    /// its app server lists them (`model/list`, `codex_hooks::ask_server`), held an hour in memory;
    /// why there are none. Its answer's other fields are not read.
    pub fn codex_models(&self, home: Option<&Path>) -> Result<Vec<(String, String)>, ModelsProblem> {
        // One ask at a time: whoever waited finds the answer held.
        static ASKING: std::sync::Mutex<()> = std::sync::Mutex::new(());
        if !self.agent_on(Agent::Codex) {
            return Err(ModelsProblem::Missing);
        }
        let _asking = ASKING.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some((_, models)) = self.codex_models_held(home).filter(|(at, _)| at.elapsed() < MODELS_FOR) {
            return Ok(models);
        }
        let codex = crate::accounts::codex_sync::codex_program().ok_or(ModelsProblem::Missing)?;
        let folder = home.map(|home| home.to_string_lossy().into_owned());
        let env: Vec<(&str, &str)> = folder.as_deref().map(|folder| (Agent::Codex.profile().account_var, folder)).into_iter().collect();
        let answer = crate::codex_hooks::ask_server(&codex, &env, home.unwrap_or(&self.cfg.codex_home), "model/list", serde_json::json!({ "limit": 100 }));
        let models = crate::agent::codex::models_in(&answer.ok_or(ModelsProblem::Missing)?);
        if models.is_empty() {
            return Err(ModelsProblem::None);
        }
        self.sessions_cache().codex_models.insert(home.map(Path::to_path_buf), (Instant::now(), models.clone()));
        Ok(models)
    }

    /// The MCP servers a Codex run in `path` would start with the account whose folder is `home`, the
    /// project's own too, by their names (`config/read`); none when Codex doesn't say.
    pub(super) fn codex_servers(&self, home: Option<&Path>, path: &str) -> Option<Vec<String>> {
        let codex = crate::accounts::codex_sync::codex_program()?;
        let folder = home.map(|home| home.to_string_lossy().into_owned());
        let env: Vec<(&str, &str)> = folder.as_deref().map(|folder| (Agent::Codex.profile().account_var, folder)).into_iter().collect();
        let asked = serde_json::json!({ "includeLayers": false, "cwd": path });
        crate::agent::codex::servers_in(&crate::codex_hooks::ask_server(&codex, &env, home.unwrap_or(&self.cfg.codex_home), "config/read", asked)?)
    }

    fn codex_models_held(&self, home: Option<&Path>) -> Option<super::sessions::ModelsRead> {
        self.sessions_cache().codex_models.get(&home.map(Path::to_path_buf)).cloned()
    }

    /// The ids a Codex start of that account takes: what Codex lists, else what it last listed, else
    /// `KNOWN_MODELS`.
    pub(super) fn codex_model_ids(&self, home: Option<&Path>) -> Vec<String> {
        let listed = self.codex_models(home).ok().or_else(|| self.codex_models_held(home).map(|(_, models)| models));
        match listed {
            Some(models) => models.into_iter().map(|(id, _)| id).collect(),
            None => crate::agent::codex::KNOWN_MODELS.map(str::to_string).into(),
        }
    }

    /// `model` while a Codex of that account has it, else none: Codex's own choice. Codex is asked
    /// only about one that the list at hand (what it last listed, else `KNOWN_MODELS`) lacks.
    pub(super) fn codex_listed(&self, model: Option<CodexModel>, home: Option<&Path>) -> Option<CodexModel> {
        model.filter(|model| {
            let at_hand = match self.codex_models_held(home) {
                Some((_, models)) => models.iter().any(|(id, _)| id == model.id()),
                None => crate::agent::codex::KNOWN_MODELS.contains(&model.id()),
            };
            at_hand || self.codex_model_ids(home).iter().any(|id| id == model.id())
        })
    }

    /// `start` with a model its agent has (`codex_listed`); an agent other than Codex checks its own.
    pub(super) fn start_listed(&self, mut start: Start, home: Option<&Path>) -> Start {
        if start.agent == Agent::Codex {
            start.codex.model = self.codex_listed(start.codex.model, home);
        }
        start
    }

    /// Why a model the radio named for `agent` can't be had, with the ones that can; none when it
    /// can, or when the agent's own start tells.
    pub(super) fn model_refused(&self, agent: Agent, model: &str, home: Option<&Path>) -> Option<String> {
        if agent != Agent::Codex || CodexModel::parse(model).is_some_and(|model| self.codex_listed(Some(model), home).is_some()) {
            return None;
        }
        Some(format!("Codex's `model` is one of: {}.", self.codex_model_ids(home).join(", ")))
    }

    /// Asks Codex itself whether it trusts and runs Pitwall's hook in its own home (Settings ›
    /// Agents › Codex, "Check"; `CodexHook::ask_codex`): once it runs every entry, that is written
    /// down and the hook reads at work without waiting for an event. What Codex said, counted.
    pub fn check_codex_hook(&self) -> Result<crate::codex_hooks::CodexTrust, String> {
        if !self.agent_on(Agent::Codex) {
            return Err(t!("core.codex.askFailed"));
        }
        let codex = crate::accounts::codex_sync::codex_program().ok_or_else(|| t!("radio.missing.codex"))?;
        let hook = self.codex_hook();
        let trust = hook.ask_codex(&codex, &[])?;
        if trust.trusted == trust.total {
            hook.note_trusted();
        }
        if self.update_codex_hook_status() {
            self.notify();
        }
        Ok(trust)
    }

    /// Takes Pitwall's entries out of Codex's `hooks.json`, nothing else of it; out of every
    /// Codex account's home too.
    pub fn uninstall_codex_hook(&self) -> Result<(), String> {
        let mut result = Ok(());
        for home in self.codex_hook_homes() {
            let done = if home == self.cfg.codex_home { self.codex_hook().take_out() } else { CodexHook::new(&home, &self.cfg.registry_dir).take_out() };
            if result.is_ok() {
                result = done;
            }
        }
        if result.is_ok() {
            result = self.codex_hook().uninstall();
        }
        self.update_codex_hook_status();
        self.notify();
        result
    }

    /// Where Pitwall's hook stands in Codex's own home, for Settings: not installed, installed and
    /// waiting for the user's trust in Codex, or at work (`CodexWatch::hook_state`). Read only
    /// while Codex is on; off, it stays as last read.
    pub(super) fn codex_hook_status(&self) -> Option<CodexHookStatus> {
        if !self.agent_on(Agent::Codex) {
            return None;
        }
        let hook = self.codex_hook();
        let mut status = hook.status();
        if status.state != HookState::Missing {
            let changed = hook.changed_at();
            let heard_before = hook.heard_since_changed();
            let mut heard = false;
            status.state = if hook.trusted_since_changed() {
                // Codex itself said it runs every entry, whatever sessions began before that.
                HookState::Working
            } else {
                self.codex.lock().map_or(status.state, |codex| {
                    heard = codex.heard_at_home(changed);
                    codex.hook_state(changed, heard_before)
                })
            };
            // Written down only on an event known to be this home's, never an account's.
            if status.state == HookState::Working && heard && !heard_before {
                hook.note_heard();
            }
        }
        Some(status)
    }

    /// Where Pitwall's hook stands in the Codex home `home`, the main one's or an account's: not
    /// in its `hooks.json`, waiting for the user's trust in that home's Codex (`/hooks`), or at
    /// work. An account's is weighed as the main one's is, from its own sessions
    /// (`CodexWatch::hook_state_in`) and what was written down of its file (`heard_since_changed`).
    /// Missing while Codex is off: nothing of it is read.
    pub fn codex_hook_in(&self, home: &Path) -> HookState {
        if !self.agent_on(Agent::Codex) {
            return HookState::Missing;
        }
        if home == self.cfg.codex_home {
            return self.codex_hook_status().map_or(HookState::Missing, |status| status.state);
        }
        let hook = CodexHook::new(home, &self.cfg.registry_dir);
        if hook.status().state == HookState::Missing {
            return HookState::Missing;
        }
        if hook.trusted_since_changed() || hook.heard_since_changed() {
            return HookState::Working;
        }
        self.codex.lock().map(|codex| codex.hook_state_in(home, hook.changed_at())).unwrap_or(HookState::Waiting)
    }

    /// The hook's state into what the snapshot carries; true when it changed.
    pub(super) fn update_codex_hook_status(&self) -> bool {
        let Some(status) = self.codex_hook_status() else {
            return false;
        };
        let heard = self.codex.lock().ok().and_then(|codex| codex.heard());
        let mut inner = self.lock();
        let seen = agents::HookSeen { state: status.state, outdated: status.outdated };
        let changed = inner.hook(Agent::Codex) != seen || inner.codex_heard != heard;
        inner.hooks.insert(Agent::Codex, seen);
        inner.codex_heard = heard;
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::codex::tests::{marked, write_rollouts, CLI, CLI_ID, LATEST, LATEST_ID, PROJECT};

    /// Every look into the Codex home under `root` (`codex::LOOKS`), from any test's thread.
    fn looks_under(root: &Path) -> Vec<PathBuf> {
        crate::codex::LOOKS.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).iter().filter(|path| path.starts_with(root)).cloned().collect()
    }

    /// `/new` while a turn runs (Codex 0.180.0 on) leaves the turn at work in the same process, as
    /// seen live: its session keeps running until it ends, or its permission request would go
    /// unheard and its tab's rest would cut it. One left idle still drops out.
    #[test]
    fn a_turn_left_behind_by_new_keeps_its_session_running() {
        let process = |parent: u32, name: &str| ProcessInfo { parent, line: name.into(), name: name.into(), program: name.into() };
        let table: HashMap<u32, ProcessInfo> = [(10, process(1, "zsh")), (20, process(10, "codex"))].into();
        let tie = |id: &str, started: u64, open: bool| Tied { id: id.into(), ppid: 20, cwd: None, started: Some(started), vscode: false, open };
        let runs = |tied: &[Tied]| {
            let mut ids: Vec<String> = running_of(&table, tied).into_keys().collect();
            ids.sort();
            ids
        };
        assert_eq!(runs(&[tie("old", 1, true), tie("new", 2, false)]), ["new", "old"]);
        assert_eq!(runs(&[tie("old", 1, false), tie("new", 2, true)]), ["new"]);
        let running = running_of(&table, &[tie("old", 1, true), tie("new", 2, false)]);
        assert_eq!(beside(&running, "new").collect::<Vec<_>>(), ["old"]);
    }

    /// A Codex model goes onto a command line only while Codex has it: what it last listed for the
    /// account the session runs with, else `KNOWN_MODELS`. Any other word of a model's shape (a
    /// settings file's, a card's, the radio's) starts Codex with its own choice.
    #[test]
    fn a_codex_start_takes_only_a_model_codex_lists() {
        let tmp = tempfile::tempdir().unwrap();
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
        core.lock().settings.agents.of_mut(Agent::Codex).on = Some(true);
        let taken = |model: &str, home: Option<&Path>| {
            let start = Start::chosen(Some("codex"), Some(model), Some("readOnly"));
            core.start_listed(start, home).codex.args().join(" ")
        };
        // Codex can't be asked in a test: the list Pitwall knows.
        assert_eq!(taken("gpt-6.3-astra", None), "-m gpt-6.3-astra -s read-only");
        for word in ["gpt-9-nova", "never", "danger-full-access"] {
            assert_eq!(taken(word, None), "-s read-only", "{word}");
            assert!(core.model_refused(Agent::Codex, word, None).unwrap().contains("gpt-6.3-astra"));
        }

        // Its answer: the models it shows, in its order, nothing else of it kept.
        let answer = r#"{"id":2,"result":{"data":[{"id":"gpt-9-nova","displayName":"GPT-9-Nova","hidden":false},{"id":"gpt-reserve","hidden":true},{"id":"--yolo"},{"id":"gpt-6-luna"}]}}"#;
        let listed = crate::agent::codex::models_in(answer);
        assert_eq!(listed, [("gpt-9-nova".to_string(), "GPT-9-Nova".to_string()), ("gpt-6-luna".into(), "gpt-6-luna".into())]);
        assert!(crate::agent::codex::models_in(r#"{"id":2,"error":{"code":1}}"#).is_empty());
        core.sessions_cache().codex_models.insert(None, (Instant::now(), listed));

        assert_eq!(taken("gpt-9-nova", None), "-m gpt-9-nova -s read-only");
        assert_eq!(taken("gpt-6.3-astra", None), "-s read-only", "one Codex no longer lists");
        assert_eq!(core.model_refused(Agent::Codex, "gpt-9-nova", None), None);
        // Another account's list is its own.
        assert_eq!(taken("gpt-9-nova", Some(&tmp.path().join("side"))), "-s read-only");
        // Claude's start is left as it is.
        let claude = Start::chosen(None, Some("opus"), None);
        assert_eq!(core.start_listed(claude, None), claude);
    }

    /// What is written down of the hook outlives a restart: an account's event, or one whose home
    /// isn't known yet, never says there that the main home's hook runs.
    #[cfg(target_os = "macos")]
    #[test]
    fn only_an_event_of_the_main_home_is_written_down_as_heard() {
        let tmp = tempfile::tempdir().unwrap();
        let (home, side) = (tmp.path().join("codex"), tmp.path().join("codex-side"));
        fs::create_dir_all(&home).unwrap();
        fs::create_dir_all(&side).unwrap();
        let core = Core::new(
            CoreConfig {
                registry_dir: tmp.path().join("registry"),
                claude_dir: tmp.path().join("claude").join("projects"),
                codex_home: home.clone(),
                antigravity_home: tmp.path().join("antigravity"),
                settings_file: tmp.path().join("config").join("settings.json"),
                claude_settings: tmp.path().join("claude").join("settings.json"),
                legacy_registries: Vec::new(),
                title: "Pitwall".into(),
            },
            Arc::new(|_| {}),
        );
        {
            let mut inner = core.lock();
            let codex = inner.settings.agents.of_mut(Agent::Codex);
            codex.on = Some(true);
            codex.accounts.others = vec![crate::settings::ClaudeAccount { id: "side".into(), name: "Side".into(), dir: side.to_string_lossy().into_owned(), shared: false, sync: false }];
        }
        core.install_codex_hook().unwrap();
        core.follow_agents();
        let heard = tmp.path().join("registry").join("codex-hook-heard.json");
        let told = |id: &str, home: &Path, rollout: &str| {
            // After `hooks.json` was written, whose time is a millisecond's.
            thread::sleep(Duration::from_millis(20));
            crate::hooks::write_event(&tmp.path().join("registry").join("codex-events"), &format!("event=SessionStart\nsession_id={id}\ncwd={PROJECT}\nppid=4242\n")).unwrap();
            core.follow_agents();
            let before = heard.exists();
            write_rollouts(home, &[(id, rollout)]);
            core.follow_agents();
            (before, heard.exists(), core.codex_hook_in(&tmp.path().join("codex")), core.codex_hook_in(&side))
        };

        assert_eq!(told(CLI_ID, &side, CLI), (false, false, HookState::Waiting, HookState::Working));
        assert_eq!(told(LATEST_ID, &home, LATEST), (false, true, HookState::Working, HookState::Working));
    }

    /// A user who turned Codex off has said Pitwall is not to read it: its rollouts, its names,
    /// its hook's file and its processes are neither read nor watched, whatever Pitwall does
    /// meanwhile, until it is turned on.
    #[test]
    fn an_agent_that_is_off_is_read_for_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("codex");
        write_rollouts(&home, &[(LATEST_ID, LATEST), (CLI_ID, CLI)]);
        fs::write(home.join("session_index.jsonl"), format!("{{\"id\":\"{CLI_ID}\",\"thread_name\":\"Login\"}}\n")).unwrap();
        fs::write(home.join("hooks.json"), "{}").unwrap();
        let events = tmp.path().join("registry").join("codex-events");
        fs::create_dir_all(&events).unwrap();
        crate::hooks::write_event(&events, &format!("event=SessionStart\nsession_id={CLI_ID}\ncwd={PROJECT}\nppid=4242\n")).unwrap();
        assert!(marked(LATEST).contains(crate::codex::tests::SECRET));

        let core = Core::new(
            CoreConfig {
                registry_dir: tmp.path().join("registry"),
                claude_dir: tmp.path().join("claude").join("projects"),
                codex_home: home.clone(),
                antigravity_home: home.with_file_name("antigravity"),
                settings_file: tmp.path().join("config").join("settings.json"),
                claude_settings: tmp.path().join("claude").join("settings.json"),
                legacy_registries: Vec::new(),
                title: "Pitwall".into(),
            },
            Arc::new(|_| {}),
        );
        core.lock().settings.agents.of_mut(Agent::Codex).on = Some(false);

        core.poll_files();
        core.look_for_agents();
        core.follow_agents();
        core.refresh_claude();
        core.mark_seen(PROJECT);
        let view = core.sessions_view(&HashMap::new());
        assert_eq!(core.last_message(CLI_ID), None);
        assert_eq!(core.codex_running(), None);
        assert!(!core.update_codex_hook_status());

        assert!(!core.agent_on(Agent::Codex));
        assert!(view.sessions.iter().all(|row| row.agent == Agent::Claude));
        assert!(core.lock().scanned.iter().all(|session| session.agent == Agent::Claude));
        assert_eq!(looks_under(&home), Vec::<PathBuf>::new());

        // On: read and followed.
        core.lock().settings.agents.of_mut(Agent::Codex).on = Some(true);
        core.agents_changed();
        assert!(!looks_under(&home).is_empty());
        let scanned: Vec<String> = core.lock().scanned.iter().filter(|session| session.agent == Agent::Codex).map(|session| session.id.clone()).collect();
        assert!(scanned.contains(&CLI_ID.to_string()) && scanned.contains(&LATEST_ID.to_string()), "{scanned:?}");
    }
}
