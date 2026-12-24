//! What the core asks of Antigravity's CLI (`agy`, `AgentCore`): its running conversations as its
//! hook tied them to their `agy`, their transcripts, and the rules they are opened again by. `agy`
//! lets two processes write one conversation (FACTS §9), so one that may run is never opened again:
//! its process looked for, and its CLI's list asked, first.

use super::super::radio::register;
use super::super::send::asks;
use super::*;
use crate::agent::antigravity::Antigravity;
use crate::antigravity_hooks::AntigravityHook;

impl AgentCore for Antigravity {
    fn folder(&self, cfg: &CoreConfig) -> Option<PathBuf> {
        Some(cfg.antigravity_home.clone())
    }

    /// Not on Windows yet: its hook and its tabs there were never tried.
    fn found(&self, cfg: &CoreConfig) -> bool {
        cfg!(not(windows)) && cfg.antigravity_home.is_dir()
    }

    fn running(&self, core: &Core) -> Option<HashMap<String, Running>> {
        core.antigravity_running()
    }

    fn running_afresh(&self, core: &Core) -> Option<HashMap<String, Running>> {
        core.sessions_cache().agy_stale = true;
        core.antigravity_running()
    }

    fn liveness(&self, core: &Core, session: &str) -> Liveness {
        let Some(running) = core.antigravity_running() else {
            return Liveness::Unknown;
        };
        match running.get(session) {
            Some(run) => Liveness::Running { entrypoint: run.entrypoint.clone(), lineage: run.lineage.clone() },
            None if core.antigravity_tied_ids().contains(session) => Liveness::Ended,
            None => Liveness::Unknown,
        }
    }

    fn log(&self, core: &Core, session: &str) -> Option<PathBuf> {
        core.antigravity.lock().ok()?.transcript(session).filter(|file| file.is_file())
    }

    /// A conversation the hook didn't tie to a process in this run (only the day's file still has it
    /// after a restart, or a `/clear` took its `agy`) can't be told while an untied `agy` may hold it
    /// (`agy_held`); once none may, one quiet a while has ended.
    fn look_at(&self, core: &Core, sessions: &[(&str, &str)], readable: bool) -> HashMap<String, Looked> {
        let held = core.sessions_cache().agy_held.filter(|_| readable);
        sessions.iter().map(|(id, _)| (id.to_string(), Looked { held, ..Looked::default() })).collect()
    }

    fn said(&self, log: &Path) -> Option<String> {
        crate::antigravity::message_in(log)
    }

    fn asked(&self, log: &Path) -> Option<String> {
        crate::antigravity::request_in(log)
    }

    fn limit_cut(&self, log: &Path) -> Option<LimitCut> {
        crate::antigravity::limit_cut(log)
    }

    fn at_work(&self, core: &Core, _running: &HashMap<String, Running>) -> HashSet<String> {
        core.lock().scanned.iter().filter(|state| state.agent == Agent::Antigravity && state.phase == SessionPhase::Working).map(|state| state.id.clone()).collect()
    }

    /// Only a conversation no `agy` holds, by its process and by its CLI's list.
    fn comes_back(&self, core: &Core, session: &str) -> bool {
        match self.liveness(core, session) {
            Liveness::Running { .. } => false,
            _ => core.antigravity_conversations().is_some_and(|list| list.get(session) == Some(&false)),
        }
    }

    /// Idle by the hook's word, with no work left in the background (S5).
    fn may_rest(&self, weighed: &Weighed) -> bool {
        weighed.hooked && weighed.phase == Some(SessionPhase::Idle) && !weighed.turn_open
    }

    fn is_own(&self, process: &ProcessInfo) -> bool {
        crate::process::is_antigravity(process)
    }

