//! What a restart for an update (`update.rs`) does to what is open, and what it puts back: the
//! dev servers this app ran, its terminal tabs with their last output, and the Claude sessions
//! in them (`claude --resume`) and Codex's (`codex resume`, while Codex is on). The record is written beside the settings just before the
//! restart, read once and deleted at the next start.
//!
//! A command that was running in a tab is not started again, and a Claude turn at work is lost
//! (its session comes back): the plan names both, so the user decides before the restart. A
//! tab's command line is never read; a running command is told from the terminal alone. An
//! administrator's tab (Windows) is never written down, only counted: Windows asks for its
//! permission each time, and nothing but the user opens one.

use serde::{Deserialize, Serialize};

use super::layout::SavedLayout;
use super::reveal::{is_session_id, Opened};
use super::shells::{shell_or_none, Shell};
use super::terminal::{Launch, TAB_NAME_MAX};
use super::*;

const FILE: &str = "restore.json";
/// The mode a record's Codex tab comes back in: read-only when it was started so.
pub(super) fn codex_mode(read_only: bool) -> crate::start::CodexMode {
    if read_only {
        crate::start::CodexMode::ReadOnly
    } else {
        crate::start::CodexMode::Normal
    }
}

/// A record older than this was left by a restart that never came back up: it is dropped.
const FRESH_MS: u64 = 10 * 60 * 1000;
/// Leaves the alternate screen, colours, a hidden cursor and mouse reporting behind: a program
/// cut off mid-screen (an editor, a pager) never got to.
const RESET: &str = "\x1b[?1049l\x1b[?1000l\x1b[?1002l\x1b[?1003l\x1b[?1006l\x1b[0m\x1b[?25h";

/// One thing a restart cuts off for good.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Cut {
    /// `claude`: a turn at work in a tab (its session is opened again); `codex`: the same of
    /// Codex's. `shell`: a command running in a tab. `admin`: an administrator's tab (Windows), which never comes back.
    /// `command`: a running custom command that is one-off or asks first.
    pub kind: &'static str,
    /// The project's name.
    pub project: String,
    /// The tab's name, or the command's.
    pub name: String,
}

/// What a restart would do to what is open, for the dialog that asks.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestartPlan {
    pub cut: Vec<Cut>,
    /// The projects whose dev server is started again, by name.
    pub servers: Vec<String>,
    /// The projects of the Claude sessions opened again, one entry per session.
    pub claude: Vec<String>,
    /// The projects of the Codex sessions opened again, the same way; none with Claude alone.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub codex: Vec<String>,
    pub terminals: usize,
    pub terminal_projects: usize,
}

/// What came back after a restart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restored {
    /// The version the restart was for.
    pub version: String,
    pub servers: usize,
    pub terminals: usize,
    pub sessions: usize,
    /// Codex's sessions among them, apart from Claude's (`sessions`).
    pub codex: usize,
    /// The main window was up.
    pub window: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Tab {
    /// The terminal it is now; a record names tabs by their places instead.
    #[serde(skip)]
    pub(super) id: u64,
    pub(super) path: String,
    pub(super) name: String,
    /// The user gave it that name: it doesn't take its session's.
    #[serde(default)]
    pub(super) renamed: bool,
    /// The agent's session running in it.
    pub(super) session: Option<String>,
    /// Whose that session is; none written (every record before Codex): Claude's.
    #[serde(default, skip_serializing_if = "Agent::is_claude")]
    pub(super) agent: Agent,
    /// The shell of the list it ran on Windows; none comes back as Command Prompt there, and
    /// elsewhere as the user's own shell.
    #[serde(default, deserialize_with = "shell_or_none", skip_serializing_if = "Option::is_none")]
    pub(super) shell: Option<Shell>,
    /// The account it ran with, by id, its session's agent's (a Codex session's a Codex
    /// account); none: the main one (`accounts/`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) account: Option<String>,
    /// `chat` for a chat tab (`chat.rs`), which comes back as a chat on its session; none for
    /// every other tab, as every record before chats has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) kind: Option<String>,
    /// The user pinned it (`TerminalView::pinned`); written only when so, as no record before
    /// pins has it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) pinned: bool,
    /// Its Codex session was started read-only (`Session::codex`), and comes back so
    /// (`-s read-only`); written only when so, as no record before it has it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) read_only: bool,
    /// That session was at work, or (without one) a command was running.
    cut: bool,
    cols: u16,
    rows: u16,
    scrollback: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Rerun {
    path: String,
    id: String,
}

/// A project's panes, by the places of the record's tabs (`layout.rs`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Laid {
    path: String,
    layout: SavedLayout,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    v: u32,
    at: u64,
    version: String,
    window: bool,
    servers: Vec<String>,
    /// Custom commands that keep running, don't ask first and weren't started by their server.
    commands: Vec<Rerun>,
    tabs: Vec<Tab>,
    #[serde(default)]
    layouts: Vec<Laid>,
    /// The project of each administrator's tab left out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    elevated: Vec<String>,
}

