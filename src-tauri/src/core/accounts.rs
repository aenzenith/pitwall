//! Claude's accounts in the core (`crate::accounts`): their settings, changed through their own
//! commands only; the account a tab put back runs with; and how many Claude sessions run with
//! each, and when one of each last worked.

use super::*;
use crate::accounts::login_end::{self, LoginEnd};
use crate::accounts::{self, MAIN};
use crate::settings::AccountSettings;

/// How long an account's sign-in end, as Claude Code said it, is shown before it is asked again.
const LOGIN_END_FOR: Duration = Duration::from_secs(10 * 60);

/// How long after Claude Code was asked to renew an account's lapsed token it isn't asked again
/// (`renew_claude_token`): a sign-in it can't renew is told, not asked about on every read.
const RENEW_EVERY: Duration = Duration::from_secs(10 * 60);

/// One asking at a time: a second caller waits for it, then finds its answers.
static ASKING_LOGIN_ENDS: Mutex<()> = Mutex::new(());

/// When an account's sign-in ends, as the window gets it (`claude_login_ends`).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AccountLoginEnd {
    pub id: String,
    #[serde(flatten)]
    pub end: LoginEnd,
}

impl Core {
    /// `agent`'s accounts as the settings hold them.
    pub fn accounts_of(&self, agent: Agent) -> AccountSettings {
        accounts::of(&self.lock().settings, agent).clone()
    }

    /// Changes `agent`'s accounts through `change` and writes the settings; an error from `change`
    /// leaves them as they were.
    pub fn change_accounts<T>(&self, agent: Agent, change: impl FnOnce(&mut AccountSettings) -> Result<T, String>) -> Result<T, String> {
        let (value, moved) = {
            let mut inner = self.lock();
            let held = agent.module().accounts_mut(&mut inner.settings);
            let mut accounts = held.clone();
            let value = change(&mut accounts)?;
            if accounts == *held {
                return Ok(value);
            }
            let dirs = |set: &AccountSettings| set.others.iter().map(|account| account.dir.clone()).collect::<Vec<_>>();
            let moved = dirs(&accounts) != dirs(held);
            *held = accounts;
            (value, moved)
        };
        self.save_settings();
        if moved {
            agent.module().accounts_moved(self);
        }
        self.notify();
        Ok(value)
    }

    /// The account of `agent` a tab of a record (a quit's, an update's) comes back with: the one it
    /// ran with while that one is listed and its folder there, else the main one; never the one in
    /// use for a tab that ran with the main one.
    pub(super) fn account_back(&self, agent: Agent, recorded: Option<&str>) -> String {
        match recorded.map(|id| accounts::start_of(&self.lock().settings, agent, Some(id))) {
            Some(Ok(Some((id, _)))) => id,
            _ => MAIN.to_string(),
        }
    }

    /// How many sessions of `agent` run with each of its accounts now, by the account's id: a
    /// session under a tab of Pitwall's that runs with another account is that one's, every other
    /// the main one's.
    pub fn sessions_by_account(&self, agent: Agent) -> HashMap<String, usize> {
        let mut counts: HashMap<String, usize> = HashMap::new();
        self.each_by_account(agent, |account, _| *counts.entry(account).or_default() += 1);
        counts
    }

    /// When a Claude of each account was last at work, by the account's id, in ms (as
    /// `sessions_by_account` tells their accounts): now for one at work, or one whose Claude Code
    /// doesn't say (no `status`), else when its status last changed, which a turn that began or
    /// ended moves. A chat's, and any other run without a terminal (`entrypoint` `sdk-*`), is left
    /// out: a chat hears its limits with its own answers. For the Fuel page's limits, which are
    /// asked for only after some work (`UsageWatch::refresh_due`).
    pub fn claudes_worked(&self) -> HashMap<String, i64> {
        let now = crate::registry::now_ms();
        let mut worked: HashMap<String, i64> = HashMap::new();
        self.each_by_account(Agent::Claude, |account, run| {
            if run.entrypoint.as_deref().is_some_and(|entry| entry.starts_with("sdk")) {
                return;
            }
            let at = match (run.status.as_deref(), run.status_at) {
                (Some("busy") | None, _) | (_, None) => now,
                (_, Some(at)) => at,
            };
            let at = i64::try_from(at).unwrap_or(i64::MAX);
            let latest = worked.entry(account).or_insert(at);
            *latest = (*latest).max(at);
        });
        worked
    }

