//! What a chat asks of Codex (`ChatAgent`): its app server behind a shim that speaks the CLI's frames
//! to the core (`crate::chat::codex`), its threads' rollouts, only whether they are there, and the mode
//! last picked in a Codex chat, which the next one starts in.

use std::process::Command;

use super::super::sessions::Running;
use super::*;
use crate::agent::codex::Codex;
use crate::chat::codex::{Opening, Pilot, Setup};
use crate::settings::ChatSettings;
use crate::start::CodexModel;

impl ChatAgent for Codex {
    fn program(&self) -> Option<PathBuf> {
        codex_program()
    }

    fn opens_here(&self, chat: &ChatSettings) -> bool {
        chat.opens_codex_chat()
    }

    fn own(&self, open: ChatOpen) -> ChatOpen {
        ChatOpen { start: None, worktree: false, ..open }
    }

    fn asked(&self, own: Start, model: Option<&str>, mode: Option<&str>) -> Result<ChatOpen, String> {
        let model = match model.map(|model| CodexModel::parse(model).ok_or(model)) {
            Some(Err(_)) => return Err("A Codex chat's `model` is one of: gpt-6.1-sol, gpt-6.1-terra, gpt-6-astra, gpt-6-luna.".into()),
            other => other.and_then(Result::ok),
        };
        let mode = match mode.map(|mode| CodexChatMode::parse(mode).ok_or(mode)) {
            Some(Err(_)) => return Err("A Codex chat's `mode` is one of: readOnly, default, auto, plan.".into()),
            other => other.and_then(Result::ok),
        };
        let mut start = CodexChatStart::from_start(own.codex);
        start.model = model.or(start.model);
        start.mode = mode.unwrap_or(start.mode);
        Ok(ChatOpen { agent: Agent::Codex, codex: Some(start), exact: mode.is_some(), ..ChatOpen::default() })
    }

    /// Its rollout, written down from the thread's first turn on.
    fn written(&self, core: &Core, _account: Option<&str>, _path: &str, session: &str, _pilot: bool) -> Option<(PathBuf, u64)> {
        core.codex_rollout(session).map(|(_, rollout, modified)| (rollout, modified))
    }

    fn runs(&self, core: &Core, session: &str, _modified: Option<u64>) -> Liveness {
        core.codex_liveness(session)
    }

    fn asks_for_older(&self) -> bool {
        true
    }

    /// Asked of Codex from the cursor it gave (`thread/turns/list`, the shim's `pitwall_older`); a
    /// chat asleep is woken for it.
    fn older(&self, core: &Arc<Core>, tab: &Arc<ChatTab>, cursor: &Value) -> Result<ChatOlder, String> {
        let cursor = cursor.as_str().filter(|cursor| !cursor.is_empty() && cursor.len() <= CURSOR_MAX).ok_or_else(refused)?;
        let reply = core.chat_needing(tab, || {
            let generation = {
                let shared = tab.lock();
                if !shared.running || !shared.ready {
                    return Err(not_running());
                }
                shared.generation
            };
            core.chat_request(tab, generation, json!({ "subtype": "pitwall_older", "cursor": cursor }))
        })?;
        let frames = reply.get("frames").and_then(Value::as_array).cloned().unwrap_or_default();
        let older = reply.get("older").filter(|older| !older.is_null()).cloned();
        Ok(ChatOlder { frames, older })
    }

    /// Codex's app server, behind the shim.
    fn command(&self, core: &Core, tab: &ChatTab, session: &ChatSession, _told: &Told) -> Result<(Command, Option<Setup>), String> {
        let mut setup = codex_setup(tab, session);
        if tab.pilot {
            let (instructions, server) = core.assistant_codex()?;
            setup.pilot = Some(Pilot { instructions, server });
        }
        let home = tab.account().map(|(_, dir)| dir);
        Ok((crate::chat::codex::command(&tab.program, &setup.cwd, home.as_deref()), Some(setup)))
    }