/// Everything that runs under this app right now, but for the laps' own tabs (`apart`).
pub(super) struct Standing {
    pub(super) servers: Vec<String>,
    /// Running custom commands: project, id, name, and whether it is started again.
    pub(super) commands: Vec<(String, String, String, bool)>,
    /// The tabs a record holds: every one but an administrator's and the laps' own.
    pub(super) tabs: Vec<Tab>,
    /// Each administrator's tab whose shell still runs, by its project and name: no record holds
    /// one, and a restart ends it.
    pub(super) elevated: Vec<(String, String)>,
}

/// The tab's last output with a line under it that says where the old shell ended.
fn replay(scrollback: &str, cut: bool, at: u64) -> String {
    let time = crate::clock::clock(at as i64);
    let line = if cut { t!("update.restored.lineCut", time = time) } else { t!("update.restored.line", time = time) };
    format!("{scrollback}{RESET}\r\n\x1b[2m── {line} ──\x1b[0m\r\n")
}

/// The record's file, readable by the user alone: it holds what the terminals showed. Written
/// beside it first, synced to the disk and moved over it whole, so a quit in between leaves the
/// one before and a power cut no file of NULs (`registry::write_durable`; the phone's channel,
/// the laps and the radio's endpoint are kept this way too).
pub(crate) fn write_private(file: &Path, json: &str) -> std::io::Result<()> {
    use std::io::Write;

    if let Some(parent) = file.parent() {
        fs::create_dir_all(parent)?;
    }
    let temp = file.with_extension(format!("{}.tmp", std::process::id()));
    // One a run before left under this pid.
    let _ = fs::remove_file(&temp);

    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let written = options
        .open(&temp)
        .and_then(|mut new| {
            new.write_all(json.as_bytes())?;
            crate::registry::sync_file(&new)
        })
        .and_then(|()| fs::rename(&temp, file));
    if written.is_err() {
        let _ = fs::remove_file(&temp);
    } else {
        crate::registry::sync_folder(file);
    }
    written
}

/// The account a record keeps for a tab whose session is `agent`'s (or, without one, a shell
/// tab, Claude's): the tab's own when it was opened for that agent, else the main one (a Codex
/// tab's shell runs Claude with the main account, a shell tab's Codex with the main home).
fn tab_account(view: &TerminalView, agent: Agent) -> Option<String> {
    let tab = Agent::of_tab(&view.kind).unwrap_or_default();
    (tab == agent).then(|| view.account.clone()).flatten()
}

impl Core {
    fn restore_file(&self) -> PathBuf {
        self.cfg.settings_file.with_file_name(FILE)
    }