    /// Each running session of `agent` with the id of the account it runs with: a session under a
    /// tab of Pitwall's that runs with another account is that one's, every other the main one's.
    fn each_by_account(&self, agent: Agent, mut each: impl FnMut(String, &super::sessions::Running)) {
        let Some(running) = self.running_of(agent) else {
            return;
        };
        let shells = self.terminal_shells();
        // An agent's tab and a chat with it have an account of that agent, a shell tab Claude's: a
        // session of another agent run in it is its main account's.
        let tabs: HashMap<u64, Option<String>> =
            self.lock().terminal_list.iter().filter(|view| view.account_agent() == agent).map(|view| (view.id, view.account.clone())).collect();
        // Delta's own counts nowhere (`assistant.rs`): its account is let go without waiting for it.
        let delta = self.assistant_session();

        for (session, run) in &running {
            if delta.as_deref() == Some(session.as_str()) {
                continue;
            }
            let account = run
                .lineage
                .iter()
                .find_map(|pid| shells.iter().find(|(shell, _, _)| shell == pid))
                .and_then(|(_, terminal, _)| tabs.get(terminal).cloned().flatten())
                .unwrap_or_else(|| MAIN.to_string());
            each(account, run);
        }
    }
}

impl Core {
    /// When each Claude account's claude.ai sign-in ends, as Claude Code says it (`login_end`),
    /// for Settings › Claude and the Fuel page: the main one, then each other whose folder is
    /// there. Nothing is asked while Claude is off or not found, nor of a Claude Code older than
    /// 2.1.318; an answer is good for `LOGIN_END_FOR`, kept in memory only. It takes a moment, so
    /// off the main thread; the accounts are asked side by side.
    pub fn claude_login_ends(&self) -> Vec<AccountLoginEnd> {
        let asked = {
            let inner = self.lock();
            agents::agent_on(&inner, Agent::Claude) && inner.found.contains(&Agent::Claude)
        };
        if !asked || !self.agent_version(Agent::Claude).is_some_and(|version| login_end::speaks(&version)) {
            return Vec::new();
        }
        let _one = ASKING_LOGIN_ENDS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let settings = self.accounts_of(Agent::Claude);
        let listed: Vec<(String, Option<String>)> = std::iter::once((MAIN.to_string(), None))
            .chain(settings.others.into_iter().filter(|account| Path::new(&account.dir).is_dir()).map(|account| (account.id, Some(account.dir))))
            .collect();

        let fresh = |id: &str, dir: &Option<String>| -> Option<LoginEnd> {
            self.lock().login_ends.get(id).filter(|(at, asked_with, _)| at.elapsed() < LOGIN_END_FOR && asked_with == dir).map(|(_, _, end)| *end)
        };
        enum Answer<'scope> {
            Kept(LoginEnd),
            Asking(thread::ScopedJoinHandle<'scope, Option<LoginEnd>>),
        }
        let answers: Vec<(String, Option<LoginEnd>)> = thread::scope(|scope| {
            let asking: Vec<_> = listed
                .into_iter()
                .map(|(id, dir)| match fresh(&id, &dir) {
                    Some(end) => (id, dir, Answer::Kept(end)),
                    None => {
                        let folder = dir.clone();
                        (id, dir, Answer::Asking(scope.spawn(move || login_end::ask(folder.as_deref()))))
                    }
                })
                .collect();
            asking
                .into_iter()
                .map(|(id, dir, answer)| match answer {
                    Answer::Kept(end) => (id, Some(end)),
                    // No answer is kept too, as nothing said, so a Claude Code that doesn't answer
                    // isn't asked again at once.
                    Answer::Asking(handle) => {
                        let end = handle.join().ok().flatten();
                        self.lock().login_ends.insert(id.clone(), (Instant::now(), dir, end.unwrap_or_default()));
                        (id, end)
                    }
                })
                .collect()
        });
        answers.into_iter().filter_map(|(id, end)| end.map(|end| AccountLoginEnd { id, end })).collect()
    }

    /// What Claude Code says of the sign-in of the account `id` alone (its folder `dir`; none: the
    /// main one), for the radio's `tab_open`: what it said within `LOGIN_END_FOR`, else asked now,
    /// as Settings asks it, and kept the same way. None while nothing is asked of it (Claude off or
    /// not found, a Claude Code older than 2.1.318) or it didn't answer.
    pub(super) fn login_end_of(&self, id: &str, dir: Option<&str>) -> Option<LoginEnd> {
        let asked = {
            let inner = self.lock();
            agents::agent_on(&inner, Agent::Claude) && inner.found.contains(&Agent::Claude)
        };
        if !asked || !self.agent_version(Agent::Claude).is_some_and(|version| login_end::speaks(&version)) {
            return None;
        }
        let dir = dir.map(str::to_string);
        let kept = || self.lock().login_ends.get(id).filter(|(at, asked_with, _)| at.elapsed() < LOGIN_END_FOR && *asked_with == dir).map(|(_, _, end)| *end);
        if let Some(end) = kept() {
            return Some(end);
        }
        let _one = ASKING_LOGIN_ENDS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        // Asked meanwhile, by Settings or another call.
        if let Some(end) = kept() {
            return Some(end);
        }
        let end = login_end::ask(dir.as_deref());
        self.lock().login_ends.insert(id.to_string(), (Instant::now(), dir, end.unwrap_or_default()));
        end
    }

