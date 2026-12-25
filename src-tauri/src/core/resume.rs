//! What was open when Pitwall quit, and putting it back at the next start: the dev servers it
//! ran, the commands it kept running, and its terminal tabs (a Claude tab comes back with its
//! session, `claude --resume`, a Codex tab with its own, `codex resume`, unless that session isn't
//! known to have ended: it may run somewhere else by then; a shell tab as a new shell). Unlike a restart for an update
//! (`restore.rs`) nothing a terminal showed is kept: the record names projects, command ids,
//! session ids, the tab names the user gave, which tabs were pinned and how the panel laid the
//! tabs out (by their places, `layout.rs`), and is read once and deleted at the next start. An administrator's tab
//! (Windows) is never written down, only counted: Windows asks for its permission each time, and
//! nothing but the user opens one.
//!
//! Settings' `resume` decides what that start does with it: `ask` offers it (the snapshot's
//! `resume`) until the user answers, `always` puts it back at once, `never` writes none.

use serde::{Deserialize, Serialize};

use super::chat::ChatStood;
use super::layout::SavedLayout;
use super::restore::{write_private, HeldTab};
use super::reveal::{is_session_id, Opened};
use super::shells::{shell_or_none, Shell};
use super::terminal::{Launch, TAB_NAME_MAX};
use super::*;

const FILE: &str = "last-session.json";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct OpenTab {
    /// The name the user gave it; a tab that had its own name gets a new one.
    name: Option<String>,
    /// The agent's session that ran in it.
    session: Option<String>,
    /// Whose that session is; none written (every record before Codex): Claude's. A newer
    /// Pitwall's agent (`AgentWord::Foreign`) opens no tab (`launch_of`).
    #[serde(skip_serializing_if = "AgentWord::is_claude")]
    agent: AgentWord,
    /// The shell of the list it ran; none, or one no longer installed, comes back as the user's
    /// own shell (on Windows as Command Prompt).
    #[serde(deserialize_with = "shell_or_none", skip_serializing_if = "Option::is_none")]
    shell: Option<Shell>,
    /// The account it ran with, by id, its session's agent's; none: the main one (`accounts/`).
    #[serde(skip_serializing_if = "Option::is_none")]
    account: Option<String>,
    /// `chat` for a chat tab, which comes back as a chat on its session; none for every other.
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<String>,
    /// The user pinned it; written only when so, as no record before pins has it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pinned: bool,
    /// Its Codex session was started read-only, and comes back so (`-s read-only`); written only
    /// when so, as no record before it has it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    read_only: bool,
    /// A chat's mode, model and effort as it stood, which it comes back with; written for chats
    /// alone, as no record before it has it.
    #[serde(skip_serializing_if = "Option::is_none")]
    stood: Option<ChatStood>,
    /// A chat that slept, with no process: it comes back so; written only when so, as no record
    /// before it has it.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    asleep: bool,
    /// It ran on in its holder, a process of its own (`hold.rs`), when Pitwall quit: the next
    /// start takes it back from the holder whatever Settings says of the rest, and this record
    /// keeps only its place among the panes (and its session, for a holder gone by then).
    #[serde(skip_serializing_if = "Option::is_none")]
    held: Option<HeldTab>,
    /// The tab it came back as from its holder (`Core::reattach_holders`), in this run only.
    #[serde(skip)]
    taken: Option<u64>,
    /// Its holder runs, but not for this Pitwall: neither offered nor opened. It keeps its holder
    /// (`held`), which a later start looks for again.
    #[serde(skip)]
    away: bool,
    /// It came back from its holder in the run that kept this offer unanswered, and is no more:
    /// it keeps its place among the panes and is never opened again. Written only when so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    gone: bool,
    /// A chat the quit let run on with the agents ("Ajanlar çalışsın, kapat"), which its process,
    /// Pitwall's own, couldn't: the next start puts it back at once, as its holders' tabs come
    /// back, whatever Settings says of the rest. Written only when so.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    cut: bool,
}

impl OpenTab {
    /// Still to be put back: not one that ran on in its holder.
    fn offered(&self) -> bool {
        self.taken.is_none() && !self.away && !self.gone
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct OpenProject {
    path: String,
    server: bool,
    /// Custom commands that keep running, don't ask first and weren't started by their server,
    /// by id.
    commands: Vec<String>,
    tabs: Vec<OpenTab>,
    /// The panel's panes, by the places of `tabs`; none while one tab showed at a time.
    #[serde(skip_serializing_if = "Option::is_none")]
    layout: Option<SavedLayout>,
    /// Administrator's tabs left out, counted.
    #[serde(skip_serializing_if = "is_zero")]
    elevated: usize,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Record {
    v: u32,
    at: u64,
    projects: Vec<OpenProject>,
}

/// The last quit's record while it waits for an answer.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Kept {
    at: u64,
    projects: Vec<OpenProject>,
    /// Administrator's tabs of its projects that were left out.
    elevated: usize,
}

/// One project of the last quit, as the UI names it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ResumeProject {
    pub path: String,
    pub name: String,
    pub server: bool,
    /// The commands' names.
    pub commands: Vec<String>,
    pub terminals: usize,
}

/// What was open when Pitwall last quit.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ResumeOffer {
    pub quit_at: u64,
    pub projects: Vec<ResumeProject>,
}

