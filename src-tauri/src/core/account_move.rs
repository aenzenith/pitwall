//! A Claude session goes on with another of Claude's accounts, from its tab's menu (the user's
//! word, 2026-12-03): a chat in its own place (`chat_move` in `chat.rs`), a Claude Code terminal by
//! a new tab in its place (`terminal_move`), since its shell's environment can't take another
//! account. Both go on with the same session, opened again by its id alone: every account Pitwall
//! set up keeps its sessions' logs in the main account's folder (`accounts::ALWAYS`), so the
//! account it goes to finds the whole conversation. Never while its agent is at work or waits on
//! the user, never one that runs elsewhere, and never to or from an account whose logs are kept
//! apart (`accounts::shares_sessions`) or whose claude.ai sign-in is over as Claude Code says it
//! (`login_end_of`).

use super::reveal::{Liveness, Opened};
use super::terminal::{tab_sessions, Launch};
use super::*;
use crate::accounts::{self, MAIN};

/// How long a terminal's Claude has to end after it was asked to, then after it was ended.
const END_WAIT: Duration = Duration::from_secs(5);
const FORCED_WAIT: Duration = Duration::from_secs(2);
/// How long the shell has after its Claude ended before Claude is typed at it again, when the
/// new tab couldn't be opened: it was just started again as a login shell (`exec "$SHELL" -l`).
const SHELL_SETTLES: Duration = Duration::from_millis(1500);

/// An account as a move names it: its id and folder; none for the main one.
pub(super) type MoveAccount = Option<(String, PathBuf)>;

/// The id a move's account goes by (`accounts::MAIN` for the main one).
pub(super) fn account_word(account: &MoveAccount) -> String {
    account.as_ref().map_or_else(|| MAIN.to_string(), |(id, _)| id.clone())
}

impl Core {
    /// The account a session moves to: `account` (`accounts::MAIN` for the main one) as listed,
    /// its folder there, its sessions' logs the main account's and its claude.ai sign-in not over.
    pub(super) fn move_target(&self, account: &str) -> Result<MoveAccount, String> {
        let (target, name) = {
            let inner = self.lock();
            let listed = accounts::start_with(&inner.settings.accounts, Some(account))?;
            let name = accounts::name_of(&inner.settings.accounts, listed.map(|listed| listed.id.as_str()));
            (listed.map(|listed| (listed.id.clone(), PathBuf::from(&listed.dir))), name)
        };
        if !accounts::shares_sessions(&self.cfg.claude_dir, target.as_ref().map(|(_, dir)| dir.as_path())) {
            return Err(t!("core.move.apart", name = name));
        }
        let dir = target.as_ref().map(|(_, dir)| dir.to_string_lossy().into_owned());
        let now = now_ms() as i64;
        let over = self.login_end_of(&account_word(&target), dir.as_deref()).is_some_and(|end| end.logged_in == Some(false) || end.ends_at.is_some_and(|at| at <= now));
        if over {
            return Err(t!("core.move.signedOut", name = name));
        }
        Ok(target)
    }

    /// The account a session moves from keeps its log where the main one does, so that the one it
    /// goes to finds it.
    pub(super) fn move_source(&self, from: &MoveAccount) -> Result<(), String> {
        if accounts::shares_sessions(&self.cfg.claude_dir, from.as_ref().map(|(_, dir)| dir.as_path())) {
            return Ok(());
        }
        let name = accounts::name_of(&self.lock().settings.accounts, from.as_ref().map(|(id, _)| id.as_str()));
        Err(t!("core.move.apart", name = name))
    }

    /// Tab `id`'s account, as a move names it; a tab whose account is no longer listed has none
    /// to move from.
    fn account_of_tab(&self, id: u64) -> Result<MoveAccount, String> {
        let inner = self.lock();
        let view = inner.terminal_list.iter().find(|view| view.id == id).ok_or_else(|| t!("core.move.gone"))?;
        match view.account.as_deref() {
            None | Some(MAIN) => Ok(None),
            Some(id) => accounts::listed(&inner.settings.accounts, id).map(|account| Some((account.id.clone(), PathBuf::from(&account.dir)))).ok_or_else(|| t!("core.accounts.unknown")),
        }
    }

    /// Whether tab `id` stands with `account` (`accounts::MAIN` for the main one).
    pub(super) fn tab_runs_with(&self, id: u64, account: &str) -> bool {
        self.account_of_tab(id).is_ok_and(|now| account_word(&now) == account)
    }

