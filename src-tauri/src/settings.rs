//! App settings, kept in the app's config folder (not shared with the extension).

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::registry::{now_ms, same_path, write_durable};
use crate::agent::{Agent, AgentWord};
use crate::start::{CodexMode, CodexModel, CodexStart, Mode, Model, Start};

/// A project's own command (queue worker, migrations, tests…), run from the detail panel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct CustomCommand {
    pub id: String,
    pub name: String,
    pub command: String,
    /// A worker or watcher: restarted if it crashes, like the dev server.
    pub keep_running: bool,
    /// Ask before running (migrations and other hard-to-undo commands).
    pub confirm: bool,
    /// Started and stopped together with the dev server.
    pub with_server: bool,
}

/// One of a project's other addresses: staging, production, the admin panel, the issue tracker…
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectLink {
    pub name: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectSettings {
    /// The folder inside the project its dev server and commands run in, and whose files are
    /// read for them (`ProjectSettings::work_dir`): written from the project's folder, its
    /// parts joined by `/` (`project`, `apps/web`); none: the project's own folder. Whatever a
    /// file says that isn't such a path (absolute, with `..`) is none.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "folder_or_none")]
    pub folder: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub script: Option<String>,
    /// The command line its dev server runs in place of the package manager's script (Project
    /// Settings › its dev server, "Command"): run as written by the user's shell in the folder it
    /// runs in, `{port}` in it filled with a free port (`resolve::fill_port`). None: the script.
    /// One that is empty or holds a control character is none, whatever the file says.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "line_or_none")]
    pub server_command: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub commands: Vec<CustomCommand>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub links: Vec<ProjectLink>,
    /// The model a Claude session started here takes (a board card given, "New Claude"); none:
    /// the one Claude Code picks itself. One of a fixed list, whatever the file says (`start.rs`).
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "crate::start::model_or_none")]
    pub claude_model: Option<Model>,
    /// The mode such a session starts in.
    #[serde(skip_serializing_if = "Mode::is_normal", deserialize_with = "crate::start::mode_or_normal")]
    pub claude_mode: Mode,
    /// The agent a session started here goes to when none is picked (a board card given, the
    /// terminal panel's `+` at a click); Claude when the file names none. One of a newer Pitwall's
    /// is kept as it is and answers for nothing (`ProjectSettings::start`): a session of the
    /// project then starts only with an agent picked for it.
    #[serde(skip_serializing_if = "AgentWord::is_claude")]
    pub agent: AgentWord,
    /// Each later agent's model and mode for the project (`{ "<agent>": { "model", "mode" } }`):
    /// Antigravity's read through its own shape (`AgentStarts::of_map`), a newer Pitwall's agent's
    /// kept as it came and written back.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "object_or_none")]
    pub agent_starts: Option<Map<String, Value>>,
    /// The model a Codex session started here takes; none: the one Codex picks itself. One of a
    /// fixed list, whatever the file says (`start.rs`).
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "crate::start::codex_model_or_none")]
    pub codex_model: Option<CodexModel>,
    /// The mode such a session starts in.
    #[serde(skip_serializing_if = "CodexMode::is_normal", deserialize_with = "crate::start::codex_mode_or_normal")]
    pub codex_mode: CodexMode,
    /// The three letters the mini tower writes for the project, in place of those told from its
    /// name (`codes` in `src/lib/tower.ts`).
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "code_or_none")]
    pub code: Option<String>,
    /// Where the project opens from each place, in place of Pitwall's own choice
    /// (`Settings::open`); a place left out takes Pitwall's.
    #[serde(skip_serializing_if = "ProjectOpen::is_empty")]
    pub open: ProjectOpen,
    /// What a double click on its row opened before `open` (`editor`, or none for its Files
    /// window): read from an older file into `open` (`ProjectSettings::upgraded`), never written.
    #[serde(skip_serializing, deserialize_with = "editor_or_none")]
    pub double_click: Option<String>,
    /// The user allowed the project's chats (O6: its hooks and MCP servers run in them): asked
    /// once, before its first chat (`Core::chat_trust`). This Mac's own: never in a backup.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub chat_trusted: bool,
    /// A card that reaches To review is read by another agent by itself (`core/second_eye/`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub second_eye: bool,
    /// The ClickUp list its board takes tasks from, and what a card's move writes there
    /// (Settings › Integrations › ClickUp, `core/clickup.rs`); none: bound to no list. In a backup like
    /// the rest of the project's settings.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "clickup_or_none")]
    pub clickup: Option<ProjectClickUp>,
    /// Posta's rules that bind a mail to the project (`core/mail/`, `docs/MAIL.md` §1): a sender's
    /// address, a domain, a recipient or a word of the subject. In a backup like the rest of the
    /// project's settings; an entry that doesn't fit, or whose value isn't plain one-line text, is
    /// dropped as it is read (`mail_rules`), and each is held to `mail::rules::valid` where it is
    /// added or used. Changed through Posta's own commands only.
    #[serde(skip_serializing_if = "Vec::is_empty", deserialize_with = "mail_rules")]
    pub mail: Vec<crate::mail::rules::Rule>,
    /// The Google Chat chats bound to the project, each with what its agents may do there
    /// (`core/gchat/bonds.rs`): its own word, over what a chat lets every project's do
    /// (`GChatSettings::everywhere`). In a backup like the rest of the project's settings, what the agents
    /// may do left out; changed through Google Chat's own commands only.
    #[serde(skip_serializing_if = "Vec::is_empty", deserialize_with = "chats")]
    pub gchat: Vec<ProjectChat>,
    /// The pages of it taken as a card is given and once it is done (Önce / Sonra,
    /// `core/captures.rs`); none: never set. In a backup like the rest of the project's settings;
    /// the sign-in its captures use is not here.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "capture_or_none")]
    pub capture: Option<ProjectCapture>,
}

/// A Google Chat chat bound to a project: a space, a group chat or a direct message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectChat {
    /// Google's name for it (`spaces/…`).
    pub space: String,
    /// What it was called when it was last seen.
    pub name: String,
    pub kind: ChatKind,
    pub agents: ChatRight,
}

impl Default for ProjectChat {
    fn default() -> Self {
        Self { space: String::new(), name: String::new(), kind: ChatKind::Space, agents: ChatRight::Ask }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ChatKind {
    #[default]
    Space,
    Group,
    /// A direct message with one person.
    Direct,
    /// A direct message with a Chat app.
    App,
}

/// What the project's agents may do in a chat bound to it: nothing, read, write once the user said
/// yes to each message, or write at once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum ChatRight {
    None,
    Read,
    #[default]
    Ask,
    Send,
}

/// A project's chats as a file names them: each once, of a name Google gives, a right it doesn't
/// know read as asking.
pub(crate) fn chats<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<ProjectChat>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    let mut kept: Vec<ProjectChat> = Vec::new();
    for mut entry in value.as_array().cloned().unwrap_or_default() {
        if let Some(right) = entry.get("agents") {
            if serde_json::from_value::<ChatRight>(right.clone()).is_err() {
                entry["agents"] = Value::from("ask");
            }
        }
        let Ok(chat) = serde_json::from_value::<ProjectChat>(entry) else { continue };
        if crate::gchat::names::is_space(&chat.space) && !kept.iter().any(|known| known.space == chat.space) {
            kept.push(chat);
        }
    }
    Ok(kept)
}

/// What a project's captures take, and whether they do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectCapture {
    pub on: bool,
    /// Paths of its own address, each from `/` on.
    pub pages: Vec<String>,
    /// Of `CAPTURE_WIDTHS`, in that order.
    pub widths: Vec<u32>,
    /// The seconds a page is left to settle: 1 or 3.
    pub wait: u8,
}

/// The widths a page is taken at: a computer's and a phone's.
pub const CAPTURE_WIDTHS: [u32; 2] = [1280, 390];
/// The most pages of a project.
pub const CAPTURE_PAGES: usize = 6;

impl Default for ProjectCapture {
    fn default() -> Self {
        Self { on: false, pages: Vec::new(), widths: CAPTURE_WIDTHS.to_vec(), wait: 1 }
    }
}

impl ProjectCapture {
    /// Itself, held to what a capture takes, whoever wrote it: paths that stay on the project's
    /// address, each once, and the two widths and waits there are.
    pub fn checked(mut self) -> Self {
        let mut kept: Vec<String> = Vec::new();
        for page in self.pages {
            let page = page.trim();
            let fits = page.starts_with('/') && !page.starts_with("//") && !page.contains('\\') && page.len() <= 300 && !page.chars().any(char::is_control);
            if fits && kept.len() < CAPTURE_PAGES && !kept.iter().any(|kept| kept == page) {
                kept.push(page.to_string());
            }
        }
        self.pages = kept;
        self.widths = CAPTURE_WIDTHS.into_iter().filter(|width| self.widths.contains(width)).collect();
        if self.widths.is_empty() {
            self.widths = CAPTURE_WIDTHS.to_vec();
        }
        self.wait = if self.wait == 3 { 3 } else { 1 };
        self
    }
}

fn capture_or_none<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<ProjectCapture>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok(serde_json::from_value::<ProjectCapture>(value).ok().map(ProjectCapture::checked))
}

/// A part a newer Pitwall writes and this one only keeps (`agentStarts`): an object as it came,
/// nothing for anything else.
pub fn object_or_none<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<Map<String, Value>>, D::Error> {
    Ok(match Value::deserialize(deserializer)? {
        Value::Object(map) => Some(map),
        _ => None,
    })
}

/// The longest value a mail rule keeps: an address is 254 bytes at most.
const MAIL_RULE_MAX: usize = 254;

/// A project's mail rules as a file or a backup has them: every entry that is a rule of a known
/// kind whose value is plain text on one line, trimmed, at most `MAIL_RULE_MAX` bytes; the rest
/// dropped. Whether a value is an address or a domain that may be bound is `mail::rules::valid`'s
/// to say where a rule is added or used.
fn mail_rules<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Vec<crate::mail::rules::Rule>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    let entries = match value {
        Value::Array(entries) => entries,
        _ => Vec::new(),
    };
    let mut rules: Vec<crate::mail::rules::Rule> = Vec::new();
    for entry in entries {
        let Ok(mut rule) = serde_json::from_value::<crate::mail::rules::Rule>(entry) else {
            continue;
        };
        rule.value = rule.value.trim().to_string();
        let plain = !rule.value.is_empty() && rule.value.len() <= MAIL_RULE_MAX && !rule.value.chars().any(char::is_control);
        if plain && !rules.contains(&rule) {
            rules.push(rule);
        }
    }
    Ok(rules)
}

/// A project's ClickUp list (`ProjectSettings::clickup`): where it is, by the names it had when it
/// was picked, the status each column writes, and whether a move writes it. One list a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectClickUp {
    /// The list's id: letters and digits only, whatever the file says (`clickup_or_none`).
    pub list: String,
    /// Its name, its space's, its folder's (none for a list in no folder) and its workspace's.
    pub name: String,
    pub space: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    pub team: String,
    pub team_name: String,
    /// The folder whose current sprint it follows ("Güncel sprint"): `list` and `name` are then the
    /// sprint last found there, the latest of its lists that has begun (`core/clickup.rs`,
    /// `current_sprint`). None: the one list picked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sprint: Option<String>,
    /// The status a card moved into each column writes; none: the task's status is left as it is.
    pub statuses: ColumnStatuses,
    /// A card's move writes its column's status ("Kart taşınınca durumu ClickUp'a yaz").
    pub write: bool,
}

impl Default for ProjectClickUp {
    fn default() -> Self {
        Self { list: String::new(), name: String::new(), space: String::new(), folder: None, team: String::new(), team_name: String::new(), sprint: None, statuses: ColumnStatuses::default(), write: true }
    }
}

/// The ClickUp status each of the board's columns writes; none leaves the task's status alone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ColumnStatuses {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub queued: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub claude: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub review: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub done: Option<String>,
}

/// A ClickUp id as Pitwall takes one (a list's, a workspace's, a task's): letters and digits,
/// nothing else, so it never carries a path or a query into an address.
pub fn is_clickup_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 32 && id.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

/// A project's ClickUp list as a file or a backup has it: none when it doesn't fit, or names a
/// list or a workspace by anything but letters and digits.
fn clickup_or_none<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<ProjectClickUp>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok(serde_json::from_value::<ProjectClickUp>(value).ok().and_then(ProjectClickUp::checked))
}

impl ProjectClickUp {
    /// Itself, when its list and its workspace are named by letters and digits alone (a sprint's
    /// folder named otherwise is dropped); else none.
    pub fn checked(mut self) -> Option<Self> {
        if !is_clickup_id(&self.list) || !is_clickup_id(&self.team) {
            return None;
        }
        self.sprint = self.sprint.filter(|folder| is_clickup_id(folder));
        Some(self)
    }
}