    /// Asks Claude Code to renew the access token of the account `id` (its folder `dir`; none: the
    /// main one), which lapsed while no Claude of it ran (`usage::UsageWatch`): `claude auth status
    /// --json`, as Settings asks it, renews it as it starts, and what it says of the sign-in is
    /// kept as Settings keeps it. Pitwall renews nothing itself. Whether it was asked: never while
    /// Claude is off or not found, of a Claude Code older than 2.1.318 (which could sign out when
    /// such a command ended mid-renewal), or within `RENEW_EVERY` of the last time for that account.
    pub fn renew_claude_token(&self, id: &str, dir: Option<&str>) -> bool {
        let asked = {
            let inner = self.lock();
            agents::agent_on(&inner, Agent::Claude) && inner.found.contains(&Agent::Claude)
        };
        if !asked || !self.agent_version(Agent::Claude).is_some_and(|version| login_end::speaks(&version)) {
            return false;
        }
        {
            let mut inner = self.lock();
            if inner.token_renewals.get(id).is_some_and(|at| at.elapsed() < RENEW_EVERY) {
                return false;
            }
            inner.token_renewals.insert(id.to_string(), Instant::now());
        }
        let _one = ASKING_LOGIN_ENDS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let dir = dir.map(str::to_string);
        let end = login_end::renew(dir.as_deref());
        self.lock().login_ends.insert(id.to_string(), (Instant::now(), dir, end.unwrap_or_default()));
        true
    }

    /// Forgets what Claude Code said of the account `id`'s sign-in: it was renewed, or the account
    /// removed.
    pub fn forget_login_end(&self, id: &str) {
        let mut inner = self.lock();
        inner.login_ends.remove(id);
        inner.token_renewals.remove(id);
    }
}

impl Core {
    /// Whether Pitwall's hook is in the main account's settings.
    pub fn main_hook_installed(&self) -> bool {
        self.hook.status().installed
    }

    /// Pitwall's hook in the own settings of the account whose folder is `dir`: installed
    /// (`install`) or taken out of them, the script left for the others that run it. Nothing is
    /// done to the settings of an account that are the main one's (a link to them), nor to an
    /// account whose folder is gone (it isn't made again for them): `Ok(false)`.
    pub fn account_hook(&self, dir: &str, install: bool) -> Result<bool, String> {
        if !Path::new(dir).is_dir() || self.shares_main_settings(dir) {
            return Ok(false);
        }
        let hook = crate::hooks::ClaudeHook::new(Path::new(dir).join("settings.json"), &self.cfg.registry_dir);
        if install {
            hook.install()?;
        } else {
            hook.take_out()?;
        }
        Ok(true)
    }

    /// Whether the settings file in the account folder `dir` is the main account's (a link to it).
    pub fn shares_main_settings(&self, dir: &str) -> bool {
        let file = Path::new(dir).join("settings.json");
        let real = |path: &Path| fs::canonicalize(path).ok();
        file.symlink_metadata().is_ok() && real(&file).is_some_and(|file| Some(file) == real(&self.cfg.claude_settings))
    }

    /// Every account that goes by the main one's instructions has them in its folder
    /// (`accounts::link_instructions`), before a Claude starts with it: at a start, and as Claude is
    /// turned on (`agents_changed`). Nothing is looked at while Claude is off.
    pub(super) fn account_instructions(&self) {
        let Some(main) = self.cfg.claude_settings.parent() else {
            return;
        };
        if !self.agent_on(Agent::Claude) {
            return;
        }
        for account in self.accounts_of(Agent::Claude).others {
            accounts::link_instructions(main, &account);
        }
    }

    /// The hook in the own settings of every account whose settings aren't the main one's (one
    /// set to share them whose folder had a settings file of its own keeps that one).
    pub(super) fn account_hooks(&self, install: bool) {
        for account in self.accounts_of(Agent::Claude).others {
            let _ = self.account_hook(&account.dir, install);
        }
    }
}

/// macOS's alone: only there is the hook a script (`hooks::Runner::Script`); elsewhere it runs the
/// installed app, which a test binary isn't, so nothing is installed at all.
#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    /// Taking the hook out of an account's own settings must leave the script the main account's
    /// settings run: without it every hook event fails, silently, until the hook is set up again.
    #[test]
    fn an_accounts_hook_taken_out_leaves_the_main_ones_script() {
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
        core.install_claude_hook().unwrap();
        let script = tmp.path().join("registry/hooks/claude-hook.sh");
        let account = tmp.path().join("account");
        fs::create_dir_all(&account).unwrap();
        let account = account.to_str().unwrap();

        assert!(core.account_hook(account, true).unwrap());
        core.account_hook(account, false).unwrap();

        assert!(!fs::read_to_string(tmp.path().join("account/settings.json")).unwrap().contains("claude-hook"));
        assert!(fs::read_to_string(tmp.path().join("claude/settings.json")).unwrap().contains("claude-hook.sh"));
        assert!(script.exists());
    }
}
