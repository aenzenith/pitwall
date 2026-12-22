//! Antigravity (Google's `agy` CLI): what tells it from another agent (`PROFILE`), the model and
//! the mode a session of it starts with, and the words of its command lines. Its models are no
//! list of Pitwall's: they are what `agy models` prints (`core/antigravity_cli.rs`), each a `Slug`
//! held to a strict shape before it may go onto a command line, and checked against that list
//! before a session starts (`Core::checked_start`). A session in a tab always has `--no-server`,
//! so that its process stays the tab's own; never `--dangerously-skip-permissions`, `--add-dir`,
//! `--sandbox` or a settings text made from anything read.

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use serde_json::{Map, Value};

use super::{Agent, AgentModule, Caps, Profile, SessionId};
use crate::start::Start;

/// Whether Antigravity is offered in Sohbet, through its ACP server (`agy acp`, `chat/acp.rs`): not
/// in the app yet. `agy` 1.6.2 was seen writing a file in its asking mode without asking; it opens
/// once a live run shows its permissions come (`a_live` in `chat/acp/tests.rs`). The tests keep the
/// chat's code checked meanwhile.
pub const CHAT: bool = cfg!(test);

pub const PROFILE: Profile = Profile {
    id: "antigravity",
    name: "Antigravity",
    program: "agy",
    version: "agy --version",
    home: ".gemini/antigravity-cli",
    home_var: None,
    account_var: "",
    week_kind: "antigravityWeek",
    spend_kind: "antigravitySpend",
    told_by: Some("antigravity"),
    // Asked of `agy` itself (`Caps::asks_models`).
    models: &[],
    modes: &["normal", "asks", "plan"],
    chat_kind: "antigravity-chat",
    session_id: SessionId::Told,
    marks: false,
    moves: false,
    tells_early: false,
    presumed: false,
    empty_day: false,
    status_app: Some("antigravity"),
    status_done: true,
    // Its limits are what `agy usage` says (`antigravity_usage.rs`); no tokens (no source of them
    // is clean yet), no accounts of Pitwall's, no chat yet (`CHAT`), none of Delta's, no run in the background (`agy -p` can't be held to
    // read-only tools), and its dialogs aren't read off the screen: the tab itself is shown for
    // them.
    caps: Caps {
        hook: true,
        permission: true,
        start: true,
        resume: true,
        models: true,
        modes: true,
        fuel: true,
        tokens: false,
        accounts: false,
        radio: true,
        vscode: false,
        chat: CHAT,
        assistant: false,
        background: false,
        asks_models: true,
        dialogs: false,
    },
};

/// The only settings text Pitwall ever gives `agy`: its mode that asks before each step. Quoted
/// for the shell the line runs in.
pub const ASKS_WORDS: [&str; 2] = ["--settings", "'{\"agentMode\":\"\"}'"];

pub struct Antigravity;

