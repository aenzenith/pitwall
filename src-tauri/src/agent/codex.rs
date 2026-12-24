//! Codex: what tells it from another agent (`PROFILE`), the models and the modes a session of it
//! can start with, and the words of its command lines, each made here from those lists and a
//! session id Pitwall checked, never from what was read. A session in a tab always has
//! `--no-daemon`, so that its process stays the tab's own, under its shell; never an option that
//! skips Codex's approvals or its sandbox.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use super::antigravity::Slug;
use super::{Agent, AgentModule, Caps, Heard, Judged, Profile, Schema, SessionId};
use crate::settings::Settings;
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
    models: &KNOWN_MODELS,
    modes: &["normal", "readOnly"],
    chat_kind: "codex-chat",
    session_id: SessionId::Told,
    marks: false,
    moves: false,
    tells_early: false,
    presumed: false,
    empty_day: false,
    status_app: Some("codex"),
    status_done: false,
    // Its permission waits come from the hook alone; nothing brings a session up inside VS Code's
    // Codex (CODEX.md, gap 8).
    caps: Caps { hook: true, permission: true, start: true, resume: true, models: true, modes: true, fuel: true, tokens: true, accounts: true, radio: true, vscode: false, chat: true, assistant: true, background: true, asks_models: true, dialogs: true },
};

pub struct Codex;

impl AgentModule for Codex {
    fn profile(&self) -> &'static Profile {
        &PROFILE
    }

    fn show_fuel(&self, all: &mut Settings, bar: Option<bool>, popover: Option<bool>, overview: Option<bool>) -> bool {
        super::show_fuel_in(all, super::Agent::Codex, bar, popover, overview)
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

    fn named<'a>(&self, start: &'a Start) -> (Option<&'a str>, Option<&'static str>) {
        let mode = Some(start.codex.mode).filter(|mode| !mode.is_normal());
        (start.codex.model.as_ref().map(CodexModel::id), mode.map(CodexMode::word))
    }

    /// `codex --no-daemon`, then the model and the mode of `start` (`CodexStart::args`). Codex
    /// takes no id for a new session: `session` is never among them.
    fn start_words(&self, start: Start, _session: Option<&str>) -> Vec<String> {
        let mut words = vec![PROFILE.program.to_string(), "--no-daemon".to_string()];
        words.extend(start.codex.args());
        words
    }

    /// `codex resume --no-daemon`, the mode it goes on in and the id: the mode alone, the model
    /// stays the session's own.
    fn resume_words(&self, session: &str, start: Option<Start>) -> Vec<String> {
        let mode = start.map(|start| start.codex.mode).unwrap_or_default();
        let mut words: Vec<String> = [PROFILE.program, "resume", "--no-daemon"].map(str::to_string).into();
        words.extend(CodexStart { model: None, mode }.args());
        words.push(session.to_string());
        words
    }

    /// Its sandbox, again each time: a Codex before 0.174.0 could let a read-only session write
    /// after its second resume. One that writes is left to Codex's own record.
    fn again(&self, read_only: bool) -> Option<Start> {
        read_only.then(|| Start { agent: Agent::Codex, codex: CodexStart { model: None, mode: CodexMode::ReadOnly }, ..Start::default() })
    }

    /// Nothing: Codex's sandboxes hold back what it writes, never what it reads, so it opens an
    /// image by the path its prompt names. `--add-dir` makes a folder one it may write to, and a
    /// Codex that writes nowhere (`-s read-only`, a folder it doesn't trust yet, `sandbox_mode` in
    /// the user's own configuration) ends at once when it is given one (0.178.0).
    #[cfg(unix)]
    fn images_flag(&self, _folder: &std::path::Path, _var: &str) -> Option<String> {
        None
    }

    /// `--no-daemon exec -s read-only -c approval_policy=never --skip-git-repo-check --json`, the
    /// model of its list and `-` (the prompt from stdin). Read-only whatever its mode says.
    fn background_args(&self, start: Start, _session: Option<&str>) -> Option<Vec<String>> {
        let mut args = vec!["--no-daemon", "exec", "-s", "read-only", "-c", NO_APPROVALS, "--skip-git-repo-check", "--json"];
        args.extend(start.codex.model.iter().flat_map(|model| ["-m", model.id()]));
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

    /// As `once_args`, without the user's apps, plugins and MCP servers, each turned off by its name
    /// for this run alone (one table: a second `-c` of it would take the first one's place).
    fn judge_args(&self, start: Start, session: Option<&str>, schema: &Schema) -> Option<Vec<String>> {
        let mut args = self.once_args(start, session, true)?;
        let at = args.iter().position(|arg| arg == "-")?;
        let mut off = ["-c", "features.apps=false", "-c", "features.plugins=false"].map(str::to_string).to_vec();
        if !schema.servers.is_empty() {
            let servers: Vec<String> = schema.servers.iter().map(|name| format!("'{name}'={{enabled=false}}")).collect();
            off.extend(["-c".to_string(), format!("mcp_servers={{{}}}", servers.join(","))]);
        }
        args.splice(at..at, off);
        let at = args.iter().position(|arg| arg == "-")?;
        args.splice(at..at, ["--output-schema".to_string(), schema.file.to_str()?.to_string()]);
        Some(args)
    }

    /// Its answer is its last message, whole once its turn completed. A warning comes as an item of
    /// kind `error`: no failure.
    fn judged(&self, line: &str, so_far: &mut Judged) {
        let Ok(line) = serde_json::from_str::<ExecLine>(line) else {
            return;
        };
        match line.kind.as_str() {
            "thread.started" => so_far.session = line.thread_id,
            "item.completed" => {
                if let Some(text) = line.item.filter(|item| item.kind == "agent_message").and_then(|item| item.text) {
                    so_far.answer = Some(text);
                }
            }
            "turn.completed" => so_far.whole = true,
            "turn.failed" | "error" => {
                so_far.whole = false;
                let said = line.error.and_then(|error| error.message).or(line.message).unwrap_or_default();
                so_far.limit |= said.contains("usage limit");
            }
            _ => {}
        }
    }
}