    /// Its ACP server behind a shim (`core/chat/antigravity.rs`).
    fn chat(&self) -> &'static dyn ChatAgent {
        &Antigravity
    }

    /// A `SIGTERM` puts its terminal back as it was (FACTS §10).
    fn leaves_modes_on(&self) -> bool {
        false
    }

    fn project_of(&self, folder: &str, listed: &[String]) -> Option<String> {
        let folder = Path::new(folder);
        listed.iter().filter(|path| !path.is_empty() && folder.starts_with(path)).max_by_key(|path| path.len()).cloned()
    }

    fn hook_in(&self, core: &Core, _dir: &Path) -> Option<HookState> {
        Some(core.lock().hook(Agent::Antigravity).state)
    }

    fn told_by_hook_alone(&self) -> bool {
        true
    }

    fn hook_by_cli(&self) -> bool {
        true
    }

    fn take_hook(&self, dir: &Path, registry: &Path, _main: bool) {
        let hook = AntigravityHook::new(dir, registry);
        if hook.status().state != HookState::Missing && register::agy(&format!("agy plugin uninstall {}", crate::antigravity_hooks::PLUGIN)).is_some_and(|(code, _)| code == Some(0)) {
            hook.forget();
        }
    }

    fn radio_put(&self, _dir: Option<&Path>) -> Result<(), String> {
        register::agy_add()
    }

    fn radio_take(&self, _dir: Option<&Path>) -> Result<(), String> {
        register::agy_remove()
    }

    fn radio_listed(&self) -> Listed {
        register::agy_listed()
    }

    fn opens_for_phone(&self, core: &Core, _path: &str, session: &str) -> Result<(Liveness, Option<String>, bool), &'static str> {
        if !core.agent_on(Agent::Antigravity) {
            return Err("off");
        }
        if self.log(core, session).is_none() {
            return Err("gone");
        }
        let liveness = match self.liveness(core, session) {
            Liveness::Unknown if self.comes_back(core, session) => Liveness::Ended,
            liveness => liveness,
        };
        Ok((liveness, None, false))
    }

    fn opens_for_lap(&self, core: &Core, session: &str, _liveness: &Liveness, _account: Option<&str>) -> Result<String, String> {
        self.log(core, session).map(|_| crate::accounts::MAIN.to_string()).ok_or_else(|| t!("core.laps.error.noSession"))
    }

    fn owns(&self, core: &Core, session: &str) -> bool {
        core.antigravity.lock().is_ok_and(|watch| watch.knows(session)) || self.log(core, session).is_some()
    }

    /// Its tab shown while it runs in one of Pitwall's; else opened again in a new one, only once
    /// no `agy` holds it (`open_tab` refuses one that may run).
    fn reveal(&self, core: &Arc<Core>, path: &str, session: &str) {
        if let Liveness::Running { lineage, .. } = self.liveness(core, session) {
            if let Some((id, path)) = core.pitwall_terminal(&lineage) {
                core.reveal_terminal(path, id);
                return;
            }
            core.open_outside(path);
            return;
        }
        if !core.reopen_antigravity(path, session) {
            core.open_outside(path);
        }
    }

    fn carry(&self, core: &Core, session: &str, ran: bool, given: Option<u64>, heard: bool) -> Carry {
        let running = core.antigravity_running();
        if running.as_ref().is_some_and(|running| running.contains_key(session)) {
            return Carry::Follow;
        }
        let gone = ran && running.is_some();
        let logged = given.is_some() && self.log(core, session).is_some();
        super::super::board::carry(true, false, &Liveness::Unknown, logged, gone || heard)
    }

    fn tied(&self, core: &Core) -> Option<HashSet<String>> {
        Some(core.antigravity_tied_ids())
    }

    fn one_conversation(&self, run: &Running, in_tab: bool) -> bool {
        run.app.is_some() || in_tab
    }

    /// The conversation whose `agy` runs under the tab's shell, started since the card was given.
    fn session_in(&self, core: &Core, _tab: u64, shell: u32, given: u64, _folder: &str, _shells: &[(u32, u64, String)]) -> Option<String> {
        let running = core.antigravity_running()?;
        running.into_iter().filter(|(_, run)| run.lineage.contains(&shell) && run.started_at.is_none_or(|at| at + 2_000 >= given)).map(|(id, _)| id).next()
    }

    fn takes(&self, core: &Core, session: &str, _run: &Running, state: Option<&SessionState>) -> Result<(), SendSkip> {
        let word = core.antigravity_hook_word(session);
        if word == Some(HookWord::Dialog) || state.is_some_and(asks) {
            return Err(SendSkip::Dialog);
        }
        word.map(|_| ()).ok_or(SendSkip::Unhooked)
    }

    fn untold(&self) -> SendSkip {
        SendSkip::Unhooked
    }

    fn last_message(&self, core: &Core, session: &str) -> Option<String> {
        core.antigravity_last_message(session)
    }

    fn hook_word(&self, core: &Core, session: &str) -> Option<HookWord> {
        core.antigravity_hook_word(session)
    }

    fn unsure(&self, read: Option<&SessionState>, word: Option<HookWord>) -> Option<String> {
        (read.is_none() || word.is_none()).then(|| "running; where it stands can't be read without Pitwall's hook".to_string())
    }

    fn followed_how(&self, core: &Core, _dir: Option<&Path>) -> &'static str {
        match core.lock().hook(Agent::Antigravity).state {
            HookState::Missing => {
                " Pitwall's hook isn't in Antigravity, so Pitwall can't follow this tab: tab_wait, tab_list and tab_result won't see it. The user adds the hook in Pitwall: Settings › Agents › Antigravity."
            }
            _ => " Pitwall sees Antigravity's dialogs only while its tab tells them (a terminal of Pitwall's on macOS or Linux).",
        }
    }

    fn fuel(&self, fuel: &Fuel) -> Held {
        fuel.antigravity()
    }

    /// Its 5-hour window's, else its week's (a free account has a week alone).
    fn refill(&self, state: &UsageState) -> Option<u64> {
        crate::fuel::refill_in(state, &["five_hour", "seven_day"])
    }

    /// Only just read, as Claude's: an older reading, kept while `agy` can't be asked, tells nothing
    /// new.
    fn alerts(&self, state: &UsageState, _window: &Window, _now: i64) -> bool {
        state.status == Status::Ready
    }

    #[cfg(target_os = "macos")]
    fn mark(&self) -> Option<&'static [u8]> {
        Some(include_bytes!("../../../icons/tray-mark-antigravity.png"))
    }

    fn no_reading(&self, status: Status) -> (&'static str, &'static str) {
        match status {
            Status::SignedOut => ("not signed in, no reading", "Antigravity's CLI isn't signed in, so there is no reading of its limits."),
            Status::Loading | Status::Ready => ("no reading yet", "Pitwall is reading Antigravity's limits for the first time. Ask again in a minute."),
            _ => ("Pitwall couldn't read it", "Pitwall couldn't read Antigravity's limits through its CLI. It tries again by itself."),
        }
    }

    /// What `agy usage` said.
    fn read_how(&self) -> &'static str {
        "as its CLI last told them"
    }
}