/// Settings › Integrations: each integration's switch. This Mac's own, in no backup.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Integrations {
    pub clickup: IntegrationSwitch,
    pub calendar: CalendarSettings,
    /// The checkpoint's hosts (`core/hosts.rs`): Bitbucket reads nothing before its token is
    /// given, GitHub nothing before the user turns it on.
    pub bitbucket: HostSettings,
    #[serde(default = "HostSettings::github")]
    pub github: HostSettings,
    /// Posta (`core/mail/`, `docs/MAIL.md`): off until the user turns it on; its accounts with it.
    pub mail: MailSettings,
    /// Google Chat (`core/gchat/`): off until the user turns it on; its account with it.
    pub gchat: GChatSettings,
}

/// Settings › Integrations › Google Chat. Nothing is asked of Google while `on` is false or no one
/// is signed in. No secret is ever kept here: the refresh token and a client of the user's own are
/// in the system's keyring alone (`gchat::secret`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct GChatSettings {
    pub on: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<GChatAccount>,
    /// The sign-in runs with the client the user gave, in place of Pitwall's.
    pub own_client: bool,
    pub notify: GChatNotify,
    /// A banner holds the message's words; off, only who wrote and where.
    pub notify_text: bool,
    /// The Overview's chip.
    pub overview: bool,
    /// The count beside the menu bar's icon.
    pub bar: bool,
    /// The chats bound to every project at once, those added later too, each with what their agents
    /// may do there; a project's own bond (`ProjectSettings::gchat`) goes before it. In a backup with
    /// the projects, as those are.
    #[serde(skip_serializing_if = "Vec::is_empty", deserialize_with = "chats")]
    pub everywhere: Vec<ProjectChat>,
}

impl Default for GChatSettings {
    fn default() -> Self {
        Self { on: false, account: None, own_client: false, notify: GChatNotify::default(), notify_text: true, overview: true, bar: false, everywhere: Vec::new() }
    }
}

/// Who is signed in: Google's id for them, and the permissions they gave.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct GChatAccount {
    pub name: String,
    pub address: String,
    /// `users/…`.
    pub user: String,
    /// The scopes given, each without its address (`chat.messages`).
    pub scopes: Vec<String>,
}

/// Which new messages are told of: direct ones and those that name the user, all, or none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum GChatNotify {
    #[default]
    Mentions,
    All,
    Off,
}

/// Settings › Integrations › Posta. Nothing is read or asked of any server while `on` is false or
/// an account's own switch is off. No secret is ever kept here: a password or a refresh token is
/// in the system's keyring alone (`mail::secret`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MailSettings {
    pub on: bool,
    pub accounts: Vec<MailAccount>,
    /// The Overview's chip, on until the user turns it off.
    pub overview: bool,
    /// The count beside the menu bar's icon, on until the user turns it off.
    pub bar: bool,
    /// A message's remote images are fetched as it opens, with no "Göster" first.
    pub remote_images: bool,
    pub notify: MailNotify,
}

impl Default for MailSettings {
    fn default() -> Self {
        Self { on: false, accounts: Vec::new(), overview: true, bar: true, remote_images: false, notify: MailNotify::default() }
    }
}

/// Which new mail is told of: `mine` (to the user from a person, or bound to a project), `all`,
/// or none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum MailNotify {
    #[default]
    Mine,
    All,
    Off,
}

/// One of Posta's accounts: where its servers are and who it is. Its password or refresh token is
/// the keyring's, under its id; nothing of it is a field here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct MailAccount {
    /// Letters, digits and `-` (`core::mail::is_account_id`): the keyring item's user, and a part
    /// of each message's id.
    pub id: String,
    /// What Pitwall's own lists call it; never sent (`sender` is).
    pub name: String,
    /// The user's name in what is sent, beside the address; empty, the address goes alone.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub sender: String,
    pub address: String,
    pub provider: MailProvider,
    pub on: bool,
    /// An `imap` account's servers; Google's and Microsoft's are their own (`mail::oauth`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub imap: Option<crate::mail::Server>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub smtp: Option<crate::mail::Server>,
    /// An `imap` account's login name.
    pub user: String,
    /// Markdown, put below `-- ` in what is sent.
    pub signature: String,
}

impl Default for MailAccount {
    fn default() -> Self {
        Self { id: String::new(), name: String::new(), sender: String::new(), address: String::new(), provider: MailProvider::Imap, on: true, imap: None, smtp: None, user: String::new(), signature: String::new() }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum MailProvider {
    Google,
    Microsoft,
    #[default]
    Imap,
}

/// Settings › Integrations › Bitbucket or GitHub (`core/hosts.rs`): the host's switch, the listed
/// projects turned off (by path), the projects whose red runs the user hid until they show them
/// again (`hidden`, by path), whether its runs and reviews stand on the Overview's road (`overview`),
/// whether the reviews asked of the user are read (`reviews`), and which changes are told
/// (`notify`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HostSettings {
    pub on: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub off: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<String>,
    pub overview: bool,
    pub reviews: bool,
    pub notify: HostNotify,
}

impl Default for HostSettings {
    fn default() -> Self {
        Self { on: true, off: Vec::new(), hidden: Vec::new(), overview: true, reviews: true, notify: HostNotify::default() }
    }
}

impl HostSettings {
    /// GitHub's: off until the user turns it on, as it reads with their own `gh` session.
    pub fn github() -> Self {
        Self { on: false, ..Self::default() }
    }
}

/// What a host's changes are told of: a run that ended red or couldn't start, one back to green,
/// a review asked, the user's pull request approved or merged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HostNotify {
    pub failed: bool,
    pub green: bool,
    pub review: bool,
    pub done: bool,
}

impl Default for HostNotify {
    fn default() -> Self {
        Self { failed: true, green: false, review: true, done: false }
    }
}

impl Default for Integrations {
    fn default() -> Self {
        Self { clickup: IntegrationSwitch::default(), calendar: CalendarSettings::default(), bitbucket: HostSettings::default(), github: HostSettings::github(), mail: MailSettings::default(), gchat: GChatSettings::default() }
    }
}

/// Settings › Integrations › Takvim (`calendar/`, `core/calendar.rs`; macOS only so far). Off until
/// the user turns it on, as macOS asks for the calendars then. `calendars`: the calendars read, by
/// the system's own ids (none: every one); `overview`: the meetings on the Overview's road, on
/// until the user turns it off; `quiet`: quiet while one is under way, off until the user turns it
/// on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CalendarSettings {
    pub on: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub calendars: Vec<String>,
    pub overview: bool,
    pub quiet: bool,
}

impl Default for CalendarSettings {
    fn default() -> Self {
        Self { on: false, calendars: Vec::new(), overview: true, quiet: false }
    }
}

/// An integration's switch: off, nothing is read from it or written to it (`core/clickup.rs`).
/// On until the user turns it off; it does nothing before a token is given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct IntegrationSwitch {
    pub on: bool,
    /// A new comment on a task a card is bound to is told of (`core/clickup/news.rs`).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub news: bool,
}

impl Default for IntegrationSwitch {
    fn default() -> Self {
        Self { on: true, news: false }
    }
}

/// A project's own choice of where it opens from each place (`OpenSettings`'s places and
/// values); none: Pitwall's. The window reads them leniently (`src/lib/open.ts`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectOpen {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub list: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pages: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub outside: Option<String>,
}

impl ProjectOpen {
    pub fn is_empty(&self) -> bool {
        self.list.is_none() && self.pages.is_none() && self.outside.is_none()
    }

    /// Each place this one has no choice for takes `other`'s.
    pub fn or(self, other: Self) -> Self {
        Self { list: self.list.or(other.list), pages: self.pages.or(other.pages), outside: self.outside.or(other.outside) }
    }
}

/// A project's code as a file has it: its letters and digits in capitals, three at most; none
/// when nothing is left.
fn code_or_none<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    let code: String = value.as_str().unwrap_or_default().chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_uppercase).take(3).collect();
    Ok((!code.is_empty()).then_some(code))
}

/// A dev server's command line as a file has it (`ProjectSettings::server_command`): trimmed, none
/// for one that is empty or holds a control character (a second line would be a second command).
fn line_or_none<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok(value.as_str().and_then(plain_line))
}

pub fn plain_line(text: &str) -> Option<String> {
    let text = text.trim();
    (!text.is_empty() && !text.chars().any(char::is_control)).then(|| text.to_string())
}

/// A project's folder as a file has it: a path under the project's folder, its parts joined by
/// `/`; none for one that is empty, absolute or climbs out with `..`.
fn folder_or_none<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok(value.as_str().and_then(plain_folder))
}

fn plain_folder(text: &str) -> Option<String> {
    let text = text.trim();
    if text.starts_with(['/', '\\']) || text.contains('\0') {
        return None;
    }
    let parts: Vec<&str> = text.split(['/', '\\']).filter(|part| !part.is_empty() && *part != ".").collect();
    // `..`, or a drive (`C:`) or a stream of Windows'.
    if parts.iter().any(|part| *part == ".." || part.contains(':')) {
        return None;
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// The folder `picked` (absolute, or written from the project's folder) as `ProjectSettings::
/// folder` keeps it: from the project's folder, once every link and `..` is followed; `Ok(None)`
/// for the project's own folder. Refused when it isn't a folder there or ends outside the
/// project's.
pub fn folder_within(root: &Path, picked: &str) -> Result<Option<String>, FolderRefused> {
    let picked = picked.trim();
    if picked.is_empty() {
        return Ok(None);
    }
    let real_root = fs::canonicalize(root).map_err(|_| FolderRefused::Missing)?;
    let real = fs::canonicalize(root.join(picked)).map_err(|_| FolderRefused::Missing)?;
    let within = real.strip_prefix(&real_root).map_err(|_| FolderRefused::Outside)?;
    if !real.is_dir() {
        return Err(FolderRefused::Missing);
    }
    let parts: Vec<String> = within.components().map(|part| part.as_os_str().to_string_lossy().into_owned()).collect();
    Ok(plain_folder(&parts.join("/")))
}

/// Why a folder can't be a project's own (`folder_within`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderRefused {
    Missing,
    Outside,
}

/// A row's double click as an older file has it: `editor`, or none for anything else (the Files
/// window).
fn editor_or_none<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok((value.as_str() == Some("editor")).then(|| "editor".to_string()))
}

impl ProjectSettings {
    /// How a session of the project starts when nothing else was chosen: its own agent, and
    /// each agent's model and mode as its settings say. None while its agent is one this version
    /// doesn't know: nothing starts for it but with an agent picked.
    pub fn start(&self) -> Option<Start> {
        self.agent.known().map(|agent| self.start_with(agent))
    }

    /// `start` with an agent picked: what the project's settings say for that one.
    pub fn start_with(&self, agent: Agent) -> Start {
        Start { agent, model: self.claude_model, mode: self.claude_mode, codex: CodexStart { model: self.codex_model, mode: self.codex_mode }, agent_starts: crate::start::AgentStarts::of_map(self.agent_starts.as_ref()) }
    }

    /// Where the project at `path` runs its dev server and commands, and whose files are read
    /// for them (`package.json`, its lock file, the Vite config, `.env`, what the Dependencies
    /// page checks): its `folder`, else its own. None when that folder isn't there or, with its
    /// links followed, ends outside the project's. It asks the file system: never under the
    /// core's lock.
    pub fn work_dir(&self, path: &str) -> Option<PathBuf> {
        let root = Path::new(path);
        let Some(folder) = self.folder.as_deref() else {
            return Some(root.to_path_buf());
        };
        let dir = root.join(folder);
        let real = fs::canonicalize(&dir).ok()?;
        (real.is_dir() && real.starts_with(fs::canonicalize(root).ok()?)).then_some(dir)
    }

    /// An older file's double click as the places it reached then: the list's row and the
    /// window's other pages (`pages`, then the Track page's tower alone); a place already chosen
    /// keeps its choice.
    pub fn upgraded(mut self) -> Self {
        if let Some(target) = self.double_click.take() {
            self.open = ProjectOpen { list: self.open.list.or(Some(target.clone())), pages: self.open.pages.or(Some(target)), ..self.open };
        }
        self
    }
}

/// Where a project opens from each place (Settings › Projects): `list`, a double click or Return
/// on its row in the list (`terminal`, its terminal in the terminal panel, the keyboard in it;
/// `files`, its Files window, or `editor`); `pages`, a double click on it on the window's other
/// pages (the Overview, the Today page), and `outside`, a click in the menu bar's popover or the
/// tray's menu (`tray.rs`), Return in the quick switcher or a double click in the mini tower
/// (`terminal`, `list`, the project in the list, `editor` or `files`). `terminal` is every place's
/// default. A project may choose its own (`ProjectOpen`). The window and the tray's menu read them
/// leniently (`src/lib/open.ts`, `Settings::open_outside`): a value not known is the default.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct OpenSettings {
    pub list: String,
    pub pages: String,
    pub outside: String,
}

