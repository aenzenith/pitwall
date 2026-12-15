//! Delta, Pitwall's assistant (the Overview's bar, Settings › Asistan): a chat of its own in the
//! projects folder, run by the agent and the account the user picked, that manages the work
//! Pitwall follows through the radio's tools and its own (`mcp::PILOT_TOOLS`), and writes no code.
//!
//! - Its chat is a chat tab like any other (`core/chat.rs`), held apart: in no snapshot's tab
//!   list, no record of a quit or an update, never taken back from its holder
//!   (`TerminalView::apart`, `ChatMeta::apart`), and its session in no project's state or list
//!   (`Core::lap_sessions`).
//! - Claude runs it with the built-in tools that read alone (`--tools Read,Grep,Glob`), none of
//!   the folder's settings (`--setting-sources user`), only Pitwall's line to the radio
//!   (`--mcp-config`, `--strict-mcp-config`, `<app> --mcp --pilot`), every other tool turned down
//!   unasked (`--permission-mode dontAsk`) and its instructions from a file
//!   (`--append-system-prompt-file`), never on its command line. Codex runs it read-only, asking
//!   nothing, its instructions its thread's developer instructions (`chat::codex::Pilot`).
//! - What it may do is Settings › Asistan's (`AssistantAllow`), applied by the core to each call
//!   (`radio/pilot_tools.rs`): what must be asked goes to the user as Pitwall's own card
//!   (`propose`), and only what they tick runs.
//! - Its files are beside the settings, the user's alone: `assistant/` (the instructions, the MCP
//!   configuration and its skills' plugin) and `assistant.json` (the day's session, to go on with
//!   it). No message of it is kept by Pitwall; Claude Code and Codex keep the session as theirs.

use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::chat::{chat_program_of, ChatOpen};
use super::*;
use crate::agent::Agent;
use crate::start::{ChatMode, ChatStart, CodexChatMode, CodexChatStart, CodexModel, Model};

mod edit;
pub(super) mod undo;
pub(super) mod watch;

pub use edit::{CardEdit, EditField};
pub use undo::UndoView;
pub use watch::WatchView;

/// The arguments of `tool` Delta's card lets the user correct (`edit.rs`).
pub(super) fn edit_fields(tool: &str, args: &Value) -> Vec<EditField> {
    edit::editable(tool, args)
}

/// Delta's folder beside the settings.
const FOLDER: &str = "assistant";
/// The day's session, beside the settings.
const RECORD: &str = "assistant.json";
/// The instructions Pitwall gives Delta; the user's own words go under them.
const PROMPT: &str = include_str!("assistant/prompt.md");
/// Its name as the tab is called.
const NAME: &str = "Delta";

/// What the core holds of Delta: its chat, the card waiting on the user, and what was changed for
/// it that the bar tells once.
#[derive(Debug, Default)]
pub(super) struct AssistantState {
    pub(super) tab: Option<u64>,
    pub(super) proposal: Option<Proposal>,
    pub(super) next: u64,
    pub(super) notice: Option<&'static str>,
    /// Moves each time Delta's conversation ends: its chat let go (`assistant_drop`) or reset in
    /// place (`/clear`, `assistant_reset`). A chat being opened meanwhile, a card being answered or
    /// undone, a tab being followed belongs to a conversation that is over.
    pub(super) epoch: u64,
    /// The sessions the record names (`Record::sessions`), read once and kept as it is written.
    pub(super) recorded: Option<HashSet<String>>,
    /// The local day's midnight (ms) the morning brief was last asked on in this run, beside the
    /// record's (`Record::brief`): no write of the record races it into a second one.
    pub(super) briefed: Option<u64>,
    /// Delta's tokens and cost as last read for Settings › Asistan, and when (`assistant_cost`).
    pub(super) cost: Option<(Instant, AssistantCost)>,
    /// The tabs Delta opened, followed until they are done (`watch.rs`). In memory only.
    pub(super) watch: watch::Watch,
    /// The last card's undo (`undo.rs`). In memory only.
    pub(super) undo: Option<undo::Ledger>,
}

impl AssistantState {
    /// The conversation is over: its card, what it followed and its undo go, and the counter
    /// moves, so that nothing of it runs in the next one.
    pub(super) fn forget(&mut self) {
        self.proposal = None;
        self.epoch += 1;
        self.watch.clear();
        self.undo = None;
    }

    /// `forget`, the chat no longer Delta's: its tab, for the caller to close with no lock held.
    #[must_use]
    fn let_go(&mut self) -> Option<u64> {
        self.forget();
        self.tab.take()
    }
}

/// Acts Delta put in front of the user (`propose`), waiting for their ticks.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Proposal {
    pub id: u64,
    pub title: String,
    pub items: Vec<ProposalItem>,
    /// When it came.
    pub at: u64,
    /// The conversation that put it up (`AssistantState::epoch`): only in that one does it run.
    #[serde(skip)]
    pub epoch: u64,
}

/// One act of a card: the tool, the project by its name and path, its arguments (the window gets
/// them only as `detail`) and the line the user reads.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProposalItem {
    pub tool: String,
    pub group: &'static str,
    pub project: String,
    pub path: String,
    #[serde(skip)]
    pub args: Value,
    pub label: String,
    /// What it runs, as Pitwall reads it from the act (`detail_of` in `radio/pilot_tools.rs`):
    /// the tool and its arguments, each cut, shown under the label Delta wrote.
    pub detail: String,
    /// The arguments the user may correct on the card, with their words now (`edit.rs`).
    pub edits: Vec<EditField>,
    /// The arguments the user corrected (`Proposal::edited`).
    #[serde(skip)]
    pub edited: Vec<&'static str>,
}

/// Delta as the windows see it: its chat, the card waiting, why it can't run now (`folder`: no
/// projects folder; `agent`: its agent is off) and what the core changed for it, told once
/// (`account`: its account was removed and it went to the main one; `agent`: its agent was turned
/// off and it went to the other).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssistantView {
    pub tab: Option<u64>,
    pub proposal: Option<Proposal>,
    pub problem: Option<&'static str>,
    pub notice: Option<&'static str>,
    /// The tabs Delta follows, each as it stands (`watch.rs`).
    pub watch: Vec<WatchView>,
    /// The last card's undo, while it lasts (`undo.rs`).
    pub undo: Option<UndoView>,
}

