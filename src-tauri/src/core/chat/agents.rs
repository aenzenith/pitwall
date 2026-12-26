//! What a chat asks of the agent it talks to (`ChatAgent`): every agent whose sessions run in a chat
//! answers in a file of its own beside this one (`chat/claude.rs`, `chat/codex.rs`), reached through
//! `AgentCore::chat`.

use std::process::Command;

use super::*;
use crate::chat::Setup;
use crate::settings::ChatSettings;

/// What a chat asks of its agent. A chat lives by the frames of Claude Code's CLI: an agent that
/// speaks otherwise has a shim between them (`shim`). What an agent leaves out its chats don't have:
/// it is refused, or nothing is done for it. What one agent alone does (Claude's sessions stood for
/// while they sleep, the mode last picked in a Codex chat) stays in that agent's own file.
pub trait ChatAgent: Sync {
    /// The program its chats run; none when it isn't found.
    fn program(&self) -> Option<PathBuf> {
        None
    }

    /// Whether a new session of it, and one that ended, open in a chat, as the settings say.
    fn opens_here(&self, _chat: &ChatSettings) -> bool {
        false
    }

    /// `open` with what is this agent's alone: a start or a worktree meant for another's chat goes.
    fn own(&self, open: ChatOpen) -> ChatOpen {
        open
    }

    /// What the radio opens a chat of it with: `own`, the project's own start, and the model and the
    /// mode the call named; else what that call is told, the words it may take.
    fn asked(&self, _own: Start, _model: Option<&str>, _mode: Option<&str>) -> Result<ChatOpen, String> {
        Err(refused())
    }

    /// The file `session` is written down in and when it last changed, for a chat with the account
    /// `account` in the folder `path`; `pilot`: Delta's, whose account may keep its logs apart.
    fn written(&self, _core: &Core, _account: Option<&str>, _path: &str, _session: &str, _pilot: bool) -> Option<(PathBuf, u64)> {
        None
    }

    /// Whether `session` runs, its file last changed at `modified`.
    fn runs(&self, _core: &Core, _session: &str, _modified: Option<u64>) -> Liveness {
        Liveness::Unknown
    }

    /// The session's earlier turns as its file `log` has them, up to the entry `at` when one is
    /// named; none for an agent whose process tells them itself.
    fn past(&self, _log: &Path, _at: Option<&str>) -> history::Past {
        history::Past::default()
    }

    /// The pictures of the messages `uuids` as the session's file `log` holds them
    /// (`Core::chat_pictures`); none for an agent whose process gives them with its turns.
    fn pictures(&self, _log: &Path, _uuids: &[String], _most: usize) -> HashMap<String, Vec<wire::OutImage>> {
        HashMap::new()
    }

    /// Its process is asked for those earlier turns: a chat that sleeps is woken for them.
    fn asks_for_older(&self) -> bool {
        false
    }

    /// The page of earlier turns before `cursor` (`Core::chat_older`).
    fn older(&self, _core: &Arc<Core>, _tab: &Arc<ChatTab>, _cursor: &Value) -> Result<ChatOlder, String> {
        Err(refused())
    }

    /// The command that runs `session` for `tab`, and what its shim starts from, where it has one.
    fn command(&self, _core: &Core, _tab: &ChatTab, _session: &ChatSession, _told: &Told) -> Result<(Command, Option<Setup>), String> {
        Err(refused())
    }

    /// A shim stands between its process and the core: it holds what its process has queued and
    /// makes its own checkpoints.
    fn has_shim(&self) -> bool {
        false
    }

    /// What its shim starts from for `session`, the chat as it stands now.
    fn shim(&self, _tab: &ChatTab, _session: &ChatSession) -> Option<Setup> {
        None
    }

    /// Its process takes the radio's skills, and Delta's, as a plugin.
    fn takes_plugins(&self) -> bool {
        false
    }

    /// Its process starts in the mode, the model and the effort the chat stood in: one that wakes is
    /// asked for none of them again.
    fn starts_as_it_stood(&self) -> bool {
        false
    }

    /// Delta's conversation shows on a paired phone while Delta runs on it.
    fn delta_on_phone(&self) -> bool {
        false
    }