impl Default for OpenSettings {
    fn default() -> Self {
        Self { list: "terminal".into(), pages: "terminal".into(), outside: "terminal".into() }
    }
}

/// A team: projects listed together, started and stopped together.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct Team {
    pub id: String,
    pub name: String,
    /// Its projects' paths, in the order they are listed and started. A project is in one team
    /// at most.
    pub projects: Vec<String>,
    /// Folded in the list: its head alone.
    pub collapsed: bool,
    /// Its servers start when Pitwall does.
    pub start_at_launch: bool,
    /// The ClickUp list each of its projects that has none of its own works with
    /// (`Settings::clickup_of`, Settings › Integrations › ClickUp); none: bound to no list. In a
    /// backup like the rest of the team.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "clickup_or_none")]
    pub clickup: Option<ProjectClickUp>,
}

/// Which of Pitwall's sounds (`sounds/`) each event plays; empty for none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Sounds {
    pub claude_finished: String,
    /// Claude asks a question or needs a permission.
    pub claude_asking: String,
    pub server_crashed: String,
    pub server_ready: String,
    pub command_done: String,
    /// New mail Posta tells of (`SignalKind::MailNew`): Zarf, the soft one, unless the user picks
    /// another.
    pub mail_new: String,
    /// A new message Google Chat tells of (`SignalKind::ChatMessage`).
    pub chat_message: String,
}

impl Sounds {
    /// Each event's sound beside the one it plays by default.
    pub fn each_mut(&mut self) -> [(&mut String, String); 7] {
        let defaults = Self::default();
        [
            (&mut self.claude_finished, defaults.claude_finished),
            (&mut self.claude_asking, defaults.claude_asking),
            (&mut self.server_crashed, defaults.server_crashed),
            (&mut self.server_ready, defaults.server_ready),
            (&mut self.command_done, defaults.command_done),
            (&mut self.mail_new, defaults.mail_new),
            (&mut self.chat_message, defaults.chat_message),
        ]
    }
}

/// A sound the user added (Settings › Notifications › Sounds, `core/custom_sounds.rs`): its id
/// (`custom:` and 16 hex digits; its file is `sounds/<hex>.wav` beside the settings) and the name
/// it is listed under, the picked file's own without its extension.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomSound {
    pub id: String,
    pub name: String,
}

impl Default for Sounds {
    fn default() -> Self {
        Self {
            claude_finished: "boxbox".into(),
            claude_asking: "limiter".into(),
            server_crashed: "yellowflag".into(),
            server_ready: "lightsout".into(),
            command_done: String::new(),
            mail_new: "envelope".into(),
            chat_message: "envelope".into(),
        }
    }
}

/// The quiet hours: every day from `from` to `to`, local time as `HH:MM`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct QuietHours {
    pub on: bool,
    pub from: String,
    pub to: String,
    /// Switched off by hand while they were under way: they don't count before this moment (ms).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub off_until: Option<u64>,
}

impl Default for QuietHours {
    fn default() -> Self {
        Self { on: false, from: "22:00".into(), to: "08:00".into(), off_until: None }
    }
}

/// A quiet period the user started. Without `until` (ms) it lasts until it is switched off.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct QuietPeriod {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<u64>,
}

/// What Pitwall tells the user about, and when it holds its tongue (`core/signals.rs`). Claude
/// waiting has its own switch (`Settings::notify`), and so has the fuel alert
/// (`Settings::fuel_alert`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Notifications {
    /// A notification when a dev server crashed.
    pub server_crashed: bool,
    /// … when a command ended, well or not.
    pub command: bool,
    /// … when an agent has been in one turn for `long_turn_minutes`.
    pub long_turn: bool,
    /// How long that turn is, in minutes: one of `LONG_TURN_MINUTES` (`turn_minutes`).
    pub long_turn_minutes: u32,
    /// … when the Garage page finds something to install, or a migration that waits.
    pub deps: bool,
    /// … when an agent put a canvas up that waits for decisions (`core/canvas.rs`).
    pub canvas: bool,
    /// Projects nothing is told about, by path.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub muted: Vec<String>,
    pub quiet_hours: QuietHours,
    /// While quiet, Claude's questions and permission prompts still come through.
    pub questions_through: bool,
    /// While quiet, the sounds are held too.
    pub sounds_too: bool,
    /// The quiet period under way, or the last one: it survives a restart.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quiet: Option<QuietPeriod>,
}

impl Default for Notifications {
    fn default() -> Self {
        Self {
            server_crashed: true,
            command: false,
            long_turn: true,
            long_turn_minutes: LONG_TURN_DEFAULT,
            deps: false,
            canvas: true,
            muted: Vec::new(),
            quiet_hours: QuietHours::default(),
            questions_through: true,
            sounds_too: true,
            quiet: None,
        }
    }
}

/// The lengths of a turn Settings › Notifications offers to be told of, in minutes.
pub const LONG_TURN_MINUTES: [u32; 4] = [10, 20, 30, 60];
const LONG_TURN_DEFAULT: u32 = 20;

impl Notifications {
    /// The minutes a turn runs before it is told of: one of those Settings offers, else the
    /// default (a settings file written by hand, or by a Pitwall that offered others).
    pub fn turn_minutes(&self) -> u32 {
        if LONG_TURN_MINUTES.contains(&self.long_turn_minutes) {
            self.long_turn_minutes
        } else {
            LONG_TURN_DEFAULT
        }
    }
}

/// The team radio (`core/radio`): what a Claude Code session may ask Pitwall, and do through it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RadioSettings {
    /// Its endpoint is open, and Pitwall is one of Claude Code's MCP servers.
    pub on: bool,
    /// Each tool's switch, by the tool's name (`mcp::TOOLS`). One not named here is off; read
    /// from a file, a tool the file doesn't name (one that came after it was written) takes its
    /// default (`switches_or_default`).
    #[serde(deserialize_with = "switches_or_default")]
    pub tools: BTreeMap<String, bool>,
}

/// The radio's switches as a settings file has them, and each tool it doesn't name as that tool
/// starts: a file written before a tool came has never had a word on it, while one the user
/// switched off is named, `false`.
fn switches_or_default<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<BTreeMap<String, bool>, D::Error> {
    let mut tools = BTreeMap::<String, bool>::deserialize(deserializer)?;
    for tool in crate::mcp::TOOLS {
        tools.entry(tool.name.to_string()).or_insert(tool.default_on);
    }
    Ok(tools)
}

impl Default for RadioSettings {
    fn default() -> Self {
        Self { on: false, tools: crate::mcp::TOOLS.iter().map(|tool| (tool.name.to_string(), tool.default_on)).collect() }
    }
}

impl RadioSettings {
    pub fn allows(&self, tool: &str) -> bool {
        crate::mcp::offered(tool) && self.tools.get(tool).copied().unwrap_or(false)
    }
}

/// The chequered flag (`core/flag.rs`): what is still open, shown before a quit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FlagSettings {
    /// A quit from one of Pitwall's own menus shows what is still open first.
    pub at_quit: bool,
}

impl Default for FlagSettings {
    fn default() -> Self {
        Self { at_quit: true }
    }
}

/// The mini tower (`tower.rs`): a small window over every other, the projects that run or wait.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TowerSettings {
    /// It is shown.
    pub on: bool,
    /// `list` (a row per project) or `strip` (one row of codes).
    pub form: String,
    /// Projects that neither run nor wait on you are left out.
    pub hide_stopped: bool,
    /// It shows on every desktop (Space).
    pub all_spaces: bool,
    /// A global shortcut of its own shows and hides it.
    pub shortcut: bool,
    /// That shortcut's keys, in global-hotkey form.
    pub shortcut_keys: String,
    /// Where it was left and how large it was there: left, top, width, height, the top counted
    /// downwards from the main screen's (`tower.rs`: points on macOS, pixels elsewhere). None
    /// until it was shown once.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub place: Option<[i32; 4]>,
}

impl Default for TowerSettings {
    fn default() -> Self {
        Self { on: false, form: "list".into(), hide_stopped: true, all_spaces: true, shortcut: false, shortcut_keys: "Ctrl+Alt+KeyK".into(), place: None }
    }
}

/// Where the terminal panel stands (`terminals.rs`): under the main window's pages (`dock`), as a
/// card over them (`float`) or in a window of its own (`window`). Changed through its own commands
/// only. This Mac's own: it goes with its screens.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TerminalPlace {
    /// `dock`, `float` or `window` (anything else reads as `dock`: `mode`).
    pub mode: String,
    /// Where the panel goes back to when its window closes: `dock` or `float` (`back`).
    pub back: String,
    /// The floating card: right and bottom (from the page area's right and bottom edges), width
    /// and height, in CSS pixels. Written by the UI; none until it is first moved or resized.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub card: Option<[i32; 4]>,
    /// Where the terminals' window was left and how large it was there: left, top, width,
    /// height, as the mini tower's place is kept (`TowerSettings::place`). None until it moved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub window: Option<[i32; 4]>,
    /// The terminals' window stays above other windows.
    pub on_top: bool,
}

impl Default for TerminalPlace {
    fn default() -> Self {
        Self { mode: "dock".into(), back: "dock".into(), card: None, window: None, on_top: false }
    }
}

impl TerminalPlace {
    /// Where the panel stands, a value not known being the dock, as the window reads it.
    pub fn mode(&self) -> &'static str {
        match self.mode.as_str() {
            "float" => "float",
            "window" => "window",
            _ => "dock",
        }
    }

    /// Where it goes back to from its window, a value not known being the dock.
    pub fn back(&self) -> &'static str {
        match self.back.as_str() {
            "float" => "float",
            _ => "dock",
        }
    }
}

/// The command line (`cli.rs`, `core/cli`): the `pitwall` command and `pitwall://` links.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct CliSettings {
    /// The command line's line is open (`core/cli`): the `pitwall` command is installed. A dev
    /// build installs nothing, and has its line only when this is set by hand.
    pub on: bool,
    /// `pitwall://` links are answered.
    pub links: bool,
}

#[allow(clippy::derivable_impls)]
impl Default for CliSettings {
    fn default() -> Self {
        Self { on: false, links: false }
    }
}

/// Claude's accounts (`accounts/`): the main one, Claude Code's own folder, always there, and the
/// others the user added, each a folder of its own (`CLAUDE_CONFIG_DIR`). Changed through their
/// own commands only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct AccountSettings {
    /// The name the user gave the main account; none: the catalog's (`accounts.main`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub main_name: Option<String>,
    /// The accounts added, in the order they were added.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub others: Vec<ClaudeAccount>,
    /// The account the Claude sessions Pitwall starts use, by id; none: the main one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub in_use: Option<String>,
}

/// An account added beside the main one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct ClaudeAccount {
    /// Lower-case hex, made when it was added; never `main`.
    pub id: String,
    pub name: String,
    /// Its folder, absolute, exactly as Claude Code is given it: the name of the Keychain item
    /// that holds its sign-in is made from these very characters (`accounts::keychain_service`).
    pub dir: String,
    /// Its folder links to the main account's settings (`accounts::SHARED`).
    pub shared: bool,
    /// Its MCP servers are brought level with the main account's when it is switched to.
    pub sync: bool,
}

/// The coding agents Pitwall follows (`agent.rs`), each with its own part under its id
/// (`"claude"`, `"codex"`), every one written in `Agent::ALL`'s order even when it is the default.
/// This Mac's own (what is installed is this Mac's): in no backup, and changed through their own
/// commands only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentsSettings {
    /// Each agent's part, in `Agent::ALL`'s order (`AgentsSettings::of`).
    parts: [AgentSettings; Agent::ALL.len()],
    /// The parts of agents a newer Pitwall added (their keys): never read here, written back as they
    /// came, after this version's, so that going back to this version and on again loses no
    /// agent's switch or accounts. Never one of this version's agents' ids.
    pub others: Map<String, Value>,
}

impl Default for AgentsSettings {
    fn default() -> Self {
        Self { parts: std::array::from_fn(|_| AgentSettings::default()), others: Map::new() }
    }
}

/// Where `agent`'s part is among `AgentsSettings::parts`.
fn slot(agent: Agent) -> usize {
    Agent::ALL.iter().position(|each| *each == agent).expect("every agent is in Agent::ALL")
}