/// The day's session, to go on with it, and the ones before it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Record {
    /// The local day's midnight (ms) it began on.
    day: u64,
    /// None after a conversation was cleared: the next message begins a new one.
    session: String,
    agent: Agent,
    #[serde(default)]
    account: Option<String>,
    /// Delta's earlier sessions (cleared, another day's, another agent's or account's): apart as
    /// its open one is (`Core::assistant_sessions`), since their turns still show on the road and
    /// in the day's lists after their chat closed. The newest `PAST_MOST`, none begun more than
    /// `PAST_DAYS` days ago.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    past: Vec<Past>,
    /// The local day's midnight (ms) the last morning brief was asked on: none more that day.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    brief: Option<u64>,
}

/// One of Delta's earlier sessions, and the day it began on (its local midnight, ms).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Past {
    session: String,
    day: u64,
}

/// How long and how many of Delta's earlier sessions are kept apart.
const PAST_DAYS: u64 = 8;
const PAST_MOST: usize = 64;
/// A day, in ms.
const DAY_MS: u64 = 24 * 60 * 60 * 1000;
/// How long after its time a morning brief missed (Pitwall closed, the Mac asleep) is still asked
/// for; later, that day goes without.
const BRIEF_LATE: u64 = 60 * 60 * 1000;
/// The first line of the morning brief's message, then its time: the bar tells it by this.
pub(super) const BRIEF_MARK: &str = "[Pitwall] brief";
/// How long a reading of Delta's tokens is good for.
const COST_FOR: Duration = Duration::from_secs(60);
/// The days of Delta's week, today among them.
const COST_DAYS: usize = 7;

/// Delta's own tokens and their API-equivalent cost (Settings › Asistan): today's and the last
/// seven days', from its sessions' logs alone, counts only (`spend.rs`, `codex_spend.rs`).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssistantCost {
    pub today: CostPart,
    pub week: CostPart,
}

/// Tokens, and the cost of those whose model has a price, in USD.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CostPart {
    pub tokens: u64,
    pub cost: f64,
}

impl CostPart {
    fn add(&mut self, (tokens, cost): (u64, f64)) {
        self.tokens += tokens;
        self.cost += cost;
    }
}

impl Record {
    /// `session` from `day` on, the session before it (if another) among the earlier ones, those
    /// begun before `today` less `PAST_DAYS` days dropped.
    fn moved_on(mut self, session: String, day: u64, today: u64) -> Record {
        if !self.session.is_empty() && self.session != session {
            let was = std::mem::take(&mut self.session);
            self.past.push(Past { session: was, day: self.day });
        }
        self.session = session;
        self.day = day;
        let since = today.saturating_sub(PAST_DAYS * DAY_MS);
        let mut seen = HashSet::new();
        let current = self.session.clone();
        // The newest first, each once, not the open one.
        self.past.reverse();
        self.past.retain(|past| past.day >= since && past.session != current && seen.insert(past.session.clone()));
        self.past.truncate(PAST_MOST);
        self.past.reverse();
        self
    }

    /// Every session it names.
    fn sessions(&self) -> HashSet<String> {
        std::iter::once(&self.session).chain(self.past.iter().map(|past| &past.session)).filter(|session| !session.is_empty()).cloned().collect()
    }

    /// Whether the next message goes on with its session, Delta set as `set` says on the day
    /// `today`: the same agent and account, and the same day unless a conversation lasts until a
    /// new one is begun.
    fn goes_on(&self, set: &crate::settings::AssistantSettings, agent: Agent, today: u64) -> bool {
        !self.session.is_empty() && self.agent == agent && self.account == set.account && (set.keep == "always" || self.day == today)
    }
}

/// One of Delta's conversations as the bar's list shows it (`Core::assistant_past`): its session,
/// its name as its agent keeps it, when its last message was, the day it began on (the local
/// midnight, ms) and whether it is the one open.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssistantPast {
    pub session: String,
    pub title: Option<String>,
    pub at: Option<u64>,
    pub day: u64,
    pub open: bool,
}

/// Where Delta's agent keeps the logs of its sessions under one account: Claude's folder for the
/// projects folder, Codex's home.
enum Logs {
    Claude(PathBuf),
    Codex(PathBuf),
}

/// When a file last changed, in ms.
fn modified_ms(file: &Path) -> Option<u64> {
    let at = fs::metadata(file).ok()?.modified().ok()?;
    Some(at.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as u64)
}

/// The view for the snapshot.
pub(super) fn assistant_view(inner: &Inner) -> AssistantView {
    let settings = &inner.settings.assistant;
    if !settings.on {
        return AssistantView::default();
    }
    let agent = Agent::parse(&settings.agent).unwrap_or_default();
    let problem = if folder_of(inner).is_none() {
        Some("folder")
    } else if !super::agents::agent_on(inner, agent) {
        Some("agent")
    } else {
        None
    };
    let undo = inner.assistant.undo.as_ref().filter(|ledger| now_ms() < ledger.until).map(|ledger| UndoView { card: ledger.card, until: ledger.until });
    AssistantView { tab: inner.assistant.tab, proposal: inner.assistant.proposal.clone(), problem, notice: inner.assistant.notice, watch: inner.assistant.watch.views(), undo }
}

/// The projects folder, where Delta runs, while it is set and there.
fn folder_of(inner: &Inner) -> Option<String> {
    folder_set(inner).filter(there)
}

/// The projects folder as the settings name it, there or not: whether it is (`there`) is looked at
/// with no lock held where that can be, since a folder on a disk that doesn't answer holds its
/// caller.
fn folder_set(inner: &Inner) -> Option<String> {
    inner.settings.projects_dir.clone().filter(|dir| !dir.trim().is_empty())
}

fn there(dir: &String) -> bool {
    Path::new(dir).is_dir()
}

/// What Delta's chat runs as: a change of it closes the chat (`assistant_set`).
fn runs_as(set: &crate::settings::AssistantSettings) -> (&str, Option<&str>, Option<&str>, Option<&str>, &str) {
    (&set.agent, set.account.as_deref(), set.model.as_deref(), set.codex_model.as_deref(), &set.prompt)
}

/// The local day's midnight, in ms.
fn today() -> u64 {
    crate::clock::local_day(now_ms()).0
}

impl Core {
    fn assistant_dir(&self) -> PathBuf {
        self.cfg.settings_file.with_file_name(FOLDER)
    }

    fn assistant_record_file(&self) -> PathBuf {
        self.cfg.settings_file.with_file_name(RECORD)
    }

    fn assistant_record(&self) -> Option<Record> {
        serde_json::from_str(&fs::read_to_string(self.assistant_record_file()).ok()?).ok()
    }