    /// The window shows tab `id` with `account`, and the records name it so (`TerminalView::account`).
    pub(super) fn show_tab_account(&self, id: u64, account: &MoveAccount) {
        {
            let mut inner = self.lock();
            if let Some(view) = inner.terminal_list.iter_mut().find(|view| view.id == id) {
                view.account = account.as_ref().map(|(id, _)| id.clone());
            }
        }
        self.notify();
    }

    /// A session moved to another account, from tab `id` of whatever kind: a chat in its place
    /// (`chat_move`; none comes back, its frames tell how it went), a Claude Code terminal by the
    /// new tab that takes its place (`terminal_move`).
    pub fn tab_move(self: &Arc<Self>, id: u64, account: &str) -> Result<Option<TerminalView>, String> {
        if self.chat_exists(id) {
            return self.chat_move(id, account).map(|_| None);
        }
        self.terminal_move(id, account).map(Some)
    }

    /// Claude Code terminal tab `id`'s session goes on with Claude's account `account` in a new tab
    /// in its place: in the tabs' order, in its pane, on its cards, with its name, its pin and the
    /// radio's mark. Its Claude is ended (as a rest ends it: asked, then made to), and the new tab
    /// opens its session by its id alone (`claude --resume`) with the model and the mode the old
    /// tab's Claude was started with (`Launch::Resume`'s `start`; one with no turn yet, and
    /// so no log, starts afresh under the same id), the other account's folder given to its shell as every tab's
    /// is; then the old tab closes. A session that rests in it isn't woken: the new tab opens it.
    /// Refused while its Claude is at work, shows a dialog or has subagents at work, runs under
    /// anything but the tab's shell, or holds a card at work; while the tab's shell runs something
    /// else; while its session runs elsewhere; for an account its log can't be found from. A new tab that doesn't open leaves the old one as
    /// it was, its Claude started again there with the account it had.
    pub fn terminal_move(self: &Arc<Self>, id: u64, account: &str) -> Result<TerminalView, String> {
        let view = self.lock().terminal_list.iter().find(|view| view.id == id).cloned().ok_or_else(|| t!("core.move.gone"))?;
        if !Agent::of_tab(&view.kind).is_some_and(|agent| agent.profile().moves) || view.apart || view.elevated {
            return Err(t!("core.move.notClaude"));
        }
        if !self.agent_on(Agent::Claude) {
            return Err(t!("terminal.claudeOff"));
        }
        let to = self.move_target(account)?;
        let from = self.account_of_tab(id)?;
        if account_word(&from) == account_word(&to) {
            return Ok(view);
        }
        self.move_source(&from)?;
        let super::terminal::TabFacts { shell, size, start } = self.terminal_facts(id).ok_or_else(|| t!("core.move.gone"))?;

        // Where its session stands: resting in it, running in it, or ended there.
        let (session, pid) = match self.rest_session(id) {
            Some((session, true)) => (session, None),
            Some((_, false)) => return Err(t!("core.move.busy")),
            None => self.terminal_claude(id, shell)?,
        };
        if pid.is_none() && self.rest_session(id).is_none() {
            // Ended there: none of it may run anywhere else, and the shell is at its prompt.
            if let Liveness::Running { .. } = self.liveness(&session) {
                return Err(t!("core.move.elsewhere"));
            }
            if self.terminal_busy(id, &mut None) {
                return Err(t!("core.move.shellBusy"));
            }
        }
        let carded = self.board().cards.iter().any(|card| card.column == board::Column::Claude && (card.terminal == Some(id) || card.session.as_deref() == Some(session.as_str())));
        if carded {
            return Err(t!("core.move.busy"));
        }

        if let Some(pid) = pid {
            process::end_process(pid, false);
            if !gone_within(pid, END_WAIT) {
                process::end_process(pid, true);
                if !gone_within(pid, FORCED_WAIT) {
                    return Err(t!("core.move.stillRunning"));
                }
            }
        }

        // The old tab no longer holds the session: its Claude has ended, or never ran in it.
        {
            let mut cache = self.sessions_cache();
            if cache.reopened.get(&session) == Some(&id) {
                cache.reopened.remove(&session);
            }
        }
        // A session with no turn yet has no log to go on with: the new tab's Claude starts it
        // afresh, under the same id.
        let start = start.unwrap_or_default();
        let launch = match self.session_log(&session) {
            Some(_) => Launch::Resume { agent: Agent::Claude, session: session.clone(), start: Some(start) },
            None => Launch::Agent { prompt: None, start, images: None, pages: false, session: Some(session.clone()) },
        };
        let word = account_word(&to);
        let open = || self.open_terminal_with(&view.path, &launch, Some(view.name.clone()), view.renamed, size, false, Some(&word));
        let new = match self.open_once(&session, open) {
            Opened::New(new) => new,
            failed => {
                // Back where it was: a rest stays as it was, an ended Claude is started again in
                // its shell, which still has the old account.
                if pid.is_some() {
                    let core = Arc::clone(self);
                    let session = session.clone();
                    thread::spawn(move || {
                        thread::sleep(SHELL_SETTLES);
                        core.wake_terminal(id, Agent::Claude, &session);
                    });
                }
                return Err(match failed {
                    Opened::Failed(error) => t!("core.move.failed", error = error),
                    _ => t!("core.move.elsewhere"),
                });
            }
        };

        // The new tab takes the old one's place, then the old one closes: its cards follow first,
        // so that its closing sends none to review.
        {
            let mut inner = self.lock();
            if let (Some(at), Some(made)) = (inner.terminal_list.iter().position(|known| known.id == id), inner.terminal_list.iter().position(|known| known.id == new.id)) {
                let mut moved = inner.terminal_list.remove(made);
                moved.pinned = view.pinned;
                moved.by = view.by;
                let at = if made < at { at - 1 } else { at };
                inner.terminal_list.insert(at, moved);
            }
            if let Some(layout) = inner.terminal_layouts.get_mut(&view.path) {
                layout.swap(id, new.id, now_ms());
            }
        }
        self.board_terminal_moved(id, new.id);
        self.board_resumed(&session, new.id);
        self.close_terminal(id);
        self.notify();
        let shown = self.lock().terminal_list.iter().find(|known| known.id == new.id).cloned();
        Ok(shown.unwrap_or(new))
    }

