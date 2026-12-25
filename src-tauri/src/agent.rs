//! The coding agents Pitwall follows, starts and counts: Claude Code and Codex today, more later.
//! Each is a word of a fixed list (`Agent`) with a module of its own (`agent/claude.rs`,
//! `agent/codex.rs`) that holds what tells it from another (`Profile`: its name, a brand never
//! translated, its home folder, what Pitwall can do with it) and the words it is started with
//! (`AgentModule`). A file that names no agent is Claude's: every file written before there was a
//! second agent names none. A word of another agent's (`foreign`: one a newer Pitwall wrote) is
//! never taken for one of these: what names it is set aside where it is read, and written back as
//! it was (`AgentWord`).
//!
//! Which agents are on is the user's (`settings::AgentsSettings`, this Mac's own): Claude unless
//! turned off; another one found on this Mac is on until the user turns it off, and one the user
//! turned off is never turned on by Pitwall. An agent that is off is read for nothing
//! (`Core::agent_on`).
//!
//! Each agent's watch implements `AgentWatch`; the core merges the results of those that are on
//! (`core/claude_state.rs`: `merge_agents`), so whatever comes after (the snapshot, the board,
//! signals, the flag, the tower, the day's file) sees sessions, each with its `agent`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::claude::ScanResult;
use crate::settings::{AccountSettings, Settings};
use crate::start::Start;

pub mod antigravity;
pub mod claude;
pub mod codex;

/// A coding agent, by the word files and the window name it with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Agent {
    #[default]
    Claude,
    Codex,
    Antigravity,
}

impl Agent {
    /// Every agent, in the order the window lists them.
    pub const ALL: [Self; 3] = [Self::Claude, Self::Codex, Self::Antigravity];

    /// What tells it from another agent, as data.
    pub fn profile(self) -> &'static Profile {
        self.module().profile()
    }

    /// What only its own module knows how to do.
    pub fn module(self) -> &'static dyn AgentModule {
        match self {
            Self::Claude => &claude::Claude,
            Self::Codex => &codex::Codex,
            Self::Antigravity => &antigravity::Antigravity,
        }
    }

    /// The word files, the window and the day's file name it with.
    pub fn id(self) -> &'static str {
        self.profile().id
    }

    /// Its name: a brand, the same in every language.
    pub fn name(self) -> &'static str {
        self.profile().name
    }

    /// One of the list, or nothing.
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|agent| agent.id() == text)
    }

    pub fn is_claude(&self) -> bool {
        *self == Self::Claude
    }

    /// What Pitwall can do with it. A capability an agent lacks shows nothing for it in the
    /// window, never a control that does nothing.
    pub fn caps(self) -> Caps {
        self.profile().caps
    }

    /// Its home folder under the user's home `home`: Claude Code's `~/.claude`; Codex's
    /// `$CODEX_HOME` when it is set, else `~/.codex`.
    pub fn home_in(self, home: &Path) -> PathBuf {
        let profile = self.profile();
        let named = profile.home_var.and_then(std::env::var_os).filter(|dir| !dir.is_empty());
        named.map(PathBuf::from).unwrap_or_else(|| home.join(profile.home))
    }

    /// Its home folder for the user Pitwall runs as (`dirs::home_dir`, as everywhere else).
    pub fn home(self) -> Option<PathBuf> {
        dirs::home_dir().map(|home| self.home_in(&home))
    }

    /// The `kind` of its sessions' events in the day's file (`core/activity.rs`): `claude`,
    /// `codex`. An older Pitwall skips a kind it doesn't know.
    pub fn day_kind(self) -> &'static str {
        self.id()
    }

    /// The `kind` of the day's file events that hold its week's limit (`week` for Claude, as
    /// before), and of those that hold its tokens (`spend`). Codex's have kinds of their own, so
    /// an older Pitwall never reads them as Claude's.
    pub fn week_kind(self) -> &'static str {
        self.profile().week_kind
    }

    pub fn spend_kind(self) -> &'static str {
        self.profile().spend_kind
    }

    /// The `kind` of a terminal tab that runs it (`TerminalView::kind`).
    pub fn tab_kind(self) -> &'static str {
        self.id()
    }

    /// The agent a terminal tab of `kind` runs; none for a shell.
    pub fn of_tab(kind: &str) -> Option<Self> {
        Self::parse(kind)
    }

    /// The agent whose chat the radio and the phone call `kind` (`Profile::chat_kind`).
    pub fn of_chat(kind: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|agent| agent.caps().chat && agent.profile().chat_kind == kind)
    }

    /// What is told of it says whose it is (`Profile::told_by`); of the others nothing had to,
    /// before there were agents.
    pub fn told_apart(self) -> bool {
        self.profile().told_by.is_some()
    }
}

