//! Claude Code: what tells it from another agent (`PROFILE`), the models and the modes a session of
//! it can start with, and the words of its command lines, each made here from those lists and a
//! session id Pitwall checked, never from what was read.

use std::ffi::OsString;
use std::path::Path;

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use super::{AgentModule, Caps, Judged, Profile, Schema, SessionId};
use crate::settings::{AccountSettings, Settings};
use crate::start::{is_uuid, Start};

pub const PROFILE: Profile = Profile {
    id: "claude",
    name: "Claude",
    program: "claude",
    version: "claude --version",
    home: ".claude",
    home_var: None,
    account_var: "CLAUDE_CONFIG_DIR",
    week_kind: "week",
    spend_kind: "spend",
    told_by: None,
    models: &["fable", "opus", "sonnet", "haiku"],
    modes: &["normal", "plan", "acceptEdits"],
    chat_kind: "chat",
    session_id: SessionId::Given,
    marks: true,
    moves: true,
    tells_early: true,
    presumed: true,
    empty_day: true,
    status_app: Some("claude-code"),
    status_done: true,
    caps: Caps { hook: true, permission: true, start: true, resume: true, models: true, modes: true, fuel: true, tokens: true, accounts: true, radio: true, vscode: true, chat: true, assistant: true, background: true, asks_models: false, dialogs: true },
};

pub struct Claude;