    pub(super) fn standing(&self) -> Standing {
        // Each tab's Claude session, by the shell among the session's parents.
        let mut sessions: HashMap<u64, (String, bool, Agent)> = HashMap::new();
        for (id, run) in self.read_running().unwrap_or_default() {
            if let Some((terminal, _)) = self.pitwall_terminal(&run.lineage) {
                sessions.insert(terminal, (id, run.status.as_deref() == Some("busy"), Agent::Claude));
            }
        }
        // Codex's the same way, while Codex is on, in a tab Claude runs in no session of; at
        // work as Codex's watch has it.
        if let Some(running) = self.codex_running() {
            let working: HashSet<String> = self.lock().scanned.iter().filter(|state| state.agent == Agent::Codex && state.phase == SessionPhase::Working).map(|state| state.id.clone()).collect();
            for (id, run) in running {
                if let Some((terminal, _)) = self.pitwall_terminal(&run.lineage) {
                    let busy = working.contains(&id);
                    sessions.entry(terminal).or_insert((id, busy, Agent::Codex));
                }
            }
        }
        // Without a foreground group to ask, a shell with a child is running something.
        let parents: HashSet<u32> = if cfg!(windows) {
            process::process_table().map(|table| table.values().map(|process| process.parent).collect()).unwrap_or_default()
        } else {
            HashSet::new()
        };
        let states = self.terminal_tabs();
        // A chat is held by its session alone: one that sent nothing has none, and isn't kept.
        let chats = self.chat_records();

        let inner = self.lock();
        // One Windows refused has no shell left: nothing of it is lost.
        let running = |id: u64| states.iter().any(|state| state.id == id && state.pid.is_some());
        // The laps' own tabs (`TerminalView::apart`) are in no record and come back by none: a
        // lap's session put back would be an ordinary tab of the panel.
        let kept = || inner.terminal_list.iter().filter(|view| !view.apart);
        let elevated = kept().filter(|view| view.elevated && running(view.id)).map(|view| (view.path.clone(), view.name.clone())).collect();
        let tabs = kept()
            .filter(|view| !view.elevated)
            .filter_map(|view| {
                if view.kind == super::chat::CHAT {
                    let (agent, session, cut) = chats.get(&view.id)?.clone();
                    return Some(Tab {
                        id: view.id,
                        path: view.path.clone(),
                        name: view.name.clone(),
                        renamed: view.renamed,
                        session: Some(session),
                        agent,
                        shell: None,
                        account: view.account.clone(),
                        kind: Some(super::chat::CHAT.into()),
                        pinned: view.pinned,
                        read_only: false,
                        cut,
                        cols: 0,
                        rows: 0,
                        // The chat reads its earlier turns from the session's log again.
                        scrollback: String::new(),
                    });
                }
                let state = states.iter().find(|state| state.id == view.id)?;
                let session = sessions.get(&view.id);
                let running = state.foreground || state.pid.is_some_and(|pid| parents.contains(&pid));
                let agent = session.map_or(Agent::Claude, |(_, _, agent)| *agent);
                Some(Tab {
                    id: view.id,
                    path: view.path.clone(),
                    name: view.name.clone(),
                    renamed: view.renamed,
                    session: session.map(|(id, _, _)| id.clone()),
                    agent,
                    shell: view.shell,
                    account: tab_account(view, agent),
                    kind: None,
                    pinned: view.pinned,
                    read_only: session.is_some() && agent == Agent::Codex && state.codex == crate::start::CodexMode::ReadOnly,
                    cut: session.map_or(running, |(_, busy, _)| *busy),
                    cols: state.cols,
                    rows: state.rows,
                    // `claude --resume` draws the conversation itself.
                    scrollback: if session.is_some() { String::new() } else { state.scrollback.clone() },
                })
            })
            .collect();

        let mut servers: Vec<String> = inner.runs.keys().cloned().collect();
        servers.sort();

        let mut commands = Vec::new();
        for key in inner.jobs.keys() {
            let Some((path, id)) = key.split_once('\u{1f}') else {
                continue;
            };
            let Some(command) = inner.settings.project(path).commands.into_iter().find(|command| command.id == id) else {
                continue;
            };
            // One that starts with its server comes back with it. One marked "ask first" never
            // comes back by itself: it is cut off.
            let again = command.keep_running && !command.confirm && !(command.with_server && inner.runs.contains_key(path));
            if !command.keep_running || again || command.confirm {
                commands.push((path.to_string(), id.to_string(), command.name, again));
            }
        }
        commands.sort();

        Standing { servers, commands, tabs, elevated }
    }

    /// The account a tab put back by a record runs with, as its launch's agent has it: a
    /// Codex session's Codex account, else the Claude account (`account_back`); one no longer
    /// listed (or whose folder is gone) is the main one.
    pub(super) fn account_back_for(&self, launch: &Launch, recorded: Option<&str>) -> String {
        match launch.agent() {
            Some(Agent::Codex) => match recorded.map(|id| self.codex_start_with(Some(id))) {
                Some(Ok(Some((id, _)))) => id,
                _ => crate::accounts::MAIN.to_string(),
            },
            _ => self.account_back(recorded),
        }
    }

