//! What the core asks of Claude Code (`AgentCore`): its running sessions as its own files list them,
//! its sessions' logs, and the rules its sessions are opened again by.

use super::super::assistant::modified_ms;
use super::super::radio::register;
use super::super::reveal::is_session_id;
use super::super::send::asks;
use super::*;
use crate::agent::claude::Claude;
use crate::hooks::ClaudeHook;

impl AgentCore for Claude {
    fn folder(&self, cfg: &CoreConfig) -> Option<PathBuf> {
        Some(cfg.claude_dir.parent().map_or_else(|| cfg.claude_dir.clone(), Path::to_path_buf))
    }

    /// Always: its own checks say more.
    fn found(&self, _cfg: &CoreConfig) -> bool {
        true
    }

    fn running(&self, core: &Core) -> Option<HashMap<String, Running>> {
        core.running_cached()
    }

    /// Its folder is read again: a file for each session that runs.
    fn running_now(&self, core: &Core) -> Option<HashMap<String, Running>> {
        core.read_running()
    }

    fn liveness(&self, core: &Core, session: &str) -> Liveness {
        core.liveness(session)
    }

    fn log(&self, core: &Core, session: &str) -> Option<PathBuf> {
        core.session_log(session).map(|(log, _)| log)
    }

    fn said(&self, log: &Path) -> Option<String> {
        crate::claude::last_message(log)
    }

    fn asked(&self, log: &Path) -> Option<String> {
        crate::claude::last_request(log)
    }

    fn limit_cut(&self, log: &Path) -> Option<LimitCut> {
        crate::claude::limit_cut(log)
    }

    /// Claude Code's own word.
    fn at_work(&self, _core: &Core, running: &HashMap<String, Running>) -> HashSet<String> {
        running.iter().filter(|(_, run)| run.status.as_deref() == Some("busy")).map(|(id, _)| id.clone()).collect()
    }

    /// Only once it is known to have ended: two Claudes would write one session.
    fn comes_back(&self, core: &Core, session: &str) -> bool {
        matches!(core.liveness(session), Liveness::Stopped | Liveness::Ended)
    }

    /// Claude Code's own `status` says idle, and the scan nothing else.
    fn may_rest(&self, weighed: &Weighed) -> bool {
        weighed.status == Some("idle") && weighed.phase.is_none_or(|phase| phase == SessionPhase::Idle)
    }

    fn is_own(&self, process: &ProcessInfo) -> bool {
        process.line.to_lowercase().contains("claude")
    }

