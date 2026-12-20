//! Codex: what tells it from another agent (`PROFILE`), the models and the modes a session of it
//! can start with, and the words of its command lines, each made here from those lists and a
//! session id Pitwall checked, never from what was read. A session in a tab always has
//! `--no-daemon`, so that its process stays the tab's own, under its shell; never an option that
//! skips Codex's approvals or its sandbox.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use super::{Agent, AgentModule, Caps, Heard, Profile, SessionId};
use crate::settings::{AccountSettings, AgentSettings, AgentsSettings, Settings};
use crate::start::Start;

pub const PROFILE: Profile = Profile {
    id: "codex",
    name: "Codex",
    program: "codex",
    version: "codex --version",
    home: ".codex",
    // Codex itself requires the folder to exist then.
    home_var: Some("CODEX_HOME"),
    account_var: "CODEX_HOME",
    week_kind: "codexWeek",
    spend_kind: "codexSpend",
    told_by: Some("codex"),
    models: &["gpt-6.1-sol", "gpt-6.1-terra", "gpt-6-astra", "gpt-6-luna"],
    modes: &["normal", "readOnly"],
    chat_kind: "codex-chat",
    session_id: SessionId::Told,
    marks: false,
    moves: false,
    presumed: false,
    empty_day: false,
    // Its permission waits come from the hook alone; nothing brings a session up inside VS Code's
    // Codex (CODEX.md, gap 8).
    caps: Caps { hook: true, permission: true, start: true, resume: true, models: true, modes: true, fuel: true, tokens: true, accounts: true, radio: true, vscode: false, chat: true, background: true },
};

pub struct Codex;

