//! What a chat asks of Claude (`ChatAgent`): Claude Code's own CLI, whose frames the core speaks, its
//! sessions' logs, where their earlier turns are read, and the sessions of its chats that sleep, stood
//! for among the running ones.

use std::process::Command;

use super::super::agents::agent_on;
use super::super::sessions::Running;
use super::*;
use crate::agent::claude::Claude;
use crate::chat::Setup;
use crate::settings::ChatSettings;

impl ChatAgent for Claude {
    fn program(&self) -> Option<PathBuf> {
        chat_program()
    }

    fn opens_here(&self, chat: &ChatSettings) -> bool {
        chat.opens_chat()
    }

    fn own(&self, open: ChatOpen) -> ChatOpen {
        ChatOpen { codex: None, ..open }
    }

    /// With neither a model nor a mode named, as any new chat of the project.
    fn asked(&self, _own: Start, model: Option<&str>, mode: Option<&str>) -> Result<ChatOpen, String> {
        let model = match model.map(|model| Model::parse(model).ok_or(model)) {
            Some(Err(_)) => return Err("A chat's `model` is one of: fable, opus, sonnet, haiku.".into()),
            other => other.and_then(Result::ok),
        };
        let mode = match mode.map(|mode| ChatMode::parse(mode).filter(|mode| mode.at_start()).ok_or(mode)) {
            Some(Err(_)) => return Err("A chat's `mode` is one of: normal, plan, acceptEdits, auto.".into()),
            other => other.and_then(Result::ok),
        };
        let start = (model.is_some() || mode.is_some()).then(|| ChatStart { model, mode: mode.unwrap_or_default(), effort: None });
        Ok(ChatOpen { start, exact: mode.is_some(), ..ChatOpen::default() })
    }

    /// Its accounts share one folder of logs, but for one that keeps its sessions apart: Delta's is
    /// looked for under the account it runs with.
    fn written(&self, core: &Core, account: Option<&str>, path: &str, session: &str, pilot: bool) -> Option<(PathBuf, u64)> {
        if pilot {
            core.assistant_claude_log(account, path, session)
        } else {
            core.session_log(session)
        }
    }

    fn runs(&self, core: &Core, session: &str, modified: Option<u64>) -> Liveness {
        core.liveness_with(session, || modified)
    }

    fn past(&self, log: &Path, at: Option<&str>) -> history::Past {
        history::read(log, at)
    }

    fn pictures(&self, log: &Path, uuids: &[String], most: usize) -> HashMap<String, Vec<wire::OutImage>> {
        history::pictures(log, uuids, most)
    }

    /// Read again from the session's log where the first read found them (`history::Older`).
    fn older(&self, _core: &Arc<Core>, tab: &Arc<ChatTab>, cursor: &Value) -> Result<ChatOlder, String> {
        let before = cursor.as_u64().and_then(|before| usize::try_from(before).ok()).ok_or_else(refused)?;
        let page = tab.older.get().ok_or_else(refused)?.page(before).ok_or_else(|| t!("chatCore.error.noLog"))?;
        let older = (page.before > 0).then(|| json!({ "cursor": page.before, "turns": page.turns }));
        Ok(ChatOlder { frames: page.frames, older })
    }

    fn command(&self, core: &Core, tab: &ChatTab, session: &ChatSession, told: &Told) -> Result<(Command, Option<Setup>), String> {
        let mut args = chat_args(tab.start, session, told.suggestions, told.hook_rows, tab.worktree.as_deref()).ok_or_else(refused)?;
        if tab.pilot {
            args.extend(core.assistant_args()?);
        }
        let spawn = cli::Spawn { program: tab.program.clone(), args, cwd: PathBuf::from(&tab.path), account: tab.account().map(|(_, dir)| dir), continue_interrupted: told.go_on };
        Ok((cli::command(&spawn), None))
    }

    fn takes_plugins(&self) -> bool {
        true
    }

    fn delta_on_phone(&self) -> bool {
        true
    }

    /// The CLI read them off its own answer: no request is made for them.
    fn fuel_heard(&self, frame: &Value, now: i64) -> Option<crate::usage::Heard> {
        crate::usage::heard_of(frame, now)
    }

    fn control(&self, control: &ChatControl, known: &Known, dry_runs: &HashSet<String>) -> Result<Value, String> {
        control::request_body(control, known, dry_runs)
    }

    fn mode_word(&self, mode: &str) -> Option<&'static str> {
        ChatMode::parse(mode).map(ChatMode::word)
    }

    fn takes_folders(&self) -> bool {
        true
    }

    fn stood(&self, tab: &ChatTab, shared: &Shared) -> ChatStood {
        let (model, effort) = switched(shared);
        ChatStood {
            // One put back whose process hasn't taken its mode yet still stands in it.
            mode: stood_mode(&shared.kept)
                .or_else(|| shared.info.as_ref().and_then(|info| info.permission_mode.clone()))
                .unwrap_or_else(|| tab.start.mode.word().to_string()),
            model: model.or_else(|| tab.start.model.map(|model| model.alias().to_string())),
            effort: effort.or_else(|| tab.start.effort.map(|effort| effort.word().to_string())),
        }
    }

    /// The mode is asked of the process too: its start has no word for `default`, under which the
    /// user's own Claude Code settings pick the mode, nor for `dontAsk`.
    fn stand(&self, made: &mut Made, stood: &ChatStood) {
        let mode = ChatMode::parse(&stood.mode).unwrap_or_default();
        made.start = ChatStart::of(stood.model.as_deref(), Some(mode.word()), stood.effort.as_deref());
        let model = stood.asked_model().filter(|_| made.start.model.is_none());
        made.kept = std::iter::once(ChatControl::SetMode { mode: mode.word().into() }).chain(model).collect();
    }

    fn stood_in_terminal(&self, stood: &ChatStood) -> Option<Start> {
        Some(terminal_start(stood.model.as_deref().and_then(Model::parse), ChatMode::parse(&stood.mode).unwrap_or_default()))
    }

    fn in_terminal(&self, tab: &ChatTab, _read_only: bool) -> Start {
        terminal_start(tab.start.model, tab.start.mode)
    }
}