    /// What a restart would cut off and what it would bring back.
    pub fn restart_plan(&self) -> RestartPlan {
        let standing = self.standing();
        let mut cut: Vec<Cut> = standing
            .tabs
            .iter()
            .filter(|tab| tab.cut)
            .map(|tab| Cut { kind: if tab.session.is_some() { tab.agent.id() } else { "shell" }, project: folder_name(&tab.path), name: tab.name.clone() })
            .collect();
        // An administrator's tab never comes back.
        cut.extend(standing.elevated.iter().map(|(path, name)| Cut { kind: "admin", project: folder_name(path), name: name.clone() }));
        cut.extend(
            standing.commands.iter().filter(|(_, _, _, again)| !again).map(|(path, _, name, _)| Cut { kind: "command", project: folder_name(path), name: name.clone() }),
        );

        let projects: HashSet<&str> = standing.tabs.iter().map(|tab| tab.path.as_str()).collect();
        RestartPlan {
            cut,
            servers: standing.servers.iter().map(|path| folder_name(path)).collect(),
            claude: standing.tabs.iter().filter(|tab| tab.session.is_some() && tab.agent == Agent::Claude).map(|tab| folder_name(&tab.path)).collect(),
            codex: standing.tabs.iter().filter(|tab| tab.session.is_some() && tab.agent == Agent::Codex).map(|tab| folder_name(&tab.path)).collect(),
            terminals: standing.tabs.len(),
            terminal_projects: projects.len(),
        }
    }

    /// Writes down what runs now, for the start that follows a restart to `version`.
    pub fn save_restore(&self, version: &str, window: bool) -> Result<(), String> {
        let standing = self.standing();
        let layouts = {
            let inner = self.lock();
            inner
                .terminal_layouts
                .iter()
                .filter_map(|(path, layout)| {
                    let layout = layout.saved(|id| standing.tabs.iter().position(|tab| tab.id == id && &tab.path == path))?;
                    Some(Laid { path: path.clone(), layout })
                })
                .collect()
        };
        let record = Record {
            v: 1,
            at: now_ms(),
            version: version.to_string(),
            window,
            servers: standing.servers,
            commands: standing.commands.into_iter().filter(|(_, _, _, again)| *again).map(|(path, id, _, _)| Rerun { path, id }).collect(),
            tabs: standing.tabs,
            layouts,
            elevated: standing.elevated.into_iter().map(|(path, _)| path).collect(),
        };
        let json = serde_json::to_string(&record).map_err(|error| error.to_string())?;
        write_private(&self.restore_file(), &json).map_err(|error| error.to_string())
    }

    /// The restart didn't happen: nothing is to be put back.
    pub fn discard_restore(&self) {
        let _ = fs::remove_file(self.restore_file());
    }