    /// Writes `record` down, readable by the user alone, and keeps what it names apart; whether it
    /// was written.
    fn assistant_write(&self, record: &Record) -> bool {
        let written = match serde_json::to_string(record) {
            Ok(text) => match super::restore::write_private(&self.assistant_record_file(), &text) {
                Ok(()) => true,
                Err(error) => {
                    eprintln!("[pitwall] delta: {error}");
                    false
                }
            },
            Err(_) => false,
        };
        self.lock().assistant.recorded = Some(record.sessions());
        written
    }

    /// Delta's folder, made for the user alone.
    fn assistant_folder(&self) -> Result<PathBuf, String> {
        let dir = self.assistant_dir();
        fs::create_dir_all(&dir).map_err(|error| t!("assistant.error.files", error = error))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&dir, fs::Permissions::from_mode(0o700));
        }
        Ok(dir)
    }

    /// Delta's instructions as its agent gets them: Pitwall's, then the user's own words, then (for
    /// Codex, which takes no plugin) its skills.
    pub(super) fn assistant_prompt(&self, agent: Agent) -> String {
        let own = self.lock().settings.assistant.prompt.trim().to_string();
        let mut prompt = PROMPT.trim_end().to_string();
        if !own.is_empty() {
            prompt.push_str("\n\nThe user's own words (Settings › Asistan):\n");
            prompt.push_str(&own);
        }
        if agent == Agent::Codex {
            prompt.push_str("\n\n# Errands\n\n");
            prompt.push_str(&crate::mcp::pilot_skills_text());
        }
        prompt.push('\n');
        prompt
    }

    /// The radio's server as Delta's agent starts it: this app, `--mcp --pilot`.
    fn assistant_server() -> Result<Value, String> {
        let app = std::env::current_exe().map_err(|error| t!("assistant.error.files", error = error))?;
        Ok(json!({ "command": app.to_string_lossy(), "args": [crate::mcp::MCP_FLAG, crate::mcp::PILOT_FLAG] }))
    }

    /// What Delta's Claude is started with beside a chat's (`chat_args`): its files written first.
    /// Its instructions and the server's configuration are files, never words on its command line.
    pub(super) fn assistant_args(&self) -> Result<Vec<String>, String> {
        let dir = self.assistant_folder()?;
        let written = |error: std::io::Error| t!("assistant.error.files", error = error);
        let prompt = dir.join("prompt.md");
        super::restore::write_private(&prompt, &self.assistant_prompt(Agent::Claude)).map_err(written)?;
        let mut server = Self::assistant_server()?;
        server["type"] = json!("stdio");
        let config = dir.join("mcp.json");
        super::restore::write_private(&config, &json!({ "mcpServers": { crate::mcp::SERVER_NAME: server } }).to_string()).map_err(written)?;
        Ok(assistant_flags(&prompt, &config))
    }

    /// Delta's Codex thread: its instructions and its server (`chat::codex::Pilot`).
    pub(super) fn assistant_codex(&self) -> Result<(String, Value), String> {
        Ok((self.assistant_prompt(Agent::Codex), Self::assistant_server()?))
    }

    /// Delta's skills' plugin, written afresh; none when it can't be.
    pub(super) fn assistant_skills(&self) -> Option<PathBuf> {
        let root = self.assistant_folder().ok()?.join("plugin");
        match crate::mcp::pilot_plugin(&root) {
            Ok(()) => root.is_absolute().then_some(root),
            Err(error) => {
                eprintln!("[pitwall] delta skills: {error}");
                None
            }
        }
    }

    /// Delta's session while its chat is open.
    pub(super) fn assistant_session(&self) -> Option<String> {
        let tab = self.lock().assistant.tab?;
        self.chat_pilot_state(tab).map(|state| state.session)
    }

    /// Delta's sessions, the open one and those the record names: a layer of their own that no
    /// project counts and no list shows, its chat open or closed.
    pub(super) fn assistant_sessions(&self) -> HashSet<String> {
        let recorded = self.lock().assistant.recorded.clone();
        let mut sessions = recorded.unwrap_or_else(|| {
            let read = self.assistant_record().map(|record| record.sessions()).unwrap_or_default();
            self.lock().assistant.recorded = Some(read.clone());
            read
        });
        sessions.extend(self.assistant_session());
        sessions
    }

    /// The session of Delta's chat when the radio's server that calls (`ppid`, the server's
    /// parent) runs under its process, through no more than a few processes between: only that
    /// server's word that it is Delta's is believed (`mcp::PILOT_FLAG`).
    pub(super) fn assistant_caller(&self, ppid: u32) -> Option<String> {
        let tab = self.lock().assistant.tab?;
        let state = self.chat_pilot_state(tab)?;
        let pid = state.pid.filter(|_| !state.ended)?;
        if ppid == 0 {
            return None;
        }
        let table = crate::process::process_table()?;
        super::sessions::lineage(&table, ppid).into_iter().take(4).any(|own| own == pid).then_some(state.session)
    }

    /// Delta's chat closed, and the card it put up with it: no card outlives the conversation that
    /// asked for it. The counter of the conversation after it.
    pub(super) fn assistant_drop(&self) -> u64 {
        let (tab, epoch) = {
            let mut inner = self.lock();
            (inner.assistant.let_go(), inner.assistant.epoch)
        };
        if let Some(tab) = tab {
            self.close_terminal(tab);
        }
        epoch
    }

    /// Delta's chat `tab` reset its conversation in place (`/clear`, Claude's `conversation_reset`):
    /// the card it put up, the tabs it followed and the last card's undo belong to the one before,
    /// and go with it. The chat itself stays; its new session is written down as it comes
    /// (`assistant_adopted`).
    pub(super) fn assistant_reset(&self, tab: u64) {
        {
            let mut inner = self.lock();
            if inner.assistant.tab != Some(tab) {
                return;
            }
            inner.assistant.forget();
        }
        self.notify();
    }

    /// The projects folder changed (`root_left`): Delta's chat, which ran in the one before,
    /// closes; the next message opens it where the folder is now.
    pub(super) fn assistant_folder_left(&self) {
        let (tab, folder) = {
            let inner = self.lock();
            (inner.assistant.tab, folder_set(&inner))
        };
        let folder = folder.filter(there);
        let Some(tab) = tab else {
            return;
        };
        let there = self.chat_pilot_state(tab).is_some_and(|state| folder.as_deref().is_some_and(|folder| same_path(&state.path, folder)));
        if !there {
            self.assistant_drop();
            self.notify();
        }
    }

    /// Delta's chat, opened when there is none (or the one there ended for good, or belongs to
    /// another day while a conversation lasts a day): the day's session goes on, else a new one.
    pub fn assistant_open(self: &Arc<Self>) -> Result<u64, String> {
        let _opening = self.assistant_opening.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        // The record as it was when this conversation's counter was read: a clear and a resume move
        // both under the same lock, so one that comes while the chat opens is always seen below.
        let (settings, folder, tab, mut epoch, record) = {
            let _writing = self.assistant_writing.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let record = self.assistant_record();
            let inner = self.lock();
            (inner.settings.assistant.clone(), folder_set(&inner), inner.assistant.tab, inner.assistant.epoch, record)
        };
        let folder = folder.filter(there);
        if !settings.on {
            return Err(t!("assistant.error.off"));
        }
        let folder = folder.ok_or_else(|| t!("assistant.error.folder"))?;
        let agent = Agent::parse(&settings.agent).unwrap_or_default();
        if !self.agent_on(agent) {
            return Err(t!("assistant.error.agentOff"));
        }
        let day = today();
        let fresh = |record: &Record| settings.keep == "always" || record.day == day;
        if let Some(id) = tab {
            match self.chat_pilot_state(id) {
                // A turn that goes on past midnight isn't cut: the new day's begins after it.
                Some(state) if !state.ended && same_path(&state.path, &folder) && (state.busy || record.as_ref().is_none_or(fresh)) => return Ok(id),
                _ => {
                    // This opening's own drop moves the counter by one; by more, another came too.
                    let dropped = self.assistant_drop();
                    if dropped != epoch + 1 {
                        return Err(t!("assistant.bar.failed"));
                    }
                    epoch = dropped;
                }
            }
        }

        let account = settings.account.clone().unwrap_or_else(|| crate::accounts::MAIN.to_string());
        let going_on = record.filter(|record| record.goes_on(&settings, agent, day)).map(|record| record.session);
        let open = |session: Option<String>| ChatOpen {
            agent,
            start: Some(ChatStart { model: settings.model.as_deref().and_then(Model::parse), mode: ChatMode::Default, effort: None }),
            codex: Some(CodexChatStart { model: settings.codex_model.as_deref().and_then(CodexModel::parse), mode: CodexChatMode::ReadOnly, effort: None }),
            account: Some(account.clone()),
            session,
            exact: true,
            pilot: true,
            ..ChatOpen::default()
        };
        let program = chat_program_of(agent)?;
        let view = match self.open_chat_as(&folder, open(going_on.clone()), program.clone(), Some(NAME.to_string()), true, true) {
            Ok(view) => view,
            // Its log gone, or one it can't be sure of: a new conversation.
            Err(_) if going_on.is_some() => self.open_chat_as(&folder, open(None), program, Some(NAME.to_string()), true, true)?,
            Err(error) => return Err(error),
        };
        {
            let mut inner = self.lock();
            // Turned off, cleared, set otherwise or moved to another folder while it opened: the
            // chat it opened goes, and the message with it.
            let still = inner.assistant.epoch == epoch && inner.settings.assistant.on && runs_as(&inner.settings.assistant) == runs_as(&settings) && folder_set(&inner).is_some_and(|now| same_path(&now, &folder));
            if !still {
                drop(inner);
                self.close_terminal(view.id);
                return Err(t!("assistant.bar.failed"));
            }
            inner.assistant.tab = Some(view.id);
            inner.assistant.proposal = None;
            inner.assistant.notice = None;
        }
        self.assistant_note(view.id, &settings.account, agent, going_on.is_none().then_some(day));
        self.notify();
        Ok(view.id)
    }

    /// Writes down the session of Delta's chat `id`, for the next start: the day it began on is
    /// `began`, or the one the record has.
    fn assistant_note(&self, id: u64, account: &Option<String>, agent: Agent, began: Option<u64>) {
        let Some(session) = self.chat_pilot_state(id).map(|state| state.session) else {
            return;
        };
        // Read, checked and written under one lock, which a clear takes too: a chat let go
        // meanwhile (cleared, closed) writes nothing over the record of the one after it.
        let _writing = self.assistant_writing.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if self.lock().assistant.tab != Some(id) {
            return;
        }
        let was = self.assistant_record();
        let day = began.or_else(|| was.as_ref().filter(|record| record.session == session).map(|record| record.day)).unwrap_or_else(today);
        let base = was.clone().unwrap_or(Record { day, session: String::new(), agent, account: account.clone(), past: Vec::new(), brief: None });
        let record = Record { agent, account: account.clone(), ..base }.moved_on(session, day, today());
        if was.as_ref() == Some(&record) {
            return;
        }
        self.assistant_write(&record);
    }

    /// Delta's chat `id` took a session other than `was` (Codex gave its thread's id): the record
    /// names it from then on, with the day its conversation began.
    pub(super) fn assistant_adopted(&self, id: u64, was: &str) {
        let (account, agent) = {
            let inner = self.lock();
            if inner.assistant.tab != Some(id) {
                return;
            }
            (inner.settings.assistant.account.clone(), Agent::parse(&inner.settings.assistant.agent).unwrap_or_default())
        };
        let began = self.assistant_record().filter(|record| record.session == was).map(|record| record.day);
        self.assistant_note(id, &account, agent, began);
    }

    /// A message to Delta, from the bar: its chat opened first when it has none.
    pub fn assistant_send(self: &Arc<Self>, message: crate::chat::wire::ChatOutgoing) -> Result<u64, String> {
        let id = self.assistant_open()?;
        self.chat_send(id, message)?;
        // A Codex thread's id is Codex's to give: written down once it gave it.
        let (account, agent) = {
            let inner = self.lock();
            (inner.settings.assistant.account.clone(), Agent::parse(&inner.settings.assistant.agent).unwrap_or_default())
        };
        self.assistant_note(id, &account, agent, None);
        Ok(id)
    }

    /// The bar taken (its field focused, ⌘J): Delta's chat opened in the background when there is
    /// none, so the first message finds it up; nothing is sent. One open, asleep or not, is left as
    /// it is, and the opening lock makes any number of calls open one chat. Nothing when Delta
    /// can't run now (off, no projects folder, its agent off): the bar says why.
    pub fn assistant_warm(self: &Arc<Self>) -> Result<Option<u64>, String> {
        let (tab, folder) = {
            let inner = self.lock();
            let set = &inner.settings.assistant;
            let agent = Agent::parse(&set.agent).unwrap_or_default();
            if !set.on || !super::agents::agent_on(&inner, agent) {
                return Ok(None);
            }
            (inner.assistant.tab, folder_set(&inner))
        };
        if folder.filter(there).is_none() {
            return Ok(None);
        }
        if let Some(tab) = tab.filter(|tab| self.chat_pilot_state(*tab).is_some_and(|state| !state.ended)) {
            return Ok(Some(tab));
        }
        self.assistant_open().map(Some)
    }

    /// "… hep kendin yap" on Delta's card: the kind of act `group` is done by Delta at once from
    /// now on (Settings › Asistan's row, `AssistantAllow`), only from "ask": a kind switched off
    /// stays off.
    pub fn assistant_always(&self, group: &str) -> Result<(), String> {
        let changed = {
            let mut inner = self.lock();
            let allow = &mut inner.settings.assistant.allow;
            let asks = allow.of(group) == "ask";
            let slot = match group {
                "tabs" => &mut allow.tabs,
                "servers" => &mut allow.servers,
                "board" => &mut allow.board,
                "laps" => &mut allow.laps,
                "app" => &mut allow.app,
                _ => return Err(t!("assistant.edit.refused")),
            };
            if asks {
                *slot = "self".into();
            }
            asks
        };
        if changed {
            self.save_settings();
            self.notify();
        }
        Ok(())
    }

    /// A new conversation: the chat closes and the record names no session to go on with; the
    /// next message opens a new one. The one cleared stays apart among the earlier ones.
    pub fn assistant_clear(&self) {
        // The chat let go and the record moved on under one lock, which an opening takes to read
        // both (`assistant_open`); the chat is closed outside it.
        let tab = {
            let _writing = self.assistant_writing.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let tab = self.lock().assistant.let_go();
            if let Some(record) = self.assistant_record() {
                let day = record.day;
                self.assistant_write(&record.moved_on(String::new(), day, today()));
            }
            tab
        };
        if let Some(tab) = tab {
            self.close_terminal(tab);
        }
        self.notify();
    }

    /// Where `agent` keeps the logs of Delta's sessions under its account `account` (none: the
    /// main one), Delta running in `folder`; none for an account Pitwall no longer lists.
    fn assistant_logs(&self, agent: Agent, account: Option<&str>, folder: &str) -> Option<Logs> {
        let account = account.filter(|id| *id != crate::accounts::MAIN);
        let inner = self.lock();
        Some(match agent {
            Agent::Claude => {
                let root = match account {
                    None => self.cfg.claude_dir.clone(),
                    Some(id) => PathBuf::from(&inner.settings.accounts.others.iter().find(|each| each.id == id)?.dir).join("projects"),
                };
                Logs::Claude(root.join(crate::claude::encode_project_path(folder)))
            }
            Agent::Codex => Logs::Codex(match account {
                None => self.cfg.codex_home.clone(),
                Some(id) => PathBuf::from(&inner.settings.agents.codex.accounts.others.iter().find(|each| each.id == id)?.dir),
            }),
        })
    }

    /// The log of Delta's Claude session `session` under the account it runs with, and when it last
    /// changed: an account whose `projects` is its own keeps it there, and not where the sessions
    /// of the others are looked for (`session_log`).
    pub(super) fn assistant_claude_log(&self, account: Option<&str>, folder: &str, session: &str) -> Option<(PathBuf, u64)> {
        let logs = self.assistant_logs(Agent::Claude, account, folder)?;
        let log = Self::assistant_log_of(&logs, session)?;
        let at = modified_ms(&log)?;
        Some((log, at))
    }

    /// The log of Delta's session `session` where `logs` says, while it is there. Names are
    /// compared; nothing is read.
    fn assistant_log_of(logs: &Logs, session: &str) -> Option<PathBuf> {
        if !crate::start::is_uuid(session) {
            return None;
        }
        match logs {
            Logs::Claude(dir) => Some(dir.join(format!("{session}.jsonl"))).filter(|log| log.is_file()),
            Logs::Codex(home) => crate::codex::find_rollout(home, session),
        }
    }

    /// Delta's conversations for the bar's list: the one open and those its record names, each
    /// only while its log is there under the agent and the account Delta runs with now (so none of
    /// another agent's or account's, which it couldn't go on with), the latest first. Of each log
    /// only its name is read (Claude's `custom-title` and `ai-title` lines, Codex's
    /// `session_index.jsonl`) and when its last message was (the last line's time, or the file's),
    /// as the list opens: never a message, and nothing kept or logged.
    pub fn assistant_past(&self) -> Vec<AssistantPast> {
        let (set, folder) = {
            let inner = self.lock();
            (inner.settings.assistant.clone(), folder_set(&inner))
        };
        let folder = folder.filter(there);
        let agent = Agent::parse(&set.agent).unwrap_or_default();
        let Some(folder) = folder.filter(|_| set.on && self.agent_on(agent)) else {
            return Vec::new();
        };
        let Some(logs) = self.assistant_logs(agent, set.account.as_deref(), &folder) else {
            return Vec::new();
        };
        let record = self.assistant_record();
        let day = today();
        let open = self.assistant_session().or_else(|| record.as_ref().filter(|record| record.goes_on(&set, agent, day)).map(|record| record.session.clone()));

        // Each session once with the day it began on: the open one, the record's, then the earlier
        // ones, the newest first.
        let mut wanted: Vec<(String, u64)> = Vec::new();
        let mut add = |session: &str, began: u64| {
            if !session.is_empty() && !wanted.iter().any(|(have, _)| have == session) {
                wanted.push((session.to_string(), began));
            }
        };
        if let Some(open) = &open {
            add(open, record.as_ref().filter(|record| &record.session == open).map_or(day, |record| record.day));
        }
        if let Some(record) = &record {
            add(&record.session, record.day);
            for past in record.past.iter().rev() {
                add(&past.session, past.day);
            }
        }

        // A record Pitwall didn't write for a while names older ones still: they are let go here
        // too, but for the one open.
        let since = day.saturating_sub(PAST_DAYS * DAY_MS);
        wanted.retain(|(session, began)| *began >= since || open.as_deref() == Some(session.as_str()));

        // A Codex home's rollouts are listed once, those written since the oldest the record keeps.
        let (rollouts, names) = match &logs {
            Logs::Codex(home) => (crate::codex::rollouts_since(home, day.saturating_sub((PAST_DAYS + 1) * DAY_MS)), crate::codex::session_names(home)),
            Logs::Claude(_) => (Vec::new(), HashMap::new()),
        };
        let mut out: Vec<AssistantPast> = wanted
            .into_iter()
            .filter(|(session, _)| crate::start::is_uuid(session))
            .filter_map(|(session, began)| {
                let (title, at) = match &logs {
                    Logs::Claude(dir) => {
                        let log = dir.join(format!("{session}.jsonl"));
                        let size = fs::metadata(&log).ok().filter(fs::Metadata::is_file)?.len();
                        let brief = crate::claude::log_brief(&log, size).unwrap_or_default();
                        (brief.title, brief.at.or_else(|| modified_ms(&log)))
                    }
                    Logs::Codex(_) => {
                        let rollout = rollouts.iter().find(|file| file.file_name().is_some_and(|name| name.to_string_lossy().contains(session.as_str())))?;
                        (names.get(&session).cloned(), modified_ms(rollout))
                    }
                };
                Some(AssistantPast { open: open.as_deref() == Some(session.as_str()), session, title, at, day: began })
            })
            .collect();
        out.sort_by_key(|past| std::cmp::Reverse(past.at.unwrap_or(past.day)));
        out
    }

    /// Delta goes on with its earlier conversation `session` (the bar's list): refused for a
    /// session its record doesn't name or whose log isn't there under the agent and the account it
    /// runs with now. Its chat closes, as a new conversation's does, and the record names that
    /// session from today on, the one open before kept among the earlier ones; the bar's next
    /// opening of the chat goes on with it.
    pub fn assistant_resume(&self, session: &str) -> Result<(), String> {
        let (set, folder) = {
            let inner = self.lock();
            (inner.settings.assistant.clone(), folder_set(&inner))
        };
        let folder = folder.filter(there);
        if !set.on {
            return Err(t!("assistant.error.off"));
        }
        let folder = folder.ok_or_else(|| t!("assistant.error.folder"))?;
        let agent = Agent::parse(&set.agent).unwrap_or_default();
        if !self.agent_on(agent) {
            return Err(t!("assistant.error.agentOff"));
        }
        // The record read, checked and moved on under its own lock, the open chat let go with it,
        // as a clear does; the chat is closed outside it.
        let tab = {
            let _writing = self.assistant_writing.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            let record = self.assistant_record().filter(|record| record.sessions().contains(session)).ok_or_else(|| t!("assistant.past.gone"))?;
            let logs = self.assistant_logs(agent, set.account.as_deref(), &folder).ok_or_else(|| t!("assistant.past.gone"))?;
            Self::assistant_log_of(&logs, session).ok_or_else(|| t!("assistant.past.gone"))?;
            let tab = self.lock().assistant.let_go();
            let day = today();
            self.assistant_write(&Record { agent, account: set.account.clone(), ..record }.moved_on(session.to_string(), day, day));
            tab
        };
        if let Some(tab) = tab {
            self.close_terminal(tab);
        }
        self.notify();
        Ok(())
    }

    /// Settings › Asistan's form. Turned off, its chat closes and its card goes; a change of what
    /// it runs as (the agent, the account, a model, its instructions) closes the chat, whose
    /// session the next message goes on with as the new settings say.
    pub fn assistant_set(self: &Arc<Self>, settings: crate::settings::AssistantSettings) -> Result<(), String> {
        let settings = settings.checked();
        let (before, tab) = {
            let mut inner = self.lock();
            let before = std::mem::replace(&mut inner.settings.assistant, settings.clone());
            if !settings.on {
                inner.assistant.notice = None;
            }
            // The calendar's two days are Delta's only while it reads them.
            if !(settings.on && settings.reads.calendar) {
                inner.day_events = None;
            }
            // The chat is let go with the settings it ran as: no message meant for the new ones
            // finds it.
            let left = !settings.on || runs_as(&before) != runs_as(&settings);
            let tab = left.then(|| inner.assistant.let_go()).flatten();
            (before, tab)
        };
        self.save_settings();
        if let Some(tab) = tab {
            self.close_terminal(tab);
        }
        if before.on != settings.on {
            self.radio_follow();
        }
        // The calendar's two days are read for Delta from now on, or let go.
        if (before.on && before.reads.calendar) != (settings.on && settings.reads.calendar) {
            self.calendar_read();
        }
        self.notify();
        Ok(())
    }

    /// The bar told its notice: it isn't told again.
    pub fn assistant_notice_seen(&self) {
        self.lock().assistant.notice = None;
        self.notify();
    }

    /// The account `id` of `agent` was removed: Delta, set to it, goes to the main account, and the
    /// bar says so once.
    pub(super) fn assistant_account_gone(&self, agent: Agent, id: &str) -> bool {
        let tab = {
            let mut inner = self.lock();
            let set = &mut inner.settings.assistant;
            if Agent::parse(&set.agent).unwrap_or_default() != agent || set.account.as_deref() != Some(id) {
                return false;
            }
            set.account = None;
            if inner.settings.assistant.on {
                inner.assistant.notice = Some("account");
            }
            inner.assistant.let_go()
        };
        if let Some(tab) = tab {
            self.close_terminal(tab);
        }
        self.save_settings();
        true
    }

    /// `agent` was turned off: Delta, run by it, goes to the other agent while that one is on (its
    /// main account, the bar saying so once); else it stays set as it is and tells why it can't
    /// run. Its chat and its card go either way: an agent that is off runs nothing.
    pub(super) fn assistant_agent_off(&self, agent: Agent) {
        let other = Agent::ALL.into_iter().find(|other| *other != agent);
        let (moved, tab) = {
            let mut inner = self.lock();
            let set = &inner.settings.assistant;
            if !set.on || Agent::parse(&set.agent).unwrap_or_default() != agent {
                return;
            }
            let moved = match other.filter(|other| super::agents::agent_on(&inner, *other)) {
                Some(other) => {
                    inner.settings.assistant.agent = other.id().to_string();
                    inner.settings.assistant.account = None;
                    inner.assistant.notice = Some("agent");
                    true
                }
                None => false,
            };
            (moved, inner.assistant.let_go())
        };
        if let Some(tab) = tab {
            self.close_terminal(tab);
        }
        if moved {
            self.save_settings();
        }
        self.notify();
    }
}