impl AgentModule for Claude {
    fn profile(&self) -> &'static Profile {
        &PROFILE
    }

    fn accounts<'a>(&self, all: &'a Settings) -> &'a AccountSettings {
        &all.accounts
    }

    fn accounts_mut<'a>(&self, all: &'a mut Settings) -> &'a mut AccountSettings {
        &mut all.accounts
    }

    fn radio(&self, all: &Settings) -> bool {
        all.radio.on
    }

    fn set_radio(&self, all: &mut Settings, on: bool) {
        all.radio.on = on;
    }

    fn fuel_in_bar(&self, all: &Settings) -> bool {
        all.fuel_in_bar
    }

    /// Its folder, and the main account's for its memory while it shares the main one's `projects`
    /// (`accounts::memory_home`).
    fn account_env(&self, dir: &Path) -> Vec<(&'static str, OsString)> {
        let memory = dirs::home_dir().and_then(|home| crate::accounts::memory_home(&home, dir));
        std::iter::once((PROFILE.account_var, dir.into())).chain(memory.map(|memory| (crate::accounts::MEMORY_ENV, memory.into()))).collect()
    }

    fn chosen(&self, model: Option<&str>, mode: Option<&str>) -> Start {
        Start::claude(model.and_then(Model::parse), mode.and_then(Mode::parse).unwrap_or_default())
    }

    fn take_model(&self, start: &mut Start, model: Option<&str>) -> bool {
        let taken = model.map(Model::parse);
        if taken == Some(None) {
            return false;
        }
        start.model = taken.flatten();
        true
    }

    fn take_mode(&self, start: &mut Start, mode: &str) -> bool {
        let taken = Mode::parse(mode);
        start.mode = taken.unwrap_or(start.mode);
        taken.is_some()
    }

    fn named<'a>(&self, start: &'a Start) -> (Option<&'a str>, Option<&'static str>) {
        (start.model.map(Model::alias), start.mode.flag())
    }

    /// `claude`, the model and the mode of `start` (`args`), and `--session-id` for a session that
    /// takes an id of Pitwall's (a lap's, one moved before its first turn).
    fn start_words(&self, start: Start, session: Option<&str>) -> Vec<String> {
        let mut words = vec![PROFILE.program];
        words.extend(args(start));
        words.extend(session.into_iter().flat_map(|session| ["--session-id", session]));
        words.into_iter().map(str::to_string).collect()
    }

    /// `claude --resume <id>`, then the model and the mode it goes on with when Pitwall gives it
    /// any (a session moved to another account); its own log holds them otherwise.
    fn resume_words(&self, session: &str, start: Option<Start>) -> Vec<String> {
        let mut words = vec![PROFILE.program, "--resume", session];
        words.extend(args(start.unwrap_or_default()));
        words.into_iter().map(str::to_string).collect()
    }

    /// Nothing: a session opened again goes on as its log has it.
    fn again(&self, _read_only: bool) -> Option<Start> {
        None
    }

    /// The folder is one Claude may read for that start alone (`--allowedTools
    /// "Read(//<folder>/**)"`): Claude reads a file outside the project only after asking, and the
    /// images are outside it. It isn't made one of Claude's directories (`--add-dir`): from 2.1.326
    /// on, an interactive Claude asks first whether to trust such a folder, on every start since
    /// the answer isn't kept, and with a first prompt its answer by default is "No, exit", a
    /// question no one sees in a tab opened unasked. Only a folder whose path the rule takes as it
    /// is (`plain_rule_path`) gets the rule; any other is still added as before.
    #[cfg(unix)]
    fn images_flag(&self, folder: &Path, var: &str) -> Option<String> {
        Some(if plain_rule_path(folder) {
            format!("--allowedTools \"Read(/${var}/**)\"")
        } else {
            format!("--add-dir \"${var}\"")
        })
    }

    /// In its asking modes Claude asks before a server's tool too, one that says it only reads as
    /// well (2.1.358).
    fn pages_words(&self) -> &'static [&'static str] {
        &["--allowedTools", "mcp__pitwall__page_shots"]
    }

    /// `--allowedTools Read(//c/Users/…/**)`, the way Claude Code writes a Windows path in a rule
    /// (its permissions page), for a folder `windows_rule` can write so; any other gets no rule, and
    /// Claude asks before it reads the images.
    #[cfg(any(windows, test))]
    fn images_words(&self, folder: &str) -> Vec<String> {
        windows_rule(folder).map(|rule| vec!["--allowedTools".to_string(), rule]).unwrap_or_default()
    }

    /// `-p --session-id <session> --tools Read,Grep,Glob --strict-mcp-config` (no MCP server
    /// either) and the model of its list. Print mode answers and ends; with its tools it can only
    /// read, so no mode flag is given. None without a session id: Claude has no run without one.
    fn background_args(&self, start: Start, session: Option<&str>) -> Option<Vec<String>> {
        let session = session.filter(|id| is_uuid(id))?;
        let mut args = vec!["-p", "--session-id", session, "--tools", BACKGROUND_TOOLS, "--strict-mcp-config"];
        args.extend(start.model.into_iter().flat_map(|model| ["--model", model.alias()]));
        Some(args.into_iter().map(str::to_string).collect())
    }

    /// As `background_args`, its session written down nowhere and its answer as plain text; without
    /// a folder to read it has no tool at all (`--tools ""`): nothing to read but what it is given.
    /// `--setting-sources user`: the settings of the project it reads, whose hooks and helpers would
    /// run unasked in print mode, are none of its.
    fn once_args(&self, start: Start, session: Option<&str>, files: bool) -> Option<Vec<String>> {
        let mut args = self.background_args(start, session)?;
        if !files {
            let at = args.iter().position(|arg| arg == "--tools")?;
            args.get_mut(at + 1)?.clear();
        }
        args.extend(["--setting-sources", "user", "--no-session-persistence", "--output-format", "text"].map(str::to_string));
        Some(args)
    }

    /// As `once_args`, its answer one line of JSON at the end. What is `closed` to it is denied by
    /// rule: Claude Code then refuses to read it, and leaves it out of a search too (2.1.358).
    fn judge_args(&self, start: Start, session: Option<&str>, schema: &Schema) -> Option<Vec<String>> {
        let mut args = self.background_args(start, session)?;
        if !schema.closed.is_empty() {
            args.push("--disallowedTools".to_string());
            args.extend(schema.closed.iter().map(|pattern| format!("Read({pattern})")));
        }
        args.extend(["--setting-sources", "user", "--no-session-persistence", "--output-format", "json"].map(str::to_string));
        if schema.inline {
            args.extend(["--json-schema".to_string(), schema.text.to_string()]);
        }
        Some(args)
    }

    /// Its last line alone says anything: the answer by the schema, else as it wrote it.
    fn judged(&self, line: &str, so_far: &mut Judged) {
        let Ok(line) = serde_json::from_str::<PrintLine>(line) else {
            return;
        };
        so_far.limit |= line.api_error_status == Some(429);
        so_far.whole = line.subtype.as_deref() == Some("success") && !line.is_error;
        so_far.answer = line.structured_output.map(|value| value.to_string()).or(line.result);
    }
}

/// The line `claude -p --output-format json` ends with.
#[derive(Deserialize)]
struct PrintLine {
    #[serde(default)]
    subtype: Option<String>,
    #[serde(default)]
    is_error: bool,
    #[serde(default)]
    api_error_status: Option<u16>,
    #[serde(default)]
    result: Option<String>,
    #[serde(default)]
    structured_output: Option<serde_json::Value>,
}

/// Claude's arguments for `start`, each a constant of this file: `--model sonnet`,
/// `--permission-mode plan`; none for the default. Letters and dashes only, so nothing to quote.
pub fn args(start: Start) -> Vec<&'static str> {
    let mut args = Vec::new();
    if let Some(model) = start.model {
        args.extend(["--model", model.alias()]);
    }
    if let Some(mode) = start.mode.flag() {
        args.extend(["--permission-mode", mode]);
    }
    args
}

/// A model, by the alias Claude Code's `--model` takes for the newest one of its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Model {
    Fable,
    Opus,
    Sonnet,
    Haiku,
}

