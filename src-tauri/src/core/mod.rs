//! The app's core: dev servers, the shared registry and Claude sessions, without any Tauri
//! types so it can be driven end to end from tests. The Tauri layer listens to `CoreEvent`s.
//!
//! Lifecycle rules follow the extension's `src/runner.ts`: login shell, whole process tree,
//! silent free port, crash restart after 3 s, give up after 3 failures within 60 s, health
//! probe every 30 s.

use std::collections::{HashMap, HashSet, VecDeque};
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use serde::Serialize;

use crate::agent::{Agent, AgentWord, HookState};
use crate::claude::{ClaudeWatch, SessionPhase, SessionState, Turn};
use crate::codex::CodexWatch;
use crate::git::GitInfo;
use crate::hooks::ClaudeHook;
use crate::i18n::{self, t};
use crate::ports::Reservations;
use crate::process;
use crate::registry::{now_ms, same_path, Favourite, Issue, PidEntry, Registry, WindowRecord};
use crate::resolve::PackageManager;
use crate::settings::{ProjectSettings, Settings};

mod account_move;
#[cfg(all(test, unix))]
mod agent_record;
mod assistant;
mod accounts;
mod activity;
mod backup;
mod day_tokens;
mod board;
pub mod laps;
mod claude_state;
mod dependencies;
mod disk;
mod discover;
mod history;
mod hold;
mod jobs;
mod layout;
mod open;
mod output;
mod peers;
mod projects;
mod relay;
mod restore;
mod resume;
mod root;
mod rest;
pub use rest::RestState;
mod reveal;
mod routing;
mod servers;
mod sessions;
mod signals;
mod snapshot;
mod supervise;
mod teams;
mod terminal;
mod prompt_images;
mod custom_sounds;
mod send;
mod first_job;
pub use send::SendResult;
mod shells;
mod watch;
mod radio;
mod reference;
mod explorer;
pub use explorer::{CommitFile, FileIndex, FileView, Found, GitMark, History, Listing, TextQuery};
mod explorer_write;
pub use explorer_write::{Refusal, SaveResult};
mod flag;
pub use flag::FlagState;
mod tower;
mod cli;
pub use cli::CliState;
mod capture;
mod chat;
mod plugins;
mod clickup;
mod calendar;
mod captures;
mod canvas;
mod continues;
mod once;
mod second_eye;
pub use second_eye::{Came, EyesView, Scope, Why};
pub use continues::CutView;
mod card_costs;
pub use card_costs::CardEstimate;
mod night;
pub use night::{NightState, Planned, Rules as NightRules};
pub use canvas::{Canvas, CanvasView, Decision, Stand};
mod hosts;
mod phone;
pub use phone::{PhoneMark, PhoneStatus};
mod gchat;
pub use gchat::{Answered as GChatAnswered, AskView as GChatAsk, Compose as GChatCompose, Drive as GChatDrive, FoundList as GChatFound, GChatSummary, GChatView, HeldView as GChatHeld, Msg as GChatMsg, NewSpace as GChatNewSpace, OutView as GChatOut, Person as GChatPerson, SpaceInfo as GChatSpaceInfo, StatusChange as GChatStatusChange, Taken as GChatTaken, Talk as GChatTalk, Unsent as GChatUnsent};
mod mail;
pub use mail::{AccountPatch, AttachTaken, Contact, Digest, ImapForm, MailAccountView, MailBody, MailDraft, MailFolderView, MailItem, MailList, MailPlace, MailPresetView, MailScope, MailSummary, MailView, MoveDone, MoveTarget, OutboxView, ParkFailure, SavedAll, Unsubscribed};
pub use hosts::{CodeView, HostsSummary, HostsView, RunLog, SeenStep};
pub use calendar::CalendarView;
pub use captures::{CaptureMeans, CaptureSent, CaptureTry, CaptureView, Which as CaptureWhich};
pub use clickup::{CheckChange, ClickUpCheck, ClickUpFailure, ClickUpSummary, ClickUpView, ListPlace, ListStatuses, Person, Said, Talk, TalkFrom, TaskChange, TaskChoices, TaskDetails, TaskPicked, TaskRow, TaskView};
pub use chat::{ChatBuffer, ChatInterruptReceipt, ChatOlder, ChatOpen};
pub use assistant::{AccountUses, AssistantCost, AssistantPast, AssistantView, CardEdit};
pub(crate) use restore::write_private;
mod agents;
mod codex_state;
mod codex_report;
mod codex_past;
mod codex_open;
mod codex_cards;
mod codex_accounts;
mod antigravity_state;
pub use antigravity_state::ModelsProblem;
pub(crate) mod uninstall;
pub use activity::{DaySummary, WeekMark};
mod export;
pub use export::{export_file_name, ExportPreview};
pub use day_tokens::{week_share, DayFuel, DaySpend, ProjectSpend};
pub use backup::{BackupInfo, BackupParts, ImportReport, MissingProject};
pub use board::{Card, Give, NewImage};
pub use disk::DiskState;
pub use discover::{Candidate, Discovery};
pub use resume::ResumeOffer;
pub use terminal::{conpty_bundled, TerminalBuffer, TerminalView};
pub use shells::{installed_shells, Shell, TerminalOpened, TerminalShells};
pub use layout::TerminalLayout;
pub use jobs::CommandView;
pub use projects::Folder;
pub use restore::{RestartPlan, Restored};
pub use routing::{Action, Origin};
pub use history::PastSession;
pub use reveal::Resumed;
pub use sessions::SessionsView;
pub use snapshot::Snapshot;
pub use relay::{PhoneConfig, PhoneView};
pub use signals::{plain_banner, Missed, QuietFor, QuietView, SignalKind, TEST_BANNER};
pub use radio::{radio_tools, AccountFuel, RadioCall, RadioState, RadioTool};
use jobs::{job_key, Job, JobResult};
use output::Outbox;
use peers::Tail;
use routing::Pending;
use servers::Run;
use snapshot::{LiveSession, ProjectView};
use supervise::{Supervisor, Unit};
pub use signals::agent_key;
pub use accounts::AccountLoginEnd;
pub use agents::{AgentCore, AgentDetail};