impl Core {
    /// Opens an Antigravity conversation again (`agy --conversation`) in a new tab of its project's
    /// terminals, in the mode written down for it, and shows it; never a second tab on one (`open_once`).
    /// A conversation of the Sessions page or a card brought up, as `resume_codex` is Codex's: its
    /// tab while it runs in one of Pitwall's; one that runs elsewhere is left alone (`agy` lets two
    /// processes write it); one that ended opened again in a new tab.
    pub fn resume_antigravity(self: &Arc<Self>, path: &str, session: &str) -> Resumed {
        if !crate::start::is_uuid(session) {
            return Resumed::Missing;
        }
        if let Liveness::Running { lineage, .. } = Antigravity.liveness(self, session) {
            if let Some((id, path)) = self.pitwall_terminal(&lineage) {
                self.reveal_terminal(path, id);
                return Resumed::Shown;
            }
            return Resumed::Missing;
        }
        if self.reopen_antigravity(path, session) { Resumed::Opened } else { Resumed::Missing }
    }

    pub(in crate::core) fn reopen_antigravity(self: &Arc<Self>, path: &str, session: &str) -> bool {
        let Some(path) = self.terminal_places().into_iter().find(|place| crate::registry::same_path(place, path)) else {
            return false;
        };
        if Antigravity.log(self, session).is_none() {
            return false;
        }
        let launch = super::super::terminal::Launch::resume(Agent::Antigravity, session.to_string(), false);
        let open = || self.open_terminal_with(&path, &launch, None, false, None, false, None);
        let tab = match self.open_once(session, open) {
            super::super::reveal::Opened::Opening => return true,
            super::super::reveal::Opened::Failed(_) => return false,
            super::super::reveal::Opened::Held(tab) => tab,
            super::super::reveal::Opened::New(view) => {
                self.board_resumed(session, view.id);
                view.id
            }
        };
        self.reveal_terminal(path, tab);
        true
    }
}