impl Serialize for AgentsSettings {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        use serde::ser::SerializeMap;
        let mut map = serializer.serialize_map(None)?;
        for (agent, part) in Agent::ALL.iter().zip(&self.parts) {
            map.serialize_entry(agent.id(), part)?;
        }
        for (key, value) in self.others.iter().filter(|(key, _)| Agent::parse(key).is_none()) {
            map.serialize_entry(key, value)?;
        }
        map.end()
    }
}

/// Read as the struct of one field per agent it was: an agent's part named twice is refused, as a
/// field named twice is, and a newer Pitwall's parts are kept in the order they came.
impl<'de> Deserialize<'de> for AgentsSettings {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Parts;
        impl<'de> serde::de::Visitor<'de> for Parts {
            type Value = AgentsSettings;

            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("each agent's settings under its id")
            }

            fn visit_map<M: serde::de::MapAccess<'de>>(self, mut map: M) -> Result<AgentsSettings, M::Error> {
                let mut all = AgentsSettings::default();
                let mut read = [false; Agent::ALL.len()];
                while let Some(key) = map.next_key::<String>()? {
                    match Agent::parse(&key) {
                        Some(agent) => {
                            if std::mem::replace(&mut read[slot(agent)], true) {
                                return Err(serde::de::Error::duplicate_field(agent.id()));
                            }
                            all.parts[slot(agent)] = map.next_value()?;
                        }
                        None => {
                            let value = map.next_value::<Value>()?;
                            all.others.insert(key, value);
                        }
                    }
                }
                Ok(all)
            }
        }
        deserializer.deserialize_map(Parts)
    }
}

impl AgentsSettings {
    pub fn of(&self, agent: Agent) -> &AgentSettings {
        &self.parts[slot(agent)]
    }

    pub fn of_mut(&mut self, agent: Agent) -> &mut AgentSettings {
        &mut self.parts[slot(agent)]
    }

    /// Whether `agent` is followed, `found` telling whether its home folder is on this Mac: as the
    /// user said; never said, Claude is on (every user before there were agents) and another
    /// agent is on once it is found. Another agent that isn't found is off, whatever was said: the
    /// user's word is kept for when it is back.
    pub fn is_on(&self, agent: Agent, found: bool) -> bool {
        (found || agent.profile().presumed) && self.of(agent).on.unwrap_or(true)
    }
}

/// One agent's part of `AgentsSettings`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct AgentSettings {
    /// The user turned it on or off; none: never said (`AgentsSettings::is_on`). Once off by the
    /// user's word, Pitwall never turns it on again.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub on: Option<bool>,
    /// The user was told that it was found and turned on (the found notice), once.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub told: bool,
    /// Its accounts besides the main one (Codex: a `CODEX_HOME` each); Claude's are
    /// `Settings::accounts`, as before. Changed through their own commands only.
    #[serde(skip_serializing_if = "is_no_accounts")]
    pub accounts: AccountSettings,
    /// Its team radio: Pitwall among its MCP servers (Codex: through `codex mcp`). Claude's is
    /// `Settings::radio`, as before. Changed through its own command only.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub radio: bool,
    /// Its fuel left in the menu bar, beside Claude's; none: as the user never said, on
    /// (`AgentSettings::fuel_in_bar`). Claude's is `Settings::fuel_in_bar`, as before.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fuel_in_bar: Option<bool>,
    /// Its dials in the popover's foot, beside Claude's; as `fuel_in_bar`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fuel_in_popover: Option<bool>,
    /// Its fuel in the Overview's fuel panel (its refill stays on the road); as `fuel_in_bar`.
    /// Read by the window alone.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fuel_in_overview: Option<bool>,
}

impl AgentSettings {
    /// Whether its fuel shows in the menu bar: on until the user turns it off.
    pub fn fuel_in_bar(&self) -> bool {
        self.fuel_in_bar.unwrap_or(true)
    }

    /// Whether its dials show in the popover's foot: on until the user turns them off.
    pub fn fuel_in_popover(&self) -> bool {
        self.fuel_in_popover.unwrap_or(true)
    }
}

fn is_no_accounts(accounts: &AccountSettings) -> bool {
    *accounts == AccountSettings::default()
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// `system` or a language code from `i18n::LANGUAGES`.
    pub language: String,
    /// npm script to run unless a project overrides it.
    pub script: String,
    /// `auto` | `npm` | `pnpm` | `yarn` | `bun`
    pub package_manager: String,
    /// `vscode` | `cursor` | `vscode-insiders` | `windsurf`
    pub editor: String,
    pub open_url_on_start: bool,
    /// A system notification when Claude waits on you.
    pub notify: bool,
    /// The sound each event plays.
    pub sounds: Sounds,
    /// New mail's sound was taken off Çan (`chime`), its first default, onto Zarf (`envelope`)
    /// once (`upgraded`), so a Çan picked after that stays. Missing only in a file written before
    /// Zarf came.
    #[serde(default)]
    pub mail_sound_moved: bool,
    /// The sounds the user added, in the order they were added; this Mac's own, as their files are.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub custom_sounds: Vec<CustomSound>,
    pub launch_at_login: bool,
    /// A global shortcut opens the quick switcher from anywhere.
    pub shortcut: bool,
    /// The keys, in global-hotkey form: `Ctrl+Alt+KeyP`, `Alt+Space`, `Super+Shift+KeyK`.
    pub shortcut_keys: String,
    /// Another one brings up the first session that waits on the user, off until it is turned on;
    /// its keys. This Mac's own.
    pub waiting_shortcut: bool,
    pub waiting_shortcut_keys: String,
    pub projects: BTreeMap<String, ProjectSettings>,
    /// The project list order the user dragged into place.
    pub order: Vec<String>,
    /// The projects added to Pitwall, starred or not: taking a star off leaves the project here,
    /// "Remove from Pitwall" takes it out (`core/projects.rs`). None until it is first made from
    /// what the settings knew of projects (`known_projects`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub added: Option<Vec<String>>,
    /// The folder whose subfolders the quick switcher searches when no project matches.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub projects_dir: Option<String>,
    /// A notification when Claude's session or weekly limit passes 90 %.
    pub fuel_alert: bool,
    /// The session's fuel left beside the icon in the menu bar (`tray.rs`).
    pub fuel_in_bar: bool,
    /// The dials in the popover, in its foot.
    pub fuel_in_popover: bool,
    /// Claude's fuel in the Overview's fuel panel; its refill stays on the road either way.
    pub fuel_in_overview: bool,
    /// Which projects the menu bar's window lists (Settings › Projects): `all`, or `working`, the
    /// favourites and the projects at work (anything else reads as `working`).
    pub bar_projects: String,
    /// Which projects the terminal panel's picker lists (Settings › Projects): `all`, or `open`,
    /// the favourites and the projects open or at work, and the panel's own (anything else reads
    /// as `open`).
    pub terminal_projects: String,
    /// Minutes between two requests for Claude's limits: 1, 5 or 15 (`fuel_every_ms`).
    pub fuel_every: u32,
    /// The count of running dev servers beside the icon in the menu bar, in green (`tray.rs`).
    pub servers_in_bar: bool,
    /// The count of Claude sessions at work beside it, in orange.
    pub claudes_in_bar: bool,
    /// Asks for new versions of Pitwall by itself and downloads them (`update.rs`). Off, only
    /// "Check now" in Settings asks.
    pub auto_update: bool,
    /// The board the Board page showed last: `all`, or a project's path. None until one is picked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub board_scope: Option<String>,
    /// How the Board page draws a project's board: `columns` or `list`. None until one is picked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub board_view: Option<String>,
    /// The Files window shows a Markdown or SVG file as its preview rather than its text, from
    /// the moment its eye is pressed until it is pressed again.
    pub files_preview: bool,
    /// The terminal panel's project column is shown, as the user last left it; shown at first.
    pub projects_column: bool,
    /// The list shows the favourites and the projects at work only ("Only favourites and open").
    pub favourites_only: bool,
    /// A press on the page folds the open terminal panel to its tab row (Settings › General).
    pub panel_fold_outside: bool,
    /// A press anywhere else in Pitwall folds the Files windows into their sidebar entries
    /// (Settings › Files and canvases).
    pub files_fold_outside: bool,
    /// The same press puts the canvases' window away, into its row in the sidebar.
    /// Not on Windows, where that window is one of its own.
    pub canvas_fold_outside: bool,
    /// A canvas an agent puts up opens by itself, the keyboard left where it is.
    pub canvas_auto_open: bool,
    /// The terminal panel's height while it shows panes (`src/lib/panes.ts`), as it was last
    /// dragged or grown to; none until it first changes. This Mac's own: it goes with its screens.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub panes_height: Option<u32>,
    /// Where the terminal panel stands: docked, floating or in a window of its own.
    #[serde(default)]
    pub terminal_place: TerminalPlace,
    /// Where the canvases' window was left (`canvas.rs`): x, y, width and height as the system
    /// measures them. This Mac's own, in no backup.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub canvas_frame: Option<[i32; 4]>,
    /// What the empty terminal panel's box opened last (`is_terminal_start`: a shell, a chat or
    /// an agent), picked again at the next start; none until one is picked, and for a word
    /// that isn't one of them. This Mac's own, in no backup.
    #[serde(skip_serializing_if = "Option::is_none", deserialize_with = "terminal_start_or_none")]
    pub terminal_start: Option<String>,
    /// How much memory, in GB, the idle Claude and Codex sessions of the terminal panel's tabs may
    /// hold together before the one idle longest rests (`core/rest.rs`; Settings › Terminal): one
    /// of `REST_ABOVE`, 0 for no bound. A file before it, or a number that isn't one of them,
    /// reads as the default. This Mac's own (its memory), in no backup.
    #[serde(deserialize_with = "rest_above_or_default")]
    pub rest_above: u32,
    /// How the app is drawn: `system` (as the system is), `dark` (a new install's) or `light`.
    pub theme: String,
    /// What the main window's pages stand on in the dark theme (Settings › Appearance, `GROUNDS`):
    /// `scene`, the night road in motion; `frozen`, one still frame of it; `plain`, a gradient
    /// with no scene. A file before it, or a word that isn't one of them, reads as `scene`.
    #[serde(deserialize_with = "ground_or_scene")]
    pub ground: String,
    /// How the windows are drawn (Settings › Appearance, the first run's last step, `LOOKS`):
    /// `quality`, the road, its glass and its openings as they are; `performance`, the same
    /// picture drawn lighter (the road still, flat panes, menus and dialogs only fading in). A file
    /// before it, or a word that isn't one of them, reads as `quality`. This Mac's own (its
    /// graphics), in no backup.
    #[serde(deserialize_with = "look_or_quality")]
    pub look: String,
    /// When the main window's road moves (Settings › Appearance › Road motion), while it moves at
    /// all: the quality look on the scene ground. This Mac's own (its graphics), in no backup.
    pub motion: RoadMotion,
    /// What a quit does to the terminal tabs (Settings › General › Quitting, where they
    /// can outlive it, `Core::try_holders`; `SESSIONS_AT_QUIT`): `end`, they end with Pitwall; `keep`, they run on in their holders
    /// (`core/hold.rs`) and the next start takes them back. The chequered flag's buttons answer a
    /// quit it holds whatever this says, and an update's restart keeps them always. A file before
    /// it, or a word that isn't one of them, reads as `end`. This Mac's own (its processes), in no
    /// backup.
    #[serde(deserialize_with = "sessions_at_quit_or_end")]
    pub sessions_at_quit: String,
    /// The list's teams, in the order they are drawn (`core/teams.rs`).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub teams: Vec<Team>,
    /// What was open at the last quit, at the next start (`core/resume.rs`): `ask`, `always` or
    /// `never`.
    pub resume: String,
    /// The newest version whose notes were shown (`whatsnew.rs`). None until the first start
    /// that knows of them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seen_version: Option<String>,
    /// The newest version of Pitwall the user was told waits for them (`Core::update_waits`): it
    /// isn't told of a second time.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub update_told: Option<String>,
    /// The first run's steps were finished or put off: they don't come up by themselves again.
    pub onboarded: bool,
    /// A project that appears in the projects folder is offered under the list
    /// (`core/discover.rs`).
    pub suggest_projects: bool,
    /// Every few minutes each listed project whose branch has an upstream is fetched from its
    /// remote, for the commits coming in (`Core::fetch_remotes`); Settings › Projects.
    pub git_fetch: bool,
    /// The projects folder's subfolders known so far, by name: none of them is offered.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub seen_folders: Vec<String>,
    /// What is told, the quiet hours and the muted projects (`core/signals.rs`).
    #[serde(default)]
    pub notifications: Notifications,
    /// The team radio: whether it is on, and what Claude may do over it.
    #[serde(default)]
    pub radio: RadioSettings,
    /// The chequered flag; changed through its own command only.
    #[serde(default)]
    pub flag: FlagSettings,
    /// The mini tower; changed through its own commands only.
    #[serde(default)]
    pub tower: TowerSettings,
    /// The command line and `pitwall://` links; changed through their own commands only.
    #[serde(default)]
    pub cli: CliSettings,
    /// Where a project opens from each place, unless it chose its own (Settings › Projects).
    #[serde(default)]
    pub open: OpenSettings,
    /// Claude's accounts; changed through their own commands only.
    #[serde(default)]
    pub accounts: AccountSettings,
    /// The coding agents followed, and each one's own part; changed through their own commands
    /// only. This Mac's own.
    #[serde(default)]
    pub agents: AgentsSettings,
    /// The chat's preferences (Settings › Claude › Sohbet), in backups like the others.
    #[serde(default)]
    pub chat: ChatSettings,
    /// Settings › Terminal's own choices, in backups like the others; the window alone reads them.
    #[serde(default)]
    pub terminal: TerminalSettings,
    /// Settings › Integrations' switches; changed through their own commands only. This Mac's
    /// own: a token given here is no other Mac's.
    #[serde(default)]
    pub integrations: Integrations,
    /// Delta, Pitwall's assistant (Settings › Asistan, `core/assistant.rs`); changed through its
    /// own command only. This Mac's own: its agent and account are this Mac's.
    #[serde(default)]
    pub assistant: AssistantSettings,
    /// The phone door (Settings › Telefon, `core/phone/`): whether it listens, on which paths and
    /// port, whether shell tabs reach a phone, and how long a phone's write grant lasts. This
    /// Mac's own and in no backup, as the paired phones are.
    #[serde(default)]
    pub phone_door: PhoneDoorSettings,
}

