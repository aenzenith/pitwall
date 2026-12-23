//! What an uninstall takes out (`<app> --uninstall-cleanup`, which the Windows uninstallers run
//! before they delete the app: `src-tauri/windows/hooks.nsh` for the `-setup.exe`,
//! `src-tauri/windows/uninstall.wxs` for the `.msi`): Pitwall's hooks from Claude Code's settings
//! and Codex's `hooks.json`, the main account's and every other one's, and the team radio's entry
//! from their MCP servers while it is on. On Windows the hooks run the app itself, so once it is
//! gone every Claude session would stop on a program that isn't there.
//!
//! Only Pitwall's entries go, as **Remove hook** and **Turn radio off** take them out
//! (`ClaudeHook::take_out`, `CodexHook::take_out`, Claude Code's and Codex's own CLIs); nothing else
//! is read of Claude's or Codex's but those files. Of Pitwall's own only the holders go: every
//! terminal tab left running in one ends, and their folder is deleted once none is left
//! (`hold::end_every_holder`). It prints nothing and always ends well, within `LIMIT`.

use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use crate::accounts;
use crate::agent::Agent;
use crate::settings::Settings;

/// The flag that runs the app as the uninstaller's cleanup.
const FLAG: &str = "--uninstall-cleanup";
/// The word after it that the `.msi` adds (`src-tauri/windows/uninstall.wxs`): Windows Installer may
/// have started this with its service's environment, so the user's own is taken first.
#[cfg(windows)]
const FROM_MSI: &str = "--from-msi";
/// How long an uninstall waits for it at most. What must not stay behind goes first (`clean_up`).
const LIMIT: Duration = Duration::from_secs(60);
/// How much of that the holders may take: one that doesn't end keeps nothing after it back.
const HOLDERS_LIMIT: Duration = Duration::from_secs(20);
/// The app's identifier (`tauri.conf.json`): its settings folder's name, as Tauri's
/// `app_config_dir` names it.
const IDENTIFIER: &str = "com.aenzenith.pitwall";

/// Uninstall mode: when `args` (after the program) are `--uninstall-cleanup`, takes Pitwall out of
/// Claude Code and Codex and returns true, before anything of the app starts.
pub fn uninstall_mode(mut args: impl Iterator<Item = OsString>) -> bool {
    if args.next().as_deref() != Some(OsStr::new(FLAG)) {
        return false;
    }
    #[cfg(windows)]
    if args.next().as_deref() == Some(OsStr::new(FROM_MSI)) {
        crate::process::take_users_environment();
    }
    let Some(home) = dirs::home_dir() else {
        return true;
    };
    let config = dirs::config_dir().map(|config| config.join(IDENTIFIER));
    let settings = config.as_ref().map(|config| config.join("settings.json"));

    // What outlasts the limit is left: the process ends, and the CLIs it started with it.
    let (done, finished) = mpsc::channel();
    std::thread::spawn(move || {
        clean_up(&home, config.as_deref(), settings.as_deref());
        let _ = done.send(());
    });
    let _ = finished.recv_timeout(LIMIT);
    true
}

/// The parts, the surest and most needed first: the hooks in the agents' own files, at once, since
/// every session of theirs runs them; the holders; what the app wrote for its links and the user's
/// PATH; and what goes through the agents' command lines last, for each of those may hang.
fn clean_up(home: &Path, config: Option<&Path>, settings_file: Option<&Path>) {
    let agents = Agents::of(home, settings_file);
    agents.take_hooks();
    if let Some(config) = config.map(Path::to_path_buf) {
        let (done, ended) = mpsc::channel();
        std::thread::spawn(move || {
            super::hold::end_every_holder(&config);
            let _ = done.send(());
        });
        let _ = ended.recv_timeout(HOLDERS_LIMIT);
    }
    super::Core::cli_uninstall();
    agents.take_by_cli();
}

/// What `clean_up` takes out of the agents alone, in its order.
#[cfg(all(test, unix))]
pub(crate) fn clean(home: &Path, settings_file: Option<&Path>) {
    let agents = Agents::of(home, settings_file);
    agents.take_hooks();
    agents.take_by_cli();
}

/// Each agent with its main account's folder and the others' that the settings list.
struct Agents {
    settings: Settings,
    registry: PathBuf,
    homes: Vec<(Agent, PathBuf, Vec<PathBuf>)>,
}