/// Whatever a file says that isn't one of the words is Claude: another type, nothing at all. Where a
/// file may name an agent of a newer Pitwall, it is read as an `AgentWord` instead, never as this.
impl<'de> Deserialize<'de> for Agent {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(Value::deserialize(deserializer)?.as_str().and_then(Self::parse).unwrap_or_default())
    }
}

/// The word a file names an agent of another Pitwall by (one a newer version added): none of this
/// version's, and of an agent id's shape (a few lowercase letters, digits, `-` or `_`). Anything
/// else that isn't one of the words (another type, nothing, a word of another shape) is Claude, as
/// before.
pub fn foreign(value: &Value) -> Option<&str> {
    value.as_str().filter(|word| Agent::parse(word).is_none() && (1..=32).contains(&word.len()) && word.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'-' || byte == b'_'))
}

/// An agent as a file names it: one of this version's, or the word of another's (`foreign`),
/// which nothing here runs and which is written back as it was. Nothing, or anything else, is
/// Claude, as `Agent` reads it, and is written as Claude always was.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum AgentWord {
    Known(Agent),
    Foreign(String),
}

impl Default for AgentWord {
    fn default() -> Self {
        Self::Known(Agent::default())
    }
}

impl From<Agent> for AgentWord {
    fn from(agent: Agent) -> Self {
        Self::Known(agent)
    }
}

impl AgentWord {
    /// The agent it names, when it is one of this version's.
    pub fn known(&self) -> Option<Agent> {
        match self {
            Self::Known(agent) => Some(*agent),
            Self::Foreign(_) => None,
        }
    }

    /// The word of an agent this version doesn't know.
    pub fn foreign(&self) -> Option<&str> {
        match self {
            Self::Known(_) => None,
            Self::Foreign(word) => Some(word),
        }
    }

    pub fn is_claude(&self) -> bool {
        *self == Self::Known(Agent::Claude)
    }
}

impl Serialize for AgentWord {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            Self::Known(agent) => agent.serialize(serializer),
            Self::Foreign(word) => serializer.serialize_str(word),
        }
    }
}

/// Never refused: a word of another agent's is kept, anything else is read as `Agent` reads it.
impl<'de> Deserialize<'de> for AgentWord {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Ok(match foreign(&value) {
            Some(word) => Self::Foreign(word.to_string()),
            None => Self::Known(value.as_str().and_then(Agent::parse).unwrap_or_default()),
        })
    }
}

/// An agent a file may name or not (who added a card or a lap over the radio): one of this
/// version's, nothing for anything else, so that a word this version doesn't know leaves it the
/// user's, which the radio changes the least.
pub fn known_or_none<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Agent>, D::Error> {
    Ok(Value::deserialize(deserializer)?.as_str().and_then(Agent::parse))
}

/// `agent`'s fuel shown in the menu bar (`bar`), in the popover's foot (`popover`) and on the Overview
/// (`overview`) or not, each left as it is when none, in its part of the agents' settings (`AgentModule::show_fuel`). On is as
/// never said: the copy of the agents' part goes while it is the default.
pub(crate) fn show_fuel_in(all: &mut Settings, agent: Agent, bar: Option<bool>, popover: Option<bool>, overview: Option<bool>) -> bool {
    let part = all.agents.of_mut(agent);
    let said = |now: Option<bool>, was: Option<bool>| now.map_or(was, |on| (!on).then_some(false));
    part.fuel_in_bar = said(bar, part.fuel_in_bar);
    part.fuel_in_popover = said(popover, part.fuel_in_popover);
    part.fuel_in_overview = said(overview, part.fuel_in_overview);
    true
}