/// The phone door's settings (`Settings::phone_door`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PhoneDoorSettings {
    /// The door listens. Off until the user turns it on.
    pub on: bool,
    /// Phones are let in from the local network.
    pub lan: bool,
    /// Phones are let in over Tailscale.
    pub tailscale: bool,
    pub port: u16,
    /// A phone with the terminal right sees and, writing, types into shell tabs too, not only
    /// agents' tabs and chats (the user's word, 19 Dec 2026: everything of the terminal).
    pub shells: bool,
    /// Minutes without a key before a write grant ends; none: it doesn't end so.
    pub grant_idle: Option<u32>,
    /// Minutes a write grant lasts at most; none: no bound.
    pub grant_max: Option<u32>,
}

impl Default for PhoneDoorSettings {
    fn default() -> Self {
        Self { on: false, lan: true, tailscale: true, port: pitwall_link::PORT, shells: true, grant_idle: Some(5), grant_max: Some(30) }
    }
}

/// The minutes Settings › Telefon offers for a write grant's limits (`None` is "unlimited").
pub const PHONE_GRANT_MINUTES: [u32; 6] = [2, 5, 10, 15, 30, 60];

/// What each kind of Delta's acts may do (`AssistantSettings::allow`): `ask`, through Pitwall's own
/// card the user answers (`propose`); `self`, at once; `off`, never.
pub const ASSISTANT_ALLOW: [&str; 3] = ["ask", "self", "off"];
/// How long a conversation with Delta lasts: a new one each day, or until the user clears it.
pub const ASSISTANT_KEEP: [&str; 2] = ["day", "always"];
/// The longest words the user adds to Delta's instructions.
pub const ASSISTANT_PROMPT_MAX: usize = 4_000;

/// Delta's own settings (Settings › Asistan). A word a file holds that isn't one of the lists is
/// taken as the default, and a model as none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AssistantSettings {
    /// Off until the user turns it on.
    pub on: bool,
    /// `claude` or `codex` (an agent with a chat, `Caps::chat`).
    pub agent: String,
    /// The account it runs with, by id: one of Claude's accounts or Codex's, as `agent` says; none,
    /// the main one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub account: Option<String>,
    /// Claude's model, one of `start::Model`'s aliases; none, Claude Code's own default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Codex's model, one of `start::CodexModel`'s ids; none, Codex's own default.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codex_model: Option<String>,
    /// What each kind of act may do.
    pub allow: AssistantAllow,
    /// Which integrations it reads (Settings › Asistan › Entegrasyonlar), each off until the user
    /// turns it on, and read only while the integration itself is on too.
    pub reads: AssistantReads,
    /// The user's own words added to Delta's instructions (`ASSISTANT_PROMPT_MAX`).
    pub prompt: String,
    /// The bar's microphone.
    pub voice: bool,
    /// `day` or `always` (`ASSISTANT_KEEP`).
    pub keep: String,
    /// The bar's voice messages, kept apart from the chat's (Settings › Asistan › Sesli mesaj, as
    /// `ChatSettings::voice_model` and the three after it are): Pitwall's model a take is written
    /// down with (`small` or `large`), whether its text goes by itself after the bar's wait, that
    /// wait (`VOICE_DELAYS`) and the language spoken.
    #[serde(deserialize_with = "voice_model_or_small")]
    pub voice_model: String,
    pub voice_send: bool,
    pub voice_delay: u32,
    pub voice_language: String,
    /// The morning brief (`core/assistant.rs`, `Core::assistant_brief_due`).
    pub brief: AssistantBrief,
}

/// Delta's morning brief: once a day at `at` (`HH:MM`, this Mac's clock), while Pitwall runs,
/// Pitwall asks Delta for the day's brief. Off until the user turns it on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AssistantBrief {
    pub on: bool,
    pub at: String,
}

impl Default for AssistantBrief {
    fn default() -> Self {
        Self { on: false, at: "09:00".into() }
    }
}

/// Whether `text` is a time of day as `HH:MM` (`09:00`, not `9:00` or `24:00`).
fn clock_time(text: &str) -> bool {
    let bytes = text.as_bytes();
    let digits = bytes.len() == 5 && bytes[2] == b':' && [0, 1, 3, 4].iter().all(|&at| bytes[at].is_ascii_digit());
    digits && text[..2].parse::<u32>().is_ok_and(|hour| hour < 24) && text[3..].parse::<u32>().is_ok_and(|minute| minute < 60)
}

impl Default for AssistantSettings {
    fn default() -> Self {
        Self {
            on: false,
            agent: "claude".into(),
            account: None,
            model: None,
            codex_model: None,
            allow: AssistantAllow::default(),
            reads: AssistantReads::default(),
            prompt: String::new(),
            voice: true,
            keep: "day".into(),
            voice_model: "small".into(),
            voice_send: true,
            voice_delay: 1500,
            voice_language: "app".into(),
            brief: AssistantBrief::default(),
        }
    }
}

/// The integrations Delta reads (`core/radio/pilot_tools.rs`), each its own switch, all off until
/// the user turns them on: ClickUp's tasks of the lists bound in Pitwall, the calendar's events of
/// today and tomorrow, the mail of the INBOXes held, Google Chat's bound chats. What it reads goes to the agent that runs it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AssistantReads {
    pub clickup: bool,
    pub calendar: bool,
    pub mail: bool,
    /// Google Chat's chats bound to a project, and no other.
    pub gchat: bool,
}

/// Each kind of Delta's acts and what it may do (`ASSISTANT_ALLOW`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AssistantAllow {
    /// The terminal panel's tabs: open, close, send, wake, rename, pin.
    pub tabs: String,
    /// The dev servers and the saved commands.
    pub servers: String,
    /// The board's cards.
    pub board: String,
    /// The laps' jobs.
    pub laps: String,
    /// Pitwall itself: a page brought up, quiet turned on or off.
    pub app: String,
}

impl Default for AssistantAllow {
    fn default() -> Self {
        Self { tabs: "ask".into(), servers: "ask".into(), board: "ask".into(), laps: "off".into(), app: "self".into() }
    }
}

impl AssistantAllow {
    /// What `group` may do, a word it doesn't know taken as `ask` (or `off` for the laps, which
    /// start off).
    pub fn of(&self, group: &str) -> &str {
        let (word, fallback) = match group {
            "tabs" => (&self.tabs, "ask"),
            "servers" => (&self.servers, "ask"),
            "board" => (&self.board, "ask"),
            "laps" => (&self.laps, "off"),
            "app" => (&self.app, "self"),
            _ => return "off",
        };
        if ASSISTANT_ALLOW.contains(&word.as_str()) {
            word
        } else {
            fallback
        }
    }
}

impl AssistantSettings {
    /// The agent Delta runs with: none while the settings name a newer Pitwall's (Delta runs on
    /// nothing until one is picked in Settings › Asistan); Claude for a word of no agent at all, as
    /// before.
    pub fn agent(&self) -> Option<Agent> {
        let word = Value::String(self.agent.clone());
        match crate::agent::foreign(&word) {
            Some(_) => None,
            None => Some(Agent::parse(&self.agent).unwrap_or_default()),
        }
    }

    /// The settings as they may be kept: every word one of its list, the prompt cut to its
    /// length, the models from `start.rs`'s lists alone, the voice's as the chat's are
    /// (`set_chat_settings`).
    pub fn checked(mut self) -> Self {
        // A newer Pitwall's agent is kept as it is: Delta then waits for one picked (`agent`).
        let foreign = crate::agent::foreign(&Value::String(self.agent.clone())).is_some();
        if !foreign && !Agent::parse(&self.agent).is_some_and(|agent| agent.caps().assistant) {
            self.agent = Agent::default().id().into();
        }
        if !ASSISTANT_KEEP.contains(&self.keep.as_str()) {
            self.keep = "day".into();
        }
        for group in ["tabs", "servers", "board", "laps", "app"] {
            let word = self.allow.of(group).to_string();
            match group {
                "tabs" => self.allow.tabs = word,
                "servers" => self.allow.servers = word,
                "board" => self.allow.board = word,
                "laps" => self.allow.laps = word,
                _ => self.allow.app = word,
            }
        }
        if self.prompt.chars().count() > ASSISTANT_PROMPT_MAX {
            self.prompt = self.prompt.chars().take(ASSISTANT_PROMPT_MAX).collect();
        }
        self.model = self.model.filter(|model| crate::start::Model::parse(model).is_some());
        self.codex_model = self.codex_model.filter(|model| crate::start::CodexModel::parse(model).is_some());
        self.account = self.account.filter(|id| !id.trim().is_empty());
        let voice = Self::default();
        if crate::voice::models::Model::parse(&self.voice_model).is_none() {
            self.voice_model = voice.voice_model;
        }
        if !VOICE_DELAYS.contains(&self.voice_delay) {
            self.voice_delay = voice.voice_delay;
        }
        if self.voice_language != "app" && !crate::voice::engine::LANGUAGES.contains(&self.voice_language.as_str()) {
            self.voice_language = voice.voice_language;
        }
        if !clock_time(&self.brief.at) {
            self.brief.at = voice.brief.at;
        }
        self
    }
}

/// What the main window can stand on (`Settings::ground`), the scene first: the default.
pub const GROUNDS: [&str; 3] = ["scene", "frozen", "plain"];

/// The ground as a file, the form or a backup has it: one of `GROUNDS`, the scene for anything
/// else.
pub(crate) fn ground_or_scene<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok(value.as_str().filter(|ground| GROUNDS.contains(ground)).unwrap_or(GROUNDS[0]).to_string())
}

/// The chat's speech model as a file, the form or a backup has it: one of Pitwall's own
/// (`voice::models::Model`), the small one for anything else (`dictation`, macOS's own, which
/// Pitwall no longer offers).
fn voice_model_or_small<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok(value.as_str().filter(|word| crate::voice::models::Model::parse(word).is_some()).unwrap_or("small").to_string())
}

/// How the windows can be drawn (`Settings::look`), the quality first: the default.
pub const LOOKS: [&str; 2] = ["quality", "performance"];

/// The look as a file or the form has it: one of `LOOKS`, the quality for anything else.
fn look_or_quality<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok(value.as_str().filter(|look| LOOKS.contains(look)).unwrap_or(LOOKS[0]).to_string())
}

/// When the road moves (`Settings::motion`). The main window alone reads it (`src/lib/night/rest.ts`),
/// leniently: a word it doesn't know is the default, as in a file before it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RoadMotion {
    /// While the main window isn't the one in front: `stop`, it stands still and is drawn again
    /// only when what it shows changes; `slow`, fifteen frames a second; `flow`, as in front.
    pub behind: String,
    /// On the Overview: `adaptive`, sixty frames a second while it is calm and the screen's own
    /// rate while the camera moves; `full`, always the screen's own.
    pub overview: String,
    /// Under the glass of every other page: `stop` or `flow`.
    pub pages: String,
    /// After so many seconds without a key or the pointer in the window in front, the road stops:
    /// 30 or 60; 0, never.
    pub idle: u32,
}

impl Default for RoadMotion {
    fn default() -> Self {
        Self { behind: "stop".into(), overview: "adaptive".into(), pages: "stop".into(), idle: 0 }
    }
}