/// The names of the MCP servers in the app server's answer to `config/read`, nothing else of it kept.
/// None when it isn't one, or when a name can't be written back as a TOML literal: that server
/// couldn't be turned off.
pub fn servers_in(answer: &str) -> Option<Vec<String>> {
    #[derive(Deserialize)]
    struct Answer {
        result: Read,
    }
    #[derive(Deserialize)]
    struct Read {
        config: Config,
    }
    #[derive(Deserialize)]
    struct Config {
        #[serde(default)]
        mcp_servers: Option<std::collections::BTreeMap<String, serde::de::IgnoredAny>>,
    }
    let answer: Answer = serde_json::from_str(answer).ok()?;
    let names: Vec<String> = answer.result.config.mcp_servers.unwrap_or_default().into_keys().collect();
    names.iter().all(|name| !name.contains('\'') && !name.chars().any(char::is_control)).then_some(names)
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
    /// A failure's words, only looked through for the usage limit's.
    #[serde(default)]
    error: Option<ExecError>,
    #[serde(default)]
    message: Option<String>,
}

#[derive(Deserialize)]
struct ExecError {
    #[serde(default)]
    message: Option<String>,
}

#[derive(Deserialize)]
struct ExecItem {
    #[serde(rename = "type")]
    kind: String,
    #[serde(default)]
    text: Option<String>,
}

/// A Codex model, by the id Codex's `-m` takes: a `Slug`, so no shell word or option is one. Which
/// ids there are is Codex's to say (`Core::codex_models`): one it doesn't list goes onto no command
/// line (`Core::codex_listed`), and the session starts with no flag, Codex's own choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct CodexModel(Slug);

/// What is offered, and taken, until Codex was asked or while it can't be: its list as 0.178.0 gave
/// it on 22 Dec 2026.
pub const KNOWN_MODELS: [&str; 9] =
    ["gpt-6.3-astra", "gpt-6.2-astra", "gpt-6.2-sol", "gpt-6.1-terra", "gpt-6.1-sol", "gpt-6-astra", "gpt-6-sol", "gpt-6-luna", "gpt-5.6-luna"];

impl CodexModel {
    /// What `-m` is given.
    pub fn id(&self) -> &str {
        self.0.as_str()
    }

    /// A model id by its shape alone; whether Codex has it is asked as it starts.
    pub fn parse(text: &str) -> Option<Self> {
        Slug::parse(text).map(Self)
    }
}

/// `model/list`'s answer, as far as it is read.
#[derive(Deserialize)]
struct ModelList {
    #[serde(default)]
    data: Vec<ListedModel>,
}

#[derive(Deserialize)]
struct ListedModel {
    id: String,
    #[serde(default, rename = "displayName")]
    name: Option<String>,
    #[serde(default)]
    hidden: bool,
}

/// The models of an answer to `model/list`, id and name, in Codex's order: the ones it shows, with
/// an id of a model's shape.
pub fn models_in(line: &str) -> Vec<(String, String)> {
    #[derive(Deserialize)]
    struct Answer {
        result: ModelList,
    }
    let Ok(answer) = serde_json::from_str::<Answer>(line) else {
        return Vec::new();
    };
    let shown = answer.result.data.into_iter().filter(|model| !model.hidden && CodexModel::parse(&model.id).is_some());
    shown.map(|model| (model.id.clone(), model.name.unwrap_or(model.id).chars().take(80).collect())).collect()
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

/// A Codex model as a file has it: an id of a model's shape, and nothing for anything else.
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

    /// Codex's arguments for it (`-m gpt-6.1-sol`, `-s read-only`), in the argument list form: a
    /// model's id and constants of this file. Never `--no-daemon`: that belongs to every command line Pitwall
    /// starts Codex with (`start_words`).
    pub fn args(self) -> Vec<String> {
        let mut args = Vec::new();
        if let Some(model) = self.model {
            args.extend(["-m".to_string(), model.id().to_string()]);
        }
        if self.mode == CodexMode::ReadOnly {
            args.extend(["-s", "read-only"].map(str::to_string));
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