/// What Pitwall can do with an agent, as data the window draws from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Caps {
    /// Pitwall's hook can be installed into it: turns told the moment they happen.
    pub hook: bool,
    /// A permission wait can be told (through the hook).
    pub permission: bool,
    /// Pitwall starts sessions of it (a terminal tab, a board card).
    pub start: bool,
    /// A session that ended opens again (`--resume`, `resume`).
    pub resume: bool,
    /// A model, and a mode, can be picked for a session it starts (`start.rs`).
    pub models: bool,
    pub modes: bool,
    /// Its limits are read (the Fuel page).
    pub fuel: bool,
    /// Its tokens and their API-equivalent cost are counted.
    pub tokens: bool,
    /// More than one account (a home folder each).
    pub accounts: bool,
    /// The team radio can be one of its MCP servers.
    pub radio: bool,
    /// A session of it in VS Code can be brought up there.
    pub vscode: bool,
    /// It runs in a chat of Pitwall's (`core/chat.rs`).
    pub chat: bool,
    /// Delta runs on it (`core/assistant.rs`): a chat of its own with Pitwall's tools alone.
    pub assistant: bool,
    /// It answers in the background, read-only and with no tab (`AgentModule::background_args`,
    /// `once_args`): a lap's run there, a mail's draft.
    pub background: bool,
    /// Its models are asked of the agent itself (`agy models`, Codex's `model/list`): its
    /// profile's list is only what is offered until it answered.
    pub asks_models: bool,
    /// Its dialogs are read off its tab's screen, for the Overview's call and the phone to answer.
    pub dialogs: bool,
}

impl Caps {
    /// Pitwall follows its sessions (`docs/AJAN-KATLAMA.md`'s tier 2): it starts them, its hook
    /// tells their turns and an ended one opens again. What waits on a session's turn needs it: a
    /// board card given, one waiting for its refill, a lap, a tab the radio or Delta opens.
    pub fn follows(&self) -> bool {
        self.start && self.hook && self.resume
    }
}

/// Where Pitwall's hook stands in an agent: not installed; installed, but the agent hasn't run
/// it yet (Codex runs a hook only once the user trusted it in `/hooks`); or at work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum HookState {
    #[default]
    Missing,
    Waiting,
    Working,
}

/// One agent as the snapshot carries it (`Snapshot::agents`): every place that names or counts an
/// agent builds from this list.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentInfo {
    pub id: Agent,
    pub name: &'static str,
    /// It is followed: read, counted, offered in start menus.
    pub on: bool,
    /// It is installed on this Mac, as far as its home folder tells (Claude: always).
    pub found: bool,
    /// The user never said on or off (`AgentSettings::on` unset): it is on because it was found,
    /// and the user is yet to be told so once (`AgentSettings::told`).
    pub undecided: bool,
    pub caps: Caps,
    /// Pitwall's hook in it.
    pub hook: HookState,
    /// The hook is installed but isn't this version's (or runs an app that moved): installing
    /// it again puts it right.
    pub hook_outdated: bool,
    /// The words of its models and its modes, in the order they are offered (`Profile::models`,
    /// `Profile::modes`): the window offers these and no others.
    pub models: &'static [&'static str],
    pub modes: &'static [&'static str],
    /// Its sessions go on with another of its accounts (`Profile::moves`).
    pub moves: bool,
    /// It is on until the user turns it off and never told of as found (`Profile::presumed`).
    pub presumed: bool,
}