/// The offer for the snapshot: the record with its commands by name.
pub(super) fn offer(inner: &Inner) -> Option<ResumeOffer> {
    let kept = inner.resume.as_ref()?;
    let projects = kept
        .projects
        .iter()
        .map(|project| {
            let known = inner.settings.project(&project.path).commands;
            ResumeProject {
                path: project.path.clone(),
                name: folder_name(&project.path),
                server: project.server,
                commands: project.commands.iter().filter_map(|id| known.iter().find(|command| &command.id == id)).map(|command| command.name.clone()).collect(),
                terminals: project.tabs.iter().filter(|tab| tab.offered()).count(),
            }
        })
        .collect();

    Some(ResumeOffer { quit_at: kept.at, projects })
}

impl Core {
    fn resume_file(&self) -> PathBuf {
        self.cfg.settings_file.with_file_name(FILE)
    }

    /// At quit, before anything is stopped: writes down what is open. Nothing open: an offer
    /// that was never answered is kept for the next start instead.
    pub fn save_last_session(&self) {
        let file = self.resume_file();
        // Tabs whose holders run on are taken back at the next start, whatever Settings says of
        // the rest: the record keeps their places among the panes.
        let keeping = self.keeps_sessions();
        let never = self.lock().settings.resume == "never";
        if never && !keeping {
            let _ = fs::remove_file(&file);
            return;
        }

        let mut standing = self.standing();
        if keeping {
            standing.tabs = standing.tabs.into_iter().map(super::restore::Tab::into_held).collect();
        }
        // A chat whose process is Pitwall's own (Windows, a holder that couldn't start apart) ends
        // with it: kept with the agents, the chat comes back at the next start instead.
        let cut = |tab: &super::restore::Tab| keeping && tab.held.is_none() && tab.session.is_some() && tab.kind.as_deref() == Some(super::chat::CHAT);
        if never {
            standing.servers.clear();
            standing.commands.clear();
            standing.elevated.clear();
            standing.tabs.retain(|tab| tab.held.is_some() || cut(tab));
        }
        let mut projects: Vec<OpenProject> = Vec::new();
        let mut entry = |path: &str| -> usize {
            match projects.iter().position(|project| project.path == path) {
                Some(at) => at,
                None => {
                    projects.push(OpenProject { path: path.to_string(), ..OpenProject::default() });
                    projects.len() - 1
                }
            }
        };

        let mut filled: Vec<(usize, bool, Option<String>, Option<OpenTab>)> = Vec::new();
        for path in &standing.servers {
            filled.push((entry(path), true, None, None));
        }
        for (path, id, _, again) in &standing.commands {
            if *again {
                filled.push((entry(path), false, Some(id.clone()), None));
            }
        }
        for tab in &standing.tabs {
            let name = tab.renamed.then(|| tab.name.clone());
            filled.push((
                entry(&tab.path),
                false,
                None,
                Some(OpenTab {
                    name,
                    session: tab.session.clone(),
                    agent: tab.agent.clone(),
                    shell: tab.shell,
                    account: tab.account.clone(),
                    kind: tab.kind.clone(),
                    pinned: tab.pinned,
                    read_only: tab.read_only,
                    stood: tab.stood.clone(),
                    asleep: tab.asleep,
                    held: tab.held.clone(),
                    taken: None,
                    away: false,
                    gone: false,
                    cut: cut(tab),
                }),
            ));
        }
        let elevated: Vec<usize> = standing.elevated.iter().map(|(path, _)| entry(path)).collect();
        for (at, server, command, tab) in filled {
            let project = &mut projects[at];
            project.server |= server;
            project.commands.extend(command);
            project.tabs.extend(tab);
        }
        for at in elevated {
            projects[at].elevated += 1;
        }

        // The panes, by the places of each project's tabs in the record.
        {
            let inner = self.lock();
            for project in &mut projects {
                let Some(layout) = inner.terminal_layouts.get(&project.path) else {
                    continue;
                };
                let ids: Vec<u64> = standing.tabs.iter().filter(|tab| tab.path == project.path).map(|tab| tab.id).collect();
                project.layout = layout.saved(|id| ids.iter().position(|own| *own == id));
            }
        }

        // Only administrator's tabs open: an offer never answered stays instead, and without one the
        // record only counts them, for the next start to say so.
        let open = projects.iter().any(|project| project.server || !project.commands.is_empty() || !project.tabs.is_empty());
        let record = match (open, self.lock().resume.take()) {
            (false, Some(mut kept)) => {
                // A tab that came back from its holder is closed by now (it would be open else):
                // it stays only as a place, so that the offer never opens it as a new tab.
                for tab in kept.projects.iter_mut().flat_map(|project| project.tabs.iter_mut()) {
                    if tab.taken.take().is_some() {
                        tab.gone = true;
                    }
                }
                Record { v: 1, at: kept.at, projects: kept.projects }
            }
            (false, None) if projects.is_empty() => {
                let _ = fs::remove_file(&file);
                return;
            }
            _ => Record { v: 1, at: now_ms(), projects },
        };

        if let Ok(json) = serde_json::to_string(&record) {
            let _ = write_private(&file, &json);
        }
    }