    fn idle_status(&self) -> Option<&'static str> {
        Some("idle")
    }

    /// Claude Code puts them back itself.
    fn leaves_modes_on(&self) -> bool {
        false
    }

    /// Once it says where it stands.
    fn is_up(&self, run: &Running) -> bool {
        run.status.is_some()
    }

    fn chat(&self) -> &'static dyn ChatAgent {
        &Claude
    }

    fn fuel(&self, fuel: &Fuel) -> Held {
        fuel.claude()
    }

    /// Its limits are asked for: until then they are on their way.
    fn unread(&self) -> Option<UsageState> {
        Some(UsageState::loading())
    }

    /// The 5-hour session's.
    fn refill(&self, state: &UsageState) -> Option<u64> {
        crate::fuel::refill_in(state, &["five_hour"])
    }

    /// Only just read: an older reading, kept while the limits can't be read, tells nothing new.
    fn alerts(&self, state: &UsageState, _window: &Window, _now: i64) -> bool {
        state.status == Status::Ready
    }

    /// The one whose folder under `~/.claude/projects` the logs are in.
    fn project_of(&self, folder: &str, listed: &[String]) -> Option<String> {
        listed.iter().find(|path| crate::claude::encode_project_path(path) == folder).cloned()
    }

    #[cfg(target_os = "macos")]
    fn mark(&self) -> Option<&'static [u8]> {
        Some(include_bytes!("../../../icons/tray-mark-claude.png"))
    }

    fn keeps_apart(&self, home: &Path, dir: &Path) -> bool {
        dir.is_dir() && !crate::accounts::shares_sessions(&crate::accounts::main_dir(home).join("projects"), Some(dir))
    }

    fn take_hook(&self, dir: &Path, registry: &Path, main: bool) {
        let hook = ClaudeHook::new(dir.join("settings.json"), registry);
        let _ = if main { hook.uninstall() } else { hook.take_out() };
    }

    fn radio_put(&self, dir: Option<&Path>) -> Result<(), String> {
        register::add(dir)
    }

    fn radio_take(&self, dir: Option<&Path>) -> Result<(), String> {
        register::remove(dir)
    }

    fn radio_listed(&self) -> Listed {
        register::listed()
    }

    /// Its claude.ai sign-in, as Claude Code says it (`login_end_of`).
    fn signed_out(&self, core: &Core, id: &str, dir: Option<&str>, shown: &str) -> Option<String> {
        let now = now_ms() as i64;
        let end = core.login_end_of(id, dir).filter(|end| end.logged_in == Some(false) || end.ends_at.is_some_and(|at| at <= now))?;
        let said = match end.ends_at.filter(|at| *at <= now && end.logged_in != Some(false)) {
            Some(at) => {
                let (year, month, day) = crate::clock::local_date(at as u64);
                format!("The claude.ai sign-in of Claude's account \"{shown}\" ended on {year}-{month:02}-{day:02}")
            }
            None => format!("Claude's account \"{shown}\" isn't signed in"),
        };
        Some(format!("{said}, so a tab opened with it couldn't work. The user signs it in again in Pitwall: Settings › Claude › Accounts."))
    }

    /// With the account in use, while its log is in the folder Claude Code looks for it in from
    /// the project at `path`.
    fn opens_for_phone(&self, core: &Core, path: &str, session: &str) -> Result<(Liveness, Option<String>, bool), &'static str> {
        let liveness = core.liveness(session);
        let log = core.cfg.claude_dir.join(crate::claude::encode_project_path(path)).join(format!("{session}.jsonl"));
        if matches!(liveness, Liveness::Ended | Liveness::Stopped) && !log.is_file() {
            return Err("gone");
        }
        Ok((liveness, None, false))
    }

    /// With the account the run had, once it is known to have ended.
    fn opens_for_lap(&self, core: &Core, session: &str, liveness: &Liveness, account: Option<&str>) -> Result<String, String> {
        if !matches!(liveness, Liveness::Ended | Liveness::Stopped) {
            return Err(t!(if core.session_log(session).is_some() { "core.laps.error.sessionUnsure" } else { "core.laps.error.noSession" }));
        }
        Ok(account.unwrap_or(crate::accounts::MAIN).to_string())
    }

    /// Where it runs, or its project when it can't be told where (`reveal_as`); nothing while
    /// Claude is off.
    fn reveal(&self, core: &Arc<Core>, path: &str, session: &str) {
        if !core.agent_on(Agent::Claude) {
            return;
        }
        let liveness = if is_session_id(session) { core.liveness(session) } else { Liveness::Unknown };
        core.reveal_as(path, session, liveness);
    }

    /// Claude Code's own files say whether it runs, its log whether there is something to open.
    fn carry(&self, core: &Core, session: &str, ran: bool, _given: Option<u64>, heard: bool) -> Carry {
        let liveness = core.liveness(session);
        let logged = core.session_log(session).is_some();
        let gone = ran && core.running_cached().is_some_and(|running| !running.contains_key(session));
        super::super::board::carry(true, false, &liveness, logged, gone || heard)
    }

    /// Claude Code lists every one that runs.
    fn tied(&self, _core: &Core) -> Option<HashSet<String>> {
        None
    }

    /// A process of its own for each (`/clear` goes on in it under a new id).
    fn one_conversation(&self, _run: &Running, _in_tab: bool) -> bool {
        true
    }

    /// By Claude Code's own `status`, else its hook's events as the scan has them.
    fn takes(&self, _core: &Core, _session: &str, run: &Running, state: Option<&SessionState>) -> Result<(), SendSkip> {
        if run.status.as_deref() == Some("waiting") || state.is_some_and(asks) {
            return Err(SendSkip::Dialog);
        }
        if run.status.is_none() && !state.is_some_and(|state| state.hooked) {
            return Err(SendSkip::Unknown);
        }
        Ok(())
    }

    /// As `/resume` shows them: the name in the session's log.
    fn titles(&self, core: &Core, sessions: &[(u64, &str, &str)]) -> Vec<(u64, String)> {
        let Ok(mut watch) = core.claude.lock() else {
            return Vec::new();
        };
        sessions.iter().filter_map(|(tab, session, folder)| Some((*tab, watch.peek(session, folder)?.title?))).collect()
    }

    /// Its log, in the folder Claude Code keeps it in; where its running sessions can be read, no
    /// other process holds one.
    fn look_at(&self, core: &Core, sessions: &[(&str, &str)], readable: bool) -> HashMap<String, Looked> {
        let mut watch = core.claude.lock().ok();
        sessions
            .iter()
            .map(|(id, folder)| {
                let peek = watch.as_mut().filter(|_| is_session_id(id) && !folder.is_empty()).and_then(|watch| watch.peek(id, folder));
                (id.to_string(), Looked { peek, held: readable.then_some(false), ..Looked::default() })
            })
            .collect()
    }

    fn past(&self, core: &Core, path: &str) -> Vec<PastSession> {
        core.claude_past(path)
    }

    fn delta_log(&self, core: &Core, account: Option<&Path>, folder: &str, session: &str) -> Option<PathBuf> {
        Some(delta_folder(core, account, folder).join(format!("{session}.jsonl"))).filter(|log| log.is_file())
    }

    /// Their names from the logs' `custom-title` and `ai-title` lines, their last line's time, else
    /// the file's.
    fn delta_past(&self, core: &Core, account: Option<&Path>, folder: &str, sessions: &[&str], _since: u64) -> HashMap<String, (Option<String>, Option<u64>)> {
        let dir = delta_folder(core, account, folder);
        sessions
            .iter()
            .filter_map(|session| {
                let log = dir.join(format!("{session}.jsonl"));
                let size = fs::metadata(&log).ok().filter(fs::Metadata::is_file)?.len();
                let brief = crate::claude::log_brief(&log, size).unwrap_or_default();
                Some((session.to_string(), (brief.title, brief.at.or_else(|| modified_ms(&log)))))
            })
            .collect()
    }

    /// Claude Code's `status`, its file read again.
    fn status_now(&self, core: &Core, session: &str, run: &Running) -> Option<String> {
        core.status_now(session, run)
    }

    fn no_reading(&self, status: Status) -> (&'static str, &'static str) {
        match status {
            Status::SignedOut => ("not signed in, no reading", "Claude Code isn't signed in for the account Pitwall uses now, so there is no reading of its limits."),
            Status::Expired => ("its sign-in has expired, no reading", "Claude Code's sign-in has expired, so Pitwall can't read its limits. Opening Claude Code renews it."),
            Status::RateLimited => ("Pitwall couldn't read it", "Anthropic asked Pitwall to wait before reading the limits again, and there is no earlier reading."),
            Status::Error => ("Pitwall couldn't read it", "Pitwall couldn't read Claude's limits. It tries again by itself."),
            Status::Loading | Status::Ready => ("no reading yet", "Pitwall is reading Claude's limits for the first time. Ask again in a minute."),
        }
    }
}

/// Claude's folder for the sessions Delta runs in `folder`, under the account whose folder is
/// `account` (none: the main one).
fn delta_folder(core: &Core, account: Option<&Path>, folder: &str) -> PathBuf {
    let root = account.map_or_else(|| core.cfg.claude_dir.clone(), |dir| dir.join("projects"));
    root.join(crate::claude::encode_project_path(folder))
}