/// What tells one agent from another, as data: each agent's own module holds its one table
/// (`agent/claude.rs`, `agent/codex.rs`: `PROFILE`).
pub struct Profile {
    /// `Agent::id`.
    pub id: &'static str,
    /// `Agent::name`.
    pub name: &'static str,
    /// Its CLI, as the user's shell finds it on its `PATH`, and as its process is called.
    pub program: &'static str,
    /// What asks the CLI which version it is, a line for the user's shell.
    pub version: &'static str,
    /// Its home folder's name, under the user's home.
    pub home: &'static str,
    /// The variable that names its main home instead, when Pitwall was started with it. None for
    /// Claude: its main account is always `~/.claude`, whatever the app was given.
    pub home_var: Option<&'static str>,
    /// The variable another account's folder is given to it by; the main one never gets it from
    /// Pitwall.
    pub account_var: &'static str,
    /// `Agent::week_kind`, `Agent::spend_kind`.
    pub week_kind: &'static str,
    pub spend_kind: &'static str,
    /// The word what is told of it is told apart by: its sentences' keys (`core/signals.rs`:
    /// `agent_key`), its banners, its events on the phone's channel. None for Claude: its own were
    /// there first and name no agent, and they stay as they are.
    pub told_by: Option<&'static str>,
    /// The words its models and its modes go by, in the order they are offered, the mode of its own
    /// first (`AgentModule::take_model`, `take_mode`).
    pub models: &'static [&'static str],
    pub modes: &'static [&'static str],
    /// The word the radio and the phone open a chat of it by.
    pub chat_kind: &'static str,
    /// Who names a session it starts.
    pub session_id: SessionId,
    /// What it does over the radio is marked in the server's output: the marks say Claude.
    pub marks: bool,
    /// Its sessions go on with another account of its own (`core/account_move.rs`).
    pub moves: bool,
    /// It says where it stands before its first turn, so that a first job typed into it can be sent
    /// with nobody looking (`core/first_job.rs`).
    pub tells_early: bool,
    /// It is on until the user turns it off, looked for or not, and the user is never told that it
    /// was found: every Pitwall before there were agents followed it.
    pub presumed: bool,
    /// A day that holds none of its tokens is told with a count of none; without it, such a day
    /// tells nothing of it.
    pub empty_day: bool,
    /// The name it gives itself in an OSC 7501 report's `app` (the holder's `status.rs`): what a
    /// tab's program says of itself is shown for it alone. None: it says nothing so.
    pub status_app: Option<&'static str>,
    /// Its report says `done` when a turn ends (Claude Code's does): its `idle` is then a turn
    /// stopped (Esc) or a dialog closed, shown at once; without it, an `idle` may be a turn's end,
    /// which waits a moment for the hook's word of it (`core/terminal.rs`, `program_said`).
    pub status_done: bool,
    pub caps: Caps,
}

/// Who makes the id of a session an agent starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionId {
    /// Pitwall: the session takes the one it is given (`AgentModule::start_words`,
    /// `AgentModule::background_args`), known before it starts.
    Given,
    /// The agent itself, which tells it once it runs: in the background on the first line it says
    /// (`AgentModule::told_session`).
    Told,
}