/// What a quit can do to the terminal tabs (`Settings::sessions_at_quit`), the end
/// first: the default, as Pitwall did before holders.
pub const SESSIONS_AT_QUIT: [&str; 2] = ["end", "keep"];

/// The choice as a file or the form has it: one of `SESSIONS_AT_QUIT`, the end for anything else.
fn sessions_at_quit_or_end<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok(value.as_str().filter(|choice| SESSIONS_AT_QUIT.contains(choice)).unwrap_or(SESSIONS_AT_QUIT[0]).to_string())
}

/// What the empty terminal panel's box can open (`Settings::terminal_start`): a shell, an
/// agent's chat (`Profile::chat_kind`) or an agent Pitwall starts in a tab.
pub fn is_terminal_start(kind: &str) -> bool {
    kind == "shell" || Agent::of_chat(kind).is_some() || Agent::parse(kind).is_some_and(|agent| agent.caps().start)
}

/// The empty terminal panel's pick as a file has it: a shell, a chat, one of the agents, or a
/// newer Pitwall's agent, kept as it came (the window opens its default for a kind it doesn't
/// know); none for anything else.
fn terminal_start_or_none<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<Option<String>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    let kept = |kind: &&str| matches!(*kind, "shell" | "chat") || Agent::parse(kind).is_some() || crate::agent::foreign(&value).is_some();
    Ok(value.as_str().filter(kept).map(str::to_string))
}

/// The bounds Settings › Terminal offers for the idle sessions' memory (`Settings::rest_above`),
/// in GB: none, then from the least; `REST_ABOVE_DEFAULT` is the one a new file takes.
pub const REST_ABOVE: [u32; 4] = [0, 2, 3, 6];
pub const REST_ABOVE_DEFAULT: u32 = 3;

/// The idle sessions' bound as a file or the form has it: one of `REST_ABOVE`, the default for
/// anything else.
fn rest_above_or_default<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<u32, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok(value.as_u64().and_then(|gb| u32::try_from(gb).ok()).filter(|gb| REST_ABOVE.contains(gb)).unwrap_or(REST_ABOVE_DEFAULT))
}

/// What a double click on the terminal panel's tab row does, which click opens the folded panel
/// and what a finished session clicked on the Overview opens (Settings › Terminal,
/// `src/lib/terminalSettings.ts`). The window reads them leniently: a value it doesn't know is the
/// default. Where an ended Claude session opens at a click is the chat's `open`, shown in the same
/// tab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct TerminalSettings {
    /// `none`, `claude`, `tab`, `newClaude`, `codex`, `chat`, `fill` or `stand`.
    pub double_click: String,
    /// `click` or `double`.
    pub unfold: String,
    /// A finished session clicked on the Overview (its light on the road, its radio row, its
    /// lane's panel): `call`, what it last said in the call over the page, answered there; or
    /// `terminal`, its tab brought up in the terminal panel.
    pub finished: String,
}

impl Default for TerminalSettings {
    fn default() -> Self {
        Self { double_click: "none".into(), unfold: "click".into(), finished: "call".into() }
    }
}

/// How chats open and behave (`src/lib/chat/wire.ts` `ChatSettings`, its defaults
/// `CHAT_DEFAULTS`). The window reads them; the core reads `open`, `codex_open` and
/// `antigravity_open` (a board card of that agent's given while it says `chat`), `mode` and `codex_mode` (what a chat starts in, `Core::chat_made`), `suggestions`, `hook_rows`
/// and `continue_interrupted` (`chat_args`, the chat's environment).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ChatSettings {
    /// What a Claude button opens, and where an ended Claude session clicked in the window opens
    /// again: `terminal` or `chat`.
    pub open: String,
    /// What a Codex button opens, and where an ended Codex session clicked in the window opens
    /// again: `terminal` (the default) or `chat`.
    pub codex_open: String,
    /// What an Antigravity button opens, and where an ended Antigravity session clicked in the
    /// window opens again: `terminal` (the default) or `chat`.
    pub antigravity_open: String,
    /// What sends a message: `enter` or `mod-enter`.
    pub send_key: String,
    /// The mode a chat starts in where nothing else names one (its start's mode `default`):
    /// `auto` (the default, the user's word, 14 Nov; Claude Code itself starts in its default
    /// mode where auto mode isn't to be had) or `default`, read as `start::ChatMode`; any other
    /// word is `default`.
    pub mode: String,
    /// The mode a Codex chat starts in where nothing else names one (its start's mode `default`):
    /// the last one the user picked in a Codex chat (`Core::chat_control`; Plan, one job's, is
    /// never kept), read as `start::CodexChatMode`; any other word is Codex's `default`, which
    /// asks first. Written by the core alone, never by the window's patch, and this Mac's own.
    pub codex_mode: String,
    pub suggestions: bool,
    pub scroll_on_send: bool,
    pub timestamps: bool,
    pub hook_rows: bool,
    pub continue_interrupted: bool,
    pub focus_view: bool,
    pub attach_file: bool,
    pub attach_selection: bool,
    /// The empty chat's ready prompts, as the user left them (added, edited, removed by a
    /// right-click or its add button); none until a chat first shows them, which writes the three
    /// of the language Pitwall showed then, so they stay in it (`src/lib/chat/examples.ts`).
    pub examples: Option<Vec<String>>,
    /// Voice messages (Settings › Terminal › Sohbet › Sesli mesaj, `src-tauri/src/voice`): the
    /// model a take is written down with (`small` or `large`, `voice::models::Model`; any other
    /// word is the small one, as for a file of a Pitwall that offered macOS's dictation, which
    /// says `dictation`), whether its text goes by itself after the composer's short wait, how
    /// long that wait is (ms, one of `VOICE_DELAYS`; 0 sends at once), and the language spoken
    /// (`app`: the window's; else one of `voice::engine::LANGUAGES`).
    #[serde(deserialize_with = "voice_model_or_small")]
    pub voice_model: String,
    pub voice_send: bool,
    pub voice_delay: u32,
    pub voice_language: String,
    /// The user was told once what Remote Control does (its first switch in a chat asks, as Claude
    /// Code asks once): its switch turns it on at once from then on.
    pub remote_asked: bool,
}

/// The waits (ms) a voice message's text may stand in the box before it goes, as Settings offers
/// them (`VOICE_DELAYS` in `src/lib/chat/wire.ts`).
pub const VOICE_DELAYS: [u32; 5] = [0, 1000, 1500, 3000, 5000];

impl Default for ChatSettings {
    fn default() -> Self {
        Self {
            open: "terminal".into(),
            codex_open: "terminal".into(),
            antigravity_open: "terminal".into(),
            send_key: "enter".into(),
            mode: "auto".into(),
            codex_mode: "default".into(),
            suggestions: true,
            scroll_on_send: true,
            timestamps: false,
            hook_rows: false,
            continue_interrupted: false,
            focus_view: false,
            attach_file: true,
            attach_selection: true,
            examples: None,
            voice_model: "small".into(),
            voice_send: true,
            voice_delay: 1500,
            voice_language: "app".into(),
            remote_asked: false,
        }
    }
}

impl ChatSettings {
    /// A Claude button opens a chat.
    pub fn opens_chat(&self) -> bool {
        self.open == "chat"
    }

    /// A Codex button opens a chat.
    pub fn opens_codex_chat(&self) -> bool {
        self.codex_open == "chat"
    }

    /// An Antigravity button opens a chat.
    pub fn opens_antigravity_chat(&self) -> bool {
        self.antigravity_open == "chat"
    }
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            language: "system".into(),
            script: "dev".into(),
            package_manager: "auto".into(),
            editor: "vscode".into(),
            open_url_on_start: false,
            notify: true,
            sounds: Sounds::default(),
            mail_sound_moved: true,
            custom_sounds: Vec::new(),
            launch_at_login: false,
            shortcut: true,
            shortcut_keys: if cfg!(target_os = "macos") { "Alt+Shift+KeyP" } else { "Ctrl+Alt+KeyP" }.into(),
            waiting_shortcut: false,
            waiting_shortcut_keys: if cfg!(target_os = "macos") { "Alt+Shift+KeyN" } else { "Ctrl+Alt+KeyN" }.into(),
            projects: BTreeMap::new(),
            order: Vec::new(),
            added: None,
            projects_dir: None,
            fuel_alert: true,
            fuel_in_bar: true,
            fuel_in_popover: true,
            fuel_in_overview: true,
            bar_projects: "working".into(),
            terminal_projects: "open".into(),
            fuel_every: 15,
            servers_in_bar: true,
            claudes_in_bar: true,
            auto_update: true,
            board_scope: None,
            board_view: None,
            files_preview: false,
            projects_column: true,
            favourites_only: false,
            panel_fold_outside: true,
            files_fold_outside: true,
            canvas_fold_outside: true,
            canvas_auto_open: true,
            panes_height: None,
            terminal_place: TerminalPlace::default(),
            canvas_frame: None,
            terminal_start: None,
            rest_above: REST_ABOVE_DEFAULT,
            theme: "dark".into(),
            ground: GROUNDS[0].into(),
            look: LOOKS[0].into(),
            motion: RoadMotion::default(),
            sessions_at_quit: SESSIONS_AT_QUIT[0].into(),
            teams: Vec::new(),
            resume: "ask".into(),
            seen_version: None,
            update_told: None,
            onboarded: false,
            suggest_projects: false,
            git_fetch: true,
            seen_folders: Vec::new(),
            notifications: Notifications::default(),
            radio: RadioSettings::default(),
            flag: FlagSettings::default(),
            tower: TowerSettings::default(),
            cli: CliSettings::default(),
            open: OpenSettings::default(),
            accounts: AccountSettings::default(),
            agents: AgentsSettings::default(),
            chat: ChatSettings::default(),
            terminal: TerminalSettings::default(),
            integrations: Integrations::default(),
            assistant: AssistantSettings::default(),
            phone_door: PhoneDoorSettings::default(),
        }
    }
}

impl Settings {
    /// The saved settings; defaults when there is no file. A file that can't be read or doesn't
    /// parse is moved aside first (`settings.json.broken-<ms>`), so no save ever overwrites what
    /// is in it. Of JSON that doesn't fit as a whole, every field that fits on its own is kept
    /// (each project, command and link separately) and written back at once.
    pub fn load(file: &Path) -> Self {
        // Defaults, but for each agent what the copy beside the settings says: the next save
        // would otherwise take the user's word on it away with the copy.
        let defaults = || Self { agents: read_agents(file).and_then(|agents| serde_json::from_value(agents).ok()).unwrap_or_default(), ..Self::default() };
        let raw = match fs::read(file) {
            Ok(raw) => raw,
            Err(error) if error.kind() == ErrorKind::NotFound => return defaults(),
            Err(error) => {
                set_aside(file, &error.to_string());
                return defaults();
            }
        };

        let mut value = match serde_json::from_slice::<Value>(&raw) {
            Ok(value) => value,
            Err(error) => {
                set_aside(file, &error.to_string());
                return defaults();
            }
        };
        // Written by an older Pitwall, which knows nothing of `agents`: the copy beside them has
        // the user's word on each agent.
        if let Value::Object(fields) = &mut value {
            if !fields.contains_key("agents") {
                if let Some(agents) = read_agents(file) {
                    fields.insert("agents".into(), agents);
                }
            }
        }

        match serde_json::from_value::<Self>(value.clone()) {
            Ok(settings) => settings.upgraded(),
            Err(error) => {
                set_aside(file, &error.to_string());
                let settings = salvage(value).upgraded();
                if settings != Self::default() {
                    settings.save(file);
                }
                settings
            }
        }
    }