/// Whether the account `id` of `agent` Delta is set to is there: the main one always is, another
/// while Pitwall lists it.
fn account_there(inner: &Inner, agent: Agent, id: Option<&str>) -> bool {
    let Some(id) = id else {
        return true;
    };
    let accounts = match agent {
        Agent::Claude => &inner.settings.accounts,
        Agent::Codex => &inner.settings.agents.codex.accounts,
    };
    accounts.others.iter().any(|account| account.id == id)
}

impl Core {
    /// `line` added to the user's own words in Delta's instructions (`remember`, which the user
    /// ticked on Delta's card): the settings written, and its instructions' file with them. Its
    /// chat took its instructions as it started, so the line holds from its next start on; the
    /// chat isn't closed for it, being the one that asked.
    pub(super) fn assistant_remember(&self, line: &str) -> Result<(), String> {
        {
            let mut inner = self.lock();
            let own = inner.settings.assistant.prompt.trim_end();
            let prompt = if own.is_empty() { line.to_string() } else { format!("{own}\n{line}") };
            if prompt.chars().count() > crate::settings::ASSISTANT_PROMPT_MAX {
                return Err(format!(
                    "The user's own words would pass their {} characters with it: nothing was added. Ask them to shorten them in Settings › Asistan.",
                    crate::settings::ASSISTANT_PROMPT_MAX
                ));
            }
            inner.settings.assistant.prompt = prompt;
        }
        self.save_settings();
        if let Ok(dir) = self.assistant_folder() {
            if let Err(error) = super::restore::write_private(&dir.join("prompt.md"), &self.assistant_prompt(Agent::Claude)) {
                eprintln!("[pitwall] delta: {error}");
            }
        }
        self.notify();
        Ok(())
    }