    /// Its sessions get their name by themselves, and the chat is told it: the core neither asks for
    /// one nor looks for it in a log.
    fn names_itself(&self) -> bool {
        false
    }

    /// What `frame` says of the account's limits, read at `now` (ms).
    fn fuel_heard(&self, _frame: &Value, _now: i64) -> Option<crate::usage::Heard> {
        None
    }

    /// A chat of it taken back from a checkpoint made before its `initialize` was answered is
    /// asked it again (its shim answering from what it has); else such a chat is taken as ready.
    fn initializes_again(&self) -> bool {
        false
    }

    /// Why `message` can't go to it; none: it can.
    fn turns_down(&self, _message: &ChatOutgoing) -> Option<String> {
        None
    }

    /// Why a card of it can't be allowed with its input changed (its process takes a change only
    /// as it proposed it); none: it can.
    fn edits_refused(&self) -> Option<String> {
        None
    }

    /// Why a `!` line can't run in a chat of it (the line would skip the steps it asks about);
    /// none: it can.
    fn shell_refused(&self) -> Option<String> {
        None
    }

    /// `control` as its process takes it, checked against what that process `known` and the dry runs
    /// of a rewind it made.
    fn control(&self, _control: &ChatControl, _known: &Known, _dry_runs: &HashSet<String>) -> Result<Value, String> {
        Err(refused())
    }

    /// Its own word for `mode`, one of its list.
    fn mode_word(&self, _mode: &str) -> Option<&'static str> {
        None
    }

    /// The user picked `mode` in chat `tab` of it.
    fn mode_picked(&self, _core: &Core, _tab: &ChatTab, _mode: &str) {}

    /// Chat `tab` of it goes on in `mode` by its process's word.
    fn mode_heard(&self, _core: &Core, _tab: &ChatTab, _mode: &str) {}

    /// The agent named the session of chat `tab` (`SessionId::Told`): it is `session` from now on.
    fn session_told(&self, _core: &Core, _tab: &ChatTab, _session: &str) {}

    /// It works in folders beside the project's that the user adds (`Core::chat_add_dir`).
    fn takes_folders(&self) -> bool {
        false
    }

    /// The chat as it stands now writes nothing, and what opens its session again has to say so.
    fn writes_nothing(&self, _tab: &ChatTab, _shared: &Shared) -> bool {
        false
    }

    /// How the chat stands now, for the start that puts it back (`stand`).
    fn stood(&self, _tab: &ChatTab, _shared: &Shared) -> ChatStood {
        ChatStood::default()
    }

    /// Makes a chat put back start as it stood: each word one of the start's lists, a mode it can't
    /// start in the one that asks first; a model no start is given is asked of its process.
    fn stand(&self, _made: &mut Made, _stood: &ChatStood) {}

    /// How a terminal opens the session of a chat put back that can't be a chat here, as it stood;
    /// none: as any session of its agent is opened again.
    fn stood_in_terminal(&self, _stood: &ChatStood) -> Option<Start> {
        None
    }

    /// What a terminal that goes on with the session of chat `tab` (`chat_to_terminal`) is given of
    /// a start; none: as any session of its agent is opened again (`Launch::resume`).
    fn goes_on_in_terminal(&self, _tab: &ChatTab, _shared: &Shared) -> Option<Start> {
        None
    }

    /// How a terminal starts the session of a chat that has no turn yet, as the chat was started;
    /// `read_only`: `writes_nothing`.
    fn in_terminal(&self, tab: &ChatTab, _read_only: bool) -> Start {
        Start { agent: tab.agent, ..Start::default() }
    }
}

/// What an agent without chats answers: nothing of one.
pub struct NoChat;

impl ChatAgent for NoChat {}

/// What the settings tell a chat's process as it starts (Settings › Claude › Sohbet).
pub struct Told {
    /// What the user may write next, after each turn.
    pub suggestions: bool,
    /// The hooks' rows.
    pub hook_rows: bool,
    /// The turn a restart cut off goes on; never for a chat that wakes, whose last turn is over.
    pub go_on: bool,
}