    /// The Claude session that runs in terminal tab `id` and its process, when one does; else the
    /// one last seen in it, which has ended there (no process). Refused for one at work, waiting on
    /// the user or with subagents at work, and for one under anything but the tab's shell.
    fn terminal_claude(&self, id: u64, shell: Option<u32>) -> Result<(String, Option<u32>), String> {
        let running = self.read_running().unwrap_or_default();
        let shells = self.terminal_shells();
        let here = tab_sessions(&running, &shells, &[id]).remove(&id).map(|(session, _)| session.clone());
        let Some(session) = here else {
            return match self.tab_seen(id) {
                Some((agent, session)) if agent.profile().moves => Ok((session, None)),
                _ => Err(t!("core.move.noSession")),
            };
        };
        let run = running.get(&session).ok_or_else(|| t!("core.move.noSession"))?;
        // A turn that ended and wasn't looked at yet holds nothing: Claude waits for a prompt.
        let (at_work, helping) = {
            let inner = self.lock();
            inner.scanned.iter().find(|state| state.id == session).map_or((false, 0), |state| {
                let done = state.phase == SessionPhase::Idle || (state.phase == SessionPhase::Waiting && state.turn.is_some_and(|turn| turn.kind == crate::claude::TurnKind::Finished));
                (!done, state.helping)
            })
        };
        if run.status.as_deref() != Some("idle") || at_work || helping > 0 {
            return Err(t!("core.move.busy"));
        }
        let table = process::process_table().ok_or_else(|| t!("core.move.busy"))?;
        let head = shell.and_then(|shell| super::rest::head(&table, run, shell, Agent::Claude));
        if head.is_none() {
            return Err(t!("core.move.underShell"));
        }
        Ok((session, Some(run.pid)))
    }
}

