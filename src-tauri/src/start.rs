//! How a session is started from Pitwall: of which agent (`agent.rs`), with which model, and in
//! which mode. Both end up on a command line (`core/terminal.rs`: `start_command`), so neither is
//! ever text: each is one of its agent's fixed lists (`agent/claude.rs`, `agent/codex.rs`), told
//! from what the window, a settings file or the board's file says by `Model::parse` and
//! `Mode::parse` (Codex's: `CodexModel::parse`, `CodexMode::parse`), and anything else is the
//! default (no flag at all). What goes onto the command line is made by the agent's module from
//! those values alone (`AgentModule::start_words`), never from what was read.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::agent::Agent;
pub use crate::agent::claude::{mode_or_normal, model_or_none, Mode, Model};
pub use crate::agent::antigravity::{AgentStarts, Slug};
pub use crate::agent::codex::{codex_mode_or_normal, codex_model_or_none, CodexMode, CodexModel, CodexStart};

/// How a session starts: the agent it goes to, and each agent's model and mode, of which only the
/// agent's own count. The default is Claude Code's own on both counts: no flag. A file that names
/// no agent (every file before Codex) is Claude's, and a Claude start is written as it was.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Start {
    #[serde(skip_serializing_if = "Agent::is_claude")]
    pub agent: Agent,
    /// Claude's model. None: the model Claude Code picks itself.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "model_or_none")]
    pub model: Option<Model>,
    /// Claude's mode.
    #[serde(skip_serializing_if = "Mode::is_normal", deserialize_with = "mode_or_normal")]
    pub mode: Mode,
    /// Codex's model and mode.
    #[serde(skip_serializing_if = "CodexStart::is_default", deserialize_with = "codex_or_default")]
    pub codex: CodexStart,
    /// The later agents' parts (Antigravity's model and mode), under `agentStarts`, where an older
    /// Pitwall keeps them as they came (`agent::antigravity::keep_later_starts`).
    #[serde(rename = "agentStarts", skip_serializing_if = "AgentStarts::is_default")]
    pub agent_starts: AgentStarts,
}

/// Where a start keeps the later agents' parts (`Start::agent_starts`).
pub const AGENT_STARTS: &str = "agentStarts";

/// Codex's part as a file has it; anything that doesn't fit is Codex's own choice.
fn codex_or_default<'de, D: Deserializer<'de>>(deserializer: D) -> Result<CodexStart, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(deserializer)?).unwrap_or_default())
}

impl Start {
    /// A Claude start, as a constant can have it.
    pub const fn claude(model: Option<Model>, mode: Mode) -> Self {
        Self { agent: Agent::Claude, model, mode, codex: CodexStart { model: None, mode: CodexMode::Normal }, agent_starts: AgentStarts::new() }
    }

    /// From what was said in text for `agent` (none: Claude, one not known: Claude too): the
    /// model and the mode of that agent's lists (`AgentModule::chosen`), or its defaults; the other
    /// agents' parts are their defaults.
    pub fn chosen(agent: Option<&str>, model: Option<&str>, mode: Option<&str>) -> Self {
        agent.and_then(Agent::parse).unwrap_or_default().module().chosen(model, mode)
    }

    /// What a lap's agent in the background is started with, after its program's name
    /// (`core/laps/run.rs`): no tab, read-only tools alone, nothing it can ask for
    /// (`AgentModule::background_args`). The prompt is never among them: it goes in on the agent's
    /// stdin, which both read when they are given none (so no text of the job's is in the process
    /// list, and Windows' `.cmd` shims, which can't take a line break in an argument, start it all
    /// the same).
    ///
    /// Every word is a constant of the agent's module but the session id, which Pitwall made
    /// (`new_uuid`; anything but a UUID is refused, and Claude has no run without one). Never
    /// `--dangerously-*`, `--yolo`, `--full-auto` or a config override but Codex's approvals.
    pub fn background_args(self, session: Option<&str>) -> Option<Vec<String>> {
        self.agent.module().background_args(self, session).filter(|_| self.agent.caps().background)
    }
}

/// A UUID as written (hex digits and dashes, 8-4-4-4-12): the only session id that reaches a
/// command line.
pub fn is_uuid(id: &str) -> bool {
    id.len() == 36 && id.char_indices().all(|(i, c)| if matches!(i, 8 | 13 | 18 | 23) { c == '-' } else { c.is_ascii_hexdigit() })
}