impl AgentModule for Antigravity {
    fn profile(&self) -> &'static Profile {
        &PROFILE
    }

    fn show_fuel(&self, all: &mut crate::settings::Settings, bar: Option<bool>, popover: Option<bool>, overview: Option<bool>) -> bool {
        super::show_fuel_in(all, Agent::Antigravity, bar, popover, overview)
    }

    /// No account of Pitwall's: nothing goes into its environment for one.
    fn account_env(&self, _dir: &std::path::Path) -> Vec<(&'static str, std::ffi::OsString)> {
        Vec::new()
    }

    fn chosen(&self, model: Option<&str>, mode: Option<&str>) -> Start {
        let antigravity = AntigravityStart { model: model.and_then(Slug::parse), mode: mode.and_then(AntigravityMode::parse).unwrap_or_default() };
        Start { agent: Agent::Antigravity, agent_starts: AgentStarts { antigravity }, ..Start::default() }
    }

    fn take_model(&self, start: &mut Start, model: Option<&str>) -> bool {
        let taken = model.map(Slug::parse);
        if taken == Some(None) {
            return false;
        }
        start.agent_starts.antigravity.model = taken.flatten();
        true
    }

    fn take_mode(&self, start: &mut Start, mode: &str) -> bool {
        let taken = AntigravityMode::parse(mode);
        start.agent_starts.antigravity.mode = taken.unwrap_or(start.agent_starts.antigravity.mode);
        taken.is_some()
    }

    fn named<'a>(&self, start: &'a Start) -> (Option<&'a str>, Option<&'static str>) {
        let part = &start.agent_starts.antigravity;
        (part.model.as_ref().map(Slug::as_str), Some(part.mode).filter(|mode| *mode != AntigravityMode::Normal).map(AntigravityMode::word))
    }

    /// `agy --no-server`, the model and the mode of `start`. `agy` takes no id for a new
    /// conversation: `session` is never among them.
    fn start_words(&self, start: Start, _session: Option<&str>) -> Vec<String> {
        let mut words = vec![PROFILE.program.to_string(), "--no-server".to_string()];
        words.extend(start.agent_starts.antigravity.args());
        words
    }

    /// `agy --no-server`, the mode it goes on in and `--conversation <id>`. `agy` keeps no mode
    /// with a conversation: one opened by its id alone comes up in `auto`, so the mode it was
    /// started in is told again each time (`Core::antigravity_mode_of`); the model stays its own.
    fn resume_words(&self, session: &str, start: Option<Start>) -> Vec<String> {
        let mode = start.map(|start| start.agent_starts.antigravity.mode).unwrap_or_default();
        let mut words = vec![PROFILE.program.to_string(), "--no-server".to_string()];
        words.extend(AntigravityStart { model: None, mode }.args());
        words.extend(["--conversation".to_string(), session.to_string()]);
        words
    }

    /// Nothing by the read-only switch: its mode is kept by session (`antigravity_modes.rs`).
    fn again(&self, _read_only: bool) -> Option<Start> {
        None
    }

    /// Nothing: it opens an image by the path its prompt names (and asks first in Asks).
    #[cfg(unix)]
    fn images_flag(&self, _folder: &std::path::Path, _var: &str) -> Option<String> {
        None
    }

    /// None: `agy` has no run held to read-only tools.
    fn background_args(&self, _start: Start, _session: Option<&str>) -> Option<Vec<String>> {
        None
    }

    /// `agy -i <prompt>` sends its prompt at once, where the others take it after `--`.
    fn prompt_flag(&self) -> &'static str {
        "-i"
    }
}

/// A model of `agy`'s, by the slug its `--model` takes: lower-case letters, digits, dots and
/// hyphens, 64 bytes at most, beginning with a letter. Nothing else is one, so no shell word or
/// option can get onto a command line through it.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Slug {
    bytes: [u8; 64],
    len: u8,
}

impl Slug {
    pub fn parse(text: &str) -> Option<Self> {
        let fits = (1..=64).contains(&text.len())
            && text.as_bytes()[0].is_ascii_lowercase()
            && text.bytes().all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'.' || byte == b'-');
        if !fits {
            return None;
        }
        let mut bytes = [0; 64];
        bytes[..text.len()].copy_from_slice(text.as_bytes());
        Some(Self { bytes, len: text.len() as u8 })
    }

    pub fn as_str(&self) -> &str {
        // Only ASCII ever gets in (`parse`).
        std::str::from_utf8(&self.bytes[..self.len as usize]).unwrap_or_default()
    }
}

impl std::fmt::Debug for Slug {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.as_str())
    }
}

impl Serialize for Slug {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

/// The mode an Antigravity session starts in: `agy`'s own (`auto` unless its settings say
/// otherwise), the one that asks before each step, or planning first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum AntigravityMode {
    #[default]
    Normal,
    Asks,
    Plan,
}

impl AntigravityMode {
    pub const ALL: [Self; 3] = [Self::Normal, Self::Asks, Self::Plan];

    /// The window's word for it.
    pub fn word(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Asks => "asks",
            Self::Plan => "plan",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|mode| mode.word() == text)
    }

    /// `agy`'s words for it, each a constant.
    fn args(self) -> &'static [&'static str] {
        match self {
            Self::Normal => &[],
            Self::Asks => &ASKS_WORDS,
            Self::Plan => &["--mode", "plan"],
        }
    }
}

/// How an Antigravity session starts. The default is `agy`'s own on both counts: no flag.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AntigravityStart {
    /// None: the model `agy` picks itself.
    pub model: Option<Slug>,
    pub mode: AntigravityMode,
}

impl AntigravityStart {
    pub const fn new() -> Self {
        Self { model: None, mode: AntigravityMode::Normal }
    }

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Its arguments: `--model <slug>` and the mode's constants.
    pub fn args(self) -> Vec<String> {
        let mut args = Vec::new();
        if let Some(model) = self.model {
            args.extend(["--model".to_string(), model.as_str().to_string()]);
        }
        args.extend(self.mode.args().iter().map(|word| word.to_string()));
        args
    }