    /// At start: reads the last quit's record, once. `restored`: a restart for an update already
    /// put back what was open, so the record is only dropped. Only listed projects whose folder
    /// is still there take part, only commands the project still has that keep running and don't
    /// ask first, and only a session id reaches Claude's command line.
    pub fn resume_start(self: &Arc<Self>, restored: bool) {
        let file = self.resume_file();
        let Ok(raw) = fs::read(&file) else {
            return;
        };
        // Gone before anything starts: a start that fails here is never tried again.
        let _ = fs::remove_file(&file);

        let (mode, settings) = {
            let inner = self.lock();
            (inner.settings.resume.clone(), inner.settings.clone())
        };
        if restored {
            return;
        }
        let Ok(mut record) = serde_json::from_slice::<Record>(&raw) else {
            return;
        };
        if record.v != 1 {
            return;
        }
        // The tabs that ran on in their holders came back already (`Core::reattach_holders`);
        // one whose holder is gone (a logout, a restart of the Mac) is put back as any other.
        for project in &mut record.projects {
            for tab in &mut project.tabs {
                let Some(held) = tab.held.clone() else {
                    continue;
                };
                match self.holds.found(&held.id) {
                    Some(super::hold::Found::Tab(id)) => {
                        tab.taken = Some(id);
                        tab.held = None;
                    }
                    Some(super::hold::Found::Elsewhere) => tab.away = true,
                    // Its shell ended while Pitwall was closed: it keeps its place, never opened.
                    Some(super::hold::Found::Ended) => {
                        tab.held = None;
                        tab.gone = true;
                    }
                    None => {
                        tab.held = None;
                        tab.session = held.session;
                    }
                }
            }
        }
        // The projects folder's tabs come back too (`root.rs`). Only listed projects whose folder
        // is still there take part, and only a session id reaches an agent's command line.
        let listed: Vec<String> = self.terminal_places();
        record.projects.retain(|project| listed.iter().any(|known| same_path(known, &project.path)) && Path::new(&project.path).is_dir());
        for project in &mut record.projects {
            let known = settings.project(&project.path).commands;
            project.commands.retain(|id| known.iter().any(|command| &command.id == id && command.keep_running && !command.confirm));
            for tab in &mut project.tabs {
                tab.session = tab.session.take().filter(|id| is_session_id(id));
                tab.kind = tab.kind.take().filter(|kind| kind == super::chat::CHAT && tab.session.is_some());
                tab.name = tab.name.take().map(|name| name.trim().chars().take(TAB_NAME_MAX).collect::<String>()).filter(|name| !name.is_empty());
            }
        }
        // The chats the quit let run on with the agents come back at once, as the holders' tabs
        // did; one that can't (its session runs elsewhere by now) stays away, never offered.
        for project in &mut record.projects {
            for tab in project.tabs.iter_mut().filter(|tab| tab.cut && tab.offered()) {
                match tab.kind.is_some().then(|| self.put_back_tab(&project.path, tab)).flatten() {
                    Some(id) => tab.taken = Some(id),
                    None => tab.gone = true,
                }
            }
        }

        // A project whose tabs all ran on is laid out as it was at once, whatever is asked.
        let mut laid = false;
        for project in &mut record.projects {
            if !project.tabs.is_empty() && project.tabs.iter().all(|tab| !tab.offered()) {
                if let Some(saved) = project.layout.take() {
                    let tabs = &project.tabs;
                    laid |= self.lay_terminals(&project.path, saved, |at| tabs.get(at).and_then(|tab| tab.taken));
                }
            }
        }
        if laid {
            self.notify();
        }
        if mode == "never" {
            return;
        }

        let projects = record.projects;
        let elevated = projects.iter().map(|project| project.elevated).sum();
        let projects: Vec<OpenProject> = projects.into_iter().filter(|project| project.server || !project.commands.is_empty() || project.tabs.iter().any(OpenTab::offered)).collect();
        if projects.is_empty() {
            // Nothing else to put back: the panel only says what wasn't.
            if elevated > 0 {
                self.lock().admin_not_restored = elevated;
                self.notify();
            }
            return;
        }

        let kept = Kept { at: record.at, projects, elevated };
        if mode == "always" {
            self.put_back(kept);
        } else {
            self.lock().resume = Some(kept);
            self.notify();
        }
    }

    /// The user's answer: put it back. `always`: from now on without asking.
    pub fn resume_restore(self: &Arc<Self>, always: bool) {
        let (kept, noted) = {
            let mut inner = self.lock();
            let kept = inner.resume.take();
            let noted = always && inner.settings.resume != "always";
            if noted {
                inner.settings.resume = "always".into();
            }
            (kept, noted)
        };

        if noted {
            self.save_settings();
        }
        if let Some(kept) = kept {
            self.put_back(kept);
        }
        self.notify();
    }

    /// The user's answer: start empty.
    pub fn resume_dismiss(&self) {
        self.lock().resume = None;
        self.notify();
    }

    /// What a tab comes back as: its agent's session going on, or a shell. None for a session
    /// that isn't known to have ended: a running session is never opened a second time
    /// (`reveal.rs`), so its tab stays away; so does an agent's session while that agent is off.
    /// What can't be told is each agent's own rule (`AgentCore::comes_back`).
    fn launch_of(&self, tab: &OpenTab) -> Option<Launch> {
        let Some(session) = &tab.session else {
            return Some(Launch::Shell { shell: tab.shell, elevated: false });
        };
        let session = session.clone();
        let agent = tab.agent.known()?;
        if !self.agent_on(agent) {
            return None;
        }
        agent.module().comes_back(self, &session).then(|| Launch::resume(agent, session, tab.read_only))
    }

    /// One tab of the record opened again in `path`: a chat as a chat on its session, any other
    /// as its terminal; pinned as it was. None when it doesn't open (`launch_of`).
    fn put_back_tab(self: &Arc<Self>, path: &str, tab: &OpenTab) -> Option<u64> {
        let launch = self.launch_of(tab)?;
        let account = self.account_back_for(&launch, tab.account.as_deref());
        let chat = tab.kind.as_deref() == Some(super::chat::CHAT);
        let open = || match (&launch, chat) {
            (Launch::Resume { .. }, true) => self.chat_back(path, &launch, tab.name.clone(), tab.name.is_some(), &account, tab.stood.as_ref(), tab.asleep),
            _ => self.open_terminal_with(path, &launch, tab.name.clone(), tab.name.is_some(), None, false, Some(&account)),
        };
        let id = match &launch {
            // Once, whoever opens it first: a click in the terminals' history may have opened it
            // since the start, before its agent lists its process.
            Launch::Resume { session, .. } => match self.open_once(session, open) {
                Opened::New(view) => {
                    self.board_resumed(session, view.id);
                    Some(view.id)
                }
                Opened::Held(_) | Opened::Opening | Opened::Failed(_) => None,
            },
            _ => open().ok().map(|view| view.id),
        };
        if let Some(id) = id.filter(|_| tab.pinned) {
            self.pin_terminal(id, true);
        }
        id
    }