/// Whether process `pid` is gone within `wait`.
fn gone_within(pid: u32, wait: Duration) -> bool {
    let deadline = Instant::now() + wait;
    while Instant::now() < deadline {
        if !process::process_alive(pid) {
            return true;
        }
        thread::sleep(Duration::from_millis(50));
    }
    !process::process_alive(pid)
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::accounts::login_end::LoginEnd;
    use crate::settings::ClaudeAccount;
    use serde_json::json;

    /// Ending a terminal's Claude can't be taken back: a move that won't go ends nothing. Claude at
    /// work or waiting on the user in the tab, an account whose sessions are kept apart, one whose
    /// sign-in ended: each is refused with Claude still running in its tab, and no tab opens. Real
    /// tabs; a stand-in agent whose command line names Claude, written down as Claude Code writes a
    /// running session.
    #[test]
    fn a_terminal_move_that_wont_go_ends_nothing() {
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
        let sessions = tmp.path().join("claude").join("sessions");
        let main_projects = tmp.path().join("claude").join("projects");
        fs::create_dir_all(&sessions).unwrap();
        fs::create_dir_all(&main_projects).unwrap();
        let (linked, apart) = (tmp.path().join("claude-linked"), tmp.path().join("claude-apart"));
        fs::create_dir_all(&linked).unwrap();
        std::os::unix::fs::symlink(&main_projects, linked.join("projects")).unwrap();
        fs::create_dir_all(apart.join("projects")).unwrap();
        let account = |id: &str, name: &str, dir: &Path| ClaudeAccount { id: id.into(), name: name.into(), dir: dir.to_string_lossy().into_owned(), shared: true, sync: false };
        let mut settings = core.settings();
        settings.accounts.others = vec![account("b17e", "Linked", &linked), account("a9a9", "Apart", &apart)];
        core.set_settings(settings);
        let far = now_ms() as i64 + 30 * 86_400_000;
        let signed = |on: bool| {
            let mut inner = core.lock();
            inner.agent_versions.insert(Agent::Claude, (Instant::now(), Some("2.1.400".into())));
            inner.login_ends.insert("b17e".into(), (Instant::now(), Some(linked.to_string_lossy().into_owned()), LoginEnd { logged_in: Some(on), ends_at: Some(far) }));
        };
        signed(true);

        let project = fs::canonicalize(tmp.path()).unwrap().to_string_lossy().into_owned();
        let session = "7b2c3d4e-5f60-4a71-8b9c-0d1e2f3a4b5c";
        let wait = |what: &str, mut done: Box<dyn FnMut() -> bool + '_>| {
            let deadline = Instant::now() + Duration::from_secs(20);
            while !done() {
                assert!(Instant::now() < deadline, "{what}");
                thread::sleep(Duration::from_millis(100));
            }
        };
        let tab = core.open_terminal(&project, false, Some((200, 24))).unwrap().id;
        core.lock().terminal_list.iter_mut().find(|view| view.id == tab).unwrap().kind = "claude".into();
        wait("the shell never came up", Box::new(|| !core.terminal_buffer(tab).data.is_empty() && !core.terminal_busy(tab, &mut None)));
        let shell = core.terminal_shells().into_iter().find(|(_, id, _)| *id == tab).map(|(shell, _, _)| shell).unwrap();
        core.write_terminal(tab, "sh -c 'while :; do sleep 1; done' claude\r");
        // Told by its own command line: a shell's hook may run a program of its own under the
        // shell with the typed line in its arguments (atuin's `history start`), which ends at once.
        let mut agent = None;
        wait("the agent never ran", Box::new(|| {
            agent = process::process_table().and_then(|table| table.iter().find(|(_, info)| info.parent == shell && info.line.starts_with("sh -c ") && info.line.ends_with(" claude")).map(|(pid, _)| *pid));
            agent.is_some()
        }));
        let agent = agent.unwrap();
        let status = |status: &str| {
            let record = json!({ "pid": agent, "sessionId": session, "cwd": project, "status": status, "entrypoint": "cli" });
            fs::write(sessions.join(format!("{agent}.json")), record.to_string()).unwrap();
        };

        let tabs = core.lock().terminal_list.len();
        let refused = |to: &str, says: &str| {
            let error = core.terminal_move(tab, to).expect_err("it moved");
            assert!(process::process_alive(agent), "its Claude was ended for a move to {to} that didn't go: {error}");
            assert!(error.contains(says), "{error}");
            assert_eq!(core.lock().terminal_list.len(), tabs, "a tab was opened");
        };
        for at_work in ["busy", "waiting"] {
            status(at_work);
            refused("b17e", "at work");
        }
        status("idle");
        refused("a9a9", "apart");
        signed(false);
        refused("b17e", "sign-in");
        assert_eq!(core.lock().terminal_list.iter().find(|view| view.id == tab).unwrap().account, None);

        process::end_process(agent, true);
        core.close_terminal(tab);
    }
}