    /// As a file keeps it (`{ "model", "mode" }`): a model that isn't a slug, or a mode that isn't
    /// one of the list, is `agy`'s own.
    pub fn of_value(value: &Value) -> Self {
        Self {
            model: value.get("model").and_then(Value::as_str).and_then(Slug::parse),
            mode: value.get("mode").and_then(Value::as_str).and_then(AntigravityMode::parse).unwrap_or_default(),
        }
    }

    pub fn to_value(self) -> Value {
        let mut part = Map::new();
        if let Some(model) = self.model {
            part.insert("model".into(), Value::String(model.as_str().to_string()));
        }
        if self.mode != AntigravityMode::Normal {
            part.insert("mode".into(), Value::String(self.mode.word().to_string()));
        }
        Value::Object(part)
    }
}

/// The later agents' parts of a start, as a file keeps them under `agentStarts`
/// (`{ "<agent>": { "model", "mode" } }`), where 1.44.0 already keeps the parts of agents it
/// doesn't know and writes them back: an older Pitwall loses none of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct AgentStarts {
    pub antigravity: AntigravityStart,
}

impl AgentStarts {
    pub const fn new() -> Self {
        Self { antigravity: AntigravityStart::new() }
    }

    pub fn is_default(&self) -> bool {
        self.antigravity.is_default()
    }

    /// From an `agentStarts` object; anything else is the default.
    pub fn of_map(map: Option<&Map<String, Value>>) -> Self {
        Self { antigravity: map.and_then(|map| map.get(PROFILE.id)).map(AntigravityStart::of_value).unwrap_or_default() }
    }
}

impl Serialize for AgentStarts {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = Map::new();
        if !self.antigravity.is_default() {
            map.insert(PROFILE.id.into(), self.antigravity.to_value());
        }
        map.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for AgentStarts {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(match Value::deserialize(deserializer)? {
            Value::Object(map) => Self::of_map(Some(&map)),
            _ => Self::default(),
        })
    }
}

/// Puts back into a start's `agentStarts` the parts of the agents this version doesn't know, as
/// `kept` (the object the file had) holds them; a known agent's part is the start's own to say.
pub fn keep_later_starts(start: &mut Map<String, Value>, kept: Option<&Value>) {
    let Some(Value::Object(kept)) = kept else {
        return;
    };
    let later: Vec<(&String, &Value)> = kept.iter().filter(|(key, _)| Agent::parse(key).is_none()).collect();
    if later.is_empty() {
        return;
    }
    let starts = start.entry(crate::start::AGENT_STARTS).or_insert_with(|| Value::Object(Map::new()));
    if let Value::Object(starts) = starts {
        for (key, value) in later {
            starts.entry(key.clone()).or_insert_with(|| value.clone());
        }
    }
}