impl AgentModule for Codex {
    fn profile(&self) -> &'static Profile {
        &PROFILE
    }

    fn settings<'a>(&self, all: &'a AgentsSettings) -> &'a AgentSettings {
        &all.codex
    }

    fn settings_mut<'a>(&self, all: &'a mut AgentsSettings) -> &'a mut AgentSettings {
        &mut all.codex
    }

    fn accounts<'a>(&self, all: &'a Settings) -> &'a AccountSettings {
        &all.agents.codex.accounts
    }

    fn accounts_mut<'a>(&self, all: &'a mut Settings) -> &'a mut AccountSettings {
        &mut all.agents.codex.accounts
    }

    fn radio(&self, all: &Settings) -> bool {
        all.agents.codex.radio
    }

    fn set_radio(&self, all: &mut Settings, on: bool) {
        all.agents.codex.radio = on;
    }

    fn fuel_in_bar(&self, all: &Settings) -> bool {
        all.agents.codex.fuel_in_bar()
    }

    /// On is as never said: the copy of the agents' part goes while it is the default.
    fn show_fuel(&self, all: &mut Settings, bar: Option<bool>, popover: Option<bool>) -> bool {
        let part = &mut all.agents.codex;
        let said = |now: Option<bool>, was: Option<bool>| now.map_or(was, |on| (!on).then_some(false));
        part.fuel_in_bar = said(bar, part.fuel_in_bar);
        part.fuel_in_popover = said(popover, part.fuel_in_popover);
        true
    }

    fn chosen(&self, model: Option<&str>, mode: Option<&str>) -> Start {
        let codex = CodexStart { model: model.and_then(CodexModel::parse), mode: mode.and_then(CodexMode::parse).unwrap_or_default() };
        Start { agent: Agent::Codex, codex, ..Start::default() }
    }

    fn take_model(&self, start: &mut Start, model: Option<&str>) -> bool {
        let taken = model.map(CodexModel::parse);
        if taken == Some(None) {
            return false;
        }
        start.codex.model = taken.flatten();
        true
    }

    fn take_mode(&self, start: &mut Start, mode: &str) -> bool {
        let taken = CodexMode::parse(mode);
        start.codex.mode = taken.unwrap_or(start.codex.mode);
        taken.is_some()
    }

    fn named(&self, start: &Start) -> (Option<&'static str>, Option<&'static str>) {
        let mode = Some(start.codex.mode).filter(|mode| !mode.is_normal());
        (start.codex.model.map(CodexModel::id), mode.map(CodexMode::word))
    }

    /// `codex --no-daemon`, then the model and the mode of `start` (`CodexStart::args`). Codex
    /// takes no id for a new session: `session` is never among them.
    fn start_words(&self, start: Start, _session: Option<&str>) -> Vec<String> {
        let mut words = vec![PROFILE.program, "--no-daemon"];
        words.extend(start.codex.args());
        words.into_iter().map(str::to_string).collect()
    }

    /// `codex resume --no-daemon`, the mode it goes on in and the id: the mode alone, the model
    /// stays the session's own.
    fn resume_words(&self, session: &str, start: Option<Start>) -> Vec<String> {
        let mode = start.map(|start| start.codex.mode).unwrap_or_default();
        let mut words = vec![PROFILE.program, "resume", "--no-daemon"];
        words.extend(CodexStart { model: None, mode }.args());
        words.push(session);
        words.into_iter().map(str::to_string).collect()
    }

    /// Its sandbox, again each time: a Codex before 0.174.0 could let a read-only session write
    /// after its second resume. One that writes is left to Codex's own record.
    fn again(&self, read_only: bool) -> Option<Start> {
        read_only.then(|| Start { agent: Agent::Codex, codex: CodexStart { model: None, mode: CodexMode::ReadOnly }, ..Start::default() })
    }

    /// The folder as one of Codex's directories.
    #[cfg(unix)]
    fn images_flag(&self, _folder: &std::path::Path, var: &str) -> String {
        format!("--add-dir \"${var}\"")
    }

    /// `--no-daemon exec -s read-only -c approval_policy=never --skip-git-repo-check --json`, the
    /// model of its list and `-` (the prompt from stdin). Read-only whatever its mode says.
    fn background_args(&self, start: Start, _session: Option<&str>) -> Option<Vec<String>> {
        let mut args = vec!["--no-daemon", "exec", "-s", "read-only", "-c", NO_APPROVALS, "--skip-git-repo-check", "--json"];
        args.extend(start.codex.model.into_iter().flat_map(|model| ["-m", model.id()]));
        args.push("-");
        Some(args.into_iter().map(str::to_string).collect())
    }

    /// A `thread.started` line's.
    fn told_session(&self, line: &str) -> Option<String> {
        let line: ExecLine = serde_json::from_str(line).ok()?;
        (line.kind == "thread.started").then_some(line.thread_id?)
    }

    /// As `background_args`, its thread written down nowhere (`--ephemeral`). It reads the folder it
    /// runs in, whichever that is.
    fn once_args(&self, start: Start, session: Option<&str>, _files: bool) -> Option<Vec<String>> {
        let mut args = self.background_args(start, session)?;
        let at = args.iter().position(|arg| arg == "exec")?;
        args.insert(at + 1, "--ephemeral".to_string());
        Some(args)
    }

    /// Its answer is its last message.
    fn heard(&self, line: &str) -> Heard {
        let Ok(line) = serde_json::from_str::<ExecLine>(line) else {
            return Heard::Nothing;
        };
        let heard = match line.kind.as_str() {
            "thread.started" => line.thread_id.map(Heard::Session),
            "item.completed" => line.item.filter(|item| item.kind == "agent_message").and_then(|item| item.text).map(Heard::Answer),
            _ => None,
        };
        heard.unwrap_or(Heard::Nothing)
    }
}

/// One line of `codex exec --json`: its type, a thread's id, an item's type and text. Nothing else
/// of it is read.
#[derive(Deserialize)]
struct ExecLine {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    thread_id: Option<String>,
    #[serde(default)]
    item: Option<ExecItem>,
}

#[derive(Deserialize)]
struct ExecItem {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    text: Option<String>,
}

