//! What the core asks of Codex (`AgentCore`): its running sessions as its hook tied them to their
//! processes, its sessions' rollouts, and the rules its sessions are opened again by. Codex lets one
//! process at a time write a thread (its writer lock), so a session that can't be told to have ended
//! is opened all the same: a second Codex says so in its tab and writes nothing.

use super::super::radio::register;
use super::*;
use crate::agent::codex::Codex;
use crate::codex_hooks::CodexHook;

impl AgentCore for Codex {
    fn folder(&self, cfg: &CoreConfig) -> Option<PathBuf> {
        Some(cfg.codex_home.clone())
    }

    fn running(&self, core: &Core) -> Option<HashMap<String, Running>> {
        core.codex_running()
    }

    /// The process table is looked at again.
    fn running_afresh(&self, core: &Core) -> Option<HashMap<String, Running>> {
        core.sessions_cache().codex_stale = true;
        core.codex_running()
    }

    fn liveness(&self, core: &Core, session: &str) -> Liveness {
        core.codex_liveness(session)
    }

    fn log(&self, core: &Core, session: &str) -> Option<PathBuf> {
        core.codex_rollout(session).map(|(_, rollout, _)| rollout)
    }

    fn said(&self, log: &Path) -> Option<String> {
        crate::codex::message_in(log)
    }

    /// As Codex's watch has it.
    fn at_work(&self, core: &Core, _running: &HashMap<String, Running>) -> HashSet<String> {
        core.lock().scanned.iter().filter(|state| state.agent == Agent::Codex && state.phase == SessionPhase::Working).map(|state| state.id.clone()).collect()
    }

    /// One that a `codex` process no hook tied may hold (`codex_runs_unseen`: the Codex plugin of
    /// Claude Code leaves its app server running) comes back too, as a click opens it (the user's
    /// word, 2026-11-03), while its rollout is there.
    fn comes_back(&self, core: &Core, session: &str) -> bool {
        match core.codex_liveness(session) {
            Liveness::Stopped | Liveness::Ended => true,
            Liveness::Running { .. } => false,
            Liveness::Unknown => core.codex_running().is_some() && core.codex_rollout(session).is_some(),
        }
    }

    /// By its hook's word, with no turn open however quiet: a Persistent turn sleeps idle-looking for
    /// hours, and one only its rollout tells of may sit at a dialog unseen.
    fn may_rest(&self, weighed: &Weighed) -> bool {
        weighed.hooked && weighed.phase == Some(SessionPhase::Idle) && !weighed.turn_open
    }

    fn is_own(&self, process: &ProcessInfo) -> bool {
        crate::process::is_codex(process)
    }

    fn fuel(&self, fuel: &Fuel) -> Held {
        fuel.codex()
    }

    /// Its 5-hour window's, else its week's.
    fn refill(&self, state: &UsageState) -> Option<u64> {
        crate::fuel::refill_in(state, &["five_hour", "seven_day"])
    }

    /// While the window its last words are of hasn't refilled since.
    fn alerts(&self, _state: &UsageState, window: &Window, now: i64) -> bool {
        window.resets_at.is_none_or(|at| at > now)
    }

    /// The innermost one that holds the folder it ran in.
    fn project_of(&self, folder: &str, listed: &[String]) -> Option<String> {
        let folder = Path::new(folder);
        listed.iter().filter(|path| !path.is_empty() && folder.starts_with(path)).max_by_key(|path| path.len()).cloned()
    }

    #[cfg(target_os = "macos")]
    fn mark(&self) -> Option<&'static [u8]> {
        Some(include_bytes!("../../../icons/tray-mark-codex.png"))
    }

    fn is_other(&self, main: &Path, dir: &Path) -> bool {
        dir.is_dir() && dir != main
    }

    fn hook_in(&self, core: &Core, dir: &Path) -> Option<HookState> {
        dir.is_dir().then(|| core.codex_hook_in(dir))
    }

    fn take_hook(&self, dir: &Path, registry: &Path, main: bool) {
        let hook = CodexHook::new(dir, registry);
        let _ = if main { hook.uninstall() } else { hook.take_out() };
    }

    fn radio_put(&self, dir: Option<&Path>) -> Result<(), String> {
        register::codex_add(dir)
    }

    fn radio_take(&self, dir: Option<&Path>) -> Result<(), String> {
        register::codex_remove(dir)
    }

    fn radio_listed(&self) -> Listed {
        register::codex_listed(None)
    }

    /// Each home's own sessions are followed: an account added is, one removed is let go, at once
    /// (`codex_homes`).
    fn accounts_moved(&self, core: &Core) {
        core.follow_codex(&core.listed_paths());
    }

    /// Whether its home has a sign-in (`codex_usage::signed_in`).
    fn signed_out(&self, core: &Core, _id: &str, dir: Option<&str>, shown: &str) -> Option<String> {
        let home = dir.map_or_else(|| core.codex_main_home(), PathBuf::from);
        (!crate::codex_usage::signed_in(&home))
            .then(|| format!("Codex's account \"{shown}\" isn't signed in, so a tab opened with it couldn't work. The user signs it in in Pitwall: Settings › Agents › Codex."))
    }

    /// With the account whose home keeps its rollout, read-only where it was; one that can't be
    /// told as one that ended.
    fn opens_for_phone(&self, core: &Core, _path: &str, session: &str) -> Result<(Liveness, Option<String>, bool), &'static str> {
        if !core.agent_on(Agent::Codex) {
            return Err("off");
        }
        let Some((account, _, _)) = core.codex_rollout(session) else {
            return Err("gone");
        };
        let liveness = match core.codex_liveness(session) {
            Liveness::Unknown => Liveness::Ended,
            liveness => liveness,
        };
        Ok((liveness, Some(account), core.codex_mode_of(session).read_only()))
    }

    /// With the account whose home keeps its rollout, whatever can be told of it.
    fn opens_for_lap(&self, core: &Core, session: &str, _liveness: &Liveness, _account: Option<&str>) -> Result<String, String> {
        core.codex_rollout(session).map(|(account, _, _)| account).ok_or_else(|| t!("core.laps.error.noSession"))
    }
}