const RESTART_DELAY: Duration = Duration::from_secs(3);
const MAX_RESTARTS: u32 = 3;
const STABLE: Duration = Duration::from_secs(60);
const OUTPUT_LINES: usize = 500;
const HEARTBEAT_EVERY: u64 = 5;
const HEALTH_EVERY: u64 = 30;
const SWEEP_EVERY: u64 = 60;
/// Claude's logs, the hook's events and Git are read again in full this often, in case a
/// file-system event was missed; otherwise they are read when they change.
const POLL_EVERY: u64 = 60;
/// The listed projects' remotes are fetched this long after a start, then this often
/// (`Core::fetch_remotes`).
const FETCH_FIRST: u64 = 30;
const FETCH_EVERY: u64 = 300;

pub enum CoreEvent {
    /// The snapshot changed; read it with `Core::snapshot`.
    State,
    /// Lines of output, batched: the dev server's (`job` empty) or a custom command's.
    Output { path: String, job: Option<String>, lines: Vec<String> },
    /// The core wants a URL opened (browser or editor).
    Open(String),
    /// A system notification: Claude waits in this project.
    Notify { path: String, title: String, body: String },
    /// Play one of Pitwall's sounds (`sound.rs`), by id.
    Sound(String),
    /// Output of a project terminal; `answers`, whether its holder answers the terminal's
    /// queries (`TerminalBuffer::answers`) as it is drawn.
    Terminal { id: u64, seq: u64, data: String, answers: bool },
    /// A project terminal ended.
    TerminalExit { id: u64 },
    /// Show this terminal in the main window: a Claude session runs in it.
    RevealTerminal { path: String, id: u64 },
    /// The board changed: every card, for the main window.
    Board(Vec<Card>),
    /// The second eye's looks changed: every card's, for the main window (`second_eye/`).
    SecondEyes(EyesView),
    /// The night shift moved, or its cards did (`night.rs`): for the main window.
    Night(night::NightState),
    /// A card's pictures of before and after moved: every card's, for the main window (`captures.rs`).
    Captures(Vec<CaptureView>),
    /// The Dependencies page's reports changed; every listed project's.
    Deps(Vec<crate::deps::DepReport>),
    /// The Garage's Disk tab changed: a size came, a folder went.
    Disk(DiskState),
    /// Show this project in the main window, with its command `job`'s output when there is one:
    /// a click on a server's or a command's notification (`signals.rs`).
    RevealProject { path: String, job: Option<String> },
    /// Show this page of the main window (`deps`, `fuel`, `board`).
    RevealPage(&'static str),
    /// Open this project in Pitwall's window as Settings › Projects says for outside the window,
    /// `target` being `terminal`, `files` or `list` (`Core::open_outside`): a click on a
    /// notification, or on the popover's or the switcher's project, that has no session to bring
    /// up where it runs.
    OpenOutside { path: String, target: &'static str },
    /// Show the checkpoint's page with this project's row picked (a click on a CI run's or a
    /// review's notification, `hosts.rs`).
    RevealCheckpoint(String),
    /// Show the Fuel page on this agent's part (a fuel alert's line in the list of what was missed).
    RevealFuel(Agent),
    /// The laps changed: every job, for the main window (`laps/`).
    Laps(laps::LapsState),
    /// Posta read something new of this account (new mail, a flag changed elsewhere, its state):
    /// the main window's list is asked for again (`mail/`).
    MailChanged(String),
    /// Posta's outbox moved: every message in it, for the main window.
    MailOutbox(Vec<mail::OutboxView>),
    /// Show the Posta page, with this mail open when there is one (a click on its banner).
    RevealMail(Option<String>),
    /// Google Chat read something new (a chat, a count, a name, how it stands): the main window's
    /// list is asked for again (`gchat/`).
    GChatChanged,
    /// The messages of this chat moved, or those of every one shown (empty): asked for again.
    GChatTalk(String),
    /// The messages on their way to Google Chat, for the main window.
    GChatOutbox(Vec<gchat::OutView>),
    /// What the agents want to write in Google Chat and wait on the user with, for its cards.
    GChatAsks(Vec<gchat::AskView>),
    /// Show the Google Chat page, on this chat when there is one (a click on a message's banner).
    RevealGChat(Option<String>),
    /// Show the board with this card's ClickUp task open, or the board alone (a click on the banner
    /// of a comment on it, `clickup/news.rs`).
    RevealTask(Option<String>),
    /// Bring the canvases up, on this canvas when there is one (a click on its banner).
    RevealCanvas(Option<String>),
    /// An agent put this canvas up: it opens by itself, the keyboard and Pitwall's place among the
    /// other apps left as they are (`Settings::canvas_auto_open`).
    CanvasUp(String),
    /// Show the Turlar page with this run's dialog open, its terminal there (a click on the banner
    /// of what a lap's session waits on, `lap_waits`).
    RevealLap(String),
    /// What a chat tab's process said (`core/chat.rs`), batched: `seq` is the number of the last
    /// of `frames`, which are numbered one after another.
    Chat { id: u64, seq: u64, frames: Vec<serde_json::Value> },
    /// A chat tab's process ended, after its last frames: its exit code, why, and the end of what
    /// it wrote on stderr when that wasn't a close.
    ChatExit { id: u64, code: Option<i32>, reason: crate::chat::ChatExitReason, stderr: Option<String> },
    /// A Claude chat's CLI said what is used of the account's limits with one of its answers
    /// (`rate_limit_event`), for the Fuel page (`fuel.rs`): the account's id and what it said.
    FuelHeard { account: String, heard: crate::usage::Heard },
}

pub type Sink = Arc<dyn Fn(CoreEvent) + Send + Sync>;

/// How an issue's text is said: once more whenever the language changes (`Core::retell_issues`).
type IssueText = Arc<dyn Fn() -> String + Send + Sync>;

pub struct CoreConfig {
    pub registry_dir: PathBuf,
    /// Claude Code's projects folder (`~/.claude/projects`).
    pub claude_dir: PathBuf,
    /// Codex's home folder (`$CODEX_HOME`, else `~/.codex`; `Agent::home_in`): its sessions, its
    /// `hooks.json`, its `session_index.jsonl`. Read only while Codex is on.
    pub codex_home: PathBuf,
    /// Antigravity's CLI folder (`~/.gemini/antigravity-cli`): its transcripts. Read only while
    /// Antigravity is on.
    pub antigravity_home: PathBuf,
    pub settings_file: PathBuf,
    /// `~/.claude/settings.json`, where the Claude Code hook goes.
    pub claude_settings: PathBuf,
    /// Registry folders of older extension versions, read for windows not yet reloaded.
    pub legacy_registries: Vec<PathBuf>,
    pub title: String,
}

#[derive(Default)]
struct Inner {
    settings: Settings,
    runs: HashMap<String, Run>,
    issues: HashMap<String, Issue>,
    /// How each of `issues` is said, by path: in the language of the moment, not the one it came in.
    issue_texts: HashMap<String, IssueText>,
    /// Servers moved off a busy port since their last start by hand: once per start, so a port
    /// that stays busy can't move one on and on.
    retried: HashSet<String>,
    busy: HashSet<String>,
    /// The project a folder is being deleted from (`disk.rs`): nothing of it starts meanwhile.
    cleaning: Option<disk::Claim>,
    /// Servers and commands being stopped, by `Unit::key`: their exit is no crash.
    stopping: HashSet<String>,
    supervisor: Supervisor,
    /// Each project's package manager as its lock file tells, read once off this lock
    /// (`Core::detect_managers`) and again at each start.
    managers: HashMap<String, PackageManager>,
    output: HashMap<String, VecDeque<String>>,
    peers: Vec<WindowRecord>,
    favourites: Vec<Favourite>,
    waiting: HashMap<String, Turn>,
    working: HashSet<String>,
    /// Sessions working or waiting on you, per project.
    claude_sessions: HashMap<String, Vec<LiveSession>>,
    /// Every session of the last scan, listed projects' and the hook's others, for the
    /// Sessions page; none of the laps'.
    scanned: Vec<SessionState>,
    /// The sessions of the last scan the laps' runs hold (`Core::lap_sessions`): a layer of
    /// their own, which only the laps follow (`set_apart` in `claude_state.rs`).
    lap_scanned: Vec<SessionState>,
    /// Delta's chat and the card it put in front of the user (`assistant.rs`). In memory only.
    assistant: assistant::AssistantState,
    /// When each session's own tab was last looked at, by session id (`mark_session_seen`): its
    /// finished turn seen though a prompt elsewhere holds its project's look back. In memory only.
    looked: HashMap<String, u64>,
    git: HashMap<String, GitInfo>,
    /// Pitwall's hook in each agent, as last looked at (`agents.rs`).
    hooks: HashMap<Agent, agents::HookSeen>,
    /// The agents whose home folder was there at the last look (`agents.rs`); Claude always.
    found: HashSet<Agent>,
    /// The board isn't on disk as it is now (`board.rs`).
    board_unsaved: bool,
    claude_scanned: bool,
    /// The newest turn announced, per project; none older is announced after it.
    notified: HashMap<String, u64>,
    /// Waiting turns seen once, not announced yet: (turn time, first seen), by project and
    /// session, so that another session's newer turn takes none of them away.
    candidates: HashMap<(String, String), (u64, Instant)>,
    pending: HashMap<String, Pending>,
    /// Running custom commands, by `job_key(path, id)`.
    jobs: HashMap<String, Job>,
    job_results: HashMap<String, JobResult>,
    /// Servers another participant runs, whose mirrored output we follow; by project path.
    tails: HashMap<String, Tail>,
    /// Open project terminals, in the order they were opened.
    terminal_list: Vec<TerminalView>,
    /// The agent's session last seen under each agent's tab, by the tab's id
    /// (`remember_tab_sessions`): the one the radio's `tab_wake` starts again once its agent has
    /// ended there. In memory only, gone with the tab.
    tab_seen: HashMap<u64, (Agent, String)>,
    /// The permission request open in each Codex tab, as its holder's meta keeps it
    /// (`TabMeta::wait`, `remember_tab_sessions`). In memory only, gone with the tab.
    tab_waits: HashMap<u64, terminal::HeldWait>,
    /// How many times the program in each tab said where it stands (`program_said`): an `idle` or
    /// a `done` is shown after a moment only while nothing came after it. In memory only, gone with
    /// the tab.
    program_heard: HashMap<u64, u64>,
    /// How the panel lays each project's terminals out, by project, while not one at a time
    /// (`layout.rs`).
    terminal_layouts: HashMap<String, layout::TerminalLayout>,
    next_run: u64,
    disposed: bool,
    crash_unseen: bool,
    last_state: String,
    /// Each project's server status as last published, to hear it crash or come up.
    statuses: HashMap<String, &'static str>,
    /// Projects that appeared in the projects folder, offered under the list (`discover.rs`).
    suggestions: Vec<Candidate>,
    /// What was open at the last quit, while it waits for the user's answer (`resume.rs`).
    resume: Option<resume::Kept>,
    /// Administrator's tabs the last quit or update had open and put back by no record, until the
    /// panel has said so (`resume.rs`, `restore.rs`).
    admin_not_restored: usize,
    /// This version's notes are still to be shown (`whatsnew.rs`).
    whats_new: bool,
    /// Each team's start under way, by its number: a stop takes it out, and the start goes no
    /// further (`teams.rs`).
    team_runs: HashMap<String, u64>,
    /// What the user wasn't told while it was quiet, newest first (`signals.rs`).
    missed: Vec<Missed>,
    /// Crashes told within the last minute: the same one again is only heard.
    told: signals::Told,
    /// The long turns told of: each session's turn, by when it began.
    long_turns: HashMap<String, u64>,
    /// What the Garage's checks said last, to tell of what newly waits.
    deps_known: signals::DepsKnown,
    /// The team radio: its endpoint while it is open, and the calls of the day (`radio`).
    radio: radio::Radio,
    /// The command line: its line while it is open, and who follows an output (`cli`).
    cli: cli::Cli,
    /// How each output's last run ended, and when, by the output's key: written into it as a
    /// marker when the next run starts (`output.rs`).
    ended: HashMap<String, (u64, String)>,
    /// A start or restart Claude asked for over the radio whose run hasn't begun, by project:
    /// the marker that run is told by, written where it begins (`output.rs`: `mark_run`).
    asked_by_claude: HashMap<String, &'static str>,
    /// Commands marked "ask first" that started with their server and weren't run, by project:
    /// each one's id and who started the server (`jobs.rs`: `hold_companions`). Never written
    /// down.
    held: HashMap<String, Vec<(String, Origin)>>,
    /// A quit was held for the chequered flag's dialog and waits on its answer (`flag.rs`).
    flag_asked: bool,
    /// When the latest event of Codex's hook came, to the minute (`CodexWatch::heard`): Settings'
    /// "Last event". In memory only.
    codex_heard: Option<u64>,
    /// When the latest event of Claude's hook came, to the minute (`ClaudeWatch::heard`), and since
    /// when a turn has gone on unheard by it (`ClaudeWatch::quiet`): Settings' hook row. In memory
    /// only.
    claude_heard: Option<u64>,
    claude_quiet: Option<u64>,
    /// What the snapshot says of ClickUp (`clickup.rs`): a token is kept, ClickUp turned it down.
    clickup: clickup::ClickUpSummary,
    /// The agents besides Claude whose sessions the last scan merged (`merge_agents`): one merged
    /// for the first time since it came on only takes note of what waits (`first_scans`).
    agents_scanned: HashSet<Agent>,
    /// Each agent's CLI version as it last said it, and when (`agents.rs`: `agent_details`).
    agent_versions: HashMap<Agent, (Instant, Option<String>)>,
    /// When each Claude account's sign-in ends as Claude Code last said it, by the account's id,
    /// with the folder it was asked with and when (`accounts.rs`: `claude_login_ends`). In memory
    /// only.
    login_ends: HashMap<String, (Instant, Option<String>, crate::accounts::login_end::LoginEnd)>,
    /// When Claude Code was last asked to renew each Claude account's lapsed token, by the
    /// account's id (`accounts.rs`: `renew_claude_token`). In memory only.
    token_renewals: HashMap<String, Instant>,
    /// The calendar's meetings as last read, their links with them (`calendar.rs`). In memory only.
    meetings: Vec<crate::calendar::Meeting>,
    /// Quiet was ended by hand while these meetings were under way (their ids): each stays loud
    /// until it ends, and a meeting that begins meanwhile is quiet (`calendar.rs`). In memory only.
    meeting_off: Vec<String>,
    /// Today's and tomorrow's events as Delta reads them (`calendar::DayEvent`: no link, location
    /// or notes), and when they were read: held only while Delta, its calendar switch and the
    /// calendar are on, none otherwise (`calendar.rs`). In memory only.
    day_events: Option<(u64, Vec<crate::calendar::DayEvent>)>,
    /// What Bitbucket and GitHub said of each listed project, by its path (`hosts.rs`). In memory
    /// only.
    code: HashMap<String, hosts::CodeRead>,
    /// Bitbucket's token is kept (`hosts.rs`): the snapshot's part of it.
    bitbucket_token: bool,
    /// A full round of the checkpoint's reads ended since the start, or since a host was turned
    /// on (`hosts.rs`): until then the snapshot says it is reading.
    hosts_read: bool,
    /// What the snapshot says of Posta (`mail/`): counts and the accounts' states. Memory only.
    mail: mail::MailSummary,
    /// What the snapshot says of Google Chat (`gchat/`): counts and how it stands. Memory only.
    gchat: gchat::GChatSummary,
    /// The tabs a phone watches or writes in (`phone/`), for the window's marks. Memory only.
    phone_marks: Vec<phone::PhoneMark>,
    /// The canvases the agents put up and what became of their answers (`canvas.rs`).
    canvases: canvas::Canvases,
    /// Tabs and chats can outlive Pitwall on this computer (`Core::try_holders`).
    sessions_apart: bool,
    /// The sessions their usage limit cut, and those told to go on (`continues.rs`).
    continues: continues::Continues,
    /// How long each project's changes and commits have waited, as `flag_refresh` last read it.
    git_ages: HashMap<String, crate::git::Ages>,
}

pub struct Core {
    pub registry: Registry,
    cfg: CoreConfig,
    inner: Mutex<Inner>,
    /// Project terminals' processes; apart from `inner` so typing never waits on it.
    terminals: Mutex<HashMap<u64, terminal::Session>>,
    /// The chat tabs (`chat.rs`), by terminal id; never taken while one of them is held
    /// (`ChatTab::shared`), which may be taken while this is.
    chat_tabs: Mutex<HashMap<u64, Arc<chat::ChatTab>>>,
    /// The panel's tabs the window draws now (`set_tabs_shown`); a leaf, held for a look only.
    shown: Arc<terminal::Shown>,
    /// The tabs whose agent's session rests (`rest.rs`), read where the running sessions are. A
    /// rest's start looks at the phones' connections under it, and a phone's keys are written under
    /// it (`terminals`, `inner`): never taken while one of those is held.
    rests: Arc<Mutex<HashMap<u64, rest::Rest>>>,
    /// The first jobs typed into their tabs (`first_job.rs`), by tab. One is written into its tab
    /// under it (`terminals`, `inner`), so that no key of the user's comes between: never taken
    /// while one of those is held.
    first_jobs: Mutex<HashMap<u64, first_job::FirstJob>>,
    /// First jobs are typed, not given on the command line: Windows, and the tests of it.
    first_typed: AtomicBool,
    /// What the day's timeline has written down last.
    activity: Mutex<activity::Recorder>,
    /// The day's Claude tokens as last looked at, and what of them was written down.
    /// The day's tokens of each agent (`day_tokens.rs`).
    day_tokens: HashMap<Agent, Mutex<day_tokens::DayTokens>>,
    /// What the Sessions page keeps between two requests.
    sessions: Mutex<sessions::SessionsCache>,
    reservations: Mutex<Reservations>,
    claude: Mutex<ClaudeWatch>,
    /// Codex's sessions (`codex.rs`). Locked after `claude` and before `inner`, never the other
    /// way: `claude` → `codex` → `inner`.
    codex: Mutex<CodexWatch>,
    /// Antigravity's conversations (`antigravity.rs`): locked after `codex` and before `inner`.
    antigravity: Mutex<crate::antigravity::AntigravityWatch>,
    hook: ClaudeHook,
    /// File-system events for Claude's logs, the hook's events and Git; started by the first
    /// poll.
    watch: Mutex<Option<watch::Watch>>,
    git_busy: AtomicBool,
    /// A round of `fetch_remotes` goes.
    fetch_busy: AtomicBool,
    /// The calendars are being read (`calendar.rs`).
    /// Answers to the canvases are being tried again (`canvas.rs`).
    canvas_busy: AtomicBool,
    /// The cut sessions are being looked at (`continues.rs`).
    continues_busy: AtomicBool,
    calendar_busy: AtomicBool,
    /// Held while the pids file is built and written, so it is never stale or torn.
    pids_lock: Mutex<()>,
    /// Our servers as our registry record last said; held while it is written (`peers.rs`).
    published: Mutex<Vec<crate::registry::ProjectState>>,
    /// The sessions `apart-sessions.json` last named, none before it was written in this run; held
    /// while it is written (`peers.rs`).
    published_apart: Mutex<Option<Vec<String>>>,
    outbox: Arc<Mutex<Outbox>>,
    /// Projects whose Git state is to be read again.
    git_queue: Mutex<HashSet<String>>,
    /// The board's cards (`board.rs`); never held together with `inner`.
    board: Mutex<board::Board>,
    /// The second eye's looks and what they found (`second_eye/`).
    eyes: second_eye::Eyes,
    /// Held while the board follows its sessions, one pass at a time.
    board_follow: Mutex<()>,
    /// The night shift (`night.rs`), and one look at it at a time; never held with `inner` or
    /// `board`.
    night: Mutex<night::Night>,
    night_looking: Mutex<()>,
    night_busy: AtomicBool,
    /// What the cards took of their agents (`card_costs.rs`); a leaf.
    card_costs: Mutex<card_costs::CardCosts>,
    /// Held while Delta's chat is opened (`assistant_open`), so two messages never open two.
    assistant_opening: Mutex<()>,
    /// Held while Delta's record is read, checked and written (`assistant_note`, `assistant_clear`).
    assistant_writing: Mutex<()>,
    /// The laps (`laps/`); never held together with `inner` or `board`.
    laps: Mutex<laps::Laps>,
    /// What the laps' events' sources tell (`laps/events.rs`); nothing is locked under it.
    lap_door: Mutex<laps::events::Door>,
    /// The Dependencies page's checks.
    deps: dependencies::Dependencies,
    /// The Disk tab's sizes, and the clean-up under way (`disk.rs`).
    disk: disk::Disk,
    /// Held while the settings are taken and written, so the file never ends up older than
    /// what the core holds (`save_settings`).
    settings_lock: Mutex<()>,
    /// The projects folder is being looked through (`discover.rs`).
    discover_busy: AtomicBool,
    sink: Sink,
    /// The phone's channel (`relay.rs`); never held together with `inner`.
    phone: relay::Phone,
    /// What went to the phone once a Linux desktop had told where the user is (`relay_told`).
    #[cfg(target_os = "linux")]
    phone_told: Arc<Mutex<Vec<Missed>>>,
    /// The phone app's door (`phone/`): its key, the paired phones, the connections; never
    /// held together with `inner`.
    door: phone::Door,
    /// ClickUp (`clickup.rs`): its token and the writes waiting; never held together with `inner`
    /// or the board.
    clickup: clickup::ClickUp,
    /// Bitbucket's token and both hosts' reading (`hosts.rs`); never held together with `inner`.
    hosts: hosts::Hosts,
    /// Pitwall's hook in Codex's own home (`codex_hooks.rs`), made at its first use.
    codex_hook: std::sync::OnceLock<crate::codex_hooks::CodexHook>,
    /// The terminals' holders (`hold.rs`).
    holds: hold::Holds,
    /// Posta (`mail/`): its watchers, what is read, the outbox and the bonds; never held together
    /// with `inner`.
    mail: mail::Mail,
    /// Google Chat (`gchat/`): what is read, the messages on their way, what the agents ask to
    /// write; never held together with `inner`.
    gchat: gchat::GChat,
    /// The pictures of before and after a card's work (`captures.rs`).
    captures: captures::Captures,
}

fn folder_name(path: &str) -> String {
    Path::new(path).file_name().and_then(|n| n.to_str()).unwrap_or(path).to_string()
}

impl Core {
    pub fn new(cfg: CoreConfig, sink: Sink) -> Arc<Self> {
        let registry = Registry::new(cfg.registry_dir.clone(), &cfg.title).with_legacy(cfg.legacy_registries.clone());
        let legacy_seen = cfg.legacy_registries.iter().map(|dir| dir.join("claude-seen.json")).collect();
        let claude = ClaudeWatch::new(cfg.claude_dir.clone(), &cfg.registry_dir).with_legacy_seen(legacy_seen);
        let codex = CodexWatch::new(cfg.codex_home.clone(), &cfg.registry_dir);
        let antigravity = crate::antigravity::AntigravityWatch::new(cfg.antigravity_home.clone(), &cfg.registry_dir);
        let found = agents::look(&cfg);
        let hook = ClaudeHook::new(cfg.claude_settings.clone(), &cfg.registry_dir);
        let favourites = registry.read_favourites();
        // A first start has seen this version's notes: they are for those who update to it.
        // No settings file alone makes no first start: an install whose settings were never
        // changed has none, but it has its day records beside where the file would be.
        let ran_before = cfg.settings_file.parent().is_some_and(|dir| fs::read_dir(dir.join("activity")).is_ok_and(|mut days| days.next().is_some()));
        let first_start = !cfg.settings_file.exists() && !ran_before;
        let mut settings = Settings::load(&cfg.settings_file);
        // Every start puts the terminal panel along the window's bottom: a card or a window of its
        // own lasts until the quit (the user's word, 14 Nov). Where the card and the window were
        // left is kept for the next time the panel goes there.
        settings.terminal_place.mode = "dock".into();
        settings.terminal_place.back = "dock".into();
        if first_start && settings.seen_version.is_none() {
            settings.seen_version = Some(crate::whatsnew::CURRENT.to_string());
        }
        // Pitwall's own list of added projects: made once from what the settings knew of
        // projects, and every favourite in it (`projects.rs`).
        let first_list = settings.added.is_none();
        if first_list {
            settings.added = Some(settings.known_projects());
        }
        let listed = projects::keep_favourites(&mut settings, &favourites) || first_list;
        if first_start || listed {
            // Written at once: the next start is no first one and finds the list made, whatever
            // was changed meanwhile.
            settings.save(&cfg.settings_file);
        }
        let whats_new = crate::whatsnew::is_pending(settings.seen_version.as_deref());
        // Claude off (Settings › Agents): its settings file isn't opened, nor anything else of it.
        let claude_off = !settings.agents.is_on(Agent::Claude, true);
        let hook_status = if claude_off { Default::default() } else { hook.status() };
        i18n::set(i18n::resolve(&settings.language));
        let peers = registry.read_peers();
        // Beside the settings, on this Mac only.
        let board = board::Board::load(cfg.settings_file.with_file_name("board.json"), now_ms());
        // What the empty panel's box gave an agent a day ago or more goes (`prompt_images`).
        prompt_images::sweep(&cfg.settings_file.with_file_name(prompt_images::DIR), std::time::SystemTime::now());
        // The sounds the user added, played from where they are kept (`custom_sounds.rs`).
        crate::sound::set_custom_dir(cfg.settings_file.with_file_name(custom_sounds::DIR));
        let laps = laps::Laps::load(&cfg.settings_file, now_ms());
        let night = Mutex::new(night::Night::load(&cfg.settings_file));
        let card_costs = Mutex::new(card_costs::CardCosts::load(&cfg.settings_file));
        let clickup = clickup::ClickUp::load(&cfg.settings_file);
        let clickup_summary = clickup.summary();
        let hosts = hosts::Hosts::load(&cfg.settings_file);
        let bitbucket_token = hosts.summary();
        let holds = hold::Holds::new(cfg.settings_file.parent().unwrap_or(Path::new(".")));
        let mail = mail::Mail::load(&cfg.settings_file);
        let captures = captures::Captures::load(&cfg.settings_file);
        let canvases = canvas::Canvases::load(&cfg.settings_file, now_ms());
        let continues = continues::Continues::load(&cfg.settings_file, now_ms());
        let eyes = second_eye::Eyes::load(&cfg.settings_file, &board.cards);
        let cfg_dir = cfg.settings_file.parent().unwrap_or(Path::new(".")).to_path_buf();
        // Every event goes past the phone app's door first, whichever clone of the sink sends it
        // (a chat's reader and the outputs' flush hold their own).
        let door = phone::Door::new(cfg_dir);
        let sink = door.tapping(sink);

        Arc::new(Self {
            registry,
            cfg,
            inner: Mutex::new(Inner {
                sessions_apart: cfg!(unix),
                settings,
                favourites,
                peers,
                hooks: HashMap::from([(Agent::Claude, agents::HookSeen::of_claude(hook_status.installed, hook_status.outdated))]),
                board_unsaved: board.read_only(),
                clickup: clickup_summary,
                canvases,
                continues,
                git_ages: HashMap::new(),
                bitbucket_token,
                whats_new,
                found,
                ..Inner::default()
            }),
            terminals: Mutex::new(HashMap::new()),
            chat_tabs: Mutex::new(HashMap::new()),
            shown: Arc::default(),
            holds,
            rests: Arc::default(),
            first_jobs: Mutex::new(HashMap::new()),
            first_typed: AtomicBool::new(cfg!(windows)),
            activity: Mutex::new(activity::Recorder::default()),
            day_tokens: Agent::ALL.map(|agent| (agent, Mutex::default())).into(),
            sessions: Mutex::new(sessions::SessionsCache::new(claude_off)),
            reservations: Mutex::new(Reservations::default()),
            claude: Mutex::new(claude),
            codex: Mutex::new(codex),
            antigravity: Mutex::new(antigravity),
            hook,
            watch: Mutex::new(None),
            git_busy: AtomicBool::new(false),
            fetch_busy: AtomicBool::new(false),
            calendar_busy: AtomicBool::new(false),
            canvas_busy: AtomicBool::new(false),
            continues_busy: AtomicBool::new(false),
            pids_lock: Mutex::new(()),
            published: Mutex::new(Vec::new()),
            published_apart: Mutex::new(None),
            outbox: Arc::new(Mutex::new(Outbox::default())),
            git_queue: Mutex::new(HashSet::new()),
            board: Mutex::new(board),
            eyes,
            laps: Mutex::new(laps),
            lap_door: Mutex::default(),
            board_follow: Mutex::new(()),
            night,
            night_looking: Mutex::new(()),
            night_busy: AtomicBool::new(false),
            card_costs,
            assistant_opening: Mutex::new(()),
            assistant_writing: Mutex::new(()),
            deps: dependencies::Dependencies::default(),
            disk: disk::Disk::default(),
            settings_lock: Mutex::new(()),
            discover_busy: AtomicBool::new(false),
            sink,
            phone: relay::Phone::default(),
            #[cfg(target_os = "linux")]
            phone_told: Arc::default(),
            door,
            clickup,
            hosts,
            codex_hook: std::sync::OnceLock::new(),
            mail,
            gchat: gchat::GChat::default(),
            captures,
        })
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn emit(&self, event: CoreEvent) {
        (self.sink)(event);
    }

    /// Quit: every server goes, nothing is left behind but the terminal tabs whose holders run on
    /// (`hold.rs`): kept when this quit keeps them (`Core::leaving`: an update's restart, a switch
    /// to another Pitwall, "Ajanlar çalışsın, kapat", Settings' "Sürsün"), else ended with the rest.
    pub fn dispose(&self) {
        // A message that waits in Posta's outbox goes into its Drafts, never sent (10 s at most).
        self.mail_quit();
        self.mail_bonds_flush();
        // A message on its way to Google Chat gets a moment to go.
        self.gchat_quit();
        let leave = self.leaving();
        self.flush_day_tokens();
        self.record_app("stop");
        self.board_quit();
        self.night_quit();
        // What a lap runs is let go of here, its records cut, before the processes go.
        self.laps_quit();
        // The chats end their turns and write their transcripts, a moment at most.
        self.quit_chats();

        let mut pids: Vec<u32> = {
            let mut inner = self.lock();
            inner.disposed = true;
            let lingering: Vec<u32> = inner.supervisor.lingering_groups().into_iter().map(|(pgid, _)| pgid).collect();
            inner.runs.values().map(|run| run.pid).chain(inner.jobs.values().map(|job| job.pid())).chain(lingering).collect()
        };
        pids.extend(self.eyes_quit());
        pids.extend(self.terminal_pids());
        pids.extend(self.chat_groups().into_iter().map(|entry| entry.pid));
        pids.sort_unstable();
        pids.dedup();
        // The tabs' jobs go with their shells, or run on with them in their holders. On Windows a
        // tab's whole tree is in a job of its holder's, which ending the shell ends.
        self.let_go_terminals(leave);

        if !pids.is_empty() {
            process::stop_groups(&pids, Duration::from_millis(600), Duration::ZERO);
        }

        // A pids file written meanwhile is done by now, and none comes after (`record_pids`).
        let _writing = self.pids_lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        self.registry.dispose();
    }

    /* ---------- the loop ---------- */

    /// One pass of the background loop; `tick` counts seconds.
    pub fn tick(self: &Arc<Self>, tick: u64) {
        // A group of ours that is gone is let go of at once, its number off the pids file: the
        // system may hand that number out again.
        let pruned = self.lock().supervisor.prune_lingering();
        if pruned {
            self.record_pids();
        }

        #[cfg(target_os = "linux")]
        self.relayed();

        for command in self.registry.drain_commands() {
            self.handle_command(command);
        }

        self.publish_changed();
        self.follow_peer_output();

        // The other participants' state is read every second, not only with the heartbeat: a
        // server started or stopped in a VS Code window shows here as soon as it does there.
        if !tick.is_multiple_of(HEARTBEAT_EVERY) {
            let peers = self.registry.read_peers();
            self.lock().peers = peers;
            self.notify();
        }

        if tick.is_multiple_of(POLL_EVERY) {
            self.poll_files();
            self.look_for_projects();
        }

        if tick == FETCH_FIRST || (tick > 0 && tick.is_multiple_of(FETCH_EVERY)) {
            self.fetch_remotes();
        }

        if tick.is_multiple_of(HEARTBEAT_EVERY) {
            self.heartbeat();
        } else if self.claude_due() {
            self.refresh_claude();
        }

        if tick.is_multiple_of(SWEEP_EVERY) {
            self.registry.sweep();
            // Not only at start: a participant that died moments before we started still looked
            // alive then, and its servers would be left running.
            self.reap_orphans();
        }

        if tick > 0 && tick.is_multiple_of(HEALTH_EVERY) {
            self.check_health();
        }

        self.deps_tick(tick);

        // A board card told to wait for its moment is given when it comes (`board.rs`).
        self.board_due();
        // The night shift gives its cards between its hours (`night.rs`).
        self.night_tick(tick);
        // The pages of a card whose work is over are taken again, off this thread (`captures.rs`).
        self.captures_tick();
        // The ClickUp statuses of the cards that moved are written, off this thread (`clickup.rs`).
        self.clickup_tick();
        // New comments on its tasks, when the user wants to hear of them, off this thread.
        self.clickup_news_tick(tick);
        // The calendar's meetings are read again, off this thread (`calendar.rs`).
        self.calendar_tick(tick);
        // Bitbucket's and GitHub's runs, pull requests and reviews are read, off this thread (`hosts.rs`).
        self.hosts_tick(tick);
        // Posta: its watchers as the settings say, the outbox's due mail, the bonds (`mail/`).
        self.mail_tick(tick);
        // Google Chat: the chats read again, what agents asked and no one answered let go (`gchat/`).
        self.gchat_tick(tick);
        // An answer held for its session is tried again, off this thread (`canvas.rs`).
        self.canvas_tick(tick);
        // A session its limit cut goes on once it refilled, when it was told to (`continues.rs`).
        self.continues_tick(tick);
        // A card that reached review is read by another agent where that was asked for (`second_eye/`).
        self.eyes_tick(tick);

        // A lap whose moment came runs (`laps/`), and the laps' tabs no one needs close.
        self.laps_due();
        // Delta's morning brief, once a day at its time (`assistant.rs`).
        self.assistant_brief_due();
        if tick.is_multiple_of(5) {
            self.lap_sweep_tabs();
        }

        // The idle sessions of the panel's tabs rest while they hold more than the bound, and
        // wake when typed into (`rest.rs`).
        self.rest_tick(tick);
    }
}

#[cfg(test)]
mod tests;