    /// A tab Delta's card closed, opened again in `path` as the user's undo asks
    /// (`assistant/undo.rs`): its session going on in a new tab as a record puts one back
    /// (`put_back_tab`), a chat as a chat, as it stood, with the name the user gave it and the
    /// account it ran with. None when its agent is off, its session runs elsewhere or it doesn't open.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn reopen_closed(self: &Arc<Self>, path: &str, agent: Agent, session: &str, chat: bool, name: Option<String>, account: Option<String>, read_only: bool, stood: Option<ChatStood>) -> Option<u64> {
        let tab = OpenTab { name, session: Some(session.to_string()), agent: agent.into(), account, kind: chat.then(|| super::chat::CHAT.to_string()), read_only, stood, ..OpenTab::default() };
        self.put_back_tab(path, &tab)
    }

    fn put_back(self: &Arc<Self>, kept: Kept) {
        let mut laid = false;
        for project in &kept.projects {
            // The terminal each of the record's tabs came back as; none for one that stayed away.
            let mut opened: Vec<Option<u64>> = Vec::new();
            for tab in &project.tabs {
                // Back from its holder, or another Pitwall's: never opened a second time.
                if !tab.offered() {
                    opened.push(tab.taken);
                    continue;
                }
                opened.push(self.put_back_tab(&project.path, tab));
            }
            if let Some(saved) = project.layout.clone() {
                laid |= self.lay_terminals(&project.path, saved, |at| opened.get(at).copied().flatten());
            }
        }
        // What wasn't put back, the panel says once.
        if kept.elevated > 0 {
            self.lock().admin_not_restored = kept.elevated;
        }
        if laid || kept.elevated > 0 {
            self.notify();
        }

        // Off the caller's thread: a start resolves the project and waits for a free port. A
        // server a window runs by now, or would run, is that window's.
        let core = Arc::clone(self);
        thread::spawn(move || {
            for project in &kept.projects {
                if project.server {
                    core.start_quietly(&project.path, Origin::Restore);
                }
                for id in &project.commands {
                    core.run_command(&project.path, id);
                }
            }
        });
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::super::reveal::Liveness;
    use super::*;

    fn core_in(tmp: &Path) -> Arc<Core> {
        Core::new(
            CoreConfig {
                registry_dir: tmp.join("registry"),
                claude_dir: tmp.join("claude").join("projects"),
                codex_home: tmp.join("codex"),
                antigravity_home: tmp.join("antigravity"),
                settings_file: tmp.join("config").join("settings.json"),
                claude_settings: tmp.join("claude").join("settings.json"),
                legacy_registries: Vec::new(),
                title: "Pitwall".into(),
            },
            Arc::new(|_| {}),
        )
    }

    /// The record is a file anyone running as the user can write, and it opens shells: nothing
    /// comes back before the user says so, a folder that isn't a listed project gets no shell
    /// from it, what isn't a session id never reaches Claude's command line (the tab comes back
    /// as a plain shell), and the record is used once.
    #[test]
    fn nothing_comes_back_unasked_and_only_listed_projects_do() {
        let tmp = tempfile::tempdir().unwrap();
        let listed = tmp.path().join("paddock");
        let unlisted = tmp.path().join("elsewhere");
        fs::create_dir_all(&listed).unwrap();
        fs::create_dir_all(&unlisted).unwrap();
        let (listed, unlisted) = (listed.to_string_lossy().into_owned(), unlisted.to_string_lossy().into_owned());

        let core = core_in(tmp.path());
        core.add_project(&listed).unwrap();

        let tab = |session: Option<&str>| OpenTab { session: session.map(str::to_string), ..OpenTab::default() };
        let record = Record {
            v: 1,
            at: now_ms(),
            projects: vec![
                OpenProject { path: unlisted.clone(), tabs: vec![tab(None)], ..OpenProject::default() },
                OpenProject { path: listed.clone(), commands: vec!["gone".into()], tabs: vec![tab(Some("x; touch pwned"))], ..OpenProject::default() },
            ],
        };
        write_private(&core.resume_file(), &serde_json::to_string(&record).unwrap()).unwrap();

        core.resume_start(false);
        assert!(!core.resume_file().exists(), "read once");
        assert!(core.lock().terminal_list.is_empty(), "nothing opens before the answer");
        let offered = core.snapshot().resume.expect("an offer");
        assert_eq!(offered.projects.iter().map(|project| (project.path.as_str(), project.terminals, project.commands.len())).collect::<Vec<_>>(), vec![(listed.as_str(), 1, 0)]);

        core.resume_restore(false);
        let tabs = core.lock().terminal_list.clone();
        assert_eq!(tabs.iter().map(|tab| (tab.path.as_str(), tab.kind.as_str())).collect::<Vec<_>>(), vec![(listed.as_str(), "shell")]);
        assert_eq!(core.snapshot().resume, None);

        core.resume_start(false);
        assert_eq!(core.lock().terminal_list.len(), 1, "no second time");

        core.dispose();
    }

    /// Putting back what was open is no yes to a command marked "ask first": a worker the user
    /// said yes to before the quit, which a record written by an older version or by hand names,
    /// is neither offered nor run; one that doesn't ask first comes back.
    #[test]
    fn a_command_marked_ask_first_never_comes_back_by_itself() {
        use crate::settings::{CustomCommand, ProjectSettings};

        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path().join("paddock");
        fs::create_dir_all(&project).unwrap();
        let project = project.to_string_lossy().into_owned();
        let (worked, watched) = (tmp.path().join("worked"), tmp.path().join("watched"));

        let core = core_in(tmp.path());
        core.add_project(&project).unwrap();
        let command = |id: &str, line: String, confirm: bool| CustomCommand { id: id.into(), name: id.into(), command: line, keep_running: true, confirm, with_server: false };
        let commands = vec![command("worker", format!("touch '{}'; sleep 30", worked.display()), false), command("watch", format!("touch '{}'; sleep 30", watched.display()), true)];
        core.set_project_settings(&project, ProjectSettings { commands, ..Default::default() });

        let open = OpenProject { path: project.clone(), commands: vec!["worker".into(), "watch".into()], ..OpenProject::default() };
        let record = Record { v: 1, at: now_ms(), projects: vec![open] };
        write_private(&core.resume_file(), &serde_json::to_string(&record).unwrap()).unwrap();

        core.resume_start(false);
        let offered = core.snapshot().resume.expect("an offer");
        assert_eq!(offered.projects.iter().map(|project| project.commands.clone()).collect::<Vec<_>>(), vec![vec!["worker".to_string()]]);
        core.resume_restore(false);

        let until = Instant::now() + Duration::from_secs(15);
        while !worked.exists() && Instant::now() < until {
            thread::sleep(Duration::from_millis(100));
        }
        assert!(worked.exists(), "the worker came back");
        thread::sleep(Duration::from_millis(500));
        assert!(!watched.exists(), "an ask-first worker came back unasked");

        core.dispose();
    }

    /// The panel's panes are written down with the tabs at a quit, by the tabs' places, and come
    /// back with them, holding the terminals they came back as; a record written before panes
    /// were puts its tabs back all the same.
    #[test]
    fn the_panes_come_back_with_their_tabs() {
        use super::super::layout::{PaneNode, SplitDir, TerminalLayout};

        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path().join("paddock");
        fs::create_dir_all(&project).unwrap();
        let project = project.to_string_lossy().into_owned();
        let core = core_in(tmp.path());
        core.add_project(&project).unwrap();

        let open = || core.open_terminal_as(&project, &Launch::Shell { shell: None, elevated: false }, None, false, None, false).unwrap().id;
        let (first, second) = (open(), open());
        let pane = |terminal| PaneNode::Pane { terminal: Some(terminal) };
        let side_by_side = |left, right| PaneNode::Split { dir: SplitDir::Row, sizes: vec![0.25, 0.75], kids: vec![pane(left), pane(right)] };
        core.set_terminal_layout(&project, Some(TerminalLayout { tree: side_by_side(second, first), focus: Some(first), zoom: None, rev: 0 }));
        core.save_last_session();
        // Claude's and shell tabs are written as before Codex: a record an older app reads the same.
        assert!(!fs::read_to_string(core.resume_file()).unwrap().contains("agent"));
        core.close_terminal(first);
        core.close_terminal(second);

        core.resume_start(false);
        core.resume_restore(false);
        let tabs: Vec<u64> = core.lock().terminal_list.iter().map(|tab| tab.id).collect();
        assert_eq!(tabs.len(), 2);
        let layout = core.snapshot().projects.into_iter().find(|listed| listed.path == project).and_then(|listed| listed.layout).expect("laid out again");
        assert_eq!((layout.tree, layout.focus), (side_by_side(tabs[1], tabs[0]), Some(tabs[0])));
        assert!(layout.rev > 0, "the UI takes it over its own");
        for id in tabs {
            core.close_terminal(id);
        }

        // A record of a version that wrote no panes.
        let old = format!(r#"{{"v":1,"at":{},"projects":[{{"path":{},"server":false,"commands":[],"tabs":[{{}}]}}]}}"#, now_ms(), serde_json::to_string(&project).unwrap());
        write_private(&core.resume_file(), &old).unwrap();
        core.resume_start(false);
        core.resume_restore(false);
        assert_eq!(core.lock().terminal_list.len(), 1);

        core.dispose();
    }

    /// A pinned tab comes back pinned, by the quit's record and by an update's. Both are read once
    /// and deleted before anything opens, so a record that didn't read would lose every tab: one
    /// written before pins (no `pinned` in it) puts its tabs back all the same, none pinned.
    #[test]
    fn a_pinned_tab_comes_back_pinned_and_an_older_record_still_reads() {
        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path().join("paddock");
        fs::create_dir_all(&project).unwrap();
        let project = project.to_string_lossy().into_owned();
        let core = core_in(tmp.path());
        core.add_project(&project).unwrap();
        let update_file = core.cfg.settings_file.with_file_name("restore.json");

        let open = || core.open_terminal_as(&project, &Launch::Shell { shell: None, elevated: false }, None, false, None, false).unwrap().id;
        open();
        let pinned = open();
        core.pin_terminal(pinned, true);
        core.save_last_session();
        core.save_restore("9.9.9", false).unwrap();
        let written = format!("{} {}", fs::read_to_string(core.resume_file()).unwrap(), fs::read_to_string(&update_file).unwrap());

        // What is open now, by its pins, each tab closed after.
        let pins = || -> Vec<bool> {
            let views = core.lock().terminal_list.clone();
            for view in &views {
                core.close_terminal(view.id);
            }
            views.iter().map(|view| view.pinned).collect()
        };
        pins();
        core.resume_start(false);
        core.resume_restore(false);
        let resumed = pins();
        core.restore();
        let restored = pins();

        // The same records as a version before pins wrote them.
        let quit = format!(r#"{{"v":1,"at":{},"projects":[{{"path":{},"server":false,"commands":[],"tabs":[{{}},{{"name":"logs"}}]}}]}}"#, now_ms(), serde_json::to_string(&project).unwrap());
        write_private(&core.resume_file(), &quit).unwrap();
        core.resume_start(false);
        core.resume_restore(false);
        let resumed_old = pins();
        let tab = serde_json::json!({ "path": project, "name": "zsh", "session": null, "cut": false, "cols": 80, "rows": 24, "scrollback": "" });
        let update = serde_json::json!({ "v": 1, "at": now_ms(), "version": "9.9.9", "window": false, "servers": [], "commands": [], "tabs": [tab.clone(), tab] });
        write_private(&update_file, &update.to_string()).unwrap();
        let restored_old = core.restore().map(|restored| restored.terminals);
        let pins_old = pins();
        core.dispose();

        assert_eq!(written.matches(r#""pinned":true"#).count(), 2, "once in each record, for the pinned tab: {written}");
        assert!(!written.contains(r#""pinned":false"#), "an unpinned tab writes nothing of it: {written}");
        assert_eq!(resumed, [false, true], "put back by the quit's record");
        assert_eq!(restored, [false, true], "put back by the update's record");
        assert_eq!(resumed_old, [false, false], "an older quit's record");
        assert_eq!((restored_old, pins_old), (Some(2), vec![false, false]), "an older update's record");
    }

    /// An administrator's shell (Windows) opens only when the user picks it, Windows asking for
    /// its permission first: neither the quit's record nor an update's holds one, and a record
    /// that says a tab was one (written by hand, or by another version) puts it back as an
    /// ordinary shell.
    #[test]
    fn an_administrators_tab_is_put_back_by_no_record() {
        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path().join("paddock");
        fs::create_dir_all(&project).unwrap();
        let project = project.to_string_lossy().into_owned();
        let core = core_in(tmp.path());
        core.add_project(&project).unwrap();

        let open = || core.open_terminal_as(&project, &Launch::Shell { shell: None, elevated: false }, None, false, None, false).unwrap().id;
        let (plain, admin) = (open(), open());
        core.mark_elevated(admin);
        core.save_last_session();
        core.save_restore("9.9.9", false).unwrap();
        core.close_terminal(plain);
        core.close_terminal(admin);

        let read = |file: &Path| -> serde_json::Value { serde_json::from_slice(&fs::read(file).unwrap()).unwrap() };
        let update_file = core.cfg.settings_file.with_file_name("restore.json");
        let (mut quit, mut update) = (read(&core.resume_file()), read(&update_file));
        let held = (quit["projects"][0]["tabs"].as_array().map(Vec::len), update["tabs"].as_array().map(Vec::len));
        let written = format!("{quit} {update}");

        // Each record made to say its tab was an administrator's.
        quit["projects"][0]["tabs"][0]["elevated"] = true.into();
        update["tabs"][0]["elevated"] = true.into();
        write_private(&core.resume_file(), &quit.to_string()).unwrap();
        core.resume_start(false);
        core.resume_restore(false);
        let resumed = core.lock().terminal_list.clone();
        for view in &resumed {
            core.close_terminal(view.id);
        }
        write_private(&update_file, &update.to_string()).unwrap();
        core.restore();
        let restored = core.lock().terminal_list.clone();
        for view in &restored {
            core.close_terminal(view.id);
        }
        core.dispose();

        assert_eq!(held, (Some(1), Some(1)), "the records hold the ordinary tab alone: {written}");
        assert_eq!(resumed.iter().map(|view| view.elevated).collect::<Vec<_>>(), [false], "put back by the quit's record");
        assert_eq!(restored.iter().map(|view| view.elevated).collect::<Vec<_>>(), [false], "put back by the update's record");
    }

    /// A lap's tab (`apart`: its run's agent, or its session opened again for the run's dialog)
    /// is the laps' own layer: no snapshot has it among its project's tabs, the panel never
    /// brings it up, and neither the quit's record nor an update's holds it, so it never comes
    /// back by itself as an ordinary tab of the panel, its session running a second time.
    #[test]
    fn a_laps_tab_is_in_no_snapshot_and_no_record() {
        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path().join("paddock");
        fs::create_dir_all(&project).unwrap();
        let project = project.to_string_lossy().into_owned();
        let core = core_in(tmp.path());
        core.add_project(&project).unwrap();

        let shell = Launch::Shell { shell: None, elevated: false };
        let plain = core.open_terminal_as(&project, &shell, None, false, None, false).unwrap().id;
        let lap = core.open_terminal_apart(&project, &shell, "nightly lap".into(), None, None).unwrap().id;
        let shown: Vec<u64> = core.snapshot().projects.iter().flat_map(|project| project.terminals.iter().map(|tab| tab.id)).collect();
        let revealed = core.reveal_terminal(project.clone(), lap);
        core.save_last_session();
        core.save_restore("9.9.9", false).unwrap();
        core.close_terminal(plain);
        core.close_terminal(lap);
        core.dispose();

        let read = |file: &Path| -> serde_json::Value { serde_json::from_slice(&fs::read(file).unwrap()).unwrap() };
        let (quit, update) = (read(&core.resume_file()), read(&core.cfg.settings_file.with_file_name("restore.json")));
        let written = format!("{quit} {update}");
        assert_eq!(shown, [plain], "the snapshot has the ordinary tab alone");
        assert!(!revealed, "the panel never brings it up");
        assert_eq!((quit["projects"][0]["tabs"].as_array().map(Vec::len), update["tabs"].as_array().map(Vec::len)), (Some(1), Some(1)), "{written}");
        assert!(!written.contains("nightly lap"), "the records hold the ordinary tab alone: {written}");
    }

    /// A process that passes for Claude Code's (`claude` in its command line), gone with the
    /// test however that ends.
    struct Sleeper(std::process::Child);

    impl Drop for Sleeper {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }

    /// Two processes on one session write one log, and nothing shows it. A tab's session comes
    /// back only once Claude Code's own list says no process runs it: while one does (the user
    /// went on with it in another terminal since the quit), the tab stays away.
    #[test]
    fn a_session_that_runs_is_not_opened_a_second_time() {
        let tmp = tempfile::tempdir().unwrap();
        let claude = tmp.path().join("claude");
        let core = core_in(tmp.path());
        let id = "9bb85e86-f618-4861-9858-03ec8fc36c28";
        let tab = OpenTab { session: Some(id.into()), ..OpenTab::default() };

        // Its log, written a moment ago, and Claude Code's file of the process that runs it.
        let log = claude.join("projects").join("-paddock").join(format!("{id}.jsonl"));
        fs::create_dir_all(log.parent().unwrap()).unwrap();
        fs::write(&log, "{}\n").unwrap();
        let sleeper = Sleeper(std::process::Command::new("sh").args(["-c", "read line", "claude"]).stdin(std::process::Stdio::piped()).spawn().unwrap());
        let pid = sleeper.0.id();
        assert!(crate::process::seen_with(pid, "claude"), "the stand-in shows as Claude Code's process");
        fs::create_dir_all(claude.join("sessions")).unwrap();
        fs::write(claude.join("sessions").join(format!("{pid}.json")), serde_json::json!({ "pid": pid, "sessionId": id }).to_string()).unwrap();

        assert_eq!(core.launch_of(&tab), None);

        // That process gone, the same tab comes back with its session; a shell tab always does.
        drop(sleeper);
        assert_eq!(core.launch_of(&tab), Some(Launch::resume(Agent::Claude, id.into(), false)));
        assert_eq!(core.launch_of(&OpenTab::default()), Some(Launch::Shell { shell: None, elevated: false }));

        // A Codex tab's session while Codex is off (no home of it here): nothing of Codex is read
        // for it, and the tab stays away rather than start Claude or Codex on that id.
        let codex = OpenTab { session: Some(id.into()), agent: Agent::Codex.into(), ..OpenTab::default() };
        assert_eq!(core.launch_of(&codex), None);

        // A newer Pitwall's agent's session: no tab opens for it, and the record keeps its word.
        let theirs: OpenTab = serde_json::from_value(serde_json::json!({ "session": id, "agent": "opencode" })).unwrap();
        assert_eq!((core.launch_of(&theirs), &serde_json::to_value(&theirs).unwrap()["agent"]), (None, &serde_json::json!("opencode")));
    }

    /// Codex lets one process at a time write a thread, Claude Code two. So a session that can't be
    /// told to have ended (Claude Code lists no running sessions; a `codex` nobody tied may hold it)
    /// comes back for Codex alone, in a new tab, with the account whose home has its rollout, and a
    /// lap's and a phone's tab ask the same rule; Claude's stays away from each of them.
    #[cfg(unix)]
    #[test]
    fn what_cant_be_told_to_have_ended_comes_back_for_codex_alone() {
        use crate::codex::tests::{write_rollouts, CLI, CLI_ID};
        use std::os::unix::process::CommandExt;
        let tmp = tempfile::tempdir().unwrap();
        let id = "9bb85e86-f618-4861-9858-03ec8fc36c28";
        let project = tmp.path().join("claude").join("projects").join(crate::claude::encode_project_path("/paddock"));
        fs::create_dir_all(&project).unwrap();
        fs::write(project.join(format!("{id}.jsonl")), "{}\n").unwrap();
        write_rollouts(&tmp.path().join("codex"), &[(CLI_ID, CLI)]);

        let core = core_in(tmp.path());
        core.look_for_agents();
        core.follow_agents();
        let _elsewhere = Sleeper(std::process::Command::new("/bin/sleep").arg0("codex").arg("30").spawn().unwrap());

        let main = Some(crate::accounts::MAIN.to_string());
        let cases = [
            (Agent::Claude, id, None, (Liveness::Unknown, None, false), None),
            (Agent::Codex, CLI_ID, Some(Launch::resume(Agent::Codex, CLI_ID.into(), false)), (Liveness::Ended, main.clone(), false), main),
        ];
        for (agent, session, launch, phone, lap) in cases {
            let liveness = core.liveness_of(agent, session);
            assert_eq!(liveness, Liveness::Unknown, "{agent:?}");
            assert_eq!(core.launch_of(&OpenTab { session: Some(session.into()), agent: agent.into(), ..OpenTab::default() }), launch, "{agent:?}");
            assert_eq!(agent.module().opens_for_phone(&core, "/paddock", session), Ok(phone), "{agent:?}");
            assert_eq!(agent.module().opens_for_lap(&core, session, &liveness, None).ok(), lap, "{agent:?}");
        }

        // One a card started read-only is opened from a phone read-only too.
        let card = serde_json::json!({ "id": "1", "path": "/paddock", "title": "Card", "column": "done", "createdAt": 1, "movedAt": 1, "session": CLI_ID, "start": { "agent": "codex", "codex": { "mode": "readOnly" } } });
        core.board().cards.push(serde_json::from_value(card).unwrap());
        assert!(core.codex_mode_of(CLI_ID).read_only());
        assert!(Agent::Codex.module().opens_for_phone(&core, "/paddock", CLI_ID).unwrap().2);
        // So is the tab of it that Delta closed and Undo opens again.
        assert!(Agent::Codex.module().writes_nothing(&core, 1, CLI_ID));

        // Each is looked for in its own agent's files, and Claude's is told once its list is there.
        for (agent, session) in [(Agent::Claude, id), (Agent::Codex, CLI_ID)] {
            let log = core.log_of(agent, session).unwrap_or_default();
            assert!(log.to_string_lossy().contains(session), "{agent:?}");
        }
        // What Claude's files say of an id tells nothing of a Codex session's.
        fs::create_dir_all(tmp.path().join("claude").join("sessions")).unwrap();
        fs::write(project.join(format!("{CLI_ID}.jsonl")), "{}\n").unwrap();
        assert_eq!(core.liveness_of(Agent::Claude, id), Liveness::Stopped);
        assert_eq!(core.liveness_of(Agent::Codex, CLI_ID), Liveness::Unknown);
    }

    /// Two processes on one session write one log. A session opened again in a tab, where
    /// Claude runs before Claude Code lists it, is neither put back by the last quit's record
    /// nor by an update's; a click on it shows that tab, and a card that goes on with it follows
    /// it there: every opening of a session takes the same claim (`open_once`), in whatever
    /// order they come.
    #[test]
    fn a_session_opened_again_is_put_back_by_no_record() {
        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path().join("paddock");
        fs::create_dir_all(&project).unwrap();
        let project = project.to_string_lossy().into_owned();
        let core = core_in(tmp.path());
        core.add_project(&project).unwrap();
        let id = "9bb85e86-f618-4861-9858-03ec8fc36c28";

        // Its log, quiet for a while, and Claude Code's list of running sessions without it: it
        // has ended.
        let claude = tmp.path().join("claude");
        let log = claude.join("projects").join(crate::claude::encode_project_path(&project)).join(format!("{id}.jsonl"));
        fs::create_dir_all(log.parent().unwrap()).unwrap();
        fs::write(&log, "{}\n").unwrap();
        let quiet = std::time::SystemTime::now() - Duration::from_millis(crate::claude::WORKING_WINDOW_MS * 2);
        fs::File::options().write(true).open(&log).unwrap().set_modified(quiet).unwrap();
        fs::create_dir_all(claude.join("sessions")).unwrap();
        assert_eq!(core.liveness(id), Liveness::Ended);
        // A card that held it.
        let card = core.board_add(&project, "Card", "", &[]).unwrap().id;
        core.board_link(&card, id).unwrap();

        // Opened again: a shell stands in for `claude --resume`, with a process under it that
        // passes for Claude Code's (`claude` in its command line).
        let Opened::New(TerminalView { id: tab, .. }) = core.open_once(id, || core.open_terminal_as(&project, &Launch::Shell { shell: None, elevated: false }, None, false, None, false)) else {
            panic!("not opened");
        };
        let started = process::wait_until(Duration::from_secs(15), || !core.terminal_buffer(tab).data.is_empty());
        core.write_terminal(tab, "sh -c 'sleep 30; true' claude\r");
        thread::sleep(super::super::terminal::STARTING);
        let held = started && process::wait_until(Duration::from_secs(15), || core.agent_may_run_in(tab));

        let (mut tabs, mut restored, mut clicked, mut given, mut followed) = (Vec::new(), None, None, None, None);
        if held {
            let record = Record { v: 1, at: now_ms(), projects: vec![OpenProject { path: project.clone(), tabs: vec![OpenTab { session: Some(id.into()), ..OpenTab::default() }], ..OpenProject::default() }] };
            write_private(&core.resume_file(), &serde_json::to_string(&record).unwrap()).unwrap();
            core.resume_start(false);
            core.resume_restore(false);
            tabs.push(core.lock().terminal_list.len());

            let update = serde_json::json!({
                "v": 1, "at": now_ms(), "version": "9.9.9", "window": false, "servers": [], "commands": [],
                "tabs": [{ "path": project, "name": "claude", "session": id, "cut": false, "cols": 80, "rows": 24, "scrollback": "" }],
            });
            write_private(&core.cfg.settings_file.with_file_name("restore.json"), &update.to_string()).unwrap();
            restored = core.restore();
            tabs.push(core.lock().terminal_list.len());

            clicked = Some(core.resume_claude(&project, id));
            tabs.push(core.lock().terminal_list.len());

            given = Some(core.board_give(&card, Give::Continue, None).map(|view| view.map(|view| view.id)));
            followed = core.board_state().into_iter().find(|held| held.id == card).and_then(|held| held.terminal);
            tabs.push(core.lock().terminal_list.len());
        }

        // Every tab goes before anything is asserted: one opened a second time runs Claude.
        let open: Vec<u64> = core.lock().terminal_list.iter().map(|view| view.id).collect();
        for view in open {
            core.close_terminal(view);
        }
        core.dispose();
        assert!(held, "Claude's stand-in never showed in its tab");
        assert_eq!(restored.map(|restored| restored.sessions.len()), Some(0), "the update's record");
        assert_eq!(clicked, Some(Resumed::Opened));
        assert_eq!(given, Some(Ok(Some(tab))), "the card goes on in the tab that runs its session");
        assert_eq!(followed, Some(tab), "the card follows that tab");
        assert_eq!(tabs, [1, 1, 1, 1], "opened a second time: by the quit's record, the update's, a click, a card");
    }
}
