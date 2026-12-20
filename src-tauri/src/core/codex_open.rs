//! Codex's sessions brought up and opened again, as `reveal.rs` is for Claude's: whose a session is,
//! the tab it runs in, and `codex resume` in a new one wherever else it runs, since Codex lets one
//! process at a time write a thread (its writer lock) and a second one says so and writes nothing.

use super::reveal::{is_session_id, Liveness, Opened, Resumed};
use super::terminal::Launch;
use super::*;

impl Core {
    /// Whether `session` (a session id) is Codex's: as Codex's watch has it, else one Codex runs
    /// or keeps a rollout of. Never while Codex is off.
    pub(super) fn is_codex_session(&self, session: &str) -> bool {
        if !self.agent_on(Agent::Codex) {
            return false;
        }
        if let Some(agent) = self.lock().scanned.iter().find(|state| state.id == session).map(|state| state.agent) {
            return agent == Agent::Codex;
        }
        self.codex_running().is_some_and(|running| running.contains_key(session)) || self.codex_rollout(session).is_some()
    }

    /// A Codex session of the terminal's history (its project `path`, listed), as `resume_claude`
    /// is Claude's: brought up in its tab while it runs in one; else, wherever else it runs or
    /// ran, opened in a new tab (`codex resume`), as `reveal_codex_as` does.
    pub fn resume_codex(self: &Arc<Self>, path: &str, session: &str) -> Resumed {
        if !is_session_id(session) {
            return Resumed::Missing;
        }
        if let Liveness::Running { lineage, .. } = self.codex_liveness(session) {
            if let Some((id, path)) = self.pitwall_terminal(&lineage) {
                self.reveal_terminal(path, id);
                return Resumed::Shown;
            }
        }
        if self.reopen_codex(path, session) { Resumed::Opened } else { Resumed::Missing }
    }

    /// A Codex session brought up: its tab of Pitwall's terminals while it runs in one; else a new
    /// tab of them that opens it (`reopen_codex`), even while it runs elsewhere (a terminal app,
    /// an editor's Codex): Codex itself lets one process at a time write a thread (its writer
    /// lock), so a second one says so in the tab and writes nothing. The project as Settings ›
    /// Projects says for outside the window (`open_outside`) only when there is no tab to open it
    /// in.
    pub(super) fn reveal_codex_as(self: &Arc<Self>, path: &str, session: &str, liveness: Liveness) {
        if let Liveness::Running { lineage, .. } = &liveness {
            if let Some((id, path)) = self.pitwall_terminal(lineage) {
                self.reveal_terminal(path, id);
                return;
            }
        }
        if !self.reopen_codex(path, session) {
            self.open_outside(path);
        }
    }

    /// The mode Codex session `session` was started with, where Pitwall knows it: read-only when a
    /// tab of its own last ran it in a Codex started read-only (`Session::codex`), or a card holds
    /// it whose session was started so (`Card::start`); else `Normal`, Codex's own record
    /// deciding, as for a session Pitwall never started.
    pub(super) fn codex_mode_of(&self, session: &str) -> crate::start::CodexMode {
        use crate::start::CodexMode;
        let tabs: Vec<u64> = self.lock().tab_seen.iter().filter(|(_, (agent, seen))| *agent == Agent::Codex && seen == session).map(|(&tab, _)| tab).collect();
        let tab = {
            let sessions = self.terminal_sessions();
            tabs.iter().filter_map(|tab| sessions.get(tab)).any(|tab| tab.codex_mode() == CodexMode::ReadOnly)
        };
        let card = || {
            self.board()
                .cards
                .iter()
                .any(|card| card.session.as_deref() == Some(session) && card.start.is_some_and(|start| start.agent == Agent::Codex && start.codex.mode == CodexMode::ReadOnly))
        };
        if tab || card() {
            CodexMode::ReadOnly
        } else {
            CodexMode::Normal
        }
    }

    /// Opens a Codex session again (`codex resume`) in a new tab of its project's terminals (or
    /// the projects folder's, `terminal_places`), with the Codex account whose home keeps its
    /// rollout, and shows it; a card that holds it follows it there. `false` when there is no such
    /// tab to open: another folder has no terminals, and a session without a rollout nothing to
    /// open. Held as `reopen` holds Claude's (`open_once`): never a second tab of Pitwall's on one
    /// session.
    fn reopen_codex(self: &Arc<Self>, path: &str, session: &str) -> bool {
        let Some(path) = self.terminal_places().into_iter().find(|place| same_path(place, path)) else {
            return false;
        };
        let Some((account, _, _)) = self.codex_rollout(session) else {
            return false;
        };

        let launch = Launch::resume(Agent::Codex, session.to_string(), self.codex_mode_of(session).read_only());
        let open = || self.open_terminal_with(&path, &launch, None, false, None, false, Some(&account));
        let tab = match self.open_once(session, open) {
            Opened::Opening => return true,
            Opened::Failed(_) => return false,
            Opened::Held(tab) => tab,
            Opened::New(view) => {
                self.board_resumed(session, view.id);
                view.id
            }
        };

        self.reveal_terminal(path, tab);
        true
    }
}