/// What each agent's own module does for the rest of Pitwall (`agent/claude.rs`,
/// `agent/codex.rs`): its table, its part of the settings and the words it is started with. How
/// those are run (the user's shell, Windows' `cmd.exe`, the prompt in its variable) is the
/// terminal's (`core/terminal.rs`), the same for all. The caller makes sure a session id is one
/// (`is_session_id`) before it gets here. What the core asks of it besides is `core::AgentCore`
/// (`core/agents.rs`), which every module answers too.
pub trait AgentModule: crate::core::AgentCore {
    fn profile(&self) -> &'static Profile;
    /// Which agent it is: the one whose table is its own.
    fn agent(&self) -> Agent {
        Agent::ALL.into_iter().find(|agent| agent.profile().id == self.profile().id).expect("every module is an agent's")
    }
    /// Its accounts in the settings, its main one's name and the others: its part of the agents'
    /// settings (`AgentsSettings::of`) unless it keeps them elsewhere (Claude's, from before there
    /// were agents).
    fn accounts<'a>(&self, all: &'a Settings) -> &'a AccountSettings {
        &all.agents.of(self.agent()).accounts
    }
    fn accounts_mut<'a>(&self, all: &'a mut Settings) -> &'a mut AccountSettings {
        &mut all.agents.of_mut(self.agent()).accounts
    }
    /// Its radio's switch: Pitwall among its MCP servers.
    fn radio(&self, all: &Settings) -> bool {
        all.agents.of(self.agent()).radio
    }
    fn set_radio(&self, all: &mut Settings, on: bool) {
        all.agents.of_mut(self.agent()).radio = on;
    }
    /// Its fuel shows in the menu bar.
    fn fuel_in_bar(&self, all: &Settings) -> bool {
        all.agents.of(self.agent()).fuel_in_bar()
    }
    /// Shows its fuel in the menu bar (`bar`), in the popover's foot (`popover`) and on the
    /// Overview (`overview`) or not, each left as it is when none; false when that isn't set here (`Core::agent_set_fuel`).
    fn show_fuel(&self, _all: &mut Settings, _bar: Option<bool>, _popover: Option<bool>, _overview: Option<bool>) -> bool {
        false
    }
    /// The variables it is given another account's folder `dir` by (`accounts::env_of`); the main
    /// account's are none.
    fn account_env(&self, dir: &Path) -> Vec<(&'static str, OsString)> {
        vec![(self.profile().account_var, dir.into())]
    }
    /// A start of it from what was said in text (the window's choice, the radio's): each one of
    /// its lists, or its default.
    fn chosen(&self, model: Option<&str>, mode: Option<&str>) -> Start;
    /// `start` with the model of this word (`Profile::models`), or with the one the agent picks
    /// itself (none); false for any other word, `start` as it was.
    fn take_model(&self, start: &mut Start, model: Option<&str>) -> bool;
    /// `start` with the mode of this word (`Profile::modes`); false for any other, `start` as it was.
    fn take_mode(&self, start: &mut Start, mode: &str) -> bool;
    /// The words of the model and the mode `start` names, each none where it is the agent's own.
    fn named<'a>(&self, start: &'a Start) -> (Option<&'a str>, Option<&'static str>);
    /// A new session's command line, word by word: its program, then what `start` says, and
    /// `session`, the id the session takes where the agent can be given one.
    fn start_words(&self, start: Start, session: Option<&str>) -> Vec<String>;
    /// The line that opens `session` again, with what it is given of a start (`again`, or the
    /// whole of one for a session that moves).
    fn resume_words(&self, session: &str, start: Option<Start>) -> Vec<String>;
    /// What a session that is opened again by its id is told once more; `read_only`: it was
    /// started so that it writes nothing. None: its id alone.
    fn again(&self, read_only: bool) -> Option<Start>;
    /// The option that lets it read `folder`, which the line names by the environment variable
    /// `var`: the images its first prompt names are there. None: it reads them without one.
    #[cfg(unix)]
    fn images_flag(&self, folder: &Path, var: &str) -> Option<String>;
    /// The same on Windows, as arguments of `cmd.exe` (`terminal::start_command`), where no
    /// variable is read safely: only words nothing there takes apart. None: it is started without
    /// one, and asks before it reads the folder where it has to.
    #[cfg(any(windows, test))]
    fn images_words(&self, _folder: &str) -> Vec<String> {
        Vec::new()
    }
    /// The fixed words that let it call the radio's `page_shots` unasked, for a start whose prompt
    /// asks for it: the tool only looks, and a card given while nobody is there would wait on its
    /// permission. None: it asks for no tool that only reads.
    fn pages_words(&self) -> &'static [&'static str] {
        &[]
    }
    /// What it runs with in the background, after its program's name (`Start::background_args`).
    fn background_args(&self, start: Start, session: Option<&str>) -> Option<Vec<String>>;
    /// The session a run in the background told on the first line it said (`SessionId::Told`),
    /// unchecked: that line's kind and the id alone are read of it.
    fn told_session(&self, _line: &str) -> Option<String> {
        None
    }
    /// What it runs with in the background for one answer alone (`core/mail/agent.rs`), its session
    /// kept nowhere; `files`: it may read the folder it runs in. None where it has no such run.
    fn once_args(&self, _start: Start, _session: Option<&str>, _files: bool) -> Option<Vec<String>> {
        None
    }
    /// What a line of such a run's output is.
    fn heard(&self, _line: &str) -> Heard {
        Heard::Text
    }
    /// As `once_args`, for a run that reads the folder it runs in and answers in the JSON of
    /// `schema` (`core/second_eye/`). None where it has no such run.
    fn judge_args(&self, _start: Start, _session: Option<&str>, _schema: &Schema) -> Option<Vec<String>> {
        None
    }
    /// Takes in a line of such a run's output.
    fn judged(&self, _line: &str, _so_far: &mut Judged) {}
    /// What comes before a first prompt on its command line: `--` for most (the prompt is then
    /// one argument that no option can be read in), `agy`'s `-i`.
    fn prompt_flag(&self) -> &'static str {
        "--"
    }
}