    /// At start: puts back what the record names, once. Only listed projects whose folder is
    /// still there take part, only commands they still have that keep running and don't ask
    /// first, and only a session id reaches Claude's command line.
    pub fn restore(self: &Arc<Self>) -> Option<Restored> {
        let file = self.restore_file();
        let raw = fs::read(&file).ok()?;
        // Gone before anything starts: a start that fails here is never tried again.
        let _ = fs::remove_file(&file);

        let record: Record = serde_json::from_slice(&raw).ok()?;
        if record.v != 1 || now_ms().saturating_sub(record.at) > FRESH_MS {
            return None;
        }

        // The projects folder's tabs come back too (`root.rs`).
        let listed: Vec<String> = self.terminal_places();
        let known = |path: &str| listed.iter().any(|listed| same_path(listed, path)) && Path::new(path).is_dir();

        let mut restored = Restored { version: record.version, servers: 0, terminals: 0, sessions: 0, codex: 0, window: record.window };
        // The terminal each of the record's tabs came back as, and its project.
        let mut opened: Vec<Option<(u64, String)>> = vec![None; record.tabs.len()];

        for (at, tab) in record.tabs.into_iter().enumerate().filter(|(_, tab)| known(&tab.path)) {
            // An agent's session while that agent is off comes back as a shell: nothing of it is read.
            let session = tab.session.filter(|id| is_session_id(id)).filter(|_| self.agent_on(tab.agent));
            let launch = match (&session, tab.agent) {
                (Some(session), Agent::Claude) => Launch::Resume { session: session.clone() },
                (Some(session), Agent::Codex) => Launch::ResumeCodex { session: session.clone(), mode: codex_mode(tab.read_only) },
                (None, _) => Launch::Shell { shell: tab.shell, elevated: false },
            };
            let name: String = tab.name.trim().chars().take(TAB_NAME_MAX).collect();
            let size = (tab.cols > 0 && tab.rows > 0).then_some((tab.cols, tab.rows));
            let account = self.account_back_for(&launch, tab.account.as_deref());
            let chat = tab.kind.as_deref() == Some(super::chat::CHAT);
            let open = || match (&launch, chat) {
                (Launch::Resume { session }, true) => self.chat_back(&tab.path, Agent::Claude, session, (!name.is_empty()).then(|| name.clone()), tab.renamed, &account),
                (Launch::ResumeCodex { session, .. }, true) => self.chat_back(&tab.path, Agent::Codex, session, (!name.is_empty()).then(|| name.clone()), tab.renamed, &account),
                _ => self.open_terminal_with(&tab.path, &launch, (!name.is_empty()).then_some(name.clone()), tab.renamed, size, false, Some(&account)),
            };
            let id = match &session {
                // Once, whoever opens it first: a click on it may come before its agent lists its
                // process.
                Some(session) => match self.open_once(session, open) {
                    Opened::New(view) => view.id,
                    Opened::Held(_) | Opened::Opening | Opened::Failed(_) => continue,
                },
                None => match open() {
                    Ok(view) => view.id,
                    Err(_) => continue,
                },
            };
            opened[at] = Some((id, tab.path.clone()));
            if tab.pinned {
                self.pin_terminal(id, true);
            }

            restored.terminals += 1;
            match session {
                Some(session) => {
                    match tab.agent {
                        Agent::Claude => restored.sessions += 1,
                        Agent::Codex => restored.codex += 1,
                    }
                    self.board_resumed(&session, id);
                }
                None => self.seed_terminal(id, &replay(&tab.scrollback, tab.cut, record.at)),
            }
        }

        let mut laid = false;
        for Laid { path, layout } in record.layouts.into_iter().filter(|laid| known(&laid.path)) {
            laid |= self.lay_terminals(&path, layout, |at| opened.get(at).and_then(|tab| tab.as_ref()).filter(|(_, own)| *own == path).map(|(id, _)| *id));
        }
        // What wasn't put back, the panel says once.
        let elevated = record.elevated.iter().filter(|path| known(path)).count();
        if elevated > 0 {
            self.lock().admin_not_restored = elevated;
        }
        if laid || elevated > 0 {
            self.notify();
        }

        let servers: Vec<String> = record.servers.into_iter().filter(|path| known(path)).collect();
        // Only commands the project still has, that keep running and don't ask first: the record
        // names no other.
        let settings = self.settings();
        let keeps_running = |command: &Rerun| settings.project(&command.path).commands.iter().any(|own| own.id == command.id && own.keep_running && !own.confirm);
        let commands: Vec<Rerun> = record.commands.into_iter().filter(|command| known(&command.path) && keeps_running(command)).collect();
        restored.servers = servers.len();

        // Off the caller's thread: a start resolves the project and waits for a free port.
        let core = Arc::clone(self);
        thread::spawn(move || {
            for path in &servers {
                core.start(path, false, Origin::Restore);
            }
            for command in &commands {
                core.run_command(&command.path, &command.id);
            }
        });

        Some(restored)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn core_in(tmp: &Path) -> Arc<Core> {
        Core::new(
            CoreConfig {
                registry_dir: tmp.join("registry"),
                claude_dir: tmp.join("claude").join("projects"),
                codex_home: tmp.join("codex"),
                settings_file: tmp.join("config").join("settings.json"),
                claude_settings: tmp.join("claude").join("settings.json"),
                legacy_registries: Vec::new(),
                title: "Pitwall".into(),
            },
            Arc::new(|_| {}),
        )
    }

    #[cfg(unix)]
    fn tab(path: &str, session: Option<&str>) -> Tab {
        Tab { id: 0, path: path.into(), name: "zsh".into(), renamed: false, session: session.map(str::to_string), agent: Agent::Claude, shell: None, account: None, kind: None, pinned: false, read_only: false, cut: false, cols: 80, rows: 24, scrollback: "old output\r\n".into() }
    }

    fn write(core: &Core, at: u64, servers: Vec<String>, tabs: Vec<Tab>) {
        let record = Record { v: 1, at, version: "9.9.9".into(), window: true, servers, commands: Vec::new(), tabs, layouts: Vec::new(), elevated: Vec::new() };
        write_private(&core.restore_file(), &serde_json::to_string(&record).unwrap()).unwrap();
    }

    /// The record starts processes: it is used once, and a stale one (a restart that never came
    /// back up) not at all, so no later start repeats it.
    #[test]
    fn a_record_is_used_once_and_a_stale_one_never() {
        let tmp = tempfile::tempdir().unwrap();
        let core = core_in(tmp.path());

        write(&core, now_ms() - FRESH_MS - 1, Vec::new(), Vec::new());
        assert_eq!(core.restore(), None);
        assert!(!core.restore_file().exists(), "a stale record is deleted too");

        write(&core, now_ms(), Vec::new(), Vec::new());
        assert_eq!(core.restore(), Some(Restored { version: "9.9.9".into(), servers: 0, terminals: 0, sessions: 0, codex: 0, window: true }));
        assert_eq!(core.restore(), None);
        assert!(!core.restore_file().exists());
    }

    /// The record is a file anyone running as the user can write: a folder that isn't a listed
    /// project gets no shell and no server from it, and what isn't a session id never reaches
    /// Claude's command line (the tab comes back as a plain shell).
    #[cfg(unix)]
    #[test]
    fn only_listed_projects_and_session_ids_come_back() {
        let tmp = tempfile::tempdir().unwrap();
        let listed = tmp.path().join("paddock");
        let unlisted = tmp.path().join("elsewhere");
        fs::create_dir_all(&listed).unwrap();
        fs::create_dir_all(&unlisted).unwrap();
        let (listed, unlisted) = (listed.to_string_lossy().into_owned(), unlisted.to_string_lossy().into_owned());

        let core = core_in(tmp.path());
        core.add_project(&listed).unwrap();

        write(
            &core,
            now_ms(),
            vec![unlisted.clone()],
            vec![
                tab(&unlisted, None),
                tab(&listed, Some("x; touch pwned")),
                tab(&tmp.path().join("gone").to_string_lossy(), None),
                // A Codex session, Codex being off here: a shell, nothing of Codex started or read.
                Tab { agent: Agent::Codex, ..tab(&listed, Some("9bb85e86-f618-4861-9858-03ec8fc36c28")) },
            ],
        );
        let restored = core.restore().expect("a fresh record");

        assert_eq!((restored.servers, restored.terminals, restored.sessions), (0, 2, 0));
        let tabs = core.lock().terminal_list.clone();
        assert_eq!(tabs.iter().map(|tab| (tab.path.as_str(), tab.kind.as_str())).collect::<Vec<_>>(), vec![(listed.as_str(), "shell"), (listed.as_str(), "shell")]);
        let shown = core.terminal_buffer(tabs[0].id).data;
        assert!(shown.starts_with("old output\r\n") && shown.contains("──"), "{shown:?}");

        core.dispose();
    }

    #[cfg(unix)]
    fn wait_for(mut done: impl FnMut() -> bool) -> bool {
        let until = Instant::now() + Duration::from_secs(15);
        while Instant::now() < until {
            if done() {
                return true;
            }
            thread::sleep(Duration::from_millis(100));
        }
        false
    }

    /// The record names the commands that keep running and don't ask first, and nothing else
    /// starts one: a one-off command marked "ask first" that a record written by hand names would
    /// run unasked, a migration with nobody there, and so would a worker marked "ask first" that
    /// the user said yes to before the restart.
    #[cfg(unix)]
    #[test]
    fn only_commands_that_keep_running_come_back() {
        use crate::settings::{CustomCommand, ProjectSettings};

        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path().join("paddock");
        fs::create_dir_all(&project).unwrap();
        let project = project.to_string_lossy().into_owned();
        let (worked, migrated, watched) = (tmp.path().join("worked"), tmp.path().join("migrated"), tmp.path().join("watched"));

        let core = core_in(tmp.path());
        core.add_project(&project).unwrap();
        let command = |id: &str, line: String, keep_running: bool, confirm: bool| CustomCommand { id: id.into(), name: id.into(), command: line, keep_running, confirm, with_server: false };
        let commands = vec![
            command("migrate", format!("touch '{}'", migrated.display()), false, true),
            command("worker", format!("touch '{}'; sleep 30", worked.display()), true, false),
            command("watch", format!("touch '{}'; sleep 30", watched.display()), true, true),
        ];
        core.set_project_settings(&project, ProjectSettings { commands, ..Default::default() });

        let rerun = |id: &str| Rerun { path: project.clone(), id: id.into() };
        let commands = vec![rerun("migrate"), rerun("worker"), rerun("watch")];
        let record = Record { v: 1, at: now_ms(), version: "9.9.9".into(), window: false, servers: Vec::new(), commands, tabs: Vec::new(), layouts: Vec::new(), elevated: Vec::new() };
        write_private(&core.restore_file(), &serde_json::to_string(&record).unwrap()).unwrap();
        core.restore().expect("a fresh record");

        assert!(wait_for(|| worked.exists()), "the worker came back");
        thread::sleep(Duration::from_millis(500));
        assert!(!migrated.exists(), "an ask-first command was run");
        assert!(!watched.exists(), "an ask-first worker came back unasked");

        core.dispose();
    }

    /// A restart ends whatever runs in a tab, and nothing starts it again: the plan must name a
    /// running command, or the dialog would promise that everything comes back. A shell at its
    /// prompt is no such thing.
    #[cfg(unix)]
    #[test]
    fn a_command_running_in_a_tab_is_named_and_an_idle_shell_is_not() {
        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path().join("paddock");
        fs::create_dir_all(&project).unwrap();
        let project = project.to_string_lossy().into_owned();

        let core = core_in(tmp.path());
        core.add_project(&project).unwrap();
        let tab = core.open_terminal(&project, false, Some((80, 24))).unwrap();

        // The shell reads its start files first; at its prompt nothing is cut.
        assert!(wait_for(|| !core.terminal_buffer(tab.id).data.is_empty() && core.restart_plan().cut.is_empty()), "the shell never came to rest");
        let plan = core.restart_plan();
        assert_eq!((plan.terminals, plan.terminal_projects, plan.servers.len(), plan.claude.len()), (1, 1, 0, 0));

        core.write_terminal(tab.id, "sleep 60\r");
        let named = Cut { kind: "shell", project: "paddock".into(), name: tab.name.clone() };
        assert!(wait_for(|| core.restart_plan().cut == vec![named.clone()]), "{:?}", core.restart_plan());

        core.dispose();
    }

    /// A file written over is the one before or the new one at every moment, never gone or half
    /// there: the phone's channel is kept in such a file, and one that can't be read is a channel
    /// that is off, its token lost.
    #[cfg(unix)]
    #[test]
    fn a_private_file_is_whole_while_it_is_written_over() {
        use std::os::unix::fs::PermissionsExt;
        use std::sync::atomic::{AtomicBool, Ordering};

        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("config").join("phone.json");
        write_private(&file, &"a".repeat(8192)).unwrap();

        let done = Arc::new(AtomicBool::new(false));
        let (read, stop) = (file.clone(), Arc::clone(&done));
        let reader = thread::spawn(move || {
            let mut broken = 0;
            while !stop.load(Ordering::SeqCst) {
                broken += usize::from(!fs::read_to_string(&read).is_ok_and(|text| text.len() == 8192));
            }
            broken
        });
        for round in 0..300 {
            write_private(&file, &["a", "b"][round % 2].repeat(8192)).unwrap();
        }
        done.store(true, Ordering::SeqCst);

        assert_eq!(reader.join().unwrap(), 0, "read while gone or half written");
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(fs::read_dir(file.parent().unwrap()).unwrap().count(), 1, "nothing is left beside it");
    }

    /// The record holds what the terminals showed: nobody but the user reads it.
    #[cfg(unix)]
    #[test]
    fn the_record_is_private_to_the_user() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempfile::tempdir().unwrap();
        let core = core_in(tmp.path());
        core.save_restore("9.9.9", false).unwrap();

        let mode = fs::metadata(core.restore_file()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
    }
}
