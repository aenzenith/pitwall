//! What a chat asks of Antigravity (`ChatAgent`): its CLI's ACP server (`agy acp`) behind the shim
//! that speaks the CLI's frames to the core (`crate::chat::acp`), its conversations' transcripts,
//! only whether they are there and when they last changed, and the mode each runs in, written down
//! as a terminal's is (`antigravity-modes.json`), since `agy` keeps none.
//!
//! `agy` lets two processes write one conversation (FACTS §9): a chat never opens one that an `agy`
//! holds, that its CLI's list calls active or can't be asked of, and a terminal never opens or wakes
//! one a chat holds (`Core::chat_writing`).

use std::process::Command;

use super::*;
use crate::agent::antigravity::{Antigravity, AntigravityMode, AntigravityStart, Slug};
use crate::chat::acp::{step_of, Opening, Profile, Setup as AcpSetup};
use crate::chat::Setup;
use crate::settings::ChatSettings;

impl ChatAgent for Antigravity {
    fn program(&self) -> Option<PathBuf> {
        agy_program()
    }

    fn opens_here(&self, chat: &ChatSettings) -> bool {
        chat.opens_antigravity_chat()
    }

    fn own(&self, open: ChatOpen) -> ChatOpen {
        ChatOpen { start: None, codex: None, worktree: false, ..open }
    }

    fn asked(&self, own: Start, model: Option<&str>, mode: Option<&str>) -> Result<ChatOpen, String> {
        let model = match model.map(|model| Slug::parse(model).ok_or(model)) {
            Some(Err(_)) => return Err("An Antigravity chat's `model` is one of the slugs `agy models` lists.".into()),
            other => other.and_then(Result::ok),
        };
        let mode = match mode.map(|mode| AntigravityMode::parse(mode).ok_or(mode)) {
            Some(Err(_)) => return Err("An Antigravity chat's `mode` is one of: normal, edits, asks, plan.".into()),
            other => other.and_then(Result::ok),
        };
        let start = own.agent_starts.antigravity;
        let start = AntigravityStart { model: model.or(start.model), mode: mode.unwrap_or(start.mode) };
        Ok(ChatOpen { agent: Agent::Antigravity, antigravity: Some(start), exact: mode.is_some(), ..ChatOpen::default() })
    }

    /// Its transcript, a plain file alone (a link there is never followed); else the conversation's
    /// own folder, which `agy` makes as the conversation begins.
    fn written(&self, core: &Core, _account: Option<&str>, _path: &str, session: &str, _pilot: bool) -> Option<(PathBuf, u64)> {
        let file = core.antigravity.lock().ok()?.transcript(session)?;
        let folder = file.ancestors().nth(3).map(Path::to_path_buf);
        let plain = |path: &Path, dir: bool| fs::symlink_metadata(path).ok().filter(|meta| if dir { meta.is_dir() } else { meta.is_file() });
        let (path, meta) = match plain(&file, false) {
            Some(meta) => (file, meta),
            None => {
                let folder = folder?;
                let meta = plain(&folder, true)?;
                (folder, meta)
            }
        };
        let modified = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as u64;
        Some((path, modified))
    }

    /// Running while an `agy` holds it by its hook's word (or a chat of Pitwall's does, `chats_running`),
    /// or its CLI's list calls it active; ended only when that list calls it idle; unknown when the
    /// list can't be read, which opens nothing.
    fn runs(&self, core: &Core, session: &str, _modified: Option<u64>) -> Liveness {
        let Some(running) = core.antigravity_running() else {
            return Liveness::Unknown;
        };
        if let Some(run) = running.get(session) {
            return Liveness::Running { entrypoint: run.entrypoint.clone(), lineage: run.lineage.clone() };
        }
        match core.antigravity_conversations().map(|list| list.get(session).copied()) {
            Some(Some(false)) => Liveness::Ended,
            Some(Some(true)) => Liveness::Running { entrypoint: None, lineage: Vec::new() },
            _ => Liveness::Unknown,
        }
    }

    fn asks_for_older(&self) -> bool {
        true
    }

    /// A page of the turns the shim holds back (`pitwall_older`), from the cursor it gave: how many
    /// of them come before it. A chat asleep is woken for it.
    fn older(&self, core: &Arc<Core>, tab: &Arc<ChatTab>, cursor: &Value) -> Result<ChatOlder, String> {
        let cursor = cursor.as_str().filter(|cursor| cursor.parse::<usize>().is_ok()).ok_or_else(refused)?;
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
        let mut frames = reply.get("frames").and_then(Value::as_array).cloned().unwrap_or_default();
        keep_pictures(&mut tab.lock().pictures, &mut frames);
        let older = reply.get("older").filter(|older| !older.is_null()).cloned();
        Ok(ChatOlder { frames, older })
    }