    /// The morning brief (Settings › Asistan): once a day at its time, while Pitwall runs, a fixed
    /// message of Pitwall's goes to Delta in the user's language, asking for the day's brief. It
    /// goes off this thread, as a message from the bar would.
    pub(super) fn assistant_brief_due(self: &Arc<Self>) {
        let Some(at) = self.assistant_brief_take(now_ms()) else {
            return;
        };
        let core = Arc::clone(self);
        thread::spawn(move || {
            let text = format!("{BRIEF_MARK} {at}\n{}", t!("assistant.brief.message"));
            let message = crate::chat::wire::ChatOutgoing { text, images: Vec::new(), documents: Vec::new(), priority: "next".into(), pasted: false };
            if let Err(error) = core.assistant_send(message) {
                eprintln!("[pitwall] delta brief: {error}");
            }
        });
    }

    /// Whether the morning brief is due at `now`, and its time when it is: on, Delta on with its
    /// folder, its agent and its account there, `now` within the hour after the day's time
    /// (`BRIEF_LATE`: a time missed while Pitwall was closed or the Mac slept is made up within it,
    /// else that day goes without), and none asked that day. The day is written into Delta's
    /// record before anything goes, so it never goes twice; one that can't be written doesn't go.
    pub(super) fn assistant_brief_take(&self, now: u64) -> Option<String> {
        let (set, folder, briefed) = {
            let inner = self.lock();
            let set = &inner.settings.assistant;
            if !(set.on && set.brief.on) {
                return None;
            }
            let agent = Agent::parse(&set.agent).unwrap_or_default();
            if !super::agents::agent_on(&inner, agent) || !account_there(&inner, agent, set.account.as_deref()) {
                return None;
            }
            (set.clone(), inner.settings.projects_dir.clone(), inner.assistant.briefed)
        };
        let (date, _) = super::laps::when::date_of(now);
        let at = super::laps::when::on_day(&super::laps::When::Daily { at: set.brief.at.clone(), days: Vec::new() }, &date).into_iter().next()?;
        if now < at || now >= at.saturating_add(BRIEF_LATE) {
            return None;
        }
        let day = crate::clock::local_day(now).0;
        // The folder is looked for only now, off the core's lock: a slow disk holds nothing up.
        if briefed == Some(day) || !folder.is_some_and(|dir| !dir.trim().is_empty() && Path::new(&dir).is_dir()) {
            return None;
        }
        // Taken in memory first: a second look meanwhile finds it taken.
        self.lock().assistant.briefed = Some(day);
        let agent = Agent::parse(&set.agent).unwrap_or_default();
        // Read and written under the record's own lock, as a clear and a new session write it: a
        // clear or a new conversation meanwhile is never written back over.
        let _writing = self.assistant_writing.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let record = match self.assistant_record() {
            Some(record) if record.brief == Some(day) => return None,
            Some(record) => Record { brief: Some(day), ..record },
            None => Record { day, session: String::new(), agent, account: set.account.clone(), past: Vec::new(), brief: Some(day) },
        };
        self.assistant_write(&record).then_some(set.brief.at)
    }