    fn has_shim(&self) -> bool {
        true
    }

    fn shim(&self, tab: &ChatTab, session: &ChatSession) -> Option<Setup> {
        Some(codex_setup(tab, session))
    }

    fn starts_as_it_stood(&self) -> bool {
        true
    }

    /// The shim saves the name a first message gives (`thread/name/set`) and reports every other.
    fn names_itself(&self) -> bool {
        true
    }

    /// Codex reads no document a message carries.
    fn turns_down(&self, message: &ChatOutgoing) -> Option<String> {
        (!message.documents.is_empty()).then(|| t!("chatCore.codex.documents"))
    }

    fn control(&self, control: &ChatControl, known: &Known, _dry_runs: &HashSet<String>) -> Result<Value, String> {
        codex_body(control, known)
    }

    fn mode_word(&self, mode: &str) -> Option<&'static str> {
        CodexChatMode::parse(mode).map(CodexChatMode::word)
    }

    fn mode_picked(&self, core: &Core, mode: &str) {
        core.note_codex_mode(mode);
    }

    fn writes_nothing(&self, tab: &ChatTab, shared: &Shared) -> bool {
        !codex_mode_now(tab, shared).writes()
    }

    fn stood(&self, tab: &ChatTab, shared: &Shared) -> ChatStood {
        let (model, effort) = switched(shared);
        ChatStood {
            mode: codex_mode_now(tab, shared).word().to_string(),
            model: model.or_else(|| tab.codex.model.map(|model| model.id().to_string())),
            effort: effort.or_else(|| tab.codex.effort.map(|effort| effort.word().to_string())),
        }
    }

    fn stand(&self, made: &mut Made, stood: &ChatStood) {
        made.codex = CodexChatStart::of(stood.model.as_deref(), Some(&stood.mode), stood.effort.as_deref());
        made.kept = stood.asked_model().filter(|_| made.codex.model.is_none()).into_iter().collect();
    }

    fn in_terminal(&self, tab: &ChatTab, read_only: bool) -> Start {
        let mode = if read_only { CodexMode::ReadOnly } else { CodexMode::Normal };
        Start { agent: Agent::Codex, codex: CodexStart { model: tab.codex.model, mode }, ..Start::default() }
    }
}

/// `codex` on the terminal's `PATH`, whose app server a Codex chat runs.
fn codex_program() -> Option<PathBuf> {
    #[cfg(test)]
    if let Some(program) = tests::CODEX_PROGRAM.with(|program| program.borrow().clone()) {
        return Some(program);
    }
    crate::chat::codex::program()
}

/// The mode a Codex chat starts in where nothing names one (`ChatSettings::codex_mode`): the one
/// last picked in a Codex chat, but Plan, which no word of the settings starts; else Codex's
/// default, which asks first.
pub(super) fn codex_start_mode(word: &str) -> CodexChatMode {
    CodexChatMode::parse(word).filter(|mode| *mode != CodexChatMode::Plan).unwrap_or_default()
}

/// A Codex chat's `start`, its mode the one last picked where it names none (`default`: a
/// project's or a card's Normal, a start with no choice); Read-only, Auto and Plan stay.
pub(super) fn codex_with_mode(start: CodexChatStart, mode: CodexChatMode) -> CodexChatStart {
    if start.mode == CodexChatMode::Default {
        CodexChatStart { mode, ..start }
    } else {
        start
    }
}

/// A control of the window's as a Codex chat's shim takes it: its mode one of Codex's words
/// (`CodexChatMode`), the model, the effort, a rename, a queued message taken back, the file
/// suggestions, the MCP servers' state and the settings as `request_body` builds them; anything
/// else is no Codex chat's.
fn codex_body(control: &ChatControl, known: &Known) -> Result<Value, String> {
    match control {
        ChatControl::SetMode { mode } => CodexChatMode::parse(mode).map(|mode| json!({ "subtype": "set_permission_mode", "mode": mode.word() })).ok_or_else(refused),
        ChatControl::SetModel { .. } | ChatControl::SetEffort { .. } | ChatControl::Rename { .. } | ChatControl::CancelQueued { .. } | ChatControl::FileSuggestions { .. } | ChatControl::McpStatus | ChatControl::Settings => {
            control::request_body(control, known, &HashSet::new())
        }
        _ => Err(t!("chatCore.codex.unserved")),
    }
}

