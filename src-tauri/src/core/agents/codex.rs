//! What the core asks of Codex (`AgentCore`): its running sessions as its hook tied them to their
//! processes, its sessions' rollouts, and the rules its sessions are opened again by. Codex lets one
//! process at a time write a thread (its writer lock), so a session that can't be told to have ended
//! is opened all the same: a second Codex says so in its tab and writes nothing.

use super::super::assistant::modified_ms;
use super::super::radio::{register, state_of};
use super::super::reveal::{codex_cli, codex_runs_unseen};
use super::super::send::asks;
use super::*;
use crate::agent::codex::Codex;
use crate::claude::TurnKind;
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

    fn asked(&self, log: &Path) -> Option<String> {
        crate::codex::request_in(log)
    }

    fn limit_cut(&self, log: &Path) -> Option<LimitCut> {
        crate::codex::limit_cut(log)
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

    fn chat(&self) -> &'static dyn ChatAgent {
        &Codex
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

    fn owns(&self, core: &Core, session: &str) -> bool {
        core.is_codex_session(session)
    }

    fn reveal(&self, core: &Arc<Core>, path: &str, session: &str) {
        let liveness = core.codex_liveness(session);
        core.reveal_codex_as(path, session, liveness);
    }

    /// Its writer lock: a second one on a thread says so in its tab and writes nothing.
    fn opens_twice(&self) -> bool {
        true
    }

    /// It runs while `codex_running` lists it; it can be opened again while Codex keeps its
    /// rollout, which its watch read or which is still among the plain ones (`codex_logged`).
    fn carry(&self, core: &Core, session: &str, ran: bool, given: Option<u64>, heard: bool) -> Carry {
        let running = core.codex_running();
        if running.as_ref().is_some_and(|running| running.contains_key(session)) {
            return Carry::Follow;
        }
        let cli = core.codex_rollout(session).is_some_and(|(_, file, _)| codex_cli(&file));
        let gone = ran && running.as_ref().is_some_and(|running| !codex_runs_unseen(running, cli));
        super::super::board::carry(true, false, &Liveness::Unknown, core.codex_logged(session, given), gone || heard)
    }

    /// The account whose home keeps its rollout: no other one's Codex finds it.
    fn kept_by(&self, core: &Core, session: &str) -> Option<String> {
        core.codex_rollout(session).map(|(account, _, _)| account)
    }

    /// Only those the hook tied to a process.
    fn tied(&self, core: &Core) -> Option<HashSet<String>> {
        Some(core.codex_tied_ids())
    }

    /// Only its own TUI's (`--no-daemon`, its parents reaching a terminal). The shared daemon runs
    /// every session, and another one there is not this one gone on.
    fn one_conversation(&self, run: &Running, in_tab: bool) -> bool {
        run.entrypoint.as_deref() == Some("cli") && (run.app.is_some() || in_tab)
    }

    fn session_in(&self, core: &Core, tab: u64, shell: u32, given: u64, folder: &str, shells: &[(u32, u64, String)]) -> Option<String> {
        core.lap_codex_session(tab, shell, given, folder, shells)
    }

    /// The hook's word of now alone lets it through. The scan leaves out a quiet session already
    /// looked at, reads a dialog looked at as work, and may hold still what the hook said of a
    /// process that ended; of it only a dialog counts.
    fn takes(&self, core: &Core, session: &str, _run: &Running, state: Option<&SessionState>) -> Result<(), SendSkip> {
        let word = core.codex_hook_word(session);
        if word == Some(HookWord::Dialog) || state.is_some_and(|state| state.hooked && asks(state)) {
            return Err(SendSkip::Dialog);
        }
        word.map(|_| ()).ok_or(SendSkip::Unhooked)
    }

    /// Its hook would have told it.
    fn untold(&self) -> SendSkip {
        SendSkip::Unhooked
    }

    /// As its own list has them (`session_index.jsonl`), held by its watch (`SessionState::title`).
    fn titles(&self, core: &Core, sessions: &[(u64, &str, &str)]) -> Vec<(u64, String)> {
        let inner = core.lock();
        let title = |session: &str| inner.scanned.iter().find(|state| state.agent == Agent::Codex && state.id == session)?.title.clone();
        sessions.iter().filter_map(|(tab, session, _)| Some((*tab, title(session)?))).collect()
    }

    /// As the hook told it: the Pitwall that takes the tab back hears no event of it.
    fn requests(&self, core: &Core, sessions: &[(u64, String)]) -> Option<HashMap<u64, HeldWait>> {
        let Ok(watch) = core.codex.lock() else {
            return Some(HashMap::new());
        };
        let open = sessions.iter().filter_map(|(tab, session)| {
            let (thread, tool, since) = watch.permission_of(session)?;
            Some((*tab, HeldWait { thread, tool, since }))
        });
        Some(open.collect())
    }

    /// Tied again, as the hook had tied it.
    fn taken_back(&self, core: &Core, session: &str, shell: u32, path: &str, wait: Option<HeldWait>) {
        core.codex_tie_back(session, shell, path, wait);
    }

    /// From its rollout, while Codex is on.
    fn last_message(&self, core: &Core, session: &str) -> Option<String> {
        core.codex_last_message(session)
    }

    /// Its rollout's last write and its name, from what its watch read, whether it is a thread of a
    /// Codex chat of Pitwall's, and the threads that are no session of their own, which only the
    /// day's file still holds (Claude Code's Codex plugin's jobs, from before they were told apart).
    /// A session the hook didn't tie to a process can't be told while a process of Codex's may hold
    /// it (`codex_held`: one of its TUI, another's); once none may, one quiet a while has ended, as a
    /// click on it finds (`codex_liveness`). Those it told of end by it. A Codex chat's thread runs
    /// only where Codex's running sessions have it, in its chat (`codex_chats`) or in the process the
    /// hook tied it to: no other process of Codex's holds it.
    fn look_at(&self, core: &Core, sessions: &[(&str, &str)], _readable: bool) -> HashMap<String, Looked> {
        let held = core.sessions_cache().codex_held;
        let mut watch = core.codex.lock().ok();
        sessions
            .iter()
            .map(|(id, _)| {
                let Some(watch) = watch.as_mut() else {
                    return (id.to_string(), Looked { held: held.map(|(_, other)| other), ..Looked::default() });
                };
                let chat = watch.is_chat(id);
                let held = held.map(|(cli, other)| !chat && if watch.is_cli(id) { cli } else { other });
                (id.to_string(), Looked { peek: watch.peek(id), held, chat, no_session: watch.no_session(id) })
            })
            .collect()
    }

    fn past(&self, core: &Core, path: &str) -> Vec<PastSession> {
        core.codex_past(path)
    }

    /// As its chat stands now (Read-only, Plan), else as it was started.
    fn writes_nothing(&self, core: &Core, tab: u64, session: &str) -> bool {
        core.chat_read_only(tab).unwrap_or_else(|| core.codex_mode_of(session).read_only())
    }

    fn delta_log(&self, core: &Core, account: Option<&Path>, _folder: &str, session: &str) -> Option<PathBuf> {
        crate::codex::find_rollout(account.unwrap_or(&core.cfg.codex_home), session)
    }

    /// The home's rollouts listed once, those written since `since`, and the names its own list has.
    fn delta_past(&self, core: &Core, account: Option<&Path>, _folder: &str, sessions: &[&str], since: u64) -> HashMap<String, (Option<String>, Option<u64>)> {
        let home = account.unwrap_or(&core.cfg.codex_home);
        let rollouts = crate::codex::rollouts_since(home, since);
        let names = crate::codex::session_names(home);
        sessions
            .iter()
            .filter_map(|session| {
                let rollout = rollouts.iter().find(|file| file.file_name().is_some_and(|name| name.to_string_lossy().contains(session)))?;
                Some((session.to_string(), (names.get(*session).cloned(), modified_ms(rollout))))
            })
            .collect()
    }

    fn hook_word(&self, core: &Core, session: &str) -> Option<HookWord> {
        core.codex_hook_word(session)
    }

    /// One only its rollout tells of (tied by Codex's own report, not the hook) reads a turn that
    /// ended there but no dialog, and a quiet turn as idle; nor is one told that the scan has by the
    /// hook's word when the hook has none now (`CodexWatch::hook_word`).
    fn unsure(&self, read: Option<&SessionState>, word: Option<HookWord>) -> Option<String> {
        const UNREAD: &str = "running; where it stands can't be read without Pitwall's hook";
        let Some(read) = read else {
            return Some(UNREAD.to_string());
        };
        if read.hooked {
            return word.is_none().then(|| UNREAD.to_string());
        }
        let over = read.phase == SessionPhase::Waiting && read.turn.is_some_and(|turn| turn.kind == TurnKind::Finished);
        let said = || match read.phase {
            SessionPhase::Working => state_of(read.phase, read.turn, read.since, read.tool.as_deref()),
            _ => "running; whether it waits on a dialog can't be read without Pitwall's hook".to_string(),
        };
        (!over).then(said)
    }

    /// Its hook in that account's Codex tells of it, and a Codex of 0.176.0 on of itself on the main
    /// account (`codex_report.rs`), which the hook covers too.
    fn followed_how(&self, core: &Core, dir: Option<&Path>) -> &'static str {
        let home = dir.map_or_else(|| core.codex_main_home(), Path::to_path_buf);
        match core.codex_hook_in(&home) {
            HookState::Missing => {
                " Pitwall's hook isn't in that account's Codex, so Pitwall may not follow this tab: unless its Codex tells Pitwall its session itself (Codex 0.176.0 or later on macOS or Linux, with its home at ~/.codex, not read-only), tab_wait, tab_list and tab_result won't see it, and even then Pitwall can't see its dialogs. The user adds the hook in Pitwall: Settings › Agents › Codex."
            }
            HookState::Waiting => {
                " Pitwall hasn't heard from its hook in that account's Codex yet: until the user trusts it there (Codex's /hooks), tab_wait, tab_list and tab_result may not follow this tab."
            }
            HookState::Working => "",
        }
    }

    fn starts_unseen(&self) -> Option<&'static str> {
        Some("A Codex tab that stays \"starting\" may be one Pitwall can't follow: its hook isn't trusted yet in that account's Codex (/hooks).")
    }

    fn no_reading(&self, status: Status) -> (&'static str, &'static str) {
        match status {
            Status::SignedOut => ("not signed in, no reading", "Codex isn't signed in for the account Pitwall uses now, so there is no reading of its limits."),
            _ => (
                "no request in the last 8 days, no reading",
                "Codex has made no request in the last 8 days, so there is no reading of its limits: Pitwall reads them from Codex's own logs, after its next request.",
            ),
        }
    }

    /// Codex's own word.
    fn read_how(&self) -> &'static str {
        "as its last request told them"
    }
}