/// A project's `agentStarts` as the window sends it, kept with what the file had: the known agents'
/// parts as the window says them (each read back through its own shape, so nothing else gets in),
/// every other agent's as the file had it.
pub fn merge_project_starts(window: Option<&Map<String, Value>>, stored: Option<&Map<String, Value>>) -> Option<Map<String, Value>> {
    let mut merged: Map<String, Value> = stored.map(|stored| stored.iter().filter(|(key, _)| Agent::parse(key).is_none()).map(|(key, value)| (key.clone(), value.clone())).collect()).unwrap_or_default();
    let ours = AgentStarts::of_map(window);
    if !ours.antigravity.is_default() {
        merged.insert(PROFILE.id.into(), ours.antigravity.to_value());
    }
    (!merged.is_empty()).then_some(merged)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only a slug of the strict shape is a model: nothing a file or the window says can put an
    /// option or a shell word onto `agy`'s command line.
    #[test]
    fn only_a_slug_of_its_shape_is_a_model() {
        for good in ["gemini-4-hydrogen-low", "gemini-helium-xhigh", "a", "g3.5-pro"] {
            assert_eq!(Slug::parse(good).map(|slug| slug.as_str().to_string()), Some(good.to_string()));
        }
        let long = "a".repeat(65);
        for bad in ["", "Gemini", "-low", "1gem", "a b", "a;b", "a'b", "$(x)", "../a", "a/b", "a\nb", "ä", "a_b", long.as_str()] {
            assert!(Slug::parse(bad).is_none(), "{bad:?}");
        }
    }

    /// A start's part goes under `agentStarts` beside the parts of agents this version doesn't
    /// know, which stay as they came; one that doesn't fit is `agy`'s own and the start stays
    /// Antigravity's.
    #[test]
    fn a_start_keeps_its_part_in_agent_starts_beside_an_unknown_agents() {
        let file = serde_json::json!({ "agent": "antigravity", "agentStarts": { "antigravity": { "model": "gemini-helium-low", "mode": "plan" }, "kimi": { "x": 1 } } });
        let start: Start = serde_json::from_value(file.clone()).unwrap();
        assert_eq!(start.agent, Agent::Antigravity);
        assert_eq!(start.agent_starts.antigravity.model.map(|slug| slug.as_str().to_string()).as_deref(), Some("gemini-helium-low"));
        assert_eq!(start.agent_starts.antigravity.mode, AntigravityMode::Plan);
        let mut written = serde_json::to_value(start).unwrap();
        keep_later_starts(written.as_object_mut().unwrap(), file.get("agentStarts"));
        assert_eq!(written, file);

        let odd: Start = serde_json::from_value(serde_json::json!({ "agent": "antigravity", "agentStarts": { "antigravity": { "model": "--yolo", "mode": "auto" } } })).unwrap();
        assert_eq!((odd.agent, odd.agent_starts.antigravity), (Agent::Antigravity, AntigravityStart::default()));

        // A part changed back to `agy`'s own isn't brought back by what the file had.
        let mut normal = serde_json::to_value(Start { agent: Agent::Antigravity, ..Start::default() }).unwrap();
        keep_later_starts(normal.as_object_mut().unwrap(), file.get("agentStarts"));
        assert_eq!(normal["agentStarts"], serde_json::json!({ "kimi": { "x": 1 } }));

        let stored = serde_json::json!({ "antigravity": { "mode": "asks" }, "kimi": { "x": 1 } });
        let window = serde_json::json!({ "antigravity": { "model": "gemini-helium-low", "mode": "nope", "extra": "$(x)" }, "kimi": { "y": 2 } });
        let merged = merge_project_starts(window.as_object(), stored.as_object()).map(Value::Object);
        assert_eq!(merged, Some(serde_json::json!({ "antigravity": { "model": "gemini-helium-low" }, "kimi": { "x": 1 } })));
    }

    /// Fixed words, a checked slug and a UUID: nothing else reaches the command line.
    #[test]
    fn an_antigravity_line_holds_fixed_words_a_checked_slug_and_a_uuid_only() {
        let id = "cbef7ca5-b52a-4f9c-b289-48166ecbd0bb";
        let start = |model: Option<&str>, mode| Start { agent: Agent::Antigravity, agent_starts: AgentStarts { antigravity: AntigravityStart { model: model.and_then(Slug::parse), mode } }, ..Start::default() };
        let line = |start| Antigravity.start_words(start, Some(id)).join(" ");
        assert_eq!(line(start(None, AntigravityMode::Normal)), "agy --no-server");
        assert_eq!(line(start(Some("gemini-4-hydrogen-low"), AntigravityMode::Asks)), "agy --no-server --model gemini-4-hydrogen-low --settings '{\"agentMode\":\"\"}'");
        assert_eq!(line(start(None, AntigravityMode::Plan)), "agy --no-server --mode plan");
        let again = |mode| Antigravity.resume_words(id, Some(start(Some("gemini-4-hydrogen-low"), mode))).join(" ");
        assert_eq!(again(AntigravityMode::Asks), format!("agy --no-server --settings '{{\"agentMode\":\"\"}}' --conversation {id}"));
        assert_eq!(again(AntigravityMode::Plan), format!("agy --no-server --mode plan --conversation {id}"));
        assert_eq!(Antigravity.resume_words(id, None).join(" "), format!("agy --no-server --conversation {id}"));
        for mode in AntigravityMode::ALL {
            let words = [line(start(Some("gemini-helium-high"), mode)), again(mode)].join(" ");
            for never in ["--dangerously-skip-permissions", "--add-dir", "--sandbox", "-p "] {
                assert!(!words.contains(never), "{words}");
            }
        }
        assert!(Antigravity.background_args(start(None, AntigravityMode::Normal), None).is_none());
    }
}
