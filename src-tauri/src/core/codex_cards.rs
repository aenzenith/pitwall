//! The cards and the laps' runs given to Codex, where only Codex's own files tell their session: the
//! one no process ties to its tab (Codex's TUI without Pitwall's hook, or under its shared daemon) is
//! found by its rollout, and one that ended opens again while Codex keeps that rollout.

use super::board::{born_for, Column, ADOPT_MS, UNSEEN_MS};
use super::sessions::Running;
use super::*;

impl Core {
    /// Codex keeps the rollout of `session` (given to a card at `given`): its watch read it, or a
    /// plain rollout named for it was written since a day before the give, in one of Codex's
    /// homes. Only file names are looked at; nothing of a rollout is read here.
    pub(super) fn codex_logged(&self, session: &str, given: Option<u64>) -> bool {
        if self.lock().scanned.iter().any(|s| s.id == session && s.agent == Agent::Codex) {
            return true;
        }
        let since = given.unwrap_or(0).saturating_sub(24 * 60 * 60 * 1000);
        let ending = format!("-{session}.jsonl");
        self.codex_homes().iter().any(|home| crate::codex::rollouts_since(home, since).iter().any(|file| file.file_name().is_some_and(|name| name.to_string_lossy().ends_with(&ending))))
    }

    /// The Codex cards whose session no process ties to their tab (`follow_board`): Codex's TUI
    /// without Pitwall's hook (or before the user trusted it in `/hooks`), or under the shared
    /// daemon, whose parents never reach the tab. A card in `claude` given lately takes its
    /// project's one session of Codex's TUI that no card holds and no Pitwall tab's process runs,
    /// its rollout begun within `ADOPT_MS` after the give; a session goes to the card given last
    /// before it began, and a card two sessions would go to takes neither. Of a rollout only its
    /// `session_meta` is read (`codex::rollout_meta`). The answer: the tabs of the cards still
    /// without a session while Codex runs in them, up to `UNSEEN_MS` after the give.
    pub(super) fn codex_adopt(&self, links: &mut HashMap<u64, (String, u64)>, running: &HashMap<Agent, HashMap<String, Running>>, shells: &[(u32, u64, String)]) -> HashSet<u64> {
        let now = now_ms();
        let (cards, mut held): (Vec<(u64, u64, String)>, HashSet<String>) = {
            let board = self.board();
            let cards = board
                .cards
                .iter()
                .filter(|card| card.column == Column::Claude && card.session.is_none() && card.agent() == Agent::Codex)
                .filter_map(|card| Some((card.terminal?, card.given_at.unwrap_or(card.moved_at), card.path.clone())))
                .filter(|(terminal, given, _)| !links.contains_key(terminal) && now.saturating_sub(*given) <= UNSEEN_MS)
                .collect();
            (cards, board.cards.iter().filter_map(|card| card.session.clone()).collect())
        };
        if cards.is_empty() {
            return HashSet::new();
        }
        // A lap's run holds its session as a card does (the board's lock let go first).
        held.extend(self.lap_sessions());
        self.codex_adopt_for(&cards, &held, links, running, shells)
    }

    /// `codex_adopt` for `cards` (each a tab, when it was given work and its folder), the sessions
    /// `held` by a card or a lap's run left out: the board's cards, and a lap's run in a Codex tab
    /// that no process ties to its session (`lap_codex_session`). Locks neither the board nor the laps.
    fn codex_adopt_for(
        &self,
        cards: &[(u64, u64, String)],
        held: &HashSet<String>,
        links: &mut HashMap<u64, (String, u64)>,
        running: &HashMap<Agent, HashMap<String, Running>>,
        shells: &[(u32, u64, String)],
    ) -> HashSet<u64> {
        let in_tab = |run: &Running| shells.iter().any(|(shell, _, _)| run.lineage.contains(shell));
        let codex = running.get(&Agent::Codex);
        let free: Vec<(String, String)> = self
            .lock()
            .scanned
            .iter()
            .filter(|s| s.agent == Agent::Codex && !s.ended && !held.contains(&s.id) && cards.iter().any(|(_, _, path)| *path == s.path))
            .filter(|s| !codex.and_then(|running| running.get(&s.id)).is_some_and(in_tab) && !links.values().any(|(linked, _)| *linked == s.id))
            .map(|s| (s.id.clone(), s.path.clone()))
            .collect();
        let mut found: HashMap<u64, Vec<(String, u64)>> = HashMap::new();
        for (session, path) in free {
            let Some(began) = self.codex_began(&session) else {
                continue;
            };
            let card = cards.iter().filter(|(_, given, of)| *of == path && *given <= began && began <= given + ADOPT_MS).max_by_key(|(_, given, _)| *given);
            if let Some((terminal, _, _)) = card {
                found.entry(*terminal).or_default().push((session, began));
            }
        }
        for (terminal, sessions) in found {
            if let [(session, began)] = sessions.as_slice() {
                links.insert(terminal, (session.clone(), *began));
            }
        }
        // One process table for all the cards, read once one needs it.
        let mut pass = None;
        cards.iter().filter(|(terminal, _, _)| !links.contains_key(terminal) && self.agent_may_run_with(*terminal, &mut pass)).map(|(terminal, _, _)| *terminal).collect()
    }

    /// When Codex's session `id` began, as the `session_meta` of the rollout Codex's watch read
    /// says: a session of Codex's TUI (`cli`) only, what a card's tab runs.
    fn codex_began(&self, id: &str) -> Option<u64> {
        let file = self.codex.lock().ok()?.rollout_of(id)?;
        let meta = crate::codex::rollout_meta(&file)?;
        (meta.id == id && meta.source.as_deref() == Some("cli")).then_some(meta.started).flatten()
    }

    /// The Codex session a lap's tab runs: the first one started in it soon after the give, as a
    /// card's; else, no process tying one to it, by the rollouts (`codex_adopt_for`), the
    /// sessions cards and laps hold left out.
    pub(super) fn lap_codex_session(&self, tab: u64, shell: u32, given: u64, folder: &str, shells: &[(u32, u64, String)]) -> Option<String> {
        let running = self.codex_running()?;
        let first = running
            .iter()
            .filter(|(_, run)| run.lineage.contains(&shell))
            .filter_map(|(session, run)| Some((session.clone(), born_for(run, given)?)))
            .min_by_key(|(_, born)| *born)
            .map(|(session, _)| session);
        if first.is_some() {
            return first;
        }
        let mut held: HashSet<String> = self.board().cards.iter().filter_map(|card| card.session.clone()).collect();
        held.extend(self.lap_sessions());
        let mut links = HashMap::new();
        let running: HashMap<Agent, HashMap<String, Running>> = HashMap::from([(Agent::Codex, running)]);
        self.codex_adopt_for(&[(tab, given, folder.to_string())], &held, &mut links, &running, shells);
        links.remove(&tab).map(|(session, _)| session)
    }
}