/// A new session id for a session Pitwall starts with one of its own (`--session-id`, a lap's
/// Claude): a version-4 UUID, its bits from SHA-256 of the clock's nanoseconds, the process id, a
/// counter and an address on this thread's stack, so no two calls give the same one. No crate
/// for it: those are what a random one would be made from.
pub fn new_uuid() -> String {
    use sha2::{Digest, Sha256};
    use std::sync::atomic::{AtomicU64, Ordering};

    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|since| since.as_nanos()).unwrap_or(0);
    let here = 0u8;
    let mut hasher = Sha256::new();
    hasher.update(nanos.to_le_bytes());
    hasher.update(std::process::id().to_le_bytes());
    hasher.update(COUNTER.fetch_add(1, Ordering::Relaxed).to_le_bytes());
    hasher.update((std::ptr::addr_of!(here) as usize).to_le_bytes());
    let digest = hasher.finalize();

    let mut bytes = [0u8; 16];
    bytes.copy_from_slice(&digest[..16]);
    // Version 4, variant 10xx.
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[0..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..32])
}

/// How hard Claude thinks in a chat (`--effort`, and `apply_flag_settings {effortLevel}` inside
/// one): one of Claude Code's levels, nothing else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effort {
    Low,
    Medium,
    High,
    Xhigh,
    Max,
}

impl Effort {
    pub const ALL: [Self; 5] = [Self::Low, Self::Medium, Self::High, Self::Xhigh, Self::Max];

    /// What `--effort` is given.
    pub fn word(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Medium => "medium",
            Self::High => "high",
            Self::Xhigh => "xhigh",
            Self::Max => "max",
        }
    }

    /// One of the list, or nothing.
    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|effort| effort.word() == text)
    }
}

/// The permission mode of a chat: Claude Code's own (`default`), edits made without asking,
/// plan first, or Claude Code's auto mode, any of which a chat starts in; `dontAsk` (whatever
/// would ask is turned down) only as a switch inside a chat. Never `bypassPermissions`: no word
/// of this list names it, so nothing a window or a file says can reach it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ChatMode {
    #[default]
    Default,
    AcceptEdits,
    Plan,
    Auto,
    DontAsk,
}

impl ChatMode {
    pub const ALL: [Self; 5] = [Self::Default, Self::AcceptEdits, Self::Plan, Self::Auto, Self::DontAsk];

    /// Claude Code's word for it (`--permission-mode`, `set_permission_mode`, `setMode`).
    pub fn word(self) -> &'static str {
        match self {
            Self::Default => "default",
            Self::AcceptEdits => "acceptEdits",
            Self::Plan => "plan",
            Self::Auto => "auto",
            Self::DontAsk => "dontAsk",
        }
    }

    /// One of the list (the TUI start's `normal` is `default`), or nothing.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "normal" => Some(Self::Default),
            _ => Self::ALL.into_iter().find(|mode| mode.word() == text),
        }
    }

    /// One a chat may start in: every one but `dontAsk`.
    pub fn at_start(self) -> bool {
        self != Self::DontAsk
    }
}

/// The mode of a Codex chat (`chat/codex.rs`): read-only, asking before every write and command
/// (Codex's `untrusted`, the default), writing in the project by itself and asking to step out of
/// it (Codex's own `on-request`), or planning first (Codex's plan mode, read-only). Never full
/// access: no word of this list names it, so nothing a window or a file says can reach it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CodexChatMode {
    ReadOnly,
    #[default]
    Default,
    Auto,
    Plan,
}

impl CodexChatMode {
    pub const ALL: [Self; 4] = [Self::ReadOnly, Self::Default, Self::Auto, Self::Plan];