    pub fn save(&self, file: &Path) {
        if let Some(parent) = file.parent() {
            let _ = fs::create_dir_all(parent);
        }

        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = write_durable(file, &json);
        }
        // `agents` again, in a file of its own that an older Pitwall leaves alone; none while
        // nothing was said or set of any agent.
        let copy = agents_file(file);
        if self.agents == AgentsSettings::default() {
            let _ = fs::remove_file(copy);
        } else if let Ok(json) = serde_json::to_string_pretty(&self.agents) {
            let _ = write_private(&copy, &json);
        }
    }

    /// What an older file says in words this version no longer writes, in those it does
    /// (`ProjectSettings::upgraded`).
    pub fn upgraded(mut self) -> Self {
        self.projects = self.projects.into_iter().map(|(path, project)| (path, project.upgraded())).collect();
        if !self.mail_sound_moved {
            if self.sounds.mail_new == "chime" {
                self.sounds.mail_new = "envelope".into();
            }
            self.mail_sound_moved = true;
        }
        self
    }

    pub fn project(&self, path: &str) -> ProjectSettings {
        self.projects.get(path).cloned().unwrap_or_default()
    }

    /// The team project `path` is in, if any.
    pub fn team_of(&self, path: &str) -> Option<&Team> {
        self.teams.iter().find(|team| team.projects.iter().any(|member| member == path))
    }

    /// The ClickUp list project `path` works with: its own, else its team's (`Team::clickup`).
    pub fn clickup_of(&self, path: &str) -> Option<ProjectClickUp> {
        self.projects.get(path).and_then(|project| project.clickup.clone()).or_else(|| self.team_of(path)?.clickup.clone())
    }

    /// The Google Chat chats project `path` has a word on: its own, then those of every project it
    /// has none of its own for. One its agents may do nothing in is among them.
    pub fn chats_of(&self, path: &str) -> Vec<ProjectChat> {
        let mut chats = self.project(path).gchat;
        let others: Vec<ProjectChat> = self.integrations.gchat.everywhere.iter().filter(|chat| !chats.iter().any(|own| own.space == chat.space)).cloned().collect();
        chats.extend(others);
        chats
    }

    /// The projects these settings knew of before Pitwall kept a list of its own (`added`): those
    /// in the order, in a team or with settings of their own, whose folder is there; the projects
    /// folder itself is none.
    pub fn known_projects(&self) -> Vec<String> {
        let mut known: Vec<String> = Vec::new();
        for path in self.order.iter().chain(self.teams.iter().flat_map(|team| &team.projects)).chain(self.projects.keys()) {
            let projects_dir = self.projects_dir.as_deref().is_some_and(|dir| same_path(dir, path));
            if !projects_dir && Path::new(path).is_dir() && !known.iter().any(|seen| same_path(seen, path)) {
                known.push(path.clone());
            }
        }
        known
    }

    /// Where the project at `path` opens from outside the window (`OpenSettings::outside`): its
    /// own choice, else Pitwall's, a value not known being the default, as the window reads it.
    pub fn open_outside(&self, path: &str) -> &'static str {
        let known = |value: &str| ["terminal", "list", "editor", "files"].into_iter().find(|target| *target == value);
        self.project(path).open.outside.as_deref().and_then(known).or_else(|| known(&self.open.outside)).unwrap_or("terminal")
    }

    pub fn script_for(&self, path: &str) -> String {
        self.project(path).script.filter(|s| !s.trim().is_empty()).unwrap_or_else(|| self.script.clone())
    }

    /// The command line the dev server of the project at `path` runs in place of its script.
    pub fn server_command(&self, path: &str) -> Option<String> {
        self.project(path).server_command.as_deref().and_then(plain_line)
    }

    /// How long Claude's limits rest between two background requests, in ms. A value that isn't
    /// one of the three Settings offers counts as the longest: the endpoint punishes polling.
    pub fn fuel_every_ms(&self) -> i64 {
        match self.fuel_every {
            1 => 60_000,
            5 => 5 * 60_000,
            _ => 15 * 60_000,
        }
    }

    /// The macOS application name of the chosen editor.
    pub fn editor_app(&self) -> &str {
        match self.editor.as_str() {
            "cursor" => "Cursor",
            "vscode-insiders" => "Visual Studio Code - Insiders",
            "windsurf" => "Windsurf",
            _ => "Visual Studio Code",
        }
    }

    /// The URL scheme that focuses (or opens) a folder in the chosen editor.
    pub fn editor_scheme(&self) -> &str {
        match self.editor.as_str() {
            "cursor" => "cursor",
            "vscode-insiders" => "vscode-insiders",
            "windsurf" => "windsurf",
            _ => "vscode",
        }
    }
}

/// Moves a settings file that can't be used to `<file>.broken-<ms>` (with `-1`, `-2`… when that
/// is taken: an earlier backup is never overwritten) and says so on stderr. False when it could
/// not be moved. The board (`core/board.rs`) keeps its file the same way.
pub(crate) fn set_aside(file: &Path, reason: &str) -> bool {
    let stamp = now_ms();

    for attempt in 0..100 {
        let suffix = if attempt == 0 { String::new() } else { format!("-{attempt}") };
        let backup = PathBuf::from(format!("{}.broken-{stamp}{suffix}", file.display()));

        // A hard link fails rather than replace an existing file; then the original goes.
        let kept = match fs::hard_link(file, &backup) {
            Ok(()) => fs::remove_file(file).is_ok(),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
            Err(_) => !backup.exists() && fs::rename(file, &backup).is_ok(),
        };

        if kept {
            eprintln!("[pitwall] {} is unusable ({reason}); kept as {}", file.display(), backup.display());
        } else {
            eprintln!("[pitwall] {} is unusable ({reason}) and could not be set aside", file.display());
        }
        return kept;
    }

    false
}

/// What one of Pitwall's smaller files holds; its default when there is none. One that can't be
/// used is set aside first (`set_aside`), so that no save ever overwrites what was in it.
pub(crate) fn read_or_set_aside<T: Default + serde::de::DeserializeOwned>(file: &Path) -> T {
    let read = match fs::read_to_string(file) {
        Err(error) if error.kind() == ErrorKind::NotFound => return T::default(),
        read => read.map_err(|error| error.to_string()).and_then(|text| serde_json::from_str(&text).map_err(|error| error.to_string())),
    };
    read.unwrap_or_else(|reason| {
        set_aside(file, &reason);
        T::default()
    })
}

/// The copy of the settings' `agents` beside them (`agents.json`), readable by the user alone:
/// what an older Pitwall writing the settings leaves out. This Mac's own, as `agents` is.
fn agents_file(file: &Path) -> PathBuf {
    file.with_file_name("agents.json")
}

/// The copy as JSON, when it is there and fits.
fn read_agents(file: &Path) -> Option<Value> {
    let raw = fs::read(agents_file(file)).ok()?;
    serde_json::from_slice::<AgentsSettings>(&raw).ok().and_then(|agents| serde_json::to_value(agents).ok())
}

/// `json` into `file` for the user alone: written beside it first, synced to the disk and moved
/// over it whole, as `registry::write_durable` writes (`core::restore::write_private`, which the
/// phone's channel is kept with).
fn write_private(file: &Path, json: &str) -> std::io::Result<()> {
    use std::io::Write;

    let temp = file.with_extension(format!("{}.tmp", std::process::id()));
    let _ = fs::remove_file(&temp);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let written = options
        .open(&temp)
        .and_then(|mut new| {
            new.write_all(json.as_bytes())?;
            crate::registry::sync_file(&new)
        })
        .and_then(|()| fs::rename(&temp, file));
    if written.is_err() {
        let _ = fs::remove_file(&temp);
    } else {
        crate::registry::sync_folder(file);
    }
    written
}

/// Settings out of JSON that doesn't fit as a whole: field by field, so a value of the wrong
/// type costs only itself. Projects, their commands and links, the sounds and each agent's part
/// are each kept or trimmed on their own.
fn salvage(mut value: Value) -> Settings {
    if let Some(Value::Object(projects)) = value.get_mut("projects") {
        for project in projects.values_mut() {
            if let Value::Object(fields) = project {
                if let Some(Value::Array(commands)) = fields.get_mut("commands") {
                    for command in commands.iter_mut() {
                        *command = fitting::<CustomCommand>(command.take());
                    }
                }
                if let Some(Value::Array(links)) = fields.get_mut("links") {
                    for link in links.iter_mut() {
                        *link = fitting::<ProjectLink>(link.take());
                    }
                }
            }
            *project = fitting::<ProjectSettings>(project.take());
        }
    }
    if let Some(sounds) = value.get_mut("sounds") {
        *sounds = fitting::<Sounds>(sounds.take());
    }
    // Each agent's part on its own: one that doesn't fit keeps the user's word on it. A newer
    // Pitwall's agent's part is left as it came (`AgentsSettings::others`): this version can't
    // tell what of it fits.
    if let Some(Value::Object(agents)) = value.get_mut("agents") {
        for (_, part) in agents.iter_mut().filter(|(id, _)| Agent::parse(id).is_some()) {
            *part = fitting::<AgentSettings>(part.take());
        }
    }

    serde_json::from_value(fitting::<Settings>(value)).unwrap_or_default()
}