/// The JSON schema an answer is held to, and what its run goes without (`AgentModule::judge_args`).
pub struct Schema<'a> {
    pub text: &'a str,
    /// The file that holds it, by its whole path.
    pub file: &'a Path,
    /// Its text may go on the command line: not to an npm install's `.cmd`, whose shell reads the
    /// quotes in it. What it is asked says the same shape in words.
    pub inline: bool,
    /// The files the run may not open, as patterns of an ignore file: for an agent that can be held
    /// to it (Claude).
    pub closed: &'a [String],
    /// The MCP servers its configuration gives it, which this run goes without: for an agent with no
    /// flag that leaves them all out (Codex).
    pub servers: &'a [String],
}

/// What a run held to a schema said so far.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Judged {
    /// The session it made for the run, unchecked.
    pub session: Option<String>,
    /// Its answer as it stands now, meant to be JSON.
    pub answer: Option<String>,
    /// The agent itself said that the run ended well: an answer without this was cut short.
    pub whole: bool,
    /// Its usage limit stopped it.
    pub limit: bool,
}

/// A line of what an agent says in a run of one answer (`AgentModule::once_args`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Heard {
    /// A line of its answer.
    Text,
    /// The session it made for the run, unchecked.
    Session(String),
    /// Its answer whole; a later one takes its place.
    Answer(String),
    /// Nothing of its answer.
    Nothing,
}

/// What each agent's watch does for the core, driven as `ClaudeWatch` is today: the projects to
/// follow, a full read of what the agent wrote for them, and where every session stands from what
/// was read so far. Events (hooks) and single files are each watch's own, outside the trait.
pub trait AgentWatch {
    fn agent(&self) -> Agent;
    /// The projects to follow; true when the list changed.
    fn set_listed(&mut self, paths: &[String]) -> bool;
    /// The one of them that holds its own folder alone, not the folders under it: the projects
    /// folder (`claude::holds`); true when it changed.
    fn set_alone(&mut self, folder: Option<&str>) -> bool;
    /// Reads what the agent wrote for the listed projects since it was last read.
    fn rescan(&mut self);
    /// A full read ran: nothing is known before.
    fn ready(&self) -> bool;
    /// Where every session stands, from what was read so far. Every `SessionState` it gives has
    /// `agent` set to `self.agent()`.
    fn evaluate(&mut self) -> ScanResult;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Files of today name no agent, and a newer Pitwall may name one this one doesn't know:
    /// either way the session, card or project is Claude's, and the file still reads.
    #[test]
    fn another_agents_word_is_kept_apart_and_anything_else_is_claude() {
        #[derive(Deserialize, Serialize)]
        struct Holder {
            #[serde(default)]
            agent: AgentWord,
        }
        let read = |json: serde_json::Value| serde_json::from_value::<Holder>(json).unwrap().agent;
        assert_eq!(read(serde_json::json!({})), AgentWord::Known(Agent::Claude));
        assert_eq!(read(serde_json::json!({ "agent": "codex" })), AgentWord::Known(Agent::Codex));
        // A newer Pitwall's agent is never one of these, and goes back into the file as it came.
        let foreign = read(serde_json::json!({ "agent": "opencode" }));
        assert_eq!((foreign.known(), foreign.foreign()), (None, Some("opencode")));
        assert_eq!(serde_json::to_value(Holder { agent: foreign }).unwrap(), serde_json::json!({ "agent": "opencode" }));
        for odd in [serde_json::json!("Codex"), serde_json::json!(" codex"), serde_json::json!(""), serde_json::json!("a".repeat(33)), serde_json::json!(7), serde_json::json!(null), serde_json::json!(["codex"])] {
            assert_eq!(read(serde_json::json!({ "agent": odd })), AgentWord::Known(Agent::Claude), "{odd}");
        }
        for agent in Agent::ALL {
            assert_eq!(serde_json::to_value(agent).unwrap(), serde_json::json!(agent.id()));
            assert_eq!(read(serde_json::json!({ "agent": agent.id() })), AgentWord::Known(agent));
            assert_eq!(serde_json::from_value::<Agent>(serde_json::json!(agent.id())).unwrap(), agent);
        }
        // Where no word of another agent's can be (none of the boundaries), `Agent` stays as it was.
        assert_eq!(serde_json::from_value::<Agent>(serde_json::json!("opencode")).unwrap(), Agent::Claude);
    }
}