impl Agents {
    fn of(home: &Path, settings_file: Option<&Path>) -> Agents {
        let settings = settings_file.map(Settings::load).unwrap_or_default();
        let homes = Agent::ALL
            .into_iter()
            .map(|agent| {
                let main = agent.home_in(home);
                let others = accounts::of(&settings, agent).others.iter().map(|account| PathBuf::from(&account.dir)).filter(|dir| agent.module().is_other(&main, dir)).collect();
                (agent, main, others)
            })
            .collect();
        Agents { settings, registry: home.join(".pitwall"), homes }
    }

    /// Takes Pitwall's hooks out of the files of Claude's main account and every other one, and of
    /// Codex's main home and its accounts'. What one of them says holds none of the others back.
    fn take_hooks(&self) {
        self.take(false);
    }

    /// What only an agent's own command line takes out: Antigravity's plugin, then the radio's
    /// entry where the settings say it is on (`claude mcp remove`, `codex mcp remove`,
    /// `agy mcp remove`).
    fn take_by_cli(&self) {
        self.take(true);
        for (agent, _, others) in self.homes.iter().filter(|(agent, ..)| agent.module().radio(&self.settings)) {
            let _ = agent.module().radio_take(None);
            for dir in others {
                let _ = agent.module().radio_take(Some(dir));
            }
        }
    }

    fn take(&self, by_cli: bool) {
        for (agent, main, others) in self.homes.iter().filter(|(agent, ..)| agent.module().hook_by_cli() == by_cli) {
            for dir in others {
                agent.module().take_hook(dir, &self.registry, false);
            }
            agent.module().take_hook(main, &self.registry, true);
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;
    use crate::codex_hooks::CodexHook;
    use crate::hooks::ClaudeHook;
    use crate::settings::ClaudeAccount;

    /// On Windows the hooks run the app itself: one an uninstall leaves behind stops every session
    /// of that account on a program that isn't there, and no Pitwall is left to take it out. So
    /// every account's of each agent goes, and the user's own hooks stay as they were. Only in a
    /// made-up home: an agent whose folder a variable of this process names is left alone.
    #[test]
    fn an_uninstall_takes_every_accounts_hook_and_leaves_the_users() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        if !Agent::ALL.into_iter().all(|agent| agent.home_in(home).starts_with(home)) {
            return;
        }
        let registry = home.join(".pitwall");
        let users = serde_json::json!({ "hooks": { "Stop": [{ "hooks": [{ "type": "command", "command": "say done" }] }] } });
        let installed = |agent: Agent, dir: &Path| match agent {
            Agent::Claude => ClaudeHook::new(dir.join("settings.json"), &registry).status().installed,
            Agent::Codex => CodexHook::new(dir, &registry).status().state != crate::agent::HookState::Missing,
            Agent::Antigravity => unreachable!("Antigravity's hook is put in and taken out by its own CLI alone"),
        };
        let file = |agent: Agent| match agent {
            Agent::Claude => "settings.json",
            Agent::Codex => "hooks.json",
            Agent::Antigravity => unreachable!(),
        };

        let mut settings = Settings::default();
        let mut dirs = Vec::new();
        for agent in Agent::ALL.into_iter().filter(|agent| agent.caps().accounts) {
            let other = PathBuf::from(format!("{}-other", agent.home_in(home).display()));
            *agent.module().accounts_mut(&mut settings) = crate::settings::AccountSettings {
                others: vec![ClaudeAccount { id: "0a".into(), name: "Other".into(), dir: other.display().to_string(), ..ClaudeAccount::default() }],
                ..Default::default()
            };
            assert!(!agent.module().radio(&settings), "no agent's own command line is run here");
            for dir in [agent.home_in(home), other] {
                std::fs::create_dir_all(&dir).unwrap();
                std::fs::write(dir.join(file(agent)), users.to_string()).unwrap();
                match agent {
                    Agent::Claude => ClaudeHook::new(dir.join("settings.json"), &registry).install().unwrap(),
                    Agent::Codex => CodexHook::new(&dir, &registry).install().unwrap(),
                    Agent::Antigravity => unreachable!(),
                }
                assert!(installed(agent, &dir), "{}", dir.display());
                dirs.push((agent, dir));
            }
        }
        let settings_file = home.join("config").join("settings.json");
        settings.save(&settings_file);

        clean(home, Some(&settings_file));

        for (agent, dir) in dirs {
            let left = std::fs::read_to_string(dir.join(file(agent))).unwrap();
            assert!(!installed(agent, &dir) && !left.contains(".pitwall"), "{}: {left}", dir.display());
            assert_eq!(serde_json::from_str::<serde_json::Value>(&left).unwrap()["hooks"]["Stop"][0], users["hooks"]["Stop"][0], "{}", dir.display());
        }
    }
}