impl Model {
    #[cfg(test)]
    pub const ALL: [Self; 4] = [Self::Fable, Self::Opus, Self::Sonnet, Self::Haiku];

    /// What `--model` is given.
    pub fn alias(self) -> &'static str {
        match self {
            Self::Fable => "fable",
            Self::Opus => "opus",
            Self::Sonnet => "sonnet",
            Self::Haiku => "haiku",
        }
    }

    /// One of the list, or nothing: no other text names a model.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "fable" => Some(Self::Fable),
            "opus" => Some(Self::Opus),
            "sonnet" => Some(Self::Sonnet),
            "haiku" => Some(Self::Haiku),
            _ => None,
        }
    }
}

/// The mode a session starts in: Claude Code's own, plan first, or edits made without asking.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Mode {
    #[default]
    Normal,
    Plan,
    AcceptEdits,
}

impl Mode {
    #[cfg(test)]
    pub const ALL: [Self; 3] = [Self::Normal, Self::Plan, Self::AcceptEdits];

    /// What `--permission-mode` is given; nothing for Claude Code's own.
    pub fn flag(self) -> Option<&'static str> {
        match self {
            Self::Normal => None,
            Self::Plan => Some("plan"),
            Self::AcceptEdits => Some("acceptEdits"),
        }
    }

    /// One of the three, or nothing.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "normal" => Some(Self::Normal),
            "plan" => Some(Self::Plan),
            "acceptEdits" => Some(Self::AcceptEdits),
            _ => None,
        }
    }

    pub fn is_normal(&self) -> bool {
        *self == Self::Normal
    }
}

/// A model as a file has it: one of the list, and nothing for anything else (another type too),
/// so a value this version doesn't know costs neither the file nor the entry that holds it.
pub fn model_or_none<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Model>, D::Error> {
    Ok(Value::deserialize(deserializer)?.as_str().and_then(Model::parse))
}

/// A mode as a file has it: one of the list, and Claude Code's own for anything else.
pub fn mode_or_normal<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Mode, D::Error> {
    Ok(Value::deserialize(deserializer)?.as_str().and_then(Mode::parse).unwrap_or_default())
}

/// The tools Claude has in the background: reading alone.
const BACKGROUND_TOOLS: &str = "Read,Grep,Glob";

/// The rule that lets Claude read the Windows folder `folder` alone. It goes into `cmd.exe`'s line,
/// maybe through npm's `claude.cmd` too, so only a drive's path of plain ASCII letters, digits, `.`,
/// `_` and `-` gets one: no space to quote, no `%`, `&`, `^`, `(` or `!` to be read there.
#[cfg(any(windows, test))]
fn windows_rule(folder: &str) -> Option<String> {
    let (drive, path) = folder.split_once(":\\")?;
    let mut letters = drive.chars();
    let letter = letters.next().filter(char::is_ascii_alphabetic)?;
    let plain = |part: &str| !part.is_empty() && part != ".." && part.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    let parts: Vec<&str> = path.split('\\').collect();
    (letters.next().is_none() && parts.iter().all(|part| plain(part))).then(|| format!("Read(//{}/{}/**)", letter.to_ascii_lowercase(), parts.join("/")))
}

/// Whether Claude's permission rule takes `folder` as it is written: an absolute path of letters,
/// digits, spaces and `/._-+@,:~=%` alone, so nothing in it reads as a pattern (`*`, `?`, `[`,
/// `!`, `\`) or ends the rule (`)`). Pitwall's own folders (`board-images/`, `prompt-images/`
/// beside the settings) are such paths.
#[cfg(unix)]
fn plain_rule_path(folder: &Path) -> bool {
    folder.to_str().is_some_and(|path| path.starts_with('/') && path.chars().all(|c| c.is_alphanumeric() || " /._-+@,:~=%".contains(c)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The rule stands in `cmd.exe`'s own line: a folder with a sign that means something there, or
    /// to the rule, gets none rather than run a part of its name or open more than the folder.
    #[test]
    fn only_a_plain_windows_folder_gets_a_read_rule() {
        assert_eq!(windows_rule(r"C:\Users\alex\AppData\Roaming\com.x.pitwall\prompt-images\0a-1").as_deref(), Some("Read(//c/Users/alex/AppData/Roaming/com.x.pitwall/prompt-images/0a-1/**)"));
        for folder in [r"C:\Users\Ali Veli\p", r"C:\Users\a&calc\p", r"C:\%PATH%\p", r"C:\a^b\p", r"C:\a)b\p", r"C:\a*\p", r"C:\çalışma\p", r"C:\a\..\p", r"C:\a\\p", r"C:\", r"\\server\share\p", "/Users/alex/p", r"CD:\a", r"\\?\C:\a"] {
            assert_eq!(windows_rule(folder), None, "{folder}");
        }
    }
}