    /// Delta's own tokens and cost (Settings › Asistan), today's and the last seven days', from its
    /// sessions' logs alone (`Record` and the open one): of Claude's, the counts `spend.rs` reads;
    /// of Codex's, those `codex_spend.rs` reads; nothing of an agent that is off. Held in memory
    /// for a minute, never written down.
    pub fn assistant_cost(&self) -> AssistantCost {
        if let Some((at, cost)) = &self.lock().assistant.cost {
            if at.elapsed() < COST_FOR {
                return cost.clone();
            }
        }
        let sessions: Vec<String> = self.assistant_sessions().into_iter().filter(|id| crate::start::is_uuid(id)).collect();
        let now = now_ms();
        let (today, until, _) = crate::clock::local_day(now);
        let mut days = vec![today];
        while days.len() < COST_DAYS {
            let before = days.last().copied().unwrap_or(today);
            days.push(crate::clock::local_day(before.saturating_sub(1)).0);
        }
        let from = days.last().copied().unwrap_or(today);

        let mut cost = AssistantCost::default();
        if !sessions.is_empty() && self.agent_on(Agent::Claude) {
            let logs = self.assistant_claude_logs(&sessions);
            let spend = crate::spend::Spend::over(self.cfg.claude_dir.clone(), &logs, from, until);
            cost.today.add(spend.since(today));
            cost.week.add(spend.since(from));
        }
        let homes = if sessions.is_empty() { Vec::new() } else { self.codex_homes() };
        if !homes.is_empty() {
            // Every rollout written in the week, wherever it began: a thread gone on with for longer
            // than a week writes into the folder of the day it began.
            let own = |path: &PathBuf| path.file_name().and_then(|name| name.to_str()).is_some_and(|name| sessions.iter().any(|id| name.contains(id.as_str())));
            let files: Vec<PathBuf> = homes.iter().flat_map(|home| crate::codex::rollouts_since(home, from)).filter(own).collect();
            let spend = crate::codex_spend::CodexSpend::over(from, until, &files);
            cost.today.add(spend.since(today));
            cost.week.add(spend.since(from));
        }
        self.lock().assistant.cost = Some((Instant::now(), cost.clone()));
        cost
    }

