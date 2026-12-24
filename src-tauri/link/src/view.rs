//! What the phone is shown of the Mac (`view.sub`), made by the door from what the windows are
//! shown already, and cut to what the phone may see: no path, no command line, no session's id,
//! nothing an agent or the user wrote but a card's, a canvas's and a session's name. A project is named
//! by its `key` (a hash of its folder the door maps back), a session by a handle of the door's own.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PhoneView {
    /// The Mac's name.
    pub mac: String,
    /// The app's language, so the phone may follow it until its user picks another.
    pub lang: String,
    pub projects: Vec<ProjectRow>,
    /// What waits on the user, newest first: permissions, questions, finished turns not looked at.
    pub waits: Vec<WaitRow>,
    pub fuel: Vec<FuelRow>,
    pub laps: LapsRow,
    /// Quiet is on, until when (ms since the epoch; 0: until turned off).
    pub quiet: Option<u64>,
    /// The tabs of the terminal panel, while the phone's terminal right is on.
    pub tabs: Vec<TabRow>,
    /// Each project's newest CI run and pull request, while the checkpoint is on.
    pub runs: Vec<RunRow>,
    /// Delta is on and runs on Claude: the phone has its own conversation.
    pub delta: bool,
    /// The canvases the agents put up, newest first: every one that waits, and the latest past ones.
    #[serde(default)]
    pub canvases: Vec<CanvasRow>,
    /// What the Mac holds of this phone's wakes and news (`push.set`, `news.set`, Settings ›
    /// Telefon's switch): never the address itself.
    #[serde(default)]
    pub notices: NoticesRow,
    pub seq: u64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct NoticesRow {
    /// The Mac holds an address to wake this phone at.
    pub wake: bool,
    /// The events it wakes it for, in the words of `push.set`.
    pub events: Vec<String>,
    /// The Mac holds this phone's news key.
    pub news: bool,
    /// Settings › Telefon lets this phone name projects on its lock screen.
    pub names: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ProjectRow {
    pub key: String,
    pub name: String,
    pub favourite: bool,
    /// `running` | `starting` | `stopped` | `crashed` | `stopping`
    pub server: String,
    pub port: Option<u16>,
    pub started_at: Option<u64>,
    /// A short reason the server is down or failing, in the app's words.
    pub issue: Option<String>,
    pub branch: Option<String>,
    /// Commits to push and to pull, changed files.
    pub ahead: u32,
    pub behind: u32,
    pub changed: u32,
    pub sessions: Vec<SessionRow>,
    pub commands: Vec<CommandRow>,
    /// Cards: up next, with an agent, in review.
    pub up_next: u32,
    pub at_work: u32,
    pub review: u32,
    pub tabs: u32,
    pub muted: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct SessionRow {
    /// The door's handle for it, good while the phone is connected.
    pub handle: String,
    /// `claude` | `codex`
    pub agent: String,
    /// `working` | `asking` | `permission` | `finished` | `idle` | `resting` | `background`
    pub state: String,
    pub since: Option<u64>,
    /// A permission's tool, by its name.
    pub tool: Option<String>,
    /// `pitwall` | `terminal` | `vscode` | `chat`
    pub place: String,
    /// The board card it was given, by its title.
    pub card: Option<String>,
    /// That card's id, for the phone to tell two cards of one title apart.
    #[serde(default)]
    pub card_id: Option<String>,
    /// The tab it runs in, when that is one of Pitwall's.
    pub tab: Option<u64>,
    /// Its name, as the Mac's tab shows it: the one the user gave its tab of Pitwall's, else the
    /// session's own (Claude's `custom-title` or `ai-title`, Codex's thread name, a chat's title);
    /// `null` while it has none. Always written, so the phone tells a Mac before names (no key)
    /// from a session not named yet.
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CommandRow {
    pub id: String,
    pub name: String,
    /// `running` | `busy` | `ok` | `failed` | `idle`
    pub status: String,
    /// Marked "ask first": the phone never runs it.
    pub ask_first: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WaitRow {
    pub handle: String,
    pub project: String,
    pub project_name: String,
    pub agent: String,
    /// `permission` | `question` | `finished` | `blocked`
    pub kind: String,
    pub tool: Option<String>,
    pub since: u64,
    /// Its tab, when it waits in one of Pitwall's (its dialog can be read and answered there).
    pub tab: Option<u64>,
    /// Its session's name, as `SessionRow::name`.
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct FuelRow {
    pub agent: String,
    pub account: String,
    /// Share used, 0–100.
    pub session: Option<f64>,
    pub session_refill: Option<u64>,
    pub week: Option<f64>,
    pub week_refill: Option<u64>,
    /// When it was read.
    pub read: Option<u64>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct LapsRow {
    pub jobs: u32,
    pub running: u32,
    pub unread: u32,
    pub failed: u32,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct TabRow {
    pub id: u64,
    pub project: String,
    pub project_name: String,
    /// `shell` | `claude` | `codex` | `chat` | `codex-chat` | `antigravity-chat`
    pub kind: String,
    pub name: String,
    pub pinned: bool,
    /// Where its agent stands, as `SessionRow::state`; none for a shell.
    pub state: Option<String>,
    pub tool: Option<String>,
    /// The phone opened it.
    pub by_phone: bool,
    /// Its agent's session rests.
    pub resting: bool,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct RunRow {
    pub project: String,
    pub project_name: String,
    /// `github` | `bitbucket`
    pub host: String,
    /// `running` | `passed` | `failed` | `stopped` | `none`
    pub run: String,
    /// `open` | `draft` | `approved` | `changes` | `none`
    pub pull: String,
    pub hidden: bool,
}

/// A canvas an agent put up for the user, by its title: never its file, nor what it asks.
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct CanvasRow {
    pub id: String,
    pub title: String,
    pub project: String,
    pub project_name: String,
    /// `claude` | `codex` | `antigravity`
    pub agent: String,
    /// `waiting` | `dialog` | `starting` | `ended` | `away` | `unheard` | `typed` | `failed` |
    /// `sent` | `closed` | `past`
    pub stand: String,
    /// The user answered it.
    pub answered: bool,
    /// How many questions it asks.
    pub questions: u32,
    /// When it was last put up.
    pub at: u64,
}