    /// The window's word for it.
    pub fn word(self) -> &'static str {
        match self {
            Self::ReadOnly => "readOnly",
            Self::Default => "default",
            Self::Auto => "auto",
            Self::Plan => "plan",
        }
    }

    /// One of the list, or nothing; Claude's `acceptEdits` (a Claude start's mode) is Codex's
    /// auto, its `normal` the default.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "normal" => Some(Self::Default),
            "acceptEdits" => Some(Self::Auto),
            _ => Self::ALL.into_iter().find(|mode| mode.word() == text),
        }
    }

    /// Codex's approval policy for it.
    pub fn approval(self) -> &'static str {
        match self {
            Self::Default => "untrusted",
            Self::ReadOnly | Self::Auto | Self::Plan => "on-request",
        }
    }

    /// Whether Codex may write in the project's folder (its `workspace-write` sandbox), else it
    /// reads only.
    pub fn writes(self) -> bool {
        matches!(self, Self::Default | Self::Auto)
    }

    /// The one of the two that lets Codex do less by itself.
    pub fn stricter(self, other: Self) -> Self {
        let reach = |mode: Self| match mode {
            Self::Plan => 0,
            Self::ReadOnly => 1,
            Self::Default => 2,
            Self::Auto => 3,
        };
        if reach(other) < reach(self) { other } else { self }
    }
}

/// How a Codex chat starts: its model, one of the list (`CodexModel`), its mode and its effort;
/// none is Codex's own choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CodexChatStart {
    pub model: Option<CodexModel>,
    pub mode: CodexChatMode,
    pub effort: Option<Effort>,
}

impl CodexChatStart {
    /// From what was said in text (the window's choice): each one of its list, or its default.
    pub fn of(model: Option<&str>, mode: Option<&str>, effort: Option<&str>) -> Self {
        Self { model: model.and_then(CodexModel::parse), mode: mode.and_then(CodexChatMode::parse).unwrap_or_default(), effort: effort.and_then(Effort::parse) }
    }

    /// A Codex TUI start's model and mode (a project's settings, a card's).
    pub fn from_start(start: CodexStart) -> Self {
        let mode = match start.mode {
            CodexMode::Normal => CodexChatMode::Default,
            CodexMode::ReadOnly => CodexChatMode::ReadOnly,
        };
        Self { model: start.model, mode, effort: None }
    }
}

/// How a chat starts: Claude's model, its mode and its effort, each one of its list; none is
/// Claude Code's own choice (no flag).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ChatStart {
    pub model: Option<Model>,
    pub mode: ChatMode,
    pub effort: Option<Effort>,
}

impl ChatStart {
    /// From what was said in text (the window's choice): each one of its list, or its default;
    /// `dontAsk` is no mode to start in.
    pub fn of(model: Option<&str>, mode: Option<&str>, effort: Option<&str>) -> Self {
        Self {
            model: model.and_then(Model::parse),
            mode: mode.and_then(ChatMode::parse).filter(|mode| mode.at_start()).unwrap_or_default(),
            effort: effort.and_then(Effort::parse),
        }
    }

    /// A TUI start's model and mode (a project's settings, a board card's).
    pub fn from_start(start: Start) -> Self {
        let mode = match start.mode {
            Mode::Normal => ChatMode::Default,
            Mode::Plan => ChatMode::Plan,
            Mode::AcceptEdits => ChatMode::AcceptEdits,
        };
        Self { model: start.model, mode, effort: None }
    }
}

/// Which session a chat's process runs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChatSession {
    /// A new one, under the id Pitwall made (`new_uuid`).
    New(String),
    /// One with a log, going on (`--resume`).
    Resume(String),
    /// A copy of `from` under the new id `id`, cut after the entry `at` when one is named.
    Fork { from: String, at: Option<String>, id: String },
}

impl ChatSession {
    /// The session the process writes.
    pub fn id(&self) -> &str {
        match self {
            Self::New(id) | Self::Resume(id) | Self::Fork { id, .. } => id,
        }
    }
}

/// The name of a git worktree a chat asks Claude Code for (O12): Pitwall's own, never the
/// window's: `chat-` and 8 hex digits of a new UUID.
pub fn worktree_name() -> String {
    format!("chat-{}", &new_uuid()[..8])
}