    /// `agy acp`, behind the shim: a new conversation, one loaded again or a copy of one (which only
    /// reads it, so one held elsewhere may be copied). A model is given only while `agy models`
    /// lists it, as a terminal's is.
    fn command(&self, core: &Core, tab: &ChatTab, session: &ChatSession, _told: &Told) -> Result<(Command, Option<Setup>), String> {
        // A copy through one message is made only where `agy` can cut: never the whole instead.
        if matches!(session, ChatSession::Fork { at: Some(at), .. } if step_of(at).is_none()) {
            return Err(refused());
        }
        let setup = acp_setup(core, tab, session);
        if let Some(model) = setup.model.as_deref() {
            let models = core.antigravity_models().map_err(|_| t!("core.terminal.error.agyModels"))?;
            if !models.iter().any(|(slug, _)| slug == model) {
                return Err(t!("core.terminal.error.agyModel"));
            }
        }
        if let Opening::Load(id) = &setup.opening {
            may_load(core, tab, id)?;
            core.antigravity_note_mode(id, &start_of(AntigravityStart { model: None, mode: mode_of(&setup.mode) }));
        }
        Ok((crate::chat::acp::command(&tab.program, &setup.profile, &setup.cwd), Some(Setup::Acp(Box::new(setup)))))
    }

    fn has_shim(&self) -> bool {
        true
    }

    fn shim(&self, tab: &ChatTab, session: &ChatSession) -> Option<Setup> {
        Some(Setup::Acp(Box::new(setup_of(tab, session, None))))
    }

    fn starts_as_it_stood(&self) -> bool {
        true
    }

    /// `agy` titles its conversations itself (`session_info_update`).
    fn names_itself(&self) -> bool {
        true
    }

    /// A message bigger than its shim takes in one (`acp::too_large`) is refused before anything of
    /// it is sent.
    fn turns_down(&self, message: &ChatOutgoing) -> Option<String> {
        crate::chat::acp::too_large(message).then(|| t!("chatCore.antigravity.tooLarge"))
    }

    /// Its shim answers an `initialize` again from what it has (a chat taken back before its last
    /// Pitwall saw the first one answered).
    fn initializes_again(&self) -> bool {
        true
    }

    /// ACP answers a permission with one of the agent's options alone: a change goes as `agy`
    /// proposed it, never as the user edited it.
    fn edits_refused(&self) -> Option<String> {
        Some(t!("chatCore.antigravity.edited"))
    }

    /// A line Pitwall's shell ran would skip the steps `agy` asks about, in Asks and Plan first too.
    fn shell_refused(&self) -> Option<String> {
        Some(t!("chatCore.antigravity.shell"))
    }

    /// Its mode (one of `AntigravityMode`'s words), the model, a queued message taken back, the file
    /// suggestions, the MCP servers' state, how full its context is and the settings as `request_body` builds them; anything
    /// else (effort among them: the model's id carries it) is no Antigravity chat's.
    fn control(&self, control: &ChatControl, known: &Known, _dry_runs: &HashSet<String>) -> Result<Value, String> {
        match control {
            ChatControl::SetMode { mode } => AntigravityMode::parse(mode).map(|mode| json!({ "subtype": "set_permission_mode", "mode": mode.word() })).ok_or_else(refused),
            ChatControl::SetModel { .. } | ChatControl::CancelQueued { .. } | ChatControl::FileSuggestions { .. } | ChatControl::McpStatus | ChatControl::Settings | ChatControl::ContextUsage => {
                control::request_body(control, known, &HashSet::new())
            }
            _ => Err(t!("chatCore.antigravity.unserved")),
        }
    }

    fn mode_word(&self, mode: &str) -> Option<&'static str> {
        AntigravityMode::parse(mode).map(AntigravityMode::word)
    }

    /// Written down for the conversation, so that a terminal opens it again in that mode.
    fn mode_picked(&self, core: &Core, tab: &ChatTab, mode: &str) {
        let Some(mode) = AntigravityMode::parse(mode) else {
            return;
        };
        let session = {
            let shared = tab.lock();
            (!tab.unnamed(&shared)).then(|| shared.session.clone())
        };
        if let Some(session) = session {
            core.antigravity_note_mode(&session, &start_of(AntigravityStart { model: None, mode }));
        }
    }

    /// A plan's yes, or a mode `agy` fell to: the conversation goes on in it, however it is opened.
    fn mode_heard(&self, core: &Core, tab: &ChatTab, mode: &str) {
        self.mode_picked(core, tab, mode);
    }

    /// Folders beside the project's go in as the conversation is loaded again with them, which the
    /// shim does (`register_repo_root`).
    fn takes_folders(&self) -> bool {
        true
    }

    /// The conversation `agy` named: the mode it runs in is written down for it.
    fn session_told(&self, core: &Core, tab: &ChatTab, session: &str) {
        let mode = mode_now(tab, &tab.lock());
        core.antigravity_note_mode(session, &start_of(AntigravityStart { model: None, mode }));
    }

    fn stood(&self, tab: &ChatTab, shared: &Shared) -> ChatStood {
        let (model, _) = switched(shared);
        ChatStood { mode: mode_now(tab, shared).word().to_string(), model: model.or_else(|| tab.antigravity.model.map(|model| model.as_str().to_string())), effort: None }
    }

    /// A model is one `agy` may list, given only while it does (`command`).
    fn stand(&self, made: &mut Made, stood: &ChatStood) {
        made.antigravity = AntigravityStart { model: stood.model.as_deref().and_then(Slug::parse), mode: mode_of(&stood.mode) };
    }

    fn stood_in_terminal(&self, stood: &ChatStood) -> Option<Start> {
        Some(start_of(AntigravityStart { model: None, mode: mode_of(&stood.mode) }))
    }

    /// In its mode now; its model as it was started, which the terminal looks up in `agy`'s list.
    fn in_terminal(&self, tab: &ChatTab, _read_only: bool) -> Start {
        let mode = mode_now(tab, &tab.lock());
        start_of(AntigravityStart { model: tab.antigravity.model, mode })
    }

    /// Its mode now, given again on the command line (`agy` keeps none); never its model, which
    /// only a new conversation's start looks up.
    fn goes_on_in_terminal(&self, tab: &ChatTab, shared: &Shared) -> Option<Start> {
        Some(start_of(AntigravityStart { model: None, mode: mode_now(tab, shared) }))
    }
}