    /// The logs of Delta's Claude `sessions`: in the folder Claude Code keeps for the projects
    /// folder, or for one it was before, under the main account's `projects` and under each other
    /// account's that has its own. Names are looked for; nothing else there is read.
    fn assistant_claude_logs(&self, sessions: &[String]) -> Vec<PathBuf> {
        let others = self.lock().settings.accounts.others.iter().map(|account| PathBuf::from(&account.dir).join("projects")).collect::<Vec<_>>();
        let main = fs::canonicalize(&self.cfg.claude_dir).ok();
        let mut roots = vec![self.cfg.claude_dir.clone()];
        roots.extend(others.into_iter().filter(|root| root.is_dir() && fs::canonicalize(root).ok() != main));
        let mut logs = Vec::new();
        for root in roots {
            let folders: Vec<PathBuf> = fs::read_dir(&root).into_iter().flatten().flatten().map(|entry| entry.path()).collect();
            for session in sessions {
                let file = format!("{session}.jsonl");
                logs.extend(folders.iter().map(|folder| folder.join(&file)).filter(|log| log.is_file()));
            }
        }
        logs
    }
}

/// What runs with an account of Pitwall's, for the dialog that removes it: Delta, and the laps'
/// jobs by name. Each goes to the main account once the account is removed (`Core::account_gone`).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountUses {
    pub assistant: bool,
    pub laps: Vec<String>,
}