/// A chat's model and mode as a terminal's start says them: a mode it has no word for (auto,
/// `dontAsk`) starts in Claude Code's own.
fn terminal_start(model: Option<Model>, mode: ChatMode) -> Start {
    let mode = match mode {
        ChatMode::Plan => Mode::Plan,
        ChatMode::AcceptEdits => Mode::AcceptEdits,
        _ => Mode::Normal,
    };
    Start { model, mode, ..Start::default() }
}

/// The `claude` a chat runs: the one on the terminal's `PATH`; in a test, the stand-in it set.
pub(in crate::core) fn chat_program() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(program) = tests::PROGRAM.with(|program| program.borrow().clone()) {
        return Some(program);
    }
    cli::program()
}

/// The mode Settings › Claude › Sohbet starts a chat in: `auto`, else Claude Code's own default.
/// Nothing but these two is ever read from the settings for it.
pub(super) fn chat_start_mode(word: &str) -> ChatMode {
    if word == "auto" {
        ChatMode::Auto
    } else {
        ChatMode::Default
    }
}

/// `start`, its mode the settings' where it names none (`default`: a project's or a card's
/// Normal, a start with no choice); a mode it names (plan, edits, auto) stays.
pub(super) fn with_mode(start: ChatStart, mode: ChatMode) -> ChatStart {
    if start.mode == ChatMode::Default {
        ChatStart { mode, ..start }
    } else {
        start
    }
}

impl Core {
    /// The sessions of the chats asleep, falling asleep or woken (`stood_for`), laid among the
    /// running ones as they were read: each stands as its process did, idle in its tab, unless
    /// Claude Code lists a process that runs it (the chat's own, or one elsewhere), which stands
    /// as read. So whatever asks whether a session runs (a card, the Sessions page, a click on it,
    /// an account's count) is told what it was told while the chat's process idled, at every
    /// moment: also while the process ends (its entry gone before its end is taken in) and while
    /// the next one starts (its entry not written yet).
    pub(in crate::core) fn chats_asleep(&self, running: &mut HashMap<String, Running>) {
        let tabs: Vec<Arc<ChatTab>> = self.chats_of(Agent::Claude);
        for tab in tabs {
            let shared = tab.lock();
            if !shared.stood_for() {
                continue;
            }
            let stand_in = resting_pid(tab.id);
            if let Some(listed) = running.get_mut(&shared.session) {
                // The tab's own process, listed as it is: the one it fell asleep from, still listed
                // as it ends, or, while it wakes, the one just started, listed before its number
                // was kept: a child of Pitwall itself (a chat's runs under its holder, on Pitwall's
                // threads), as no agent in a terminal is (it runs under the tab's shell).
                let own = Some(listed.pid) == shared.pid.filter(|_| shared.running)
                    || Some(listed.pid) == shared.slept_pid
                    || (shared.rest == Rest::Waking && !shared.running && listed.lineage.get(1) == Some(&std::process::id()));
                if own && !listed.lineage.contains(&stand_in) {
                    listed.lineage.push(stand_in);
                }
                continue;
            }
            let pid = shared.pid.filter(|_| shared.running).unwrap_or(stand_in);
            let lineage = if pid == stand_in { vec![pid] } else { vec![pid, stand_in] };
            running.entry(shared.session.clone()).or_insert_with(|| Running {
                pid,
                entrypoint: Some("sdk-cli".into()),
                cwd: Some(tab.path.clone()),
                started_at: None,
                status: Some("idle".into()),
                status_at: None,
                lineage,
                app: None,
            });
        }
    }

    /// The radio's skills for a Claude chat: the plugin they are in (`mcp::chat_plugin`, beside
    /// the settings), written as the radio's switches stand, while Claude's radio is on and some
    /// skill's tools are all switched on; else none.
    pub(super) fn chat_skills(&self) -> Option<PathBuf> {
        let on: Vec<String> = {
            let inner = self.lock();
            if !(inner.settings.radio.on && agent_on(&inner, Agent::Claude)) {
                return None;
            }
            crate::mcp::TOOLS.iter().filter(|tool| inner.settings.radio.allows(tool.name)).map(|tool| tool.name.to_string()).collect()
        };
        let root = self.cfg.settings_file.with_file_name(crate::mcp::CHAT_PLUGIN_DIR);
        match crate::mcp::chat_plugin(&root, &on) {
            Ok(any) => (any && root.is_absolute()).then_some(root),
            Err(error) => {
                eprintln!("[pitwall] chat skills: {error}");
                None
            }
        }
    }
}