/// The mode a Codex chat stands in now: what its last process took, else its start.
fn codex_mode_now(tab: &ChatTab, shared: &Shared) -> CodexChatMode {
    shared.info.as_ref().and_then(|info| info.permission_mode.as_deref()).and_then(CodexChatMode::parse).unwrap_or(tab.codex.mode)
}

/// What a Codex chat's next process opens with: its thread (`session`), and the mode, model and
/// effort the chat stands in now (what its last process took, else its start); the thread's
/// earlier turns go to the window with the tab's first process only.
fn codex_setup(tab: &ChatTab, session: &ChatSession) -> Setup {
    let shared = tab.lock();
    let opening = match session {
        ChatSession::New(_) => Opening::New,
        ChatSession::Resume(id) => Opening::Resume(id.clone()),
        ChatSession::Fork { from, at, .. } => Opening::Fork { from: from.clone(), at: at.clone() },
    };
    let mode = codex_mode_now(tab, &shared);
    let (model, effort) = switched(&shared);
    Setup {
        opening,
        cwd: tab.path.clone(),
        model: model.or_else(|| tab.codex.model.map(|model| model.id().to_string())),
        mode,
        effort: effort.or_else(|| tab.codex.effort.map(|effort| effort.word().to_string())),
        history: shared.generation == 0,
        version: env!("CARGO_PKG_VERSION").to_string(),
        pilot: None,
    }
}

impl Core {
    /// Each Codex chat's thread laid among Codex's running sessions (`codex_running`), as
    /// `chats_asleep` lays Claude's: its app server (what stands for it while it sleeps, falls
    /// asleep or wakes), idle in its tab, unless the hook tied a process to it. So its app server
    /// is never a process of Codex's that may hold any session unseen (`untied_codex`), and a
    /// thread that sleeps still runs here. A new thread Codex hasn't named yet stands for none.
    pub(in crate::core) fn codex_chats(&self, running: &mut HashMap<String, Running>) {
        let tabs: Vec<Arc<ChatTab>> = self.chats_of(Agent::Codex);
        for tab in tabs {
            let shared = tab.lock();
            if shared.gone || shared.reset {
                continue;
            }
            let pid = shared.pid.filter(|_| shared.running);
            let stand_in = shared.stood_for().then(|| resting_pid(tab.id));
            let lineage: Vec<u32> = pid.into_iter().chain(stand_in).collect();
            let Some(&first) = lineage.first() else {
                continue;
            };
            running.entry(shared.session.clone()).or_insert_with(|| Running {
                pid: first,
                entrypoint: Some("sdk-cli".into()),
                cwd: Some(tab.path.clone()),
                started_at: None,
                status: None,
                status_at: None,
                lineage,
                app: None,
            });
        }
    }

    /// A mode the user picked in a Codex chat (`mode`, a word of `CodexChatMode`'s): a new Codex
    /// chat starts in it from then on where nothing else names one (`codex_with_mode`). Plan is
    /// one job's and stays out, as does any word not of the list.
    pub(super) fn note_codex_mode(&self, mode: &str) {
        let Some(mode) = CodexChatMode::parse(mode).filter(|mode| *mode != CodexChatMode::Plan) else {
            return;
        };
        {
            let mut inner = self.lock();
            if inner.settings.chat.codex_mode == mode.word() {
                return;
            }
            inner.settings.chat.codex_mode = mode.word().to_string();
        }
        self.save_settings();
        self.notify();
    }
}