impl Core {
    /// What runs with the account `id` of `agent`.
    pub fn account_uses(&self, agent: Agent, id: &str) -> AccountUses {
        let assistant = {
            let inner = self.lock();
            let set = &inner.settings.assistant;
            Agent::parse(&set.agent).unwrap_or_default() == agent && set.account.as_deref() == Some(id)
        };
        AccountUses { assistant, laps: self.laps_using(agent, id) }
    }

    /// The account `id` of `agent` was removed: Delta and the laps' jobs set to it go to the main
    /// account.
    pub fn account_gone(&self, agent: Agent, id: &str) {
        let moved = self.assistant_account_gone(agent, id);
        self.laps_account_gone(agent, id);
        if moved {
            self.notify();
        }
    }
}

/// The flags of Delta's Claude beside a chat's: `prompt` its instructions' file, `config` its MCP
/// configuration's.
pub(super) fn assistant_flags(prompt: &Path, config: &Path) -> Vec<String> {
    let path = |path: &Path| path.to_string_lossy().into_owned();
    [
        "--tools",
        "Read,Grep,Glob",
        "--setting-sources",
        "user",
        "--strict-mcp-config",
        "--mcp-config",
        &path(config),
        "--allowedTools",
        "mcp__pitwall",
        "--permission-mode",
        "dontAsk",
        "--append-system-prompt-file",
        &path(prompt),
    ]
    .into_iter()
    .map(str::to_string)
    .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 24 * 60 * 60 * 1000;

    fn record(session: &str, day: u64) -> Record {
        Record { day, session: session.into(), agent: Agent::Claude, account: None, past: Vec::new(), brief: None }
    }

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

    /// Delta goes on only with an earlier conversation of its own: a session its record doesn't
    /// name is refused, its log there or not, and nothing is written; its own takes the record's
    /// place from today, the one open before kept among the earlier ones.
    #[test]
    fn resuming_takes_only_deltas_own_and_keeps_the_open_one() {
        let tmp = tempfile::tempdir().unwrap();
        let core = core_in(tmp.path());
        let projects = tmp.path().join("projects");
        fs::create_dir_all(&projects).unwrap();
        let mut settings = core.settings();
        settings.projects_dir = Some(projects.to_string_lossy().into_owned());
        settings.assistant.on = true;
        core.set_settings(settings);

        let (open, earlier, foreign) = ("0b5e7c1a-0000-4000-8000-0000000000e1", "0b5e7c1a-0000-4000-8000-0000000000e2", "0b5e7c1a-0000-4000-8000-0000000000e3");
        let day = today();
        assert!(core.assistant_write(&Record { past: vec![Past { session: earlier.into(), day: day - DAY }], ..record(open, day) }));
        // Each has its log where Delta's Claude keeps them, the foreign one too.
        let logs = core.cfg.claude_dir.join(crate::claude::encode_project_path(&projects.to_string_lossy()));
        fs::create_dir_all(&logs).unwrap();
        for session in [open, earlier, foreign] {
            fs::write(logs.join(format!("{session}.jsonl")), "{}\n").unwrap();
        }

        assert!(core.assistant_resume(foreign).is_err(), "a session that isn't Delta's is refused");
        assert!(core.assistant_resume("../../elsewhere").is_err());
        assert_eq!(core.assistant_record().map(|record| record.session), Some(open.to_string()), "nothing was written");

        core.assistant_resume(earlier).unwrap();
        let record = core.assistant_record().unwrap();
        assert_eq!((record.session.as_str(), record.day), (earlier, day));
        assert_eq!(record.past.iter().map(|past| past.session.as_str()).collect::<Vec<_>>(), [open], "the one open before stays among the earlier ones");
    }

    /// Delta's sessions stay apart once their chat closed: a new one, a cleared conversation and
    /// another day's keep the one before among the earlier ones, each once, until it is
    /// `PAST_DAYS` old, the newest `PAST_MOST` at most.
    #[test]
    fn earlier_sessions_stay_apart_until_a_week_old() {
        let today = 100 * DAY;
        let cleared = record("a", today - DAY).moved_on("b".into(), today, today).moved_on(String::new(), today, today);
        assert_eq!(cleared.session, "", "a cleared conversation names none to go on with");
        assert_eq!(cleared.sessions(), HashSet::from(["a".to_string(), "b".to_string()]));

        let again = cleared.moved_on("c".into(), today, today).moved_on("c".into(), today, today).moved_on("b".into(), today, today);
        assert_eq!(again.past.iter().map(|past| past.session.as_str()).collect::<Vec<_>>(), ["a", "c"], "each once, never the open one");

        let later = record("old", today - (PAST_DAYS + 1) * DAY).moved_on("new".into(), today, today).moved_on("newer".into(), today, today);
        assert_eq!(later.sessions(), HashSet::from(["new".to_string(), "newer".to_string()]), "one begun over a week ago is let go");

        let many = (0..PAST_MOST + 6).fold(record("s0", today), |record, n| record.moved_on(format!("s{}", n + 1), today, today));
        assert_eq!(many.past.len(), PAST_MOST);
        assert_eq!(many.past.last().map(|past| past.session.as_str()), Some(format!("s{}", PAST_MOST + 5).as_str()), "the newest are kept");
    }
}