/// `agy` on the terminal's `PATH`, whose ACP server an Antigravity chat runs.
fn agy_program() -> Option<PathBuf> {
    crate::process::terminal_program("agy")
}

/// A start of Antigravity's with `start`.
fn start_of(start: AntigravityStart) -> Start {
    let mut whole = Start { agent: Agent::Antigravity, ..Start::default() };
    whole.agent_starts.antigravity = start;
    whole
}

/// The mode a record names; one this Pitwall doesn't know asks before each step.
fn mode_of(word: &str) -> AntigravityMode {
    AntigravityMode::parse(word).unwrap_or(AntigravityMode::Asks)
}

/// Whether chat `tab` may load conversation `session` again, asked right before each load: never
/// while an `agy` holds it by its hook's word or another chat of Pitwall's does (the tab's own rest
/// alone stands for it), and only once a fresh `agy conversations list` calls it idle; one that
/// list doesn't name, or a list that can't be read, opens nothing.
fn may_load(core: &Core, tab: &ChatTab, session: &str) -> Result<(), String> {
    let unread = || t!("core.terminal.error.agyConversations");
    let elsewhere = || t!("core.terminal.error.openElsewhere.antigravity");
    let own = super::resting_pid(tab.id);
    let running = core.antigravity_running().ok_or_else(unread)?;
    if running.get(session).is_some_and(|run| !run.lineage.contains(&own)) {
        return Err(elsewhere());
    }
    match core.antigravity_conversations().ok_or_else(unread)?.get(session) {
        Some(false) => Ok(()),
        Some(true) => Err(elsewhere()),
        None => Err(unread()),
    }
}

/// The mode an Antigravity chat stands in now: what its last process took, else its start.
fn mode_now(tab: &ChatTab, shared: &Shared) -> AntigravityMode {
    shared.info.as_ref().and_then(|info| info.permission_mode.as_deref()).and_then(AntigravityMode::parse).unwrap_or(tab.antigravity.mode)
}

/// What an Antigravity chat's next process opens with: its conversation, loaded again once it has
/// one, in the mode the chat stands in now (a conversation opened again with no word of the
/// chat's own: the mode written down for it), with the model it last took, else its start's; the
/// conversation's earlier turns go to the window with the tab's first process only.
fn acp_setup(core: &Core, tab: &ChatTab, session: &ChatSession) -> AcpSetup {
    let kept = match session {
        ChatSession::Resume(id) if tab.lock().info.is_none() => core.antigravity_mode_of(id).map(|start| start.agent_starts.antigravity.mode),
        _ => None,
    };
    setup_of(tab, session, kept)
}

fn setup_of(tab: &ChatTab, session: &ChatSession, kept: Option<AntigravityMode>) -> AcpSetup {
    let shared = tab.lock();
    let opening = match session {
        ChatSession::Resume(id) => Opening::Load(id.clone()),
        ChatSession::Fork { from, at, .. } => Opening::Fork { from: from.clone(), at: at.as_deref().and_then(step_of) },
        ChatSession::New(_) => Opening::New,
    };
    let (model, _) = switched(&shared);
    let mode = match shared.info.as_ref().and_then(|info| info.permission_mode.as_deref()).and_then(AntigravityMode::parse) {
        Some(mode) => mode,
        None => kept.unwrap_or(tab.antigravity.mode),
    };
    AcpSetup {
        profile: Profile::antigravity(),
        opening,
        cwd: tab.path.clone(),
        model: model.or_else(|| tab.antigravity.model.map(|model| model.as_str().to_string())),
        mode: mode.word().to_string(),
        history: shared.generation == 0,
        version: env!("CARGO_PKG_VERSION").to_string(),
    }
}
