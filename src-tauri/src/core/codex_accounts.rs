//! Codex's accounts, as `core/accounts.rs` is Claude's: each a `CODEX_HOME` of its own
//! (`settings.agents.codex.accounts`), the main one Codex's own home (`CoreConfig::codex_home`),
//! which never gets the variable. CX5's file.

use super::*;
use crate::accounts::{self, MAIN};
use crate::codex_hooks::CodexHook;

impl Core {
    /// Every Codex home to follow, the main one first, then each added account's that is there:
    /// what CX1's watch reads and where Pitwall's hook goes. None while Codex is off.
    pub(super) fn codex_homes(&self) -> Vec<PathBuf> {
        self.codex_account_homes().into_iter().map(|(_, home)| home).collect()
    }

    /// `codex_homes` with each one's account id (`accounts::MAIN` for the main one): what the
    /// Fuel page reads the limits and tokens of. None while Codex is off.
    pub fn codex_account_homes(&self) -> Vec<(String, PathBuf)> {
        if !self.agent_on(Agent::Codex) {
            return Vec::new();
        }
        let others = self.accounts_of(Agent::Codex).others.into_iter().map(|account| (account.id, PathBuf::from(account.dir))).filter(|(_, dir)| dir.is_dir());
        std::iter::once((MAIN.to_string(), self.cfg.codex_home.clone())).chain(others).collect()
    }

    /// The main account's home.
    pub fn codex_main_home(&self) -> PathBuf {
        self.cfg.codex_home.clone()
    }

    /// Codex's folders while Codex is on, its main home first: no Claude account may have one,
    /// be inside one or hold one (`accounts::check_dir`). None while it is off, as before Codex.
    pub fn codex_folders(&self) -> Vec<PathBuf> {
        if !self.agent_on(Agent::Codex) {
            return Vec::new();
        }
        accounts::folders_of(self.cfg.codex_home.clone(), &self.accounts_of(Agent::Codex))
    }

    /// Whether Codex may run with the account `id` now: a session of it the hook told of
    /// (`sessions_by_account`), or a tab of Pitwall's started with it where Codex may run
    /// (`agent_may_run_in`), which alone tells of one while the account's hook isn't trusted yet
    /// or isn't there.
    pub fn codex_account_runs(&self, id: &str) -> bool {
        if self.sessions_by_account(Agent::Codex).get(id).is_some_and(|count| *count > 0) {
            return true;
        }
        // Delta's chat holds no account back: it goes to the main one (`account_gone`).
        let theirs = |view: &TerminalView| view.agent() == Some(Agent::Codex) && !(view.apart && view.kind == super::chat::CHAT);
        let tabs: Vec<u64> = self.lock().terminal_list.iter().filter(|view| theirs(view) && view.account.as_deref() == Some(id)).map(|view| view.id).collect();
        tabs.into_iter().any(|tab| self.agent_may_run_in(tab))
    }

    /// Whether Pitwall's hook is in the main Codex home's `hooks.json`.
    pub fn codex_main_hook_installed(&self) -> bool {
        CodexHook::new(&self.cfg.codex_home, &self.cfg.registry_dir).status().state != HookState::Missing
    }

    /// Pitwall's hook in the `hooks.json` of the Codex account whose home is `dir`: installed or
    /// taken out (Pitwall's entries only; the script stays, the main home's and the others' hook
    /// run it too). Codex runs it once the user trusted it in that account's `/hooks`. Nothing is
    /// done to a home that is gone (it isn't made again for it): `Ok(false)`.
    pub fn codex_account_hook(&self, dir: &str, install: bool) -> Result<bool, String> {
        if !Path::new(dir).is_dir() {
            return Ok(false);
        }
        let hook = CodexHook::new(Path::new(dir), &self.cfg.registry_dir);
        if install {
            hook.install()?;
        } else {
            hook.take_out()?;
        }
        Ok(true)
    }
}