/// A Codex model, by the id Codex's `-m` takes. The list rots fast: a saved model no longer
/// listed starts with no flag, Codex's own choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum CodexModel {
    #[serde(rename = "gpt-6.1-sol")]
    Sol,
    #[serde(rename = "gpt-6.1-terra")]
    Terra,
    #[serde(rename = "gpt-6-astra")]
    Astra,
    #[serde(rename = "gpt-6-luna")]
    Luna,
}

impl CodexModel {
    /// In the order the window offers them.
    pub const ALL: [Self; 4] = [Self::Sol, Self::Terra, Self::Astra, Self::Luna];

    /// What `-m` is given.
    pub fn id(self) -> &'static str {
        match self {
            Self::Sol => "gpt-6.1-sol",
            Self::Terra => "gpt-6.1-terra",
            Self::Astra => "gpt-6-astra",
            Self::Luna => "gpt-6-luna",
        }
    }

    /// One of the list, or nothing: no other text names a model.
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|model| model.id() == text)
    }
}

/// The mode a Codex session starts in: Codex's own, or read-only (`--sandbox read-only`). Nothing
/// else: no plan mode (Codex has no start flag for it), never one that skips approvals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CodexMode {
    #[default]
    Normal,
    ReadOnly,
}

impl CodexMode {
    pub const ALL: [Self; 2] = [Self::Normal, Self::ReadOnly];

    /// The window's word for it.
    pub fn word(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::ReadOnly => "readOnly",
        }
    }

    /// One of the two, or nothing.
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.word() == text)
    }

    pub fn is_normal(&self) -> bool {
        *self == Self::Normal
    }

    /// The session writes nothing: said again whenever it is opened again (`AgentModule::again`).
    pub fn read_only(self) -> bool {
        self == Self::ReadOnly
    }
}

/// A Codex model as a file has it: one of the list, and nothing for anything else.
pub fn codex_model_or_none<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<CodexModel>, D::Error> {
    Ok(Value::deserialize(deserializer)?.as_str().and_then(CodexModel::parse))
}

/// A Codex mode as a file has it: one of the list, and Codex's own for anything else.
pub fn codex_mode_or_normal<'de, D: Deserializer<'de>>(deserializer: D) -> Result<CodexMode, D::Error> {
    Ok(Value::deserialize(deserializer)?.as_str().and_then(CodexMode::parse).unwrap_or_default())
}

/// How a Codex session starts. The default is Codex's own on both counts: no flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct CodexStart {
    /// None: the model Codex picks itself.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "codex_model_or_none")]
    pub model: Option<CodexModel>,
    #[serde(skip_serializing_if = "CodexMode::is_normal", deserialize_with = "codex_mode_or_normal")]
    pub mode: CodexMode,
}

impl CodexStart {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Codex's arguments for it, each a constant of this file (`-m gpt-6.1-sol`, `-s read-only`),
    /// in the argument list form. Never `--no-daemon`: that belongs to every command line Pitwall
    /// starts Codex with (`start_words`).
    pub fn args(self) -> Vec<&'static str> {
        let mut args = Vec::new();
        if let Some(model) = self.model {
            args.extend(["-m", model.id()]);
        }
        if self.mode == CodexMode::ReadOnly {
            args.extend(["-s", "read-only"]);
        }
        args
    }
}

/// Codex's approval policy in the background (`-c`), the one config override: no one is there to
/// ask, so nothing is asked and nothing escalated; a command the sandbox stops fails back to the
/// model. Since Codex 0.174.0 `exec` takes the folder's own policy instead of forcing `never`, and
/// in a folder the user didn't trust in Codex that is `untrusted`, under which `exec` turns down
/// every command, a `cat` too, so the job read nothing and still ended well. `never` is what `exec`
/// ran with before, and under it nothing leaves the read-only sandbox (no escalation, not even
/// through Codex's auto review). `-a never` is no way round it: `exec` ignores it. Unquoted, as
/// Codex takes a value that isn't TOML as a string: no `"` for Windows' `.cmd` shims to mangle.
const NO_APPROVALS: &str = "approval_policy=never";