/// `value` with only the fields that fit `T`: each is tried on top of the defaults and dropped
/// (with a word on stderr) when it doesn't parse.
fn fitting<T: DeserializeOwned + Serialize + Default>(value: Value) -> Value {
    let mut kept = match serde_json::to_value(T::default()) {
        Ok(Value::Object(defaults)) => defaults,
        _ => Map::new(),
    };
    let Value::Object(fields) = value else {
        return Value::Object(kept);
    };

    for (name, field) in fields {
        let before = kept.insert(name.clone(), field);
        if serde_json::from_value::<T>(Value::Object(kept.clone())).is_err() {
            eprintln!("[pitwall] settings: dropped `{name}`, which doesn't parse");
            match before {
                Some(before) => kept.insert(name, before),
                None => kept.remove(&name),
            };
        }
    }

    Value::Object(kept)
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;


    /// Settings a newer Pitwall wrote with an agent this one doesn't know: its word on a project
    /// (with the later agents' models and modes, `agentStarts`), its part of `agents`, Delta's agent
    /// and the terminal's last kind are read without a start of their own here and written back as
    /// they came. Lost, going back to this version would silently give the newer agent's work to
    /// Claude.
    #[test]
    fn a_newer_agents_word_in_the_settings_is_kept_and_starts_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("settings.json");
        let starts = json!({ "opencode": { "model": "big", "mode": "plan" } });
        let theirs = json!({ "on": true, "radio": true });
        fs::write(&file, json!({
            "projects": { "/p": { "agent": "opencode", "agentStarts": starts }, "/q": { "agent": "codex", "agentStarts": starts } },
            "agents": { "codex": { "on": true }, "opencode": theirs },
            "assistant": { "on": true, "agent": "opencode" },
            "terminalStart": "opencode",
        }).to_string()).unwrap();

        let settings = Settings::load(&file);
        assert_eq!(settings.project("/p").start(), None);
        assert_eq!(settings.project("/q").start().map(|start| start.agent), Some(Agent::Codex));
        assert_eq!(settings.assistant.clone().checked().agent(), None);
        assert_eq!(settings.terminal_start.as_deref(), Some("opencode"));

        settings.save(&file);
        let written: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        assert_eq!((&written["projects"]["/p"]["agent"], &written["projects"]["/p"]["agentStarts"]), (&json!("opencode"), &starts));
        assert_eq!(written["projects"]["/q"]["agentStarts"], starts);
        assert_eq!(written["agents"]["opencode"], theirs);
        assert_eq!((&written["assistant"]["agent"], &written["terminalStart"]), (&json!("opencode"), &json!("opencode")));
        let copy: Value = serde_json::from_slice(&fs::read(agents_file(&file)).unwrap()).unwrap();
        assert_eq!(copy["opencode"], theirs);
    }

    /// A newer Pitwall's parts of `agents` are kept as they came and in their order, also when the
    /// file had to be salvaged for a field of another type; an agent named twice reads as no
    /// settings, as it did while each agent was a field. Lost, going back to this version would drop
    /// the newer agent's switches without a word; reordered, each start would rewrite the file.
    #[test]
    fn a_newer_agents_parts_keep_their_place_and_outlive_a_salvage() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("settings.json");
        let (alpha, beta) = (json!({ "on": true, "radio": { "tools": 1 } }), json!({ "told": "yes" }));
        fs::write(&file, format!(r#"{{ "script": 5, "agents": {{ "claude": {{}}, "codex": {{ "on": true }}, "alpha": {alpha}, "beta": {beta} }} }}"#)).unwrap();

        let settings = Settings::load(&file);
        assert_eq!(settings.agents.of(Agent::Codex).on, Some(true));
        settings.save(&file);
        let written: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
        let agents = written["agents"].as_object().unwrap();
        let order: Vec<&str> = Agent::ALL.iter().map(|agent| agent.id()).chain(["alpha", "beta"]).collect();
        assert_eq!(agents.keys().map(String::as_str).collect::<Vec<_>>(), order);
        assert_eq!((&agents["alpha"], &agents["beta"]), (&alpha, &beta));

        assert!(serde_json::from_str::<AgentsSettings>(r#"{ "codex": { "on": false }, "codex": { "on": true } }"#).is_err());
    }

    /// A tool that came after the settings were written starts as it starts for everyone, on or
    /// off; one the user switched off stays off, and nothing a file lacks turns a tool on that
    /// starts off.
    #[test]
    fn a_radio_tool_the_settings_never_named_takes_its_default_and_the_users_word_stays() {
        let read: RadioSettings = serde_json::from_value(json!({ "on": true, "tools": { "board_add": false, "run_command": true } })).unwrap();
        for tool in crate::mcp::TOOLS {
            let expected = match tool.name {
                "board_add" => false,
                "run_command" => true,
                _ => tool.default_on,
            };
            assert_eq!(read.allows(tool.name), expected, "{}", tool.name);
        }
    }

    #[test]
    fn an_older_double_click_still_opens_the_places_it_did() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        let older = json!({ "projects": {
            "/a": { "doubleClick": "editor" },
            "/b": { "doubleClick": "editor", "open": { "list": "files" } },
            "/c": { "doubleClick": "files", "script": "serve" },
        } });
        fs::write(&file, older.to_string()).unwrap();

        let settings = Settings::load(&file);
        let open = |path: &str| settings.project(path).open;
        let place = |value: &str| Some(value.to_string());
        assert_eq!(open("/a"), ProjectOpen { list: place("editor"), pages: place("editor"), outside: None });
        assert_eq!(open("/b"), ProjectOpen { list: place("files"), pages: place("editor"), outside: None }, "a place chosen keeps its choice");
        assert!(open("/c").is_empty(), "the Files window was no choice of its own");

        settings.save(&file);
        let saved: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        let projects = saved["projects"].as_object().unwrap();
        assert!(projects.values().all(|project| project.get("doubleClick").is_none()));
        assert_eq!(Settings::load(&file), settings);
    }

    #[test]
    fn a_broken_settings_file_is_kept_and_what_parses_survives() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        let backups = || {
            let mut found: Vec<String> = fs::read_dir(dir.path())
                .unwrap()
                .flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .filter(|name| name.starts_with("settings.json.broken-"))
                .collect();
            found.sort();
            found
        };

        // Not JSON at all: nothing to recover, but the file is kept and no save touches it.
        fs::write(&file, "{\"projects\": {\"/a\": {\"script\": \"dev\"").unwrap();
        assert_eq!(Settings::load(&file), Settings::default());
        Settings::default().save(&file);

        // JSON with one value of the wrong type: the rest stays.
        let mixed = r#"{"script":"serve","notify":"yes","projects":{"/a":{"port":"x","url":"https://a.test","commands":[{"id":"w","name":"Worker","command":"php artisan queue:work","keepRunning":"yes"}],"links":[{"name":"Staging","url":"https://s.a.test"}]}}}"#;
        fs::write(&file, mixed).unwrap();
        let loaded = Settings::load(&file);

        assert_eq!(loaded.script, "serve");
        assert!(loaded.notify);
        let project = loaded.project("/a");
        assert_eq!(project.port, None);
        assert_eq!(project.url.as_deref(), Some("https://a.test"));
        assert_eq!(project.commands.len(), 1);
        assert_eq!(project.commands[0].command, "php artisan queue:work");
        assert_eq!(project.links.len(), 1);
        assert_eq!(Settings::load(&file), loaded, "what was recovered is written back");

        // Two backups, neither overwritten, each with what it had.
        let found = backups();
        assert_eq!(found.len(), 2, "{found:?}");
        let contents: Vec<String> = found.iter().map(|name| fs::read_to_string(dir.path().join(name)).unwrap()).collect();
        assert!(contents.iter().any(|c| c.starts_with("{\"projects\"")));
        assert!(contents.iter().any(|c| c == mixed));
    }

    /// The folder a project runs in never leads out of it: not as the settings file writes it,
    /// not as it is typed or picked, not through a link inside the project.
    #[cfg(unix)]
    #[test]
    fn the_folder_a_project_runs_in_stays_inside_it() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("hotel");
        fs::create_dir_all(root.join("project/public")).unwrap();
        fs::create_dir_all(tmp.path().join("hotel-admin")).unwrap();
        std::os::unix::fs::symlink(tmp.path().join("hotel-admin"), root.join("out")).unwrap();
        std::os::unix::fs::symlink(root.join("project"), root.join("app")).unwrap();
        let path = root.to_string_lossy().into_owned();

        // As the file has it.
        let file = tmp.path().join("settings.json");
        let folders = ["project", "./project/", "/etc", "../hotel-admin", "project/../../hotel-admin", "C:/Windows", ""];
        let projects: Map<String, Value> = folders.iter().enumerate().map(|(i, folder)| (format!("/p{i}"), serde_json::json!({ "folder": folder }))).collect();
        fs::write(&file, serde_json::json!({ "projects": projects }).to_string()).unwrap();
        let read: Vec<Option<String>> = (0..folders.len()).map(|i| Settings::load(&file).project(&format!("/p{i}")).folder).collect();
        assert_eq!(read, [Some("project".into()), Some("project".into()), None, None, None, None, None]);

        // As it is typed or picked.
        let real = |relative: &str| fs::canonicalize(&root).unwrap().join(relative).to_string_lossy().into_owned();
        assert_eq!(folder_within(&root, "project"), Ok(Some("project".into())));
        assert_eq!(folder_within(&root, &real("project/public")), Ok(Some("project/public".into())), "absolute, inside");
        assert_eq!(folder_within(&root, "app"), Ok(Some("project".into())), "a link inside, as where it leads");
        assert_eq!(folder_within(&root, &path), Ok(None), "the project's own");
        assert_eq!(folder_within(&root, "../hotel-admin"), Err(FolderRefused::Outside));
        assert_eq!(folder_within(&root, &tmp.path().join("hotel-admin").to_string_lossy()), Err(FolderRefused::Outside), "a neighbour whose name begins as the project's");
        assert_eq!(folder_within(&root, "out"), Err(FolderRefused::Outside), "a link that leads out");
        assert_eq!(folder_within(&root, "nowhere"), Err(FolderRefused::Missing));

        // Where it runs.
        let at = |folder: &str| ProjectSettings { folder: Some(folder.into()), ..Default::default() }.work_dir(&path);
        assert_eq!(at("project"), Some(root.join("project")));
        assert_eq!(ProjectSettings::default().work_dir(&path), Some(root.clone()));
        assert_eq!(at("out"), None, "a link made after it was set, leading out");
        assert_eq!(at("nowhere"), None);
    }

    /// The user's word on an agent (D2) outlives an older Pitwall that wrote the settings without
    /// it (a dev build shares the installed app's file): its copy beside them is read. A
    /// Claude-only user, who said nothing, gets no such file.
    #[test]
    fn codex_turned_off_outlives_an_older_app_writing_the_settings() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        let copy = dir.path().join("agents.json");

        Settings::default().save(&file);
        assert!(!copy.exists(), "nothing said, nothing kept");

        let mut settings = Settings { script: "serve".into(), ..Settings::default() };
        settings.agents.of_mut(Agent::Codex).on = Some(false);
        settings.agents.of_mut(Agent::Codex).told = true;
        settings.agents.of_mut(Agent::Codex).radio = true;
        settings.save(&file);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&copy).unwrap().permissions().mode() & 0o777, 0o600, "the user's alone");
        }

        // An older app saves: the settings it knows, no `agents`.
        let mut older: Value = serde_json::from_str(&fs::read_to_string(&file).unwrap()).unwrap();
        older.as_object_mut().unwrap().remove("agents");
        fs::write(&file, older.to_string()).unwrap();

        let loaded = Settings::load(&file);
        assert_eq!(loaded.script, "serve");
        assert_eq!(loaded.agents, settings.agents, "Codex stays off, told, its radio as it was");
        assert!(!loaded.agents.is_on(Agent::Codex, true));

        // A settings file that doesn't parse at all is set aside; the copy still has the word.
        fs::write(&file, "{ not json").unwrap();
        let loaded = Settings::load(&file);
        assert_eq!(loaded.agents, settings.agents, "a broken file doesn't turn Codex back on");
        loaded.save(&file);
        assert!(copy.exists(), "and the next save keeps the copy");
    }

    /// The phone channel's address, ClickUp's token and the like are in no backup: a file that
    /// doesn't parse is kept beside, whole, before anything is written in its place.
    #[test]
    fn a_small_file_that_doesnt_parse_is_kept_beside() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("phone.json");
        assert_eq!(read_or_set_aside::<Vec<u32>>(&file), [0; 0]);
        fs::write(&file, "[1, 2]").unwrap();
        assert_eq!(read_or_set_aside::<Vec<u32>>(&file), [1, 2]);
        fs::write(&file, "[1, 2").unwrap();
        assert_eq!(read_or_set_aside::<Vec<u32>>(&file), [0; 0]);
        assert!(!file.exists());
        let kept: Vec<_> = fs::read_dir(dir.path()).unwrap().flatten().collect();
        assert_eq!(kept.len(), 1);
        assert_eq!(fs::read_to_string(kept[0].path()).unwrap(), "[1, 2");
    }

    /// A part of an agent's settings that doesn't parse costs only itself: the user's "off" stays.
    #[test]
    fn a_bad_part_of_an_agent_keeps_its_off() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        fs::write(&file, r#"{ "script": "serve", "agents": { "codex": { "on": false, "told": true, "accounts": { "others": [ { "id": 7 } ] } } } }"#).unwrap();

        let settings = Settings::load(&file);
        assert_eq!(settings.script, "serve", "the rest is kept");
        assert_eq!(settings.agents.of(Agent::Codex).on, Some(false));
        assert!(settings.agents.of(Agent::Codex).told);
        assert!(settings.agents.of(Agent::Codex).accounts.others.is_empty(), "the account that doesn't parse goes");
        assert!(!settings.agents.is_on(Agent::Codex, true));
        assert_eq!(Settings::load(&file), settings, "and is written back so");
    }

    /// A file written while the Track page was there still carries that page's settings. Were it
    /// refused for them, the first start of this version would set every preference in it aside;
    /// it is read whole, and only what was the page's is dropped.
    #[test]
    fn a_file_with_the_track_pages_settings_still_loads_whole() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        let mut settings = Settings { script: "serve".into(), theme: "light".into(), ground: "frozen".into(), favourites_only: true, onboarded: true, ..Settings::default() };
        settings.projects.insert("/a".into(), ProjectSettings { port: Some(4000), code: Some("PDK".into()), ..Default::default() });
        let mut older = serde_json::to_value(&settings).unwrap();
        older["track"] = json!({ "circuit": "oval", "labels": "name", "motion": "calm", "glow": false });
        fs::write(&file, older.to_string()).unwrap();

        assert_eq!(Settings::load(&file), settings);
        let names: Vec<_> = fs::read_dir(dir.path()).unwrap().flatten().map(|entry| entry.file_name()).collect();
        assert_eq!(names, ["settings.json"], "nothing was set aside");
    }

    /// The ground a file names is the one drawn; a file of a version before it, or a word this
    /// version doesn't know, stands on the scene and keeps the rest.
    /// New mail's Çan, its first default, becomes Zarf once; a Çan picked after that, or any
    /// other sound, stays.
    #[test]
    fn new_mail_moves_off_the_old_chime_once() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        let mail = |file: &Path| Settings::load(file).sounds.mail_new;

        fs::write(&file, r#"{ "sounds": { "mailNew": "chime", "commandDone": "chime" } }"#).unwrap();
        let moved = Settings::load(&file);
        assert_eq!((moved.sounds.mail_new.as_str(), moved.sounds.command_done.as_str()), ("envelope", "chime"));

        let picked = Settings { sounds: Sounds { mail_new: "chime".into(), ..moved.sounds }, ..moved };
        picked.save(&file);
        assert_eq!(mail(&file), "chime", "picked after the move");

        fs::write(&file, r#"{ "sounds": { "mailNew": "lights" } }"#).unwrap();
        assert_eq!(mail(&file), "lights");
    }

    #[test]
    fn the_ground_is_the_scene_unless_the_file_names_another() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");

        fs::write(&file, r#"{ "script": "serve" }"#).unwrap();
        assert_eq!(Settings::load(&file).ground, "scene");
        fs::write(&file, r#"{ "script": "serve", "ground": "lava" }"#).unwrap();
        let read = Settings::load(&file);
        assert_eq!((read.script.as_str(), read.ground.as_str()), ("serve", "scene"));

        let frozen = Settings { ground: "frozen".into(), ..Settings::default() };
        frozen.save(&file);
        assert_eq!(Settings::load(&file), frozen);
    }

    /// macOS's dictation, which a Mac's settings started with, is gone: such a file reads as the
    /// small model, so a later change of the chat's settings isn't refused for its word.
    #[test]
    fn a_file_that_picked_macos_dictation_writes_with_the_small_model() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");

        fs::write(&file, r#"{ "chat": { "voiceModel": "dictation", "voiceSend": false } }"#).unwrap();
        let read = Settings::load(&file);
        assert_eq!((read.chat.voice_model.as_str(), read.chat.voice_send), ("small", false));
        fs::write(&file, r#"{ "chat": { "voiceModel": "large" } }"#).unwrap();
        assert_eq!(Settings::load(&file).chat.voice_model, "large");
        assert_eq!(Settings::default().chat.voice_model, "small");
    }
}