/// A worktree name as `worktree_name` makes them.
fn is_worktree_name(name: &str) -> bool {
    name.strip_prefix("chat-").is_some_and(|hex| hex.len() == 8 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
}

/// The whole line a chat's `claude` runs with after its program's name (`chat/process.rs`):
/// print mode over stream-json both ways, partial messages, the permission prompts to Pitwall
/// (`--permission-prompt-tool stdio`), the user's messages echoed; then the model, the mode and
/// the effort of `start`, Claude Code's prompt suggestions (`suggestions`) and hook events
/// (`hook_events`) as Settings › Claude says, the session, and the worktree Pitwall named.
///
/// Every word is a constant of this file, a word of its lists or a UUID: a session id that isn't
/// one gives no line at all, and a worktree name that isn't Pitwall's is left out. Never
/// `bypassPermissions`, a `--dangerously-*` flag, `--allow-dangerously-skip-permissions`,
/// `--settings`, `--mcp-config`, `--system-prompt`, `--agent` or `--add-dir`. A new session's id
/// goes with `--session-id`; a fork's too, beside `--resume --fork-session`, so its id is known
/// before it starts.
pub fn chat_args(start: ChatStart, session: &ChatSession, suggestions: bool, hook_events: bool, worktree: Option<&str>) -> Option<Vec<String>> {
    let mut args: Vec<&str> = vec![
        "-p",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--verbose",
        "--include-partial-messages",
        "--permission-prompt-tool",
        "stdio",
        "--replay-user-messages",
    ];
    if let Some(model) = start.model {
        args.extend(["--model", model.alias()]);
    }
    if start.mode.at_start() && start.mode != ChatMode::Default {
        args.extend(["--permission-mode", start.mode.word()]);
    }
    if let Some(effort) = start.effort {
        args.extend(["--effort", effort.word()]);
    }
    if suggestions {
        args.push("--prompt-suggestions");
    }
    if hook_events {
        args.push("--include-hook-events");
    }
    match session {
        ChatSession::New(id) => {
            if !is_uuid(id) {
                return None;
            }
            args.extend(["--session-id", id]);
        }
        ChatSession::Resume(id) => {
            if !is_uuid(id) {
                return None;
            }
            args.extend(["--resume", id]);
        }
        ChatSession::Fork { from, at, id } => {
            if !is_uuid(from) || !is_uuid(id) || at.as_deref().is_some_and(|at| !is_uuid(at)) {
                return None;
            }
            args.extend(["--resume", from, "--fork-session", "--session-id", id]);
            if let Some(at) = at {
                args.extend(["--resume-session-at", at]);
            }
        }
    }
    if let Some(name) = worktree.filter(|name| is_worktree_name(name)) {
        args.extend(["--worktree", name]);
    }
    Some(args.into_iter().map(str::to_string).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent::claude::args;
    use crate::agent::codex::KNOWN_MODELS;

    /// The agent, the model and the mode are written into a command line. Only the values of the
    /// lists get there, for either agent: whatever else the window, a settings file or the board's
    /// file names (shell syntax, another of the agent's options, one that skips its approvals, a
    /// full model name, the right word in other letters) is the default, which adds nothing to the
    /// line, and an agent named in other words is Claude.
    #[test]
    fn only_listed_models_and_modes_reach_the_command_line() {
        let hostile = [
            "",
            " ",
            "opus ",
            " sonnet",
            "Opus",
            "SONNET",
            "opus; touch /tmp/pwned",
            "sonnet --dangerously-skip-permissions",
            "$(touch /tmp/pwned)",
            "`touch /tmp/pwned`",
            "haiku\n--dangerously-skip-permissions",
            "--dangerously-skip-permissions",
            "bypassPermissions",
            "dontAsk",
            "auto",
            "acceptedits",
            "plan --model x",
            "claude-opus-5-5",
            "opus[1m]",
            "Fable",
            "claude-fable-5-1[1m]",
            "' || true #",
            "\"; rm -rf ~; \"",
            // Codex's: the ids in other letters or padded, its other sandboxes and approvals, its
            // options that skip them, retired models.
            "gpt-6.1-sol ",
            " gpt-6-luna",
            "GPT-6.1-SOL",
            "gpt-6.1-Terra",
            "gpt-6.1-sol; touch /tmp/pwned",
            "gpt-6-astra --yolo",
            "gpt-6-sol",
            "gpt-5.5",
            "o3",
            "read-only",
            "readonly",
            "ReadOnly",
            "readOnly --dangerously-bypass-approvals-and-sandbox",
            "workspace-write",
            "danger-full-access",
            "--dangerously-bypass-approvals-and-sandbox",
            "--dangerously-bypass-hook-trust",
            "--yolo",
            "--full-auto",
            "--approve-for-me",
            "never",
            "-s danger-full-access",
            "-c sandbox_mode=\"danger-full-access\"",
        ];
        for text in hostile {
            assert_eq!(Model::parse(text), None, "{text:?}");
            assert_eq!(Mode::parse(text), None, "{text:?}");
            // A Codex model is told by its shape here, by Codex's own list as it starts
            // (`Core::codex_listed`): nothing with a space, a quote or an option's dash is one.
            let codex_model = CodexModel::parse(text);
            assert_eq!(codex_model.is_some(), text.starts_with(|c: char| c.is_ascii_lowercase()) && text.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-')), "{text:?}");
            assert_eq!(CodexMode::parse(text), None, "{text:?}");
            // As the window says it, and as a file does: the default, with nothing on the line.
            assert_eq!(Start::chosen(None, Some(text), Some(text)), Start::default(), "{text:?}");
            let read: Start = serde_json::from_value(serde_json::json!({ "model": text, "mode": text })).unwrap();
            assert_eq!(read, Start::default(), "{text:?}");
            assert!(args(read).is_empty(), "{text:?}");
            // Said or read for Codex: Codex's own choice, nothing on its line either.
            let codex = Start { agent: Agent::Codex, codex: CodexStart { model: codex_model, mode: CodexMode::Normal }, ..Start::default() };
            let said = Start::chosen(Some("codex"), Some(text), Some(text));
            let read: Start = serde_json::from_value(serde_json::json!({ "agent": "codex", "codex": { "model": text, "mode": text } })).unwrap();
            for start in [said, read] {
                assert_eq!(start, codex, "{text:?}");
                assert_eq!(start.codex.args().len(), if codex_model.is_some() { 2 } else { 0 }, "{text:?}");
                assert!(args(start).is_empty(), "{text:?}");
            }
            // An agent named in other words is Claude, with Claude's default.
            assert_eq!(Start::chosen(Some(text), Some("gpt-6.1-sol"), Some("readOnly")), Start::default(), "{text:?}");
        }
        // Not text at all: the default too, and the file still reads.
        for odd in [serde_json::json!(7), serde_json::json!(null), serde_json::json!(["opus "]), serde_json::json!({ "opus": true })] {
            let read: Start = serde_json::from_value(serde_json::json!({ "model": odd, "mode": odd })).unwrap();
            assert_eq!(read, Start::default(), "{odd}");
            // Codex's part of another type, or holding one: Codex's own choice, the agent kept.
            let read: Start = serde_json::from_value(serde_json::json!({ "agent": "codex", "codex": odd })).unwrap();
            assert_eq!(read, Start { agent: Agent::Codex, ..Start::default() }, "{odd}");
            let read: Start = serde_json::from_value(serde_json::json!({ "agent": "codex", "codex": { "model": odd, "mode": odd } })).unwrap();
            assert_eq!(read, Start { agent: Agent::Codex, ..Start::default() }, "{odd}");
        }

        // Every start there is, in both forms: the words of the two lists and nothing else.
        let allowed = ["--model", "fable", "opus", "sonnet", "haiku", "--permission-mode", "plan", "acceptEdits"];
        let mut seen = std::collections::HashSet::new();
        for model in std::iter::once(None).chain(Model::ALL.into_iter().map(Some)) {
            for mode in Mode::ALL {
                let start = Start { model, mode, ..Start::default() };
                let args = args(start);
                assert!(args.iter().all(|arg| allowed.contains(arg)), "{args:?}");
                assert_eq!(args.len(), 2 * (usize::from(model.is_some()) + usize::from(mode != Mode::Normal)), "{args:?}");
                let line = args.join(" ");
                assert!(line.bytes().all(|byte| byte.is_ascii_alphabetic() || byte == b'-' || byte == b' '), "{line:?}");
                // What is written to a file reads back as it was.
                let written = serde_json::to_value(start).unwrap();
                assert_eq!(serde_json::from_value::<Start>(written).unwrap(), start);
                // And what the window names by the words of the lists is that start.
                assert_eq!(Start::chosen(None, model.map(Model::alias), Some(mode.flag().unwrap_or("normal"))), start);
                assert!(seen.insert(line));
            }
        }
        assert_eq!(seen.len(), 15);
        assert_eq!(args(Start { model: Some(Model::Sonnet), mode: Mode::Plan, ..Start::default() }), ["--model", "sonnet", "--permission-mode", "plan"]);
        assert_eq!(args(Start { model: Some(Model::Haiku), mode: Mode::AcceptEdits, ..Start::default() }), ["--model", "haiku", "--permission-mode", "acceptEdits"]);

        // Every Codex start there is: the words of its two lists and nothing else, never a flag
        // that skips its approvals or its sandbox.
        let allowed = [&KNOWN_MODELS[..], &["-m", "-s", "read-only"]].concat();
        let mut seen = std::collections::HashSet::new();
        for model in std::iter::once(None).chain(KNOWN_MODELS.map(CodexModel::parse)) {
            for mode in CodexMode::ALL {
                let codex = CodexStart { model, mode };
                let start = Start { agent: Agent::Codex, codex, ..Start::default() };
                let words = codex.args();
                assert!(words.iter().all(|arg| allowed.contains(&arg.as_str())), "{words:?}");
                assert_eq!(words.len(), 2 * (usize::from(model.is_some()) + usize::from(mode != CodexMode::Normal)), "{words:?}");
                let line = words.join(" ");
                assert!(line.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b' ')), "{line:?}");
                // Claude's part of a Codex start says nothing.
                assert!(args(start).is_empty(), "{start:?}");
                // Written as the board's file and a project's settings hold it, and read back.
                let written = serde_json::to_value(start).unwrap();
                assert_eq!(written["agent"], "codex");
                assert_eq!(serde_json::from_value::<Start>(written).unwrap(), start);
                // And what the window names by the words of the lists is that start.
                assert_eq!(Start::chosen(Some("codex"), model.as_ref().map(CodexModel::id), Some(mode.word())), start);
                assert!(seen.insert(line));
            }
        }
        assert_eq!(seen.len(), 20);
        assert_eq!(CodexStart { model: CodexModel::parse("gpt-6.1-terra"), mode: CodexMode::ReadOnly }.args(), ["-m", "gpt-6.1-terra", "-s", "read-only"]);

        // A Claude start is written as before there were agents: the default as `{}`, with neither
        // an agent nor a Codex part, and Claude's words for its model and mode.
        assert_eq!(serde_json::to_value(Start::default()).unwrap(), serde_json::json!({}));
        assert_eq!(serde_json::to_value(Start::claude(Some(Model::Opus), Mode::Plan)).unwrap(), serde_json::json!({ "model": "opus", "mode": "plan" }));
        assert_eq!(Start::chosen(None, Some("opus"), Some("plan")), Start::claude(Some(Model::Opus), Mode::Plan));
        assert_eq!(Start::chosen(Some("claude"), Some("gpt-6.1-sol"), Some("readOnly")), Start::default());
    }

    /// A chat's command line (Test 1): only fixed words, words of the lists and UUIDs, whatever the
    /// window or a file names; never a word that skips Claude Code's permissions or replaces its
    /// settings, servers or prompt; a session id that isn't a UUID gives no line at all, and a
    /// worktree name that isn't Pitwall's never reaches it.
    #[test]
    fn a_chat_line_holds_fixed_words_list_words_and_uuids_only() {
        let hostile = [
            "",
            "bypassPermissions",
            "--dangerously-skip-permissions",
            "--allow-dangerously-skip-permissions",
            "dangerously-skip-permissions",
            "--settings",
            "--system-prompt",
            "--mcp-config",
            "dontAsk",
            "Default",
            "AUTO",
            "plan --settings x",
            "opus; touch /tmp/pwned",
            "$(touch /tmp/pwned)",
            "high\n--dangerously-skip-permissions",
            "XHIGH",
            "auto ",
        ];
        for text in hostile {
            let start = ChatStart::of(Some(text), Some(text), Some(text));
            assert_eq!(start, ChatStart::default(), "{text:?}");
        }
        // `dontAsk` is a switch inside a chat, never a start.
        assert_eq!(ChatStart::of(None, Some("dontAsk"), None).mode, ChatMode::Default);
        assert_eq!(ChatMode::parse("bypassPermissions"), None);
        assert!(ChatMode::ALL.iter().all(|mode| mode.word() != "bypassPermissions"));

        let id = new_uuid();
        let other = new_uuid();
        let fixed = [
            "-p",
            "--input-format",
            "stream-json",
            "--output-format",
            "--verbose",
            "--include-partial-messages",
            "--permission-prompt-tool",
            "stdio",
            "--replay-user-messages",
            "--model",
            "--permission-mode",
            "--effort",
            "--prompt-suggestions",
            "--include-hook-events",
            "--session-id",
            "--resume",
            "--fork-session",
            "--resume-session-at",
            "--worktree",
        ];
        let words: Vec<&str> = Model::ALL
            .iter()
            .map(|model| model.alias())
            .chain(ChatMode::ALL.iter().map(|mode| mode.word()))
            .chain(Effort::ALL.iter().map(|effort| effort.word()))
            .collect();
        let forbidden = ["bypassPermissions", "--dangerously-skip-permissions", "--allow-dangerously-skip-permissions", "--settings", "--system-prompt", "--mcp-config", "--agent", "--add-dir", "--strict-mcp-config"];
        let name = worktree_name();
        assert!(is_worktree_name(&name), "{name}");
        let sessions = [
            ChatSession::New(id.clone()),
            ChatSession::Resume(id.clone()),
            ChatSession::Fork { from: other.clone(), at: None, id: id.clone() },
            ChatSession::Fork { from: other.clone(), at: Some(new_uuid()), id: id.clone() },
        ];
        for model in std::iter::once(None).chain(Model::ALL.into_iter().map(Some)) {
            for mode in ChatMode::ALL {
                for effort in std::iter::once(None).chain(Effort::ALL.into_iter().map(Some)) {
                    for session in &sessions {
                        for (suggestions, hooks) in [(false, false), (true, true)] {
                            for worktree in [None, Some(name.as_str()), Some("../../etc"), Some("chat-zzzzzzzz"), Some("--settings")] {
                                let start = ChatStart { model, mode, effort };
                                let args = chat_args(start, session, suggestions, hooks, worktree).unwrap();
                                for arg in &args {
                                    let uuid = is_uuid(arg);
                                    assert!(fixed.contains(&arg.as_str()) || words.contains(&arg.as_str()) || uuid || *arg == name, "{arg:?} in {args:?}");
                                    assert!(!forbidden.contains(&arg.as_str()), "{arg:?}");
                                }
                                // `dontAsk` never starts a chat.
                                assert!(!args.iter().any(|arg| arg == "dontAsk"), "{args:?}");
                                assert_eq!(args.iter().any(|arg| arg == "--worktree"), worktree == Some(name.as_str()), "{args:?}");
                                assert_eq!(args.iter().any(|arg| arg == "--prompt-suggestions"), suggestions);
                                assert_eq!(args.iter().any(|arg| arg == "--include-hook-events"), hooks);
                            }
                        }
                    }
                }
            }
        }

        // A session id that isn't a UUID gives no line: no `--resume` with anything else.
        for bad in ["", "abc", "../x", "--settings", "11111111-1111-1111-1111-11111111111", "11111111-1111-1111-1111-1111111111111", "g1111111-1111-1111-1111-111111111111"] {
            let start = ChatStart::default();
            assert_eq!(chat_args(start, &ChatSession::Resume(bad.into()), false, false, None), None, "{bad:?}");
            assert_eq!(chat_args(start, &ChatSession::New(bad.into()), false, false, None), None, "{bad:?}");
            assert_eq!(chat_args(start, &ChatSession::Fork { from: bad.into(), at: None, id: id.clone() }, false, false, None), None, "{bad:?}");
            assert_eq!(chat_args(start, &ChatSession::Fork { from: other.clone(), at: Some(bad.into()), id: id.clone() }, false, false, None), None, "{bad:?}");
        }
        let fork = chat_args(ChatStart::default(), &ChatSession::Fork { from: other.clone(), at: None, id: id.clone() }, false, false, None).unwrap();
        assert_eq!(fork[fork.len() - 5..], ["--resume".to_string(), other.clone(), "--fork-session".into(), "--session-id".into(), id.clone()]);
    }
}
