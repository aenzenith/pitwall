//! The team radio, the app's end: a Claude Code session working in a listed project asks Pitwall
//! instead of guessing (is the server up, where, what does it print) and does a few things
//! through it (the server, a saved command, the board). Claude Code reaches it as an MCP server,
//! the app's own binary run as `--mcp` (`mcp.rs`), which passes each call on to here.
//!
//! The gates, in the order a call meets them:
//! - the endpoint: a port on 127.0.0.1 that is there only while the radio is on, and says
//!   nothing to a caller that doesn't show the key from the endpoint's file, which only the user
//!   can read (`~/.pitwall/radio.json`); until it has shown it, it is a stranger with a second's
//!   time and no caller's place (`Stranger`);
//! - the radio's own switch, read again for every call;
//! - the folder: a call acts on the listed project that holds the folder it comes from (the
//!   longest match) and on no other. No tool takes a project or a path, and from any other
//!   folder every tool is refused;
//! - the tool's switch in Settings (`run_command` starts off).
//!
//! Whose call it is comes from the caller's parent pid, through Claude Code's running sessions
//! (`sessions.rs`: its allowed fields only). Codex has a radio of its own beside Claude's
//! (Settings › Agents › Codex), on the same endpoint: a call whose server Codex started is
//! Codex's and acts on the project of the folder it comes from, as Claude's does (Codex starts
//! the server in its session's folder, its shared server too); it is tied to its session through
//! the hook's pid (`codex_running`) when that tells exactly one, and noted nowhere when it
//! doesn't. Today's calls are kept per session, in memory, for that session's details: the
//! tool, the time and what came of it, never what an argument said but a new card's title.

use std::io::BufReader;
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;
use crate::mcp::{self, receive, same_secret, send, Call, Endpoint, Hello, Reply, Timed, Welcome, TOOLS};

mod board_tools;
mod canvas_tools;
mod clickup_tools;
mod gchat_tools;
mod lap_tools;
mod pilot_tools;
mod tab_tools;
pub(super) mod register;
mod team_tools;
pub use team_tools::AccountFuel;
pub(in crate::core) use team_tools::state_of;
pub(in crate::core) use tab_tools::TabNow;
mod tools;

// The command line (`cli`) tells a saved command and an output's current run the same way.
pub(in crate::core) use tools::{last_lines, saved};
// An agent's version for Settings › Agents is asked of its CLI as the radio's questions are.
pub(in crate::core) use register::cli_version;

use register::Listed;

/// Callers answered at once, each having shown the key; one more is closed unanswered.
const CALLERS_MAX: usize = 16;
/// Those who haven't shown the key yet, at once, on either line (this one and the command
/// line's, `cli`): a newcomer takes the place of the oldest.
const STRANGERS_MAX: usize = 8;
/// A caller shows its key within this long,
pub(in crate::core) const HELLO_LIMIT: Duration = Duration::from_secs(1);
/// and, having shown it, says what it wants within this long: all of it, so one that says a byte
/// now and then keeps no line.
const SAY_LIMIT: Duration = Duration::from_secs(5);
/// What Claude Code said of the radio is good for this long: Settings asks each time the section
/// comes into view.
const ASKED_FOR: Duration = Duration::from_secs(30);
/// Calls kept per session, and sessions they are kept for.
const CALLS_KEPT: usize = 50;
const SESSIONS_KEPT: usize = 64;

/// Held while the endpoint's file is written or taken away, so it never tells of an endpoint
/// that has closed meanwhile.
static FILE: Mutex<()> = Mutex::new(());

/// The endpoint while it is open.
struct Listening {
    port: u16,
    /// What a caller shows, and what it is shown back (`mcp.rs`).
    key: String,
    answer: String,
    /// Set to close it: the listener takes no caller after.
    closed: Arc<AtomicBool>,
}

#[derive(Default)]
pub(super) struct Radio {
    listening: Option<Listening>,
    /// The calls of each session, the oldest first.
    calls: HashMap<String, VecDeque<RadioCall>>,
    /// How many calls were noted: when it moves, the window asks for a session's calls again.
    pub(super) noted: u64,
    /// What each agent's CLI last said of its radio, and when. Held while that CLI is asked or
    /// told: one of those at a time.
    asked: HashMap<Agent, AskedRadio>,
    /// What the team's tools keep: where each caller last read an output, and how the fuel
    /// readings are asked for (`team_tools.rs`).
    pub(super) team: team_tools::Team,
    /// When each session last opened tabs over the radio, the latest few (`tab_tools.rs`): its
    /// bound on tabs a minute. In memory only.
    pub(super) opens: HashMap<String, VecDeque<Instant>>,
}

/// What an agent's CLI last said of its radio, and when.
type AskedRadio = Arc<Mutex<Option<(Instant, RadioState)>>>;

/// Who calls: the folder Claude Code started its server in, and Claude Code's own pid.
pub(super) struct Caller {
    pub(super) cwd: String,
    pub(super) ppid: u32,
}

/// One call, for its session's details.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RadioCall {
    pub at: u64,
    pub tool: &'static str,
    pub result: CallResult,
}

/// What came of a call, as the list shows it. Of what Claude wrote, only a new card's title.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum CallResult {
    /// The server as it was answered: `running` | `stopped` | `crashed` | `busy`, and the line
    /// the app shows for it.
    Status { status: &'static str, port: Option<u16>, issue: Option<String> },
    /// Lines of output read.
    Lines { count: usize },
    /// A card added to the board; its id for Delta's undo (`assistant/undo.rs`), not listed.
    Card {
        title: String,
        #[serde(skip)]
        id: String,
    },
    /// A note on the session's card, which went to review.
    Noted,
    /// Pages of the project taken before the session's card changes them: how many.
    Pages { count: usize },
    /// A saved command run, by the name the user gave it.
    Ran { name: String },
    // [seam A board results]
    /// The board read: how many cards were listed, or the one card read, by its title.
    Listed { count: usize, title: Option<String> },
    /// A card's title or note changed, by its title as it is now.
    Edited { title: String },
    /// A card moved within "Up next", between it and "Done", or from review to "Done", into
    /// `column`.
    Moved { title: String, column: super::board::Column },
    /// Several cards moved at once into `column`: how many.
    MovedCards { count: usize, column: super::board::Column },
    /// A card the radio added, deleted.
    Deleted { title: String },
    /// A card the session took for itself, now with its `agent`.
    Taken { title: String, agent: Agent },
    // [seam B lap results]
    /// The project's laps listed: how many.
    LapList { count: usize },
    /// One of its laps read whole, by its name.
    LapRead { name: String },
    /// A lap added, by its name; `held` while its script waits, paused, for the user.
    LapAdded { name: String, held: bool },
    /// A lap changed, by its name; `held` as `LapAdded`'s.
    LapEdited { name: String, held: bool },
    /// A lap paused, or resumed (`paused` false), by its name.
    LapPaused { name: String, paused: bool },
    /// A lap deleted with its runs, by its name.
    LapDeleted { name: String },
    // [seam C server and team results]
    /// A saved command stopped, by its name; `running` false when it wasn't running.
    Stopped { name: String, running: bool },
    /// The sessions `team_status` listed.
    Team { count: usize },
    /// The shares used `fuel_status` answered, in whole percents: the 5-hour session's and the
    /// week's, none where there was no reading of it.
    Fuel { session: Option<u32>, week: Option<u32> },
    /// Delta's look over every project (`projects`, `attention`, `checkpoint_status`): how many
    /// lines it answered; for a project's Git (`git_log`), how many commits.
    Pilot { count: usize },
    /// Delta's card put in front of the user: how many acts it holds.
    Proposed { count: usize },
    /// A page or a project brought up for Delta.
    Shown,
    /// Quiet turned on or off for Delta.
    Quiet { on: bool },
    /// A line added to Delta's own instructions (`remember`).
    Remembered,
    // [seam D tab results]
    /// The tabs `tab_list` listed: how many.
    Tabs { count: usize },
    /// A tab opened, by its name; its id for what Delta follows (`assistant/watch.rs`), not listed.
    TabOpened {
        name: String,
        #[serde(skip)]
        id: u64,
    },
    /// Tabs closed, or sent a message: how many of those asked.
    TabsClosed { count: usize },
    TabsSent { count: usize },
    /// A tab's session started again, its last answer read, or the tab renamed: by its name.
    TabWoken { name: String },
    /// Tabs waited for (`tab_wait`): by the first one's name.
    TabWaited { name: String },
    TabRead { name: String },
    TabRenamed { name: String },
    /// A tab pinned, or unpinned (`pinned` false), by its name.
    TabPinned { name: String, pinned: bool },
    /// A chat kept awake, or let sleep again (`awake` false), by its name.
    TabAwake { name: String, awake: bool },
    /// A canvas put up for the user, by its title; the answers read, how many.
    CanvasShown { title: String },
    CanvasAnswers { count: usize },
    /// The project's Google Chat chats listed: how many.
    ChatList { count: usize },
    /// Messages read of one of them, by its name (empty for a search over all of them).
    ChatRead { count: usize, name: String },
    /// A message or a reaction sent to it, or put up for the user's yes, by its name.
    ChatSent { name: String },
    ChatAsked { name: String },
    Refused,
}

/// The radio as Claude Code has it: what Settings waits for. The tools are no part of it
/// (`radio_tools`), and each one's switch is the settings' own.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RadioState {
    /// `on` | `off`
    pub status: &'static str,
    /// Claude Code's CLI wasn't found: Pitwall can't be added to it or taken out.
    pub missing: bool,
    /// Claude Code sessions with a line to Pitwall right now.
    pub sessions: usize,
}

/// One tool, for its row in Settings.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RadioTool {
    pub name: &'static str,
    /// It changes something; the others only read.
    pub acts: bool,
}

impl RadioState {
    fn off(missing: bool) -> Self {
        Self { status: "off", missing, sessions: 0 }
    }

    /// `agent`'s radio on: its own sessions' lines only.
    fn on(agent: Agent, missing: bool) -> Self {
        Self { status: "on", missing, sessions: register::lines_of(agent) }
    }
}

/// The endpoint is wanted while an agent's radio is on, each only while its agent is, and while
/// Delta is on: its line goes through it (`mcp::PILOT_FLAG`).
fn wanted(inner: &Inner) -> bool {
    Agent::ALL.into_iter().any(|agent| answers(inner, agent)) || inner.settings.assistant.on
}

/// Whether `agent`'s radio answers: its switch on, and the agent on.
fn answers(inner: &Inner, agent: Agent) -> bool {
    agent.module().radio(&inner.settings) && super::agents::agent_on(inner, agent)
}

/// The tools there are (`mcp::TOOLS`), for their rows in Settings. Nothing is asked for it: the
/// rows stand before Claude Code's CLI has said how the radio stands (`Core::radio_state`).
pub fn radio_tools() -> Vec<RadioTool> {
    TOOLS.iter().filter(|tool| mcp::offered(tool.name)).map(|tool| RadioTool { name: tool.name, acts: tool.acts }).collect()
}

/// One caller being answered; counted while it is.
struct Line(Arc<AtomicUsize>);

impl Drop for Line {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Those who came and haven't shown the key yet: each one's number and a hold on its line, the
/// oldest first.
pub(in crate::core) type Strangers = Mutex<VecDeque<(u64, TcpStream)>>;

/// One of them, until it has said its hello or is gone.
pub(in crate::core) struct Stranger {
    number: u64,
    among: Arc<Strangers>,
}

impl Stranger {
    /// Takes a place among the strangers for whoever is on `stream`. They have few places: the
    /// one who waited longest without a word is hung up on for a newcomer, so that those who
    /// say nothing keep nobody out.
    pub(in crate::core) fn come(among: &Arc<Strangers>, number: u64, stream: &TcpStream) -> std::io::Result<Self> {
        let hold = stream.try_clone()?;
        let mut waiting = among.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if waiting.len() >= STRANGERS_MAX {
            if let Some((_, oldest)) = waiting.pop_front() {
                let _ = oldest.shutdown(Shutdown::Both);
            }
        }
        waiting.push_back((number, hold));
        Ok(Self { number, among: Arc::clone(among) })
    }
}

impl Drop for Stranger {
    fn drop(&mut self) {
        self.among.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).retain(|(number, _)| *number != self.number);
    }
}

#[cfg(unix)]
fn system_random(bytes: &mut [u8]) -> bool {
    fs::File::open("/dev/urandom").and_then(|mut source| source.read_exact(bytes)).is_ok()
}

#[cfg(not(unix))]
fn system_random(_bytes: &mut [u8]) -> bool {
    false
}

/// Fills `bytes` with what nobody can guess: from the system's generator, and where that is no
/// file, from the keys std draws from it for its hashers. The phone's topic is made of it too
/// (`relay.rs`).
pub(in crate::core) fn random(bytes: &mut [u8]) {
    use std::hash::BuildHasher;

    if !system_random(bytes) {
        for (at, part) in bytes.chunks_mut(8).enumerate() {
            let drawn = std::collections::hash_map::RandomState::new().hash_one((at, std::process::id(), now_ms())).to_le_bytes();
            part.copy_from_slice(&drawn[..part.len()]);
        }
    }
}

/// A secret nobody can guess, as 32 hex digits. The command line's line has its own two (`cli`).
pub(in crate::core) fn secret() -> String {
    let mut bytes = [0u8; 16];
    random(&mut bytes);
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

impl Core {
    fn radio_file(&self) -> PathBuf {
        mcp::endpoint_file(&self.cfg.registry_dir)
    }

    /// At start: the endpoint opens when the radio is on (Claude's or Codex's). Off, a file a
    /// run before left goes.
    pub fn radio_start(self: &Arc<Self>) {
        if wanted(&self.lock()) {
            if let Err(error) = self.radio_open() {
                eprintln!("[pitwall] {error}");
            }
        } else {
            let _ = fs::remove_file(self.radio_file());
        }
    }

    /// An agent was turned on or off, or found or gone: the endpoint opens or closes as it is now
    /// wanted. One this run didn't open is left alone.
    pub(super) fn radio_follow(self: &Arc<Self>) {
        if wanted(&self.lock()) {
            if let Err(error) = self.radio_open() {
                eprintln!("[pitwall] {error}");
            }
        } else if self.lock().radio.listening.is_some() {
            self.radio_close();
        }
    }

    /// Opens the endpoint: a port of its own, reachable from this machine only, new secrets, and
    /// the file that tells them. Open already, it stays as it is.
    fn radio_open(self: &Arc<Self>) -> Result<(), String> {
        let failed = |error: std::io::Error| t!("core.radio.noEndpoint", error = error);
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(failed)?;
        let port = listener.local_addr().map_err(failed)?.port();
        let closed = Arc::new(AtomicBool::new(false));
        let listening = Listening { port, key: secret(), answer: secret(), closed: Arc::clone(&closed) };
        {
            let mut inner = self.lock();
            if inner.radio.listening.is_some() {
                return Ok(());
            }
            inner.radio.listening = Some(listening);
        }
        if let Err(error) = self.radio_publish() {
            self.lock().radio.listening = None;
            return Err(failed(error));
        }

        // The listener only hands callers on: each is answered on a thread of its own, so a call
        // that waits (a server on its way up) holds nobody else up.
        let core = Arc::downgrade(self);
        let callers = Arc::new(AtomicUsize::new(0));
        let strangers = Arc::new(Strangers::default());
        thread::spawn(move || {
            let mut came: u64 = 0;
            for stream in listener.incoming() {
                if closed.load(Ordering::SeqCst) {
                    break;
                }
                let Some(core) = core.upgrade() else {
                    break;
                };
                let Ok(stream) = stream else {
                    thread::sleep(Duration::from_millis(100));
                    continue;
                };

                // A stranger until it shows the key: it has a place among the callers only then.
                came += 1;
                let Ok(stranger) = Stranger::come(&strangers, came, &stream) else {
                    continue;
                };
                let callers = Arc::clone(&callers);
                thread::spawn(move || {
                    let _ = core.radio_answer(stream, stranger, &callers);
                });
            }
        });
        Ok(())
    }

    /// Writes the endpoint's file as things are now: where the app listens, and the tools that
    /// are on. For the user alone, and whole: the other end never reads half of it.
    pub(super) fn radio_publish(&self) -> std::io::Result<()> {
        let _file = FILE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let endpoint = {
            let inner = self.lock();
            let Some(listening) = &inner.radio.listening else {
                return Ok(());
            };
            // `page_shots` is told of only while some project compares its pages.
            let pages = inner.settings.projects.values().any(|project| project.capture.as_ref().is_some_and(|capture| capture.on));
            // Google Chat's of only while it is on with someone signed in.
            let gchat = &inner.settings.integrations.gchat;
            let chats = gchat.on && gchat.account.is_some();
            let offered = |name: &str| (pages || name != "page_shots") && (chats || !name.starts_with("gchat_"));
            let tools = TOOLS.iter().filter(|tool| inner.settings.radio.allows(tool.name) && offered(tool.name)).map(|tool| tool.name.to_string()).collect();
            Endpoint { v: mcp::ENDPOINT_VERSION, port: listening.port, key: listening.key.clone(), answer: listening.answer.clone(), tools }
        };

        super::restore::write_private(&self.radio_file(), &serde_json::to_string(&endpoint)?)
    }

    /// Closes the endpoint: nobody listens, a caller on its way in gets nothing, and the file
    /// goes.
    fn radio_close(&self) {
        let _file = FILE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let listening = self.lock().radio.listening.take();
        let _ = fs::remove_file(self.radio_file());

        if let Some(listening) = listening {
            listening.closed.store(true, Ordering::SeqCst);
            // The listener waits for a caller: this last one lets it see that it is closed.
            let _ = TcpStream::connect_timeout(&SocketAddr::from((Ipv4Addr::LOCALHOST, listening.port)), Duration::from_secs(1));
        }
    }

    /// One caller: its key, then its call. Anything else on the line (a wrong key, no JSON, a
    /// line too long, silence) closes it without a word. Only one who showed the key counts
    /// among the `callers`: until then it is a `stranger`, with a stranger's place and time.
    fn radio_answer(self: &Arc<Self>, stream: TcpStream, stranger: Stranger, callers: &Arc<AtomicUsize>) -> std::io::Result<()> {
        stream.set_write_timeout(Some(SAY_LIMIT))?;
        let mut reader = BufReader::new(Timed::new(stream.try_clone()?, HELLO_LIMIT));
        let mut writer = stream;

        let hello = receive::<Hello>(&mut reader);
        drop(stranger);
        let hello = hello?;
        // The key as it is now: a caller that came in before the radio was closed has none.
        let answer = {
            let inner = self.lock();
            inner.radio.listening.as_ref().filter(|listening| same_secret(&hello.key, &listening.key)).map(|listening| listening.answer.clone())
        };
        let Some(answer) = answer else {
            return Ok(());
        };
        let _line = Line(Arc::clone(callers));
        if callers.fetch_add(1, Ordering::SeqCst) >= CALLERS_MAX {
            return Ok(());
        }
        send(&mut writer, &Welcome { answer })?;

        reader.get_mut().extend(SAY_LIMIT);
        let call: Call = receive(&mut reader)?;
        // The other end is as old as its session: one of another version of the app is told so,
        // and nothing is done for it.
        let reply = if hello.v == mcp::ENDPOINT_VERSION && call.pilot {
            self.radio_pilot_call(&Caller { cwd: call.cwd, ppid: call.ppid }, &call.tool, &call.args)
        } else if hello.v == mcp::ENDPOINT_VERSION {
            self.radio_call(&Caller { cwd: call.cwd, ppid: call.ppid }, &call.tool, &call.args)
        } else if self.radio_codex_parent(call.ppid).is_some() {
            Reply::refused(mcp::CODEX_OTHER_VERSION)
        } else if self.radio_antigravity_parent(call.ppid).is_some() {
            Reply::refused(mcp::ANTIGRAVITY_OTHER_VERSION)
        } else {
            Reply::refused(mcp::OTHER_VERSION)
        };
        send(&mut writer, &reply)
    }

    /// `agent`'s radio switch: the endpoint is open while one of them is on, now and at the next
    /// start.
    fn radio_switch(self: &Arc<Self>, agent: Agent, on: bool) -> Result<(), String> {
        let set = |inner: &mut Inner, on: bool| agent.module().set_radio(&mut inner.settings, on);
        let open = {
            let mut inner = self.lock();
            set(&mut inner, on);
            wanted(&inner)
        };
        self.save_settings();

        let opened = if open {
            self.radio_open()
        } else {
            self.radio_close();
            Ok(())
        };
        if opened.is_err() {
            set(&mut self.lock(), false);
            self.save_settings();
        }
        self.notify();
        opened
    }

    /// Turns Claude's radio on or off (`radio_turn`).
    pub fn radio_set(self: &Arc<Self>, on: bool) -> Result<RadioState, String> {
        self.radio_turn(Agent::Claude, on)
    }

    /// Turns Codex's radio on or off (`radio_turn`).
    pub fn codex_radio_set(self: &Arc<Self>, on: bool) -> Result<RadioState, String> {
        self.radio_turn(Agent::Codex, on)
    }

    /// A later agent's radio turned on or off, as Codex's is (`radio_turn`); Claude's has its own.
    pub fn agent_radio_set(self: &Arc<Self>, agent: Agent, on: bool) -> Result<RadioState, String> {
        if agent == Agent::Claude {
            return Err("Claude's radio has its own switch".into());
        }
        self.radio_turn(agent, on)
    }

    /// Turns `agent`'s radio on or off. On: Pitwall is added to its MCP servers as this app's own
    /// binary (in the place of whatever is there under its name), then the endpoint opens, then its
    /// other accounts get it too. Off: Pitwall is taken out again, from every account, and the
    /// endpoint closes, whatever the CLI says; when it couldn't be taken out that is said once, and
    /// it goes the next time the state is asked (`radio_ask`). Until then it only answers that the
    /// radio is off. The agent's CLI is told to write here; it takes a moment, so off the main
    /// thread. Only while the agent is on, but for taking it out.
    fn radio_turn(self: &Arc<Self>, agent: Agent, on: bool) -> Result<RadioState, String> {
        if on && !self.agent_on(agent) {
            return Err(t!(&agent_key(agent, "core.radio.agentOff")));
        }
        let asked = self.radio_asked(agent);
        let mut asked = asked.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        // Whatever comes of it, what the CLI said before holds no more.
        *asked = None;

        let state = if on {
            agent.module().radio_put(None)?;
            if let Err(error) = self.radio_switch(agent, true) {
                let _ = agent.module().radio_take(None);
                return Err(error);
            }
            self.radio_accounts(agent, true);
            RadioState::on(agent, false)
        } else {
            let removed = agent.module().radio_take(None);
            let _ = self.radio_switch(agent, false);
            self.radio_accounts(agent, false);
            removed?;
            RadioState::off(false)
        };
        *asked = Some((Instant::now(), state.clone()));
        Ok(state)
    }

    /// What `agent`'s CLI last said of its radio, held by one caller at a time.
    fn radio_asked(&self, agent: Agent) -> AskedRadio {
        Arc::clone(self.lock().radio.asked.entry(agent).or_default())
    }

    /// `agent`'s radio as the agent has it. What its CLI says is asked by one caller at a time and
    /// good for `ASKED_FOR`; it takes a moment, so off the main thread. An agent turned off is asked
    /// nothing: its switch as the settings have it.
    pub fn radio_state(self: &Arc<Self>, agent: Agent) -> RadioState {
        if !self.agent_on(agent) {
            let on = agent.module().radio(&self.lock().settings);
            return if on { RadioState { status: "on", missing: false, sessions: 0 } } else { RadioState::off(false) };
        }
        let asked = self.radio_asked(agent);
        let mut asked = asked.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let state = match asked.as_ref().filter(|(at, _)| at.elapsed() < ASKED_FOR) {
            Some((_, state)) => state.clone(),
            None => {
                let state = self.radio_ask(agent);
                *asked = Some((Instant::now(), state.clone()));
                state
            }
        };
        drop(asked);
        state
    }

    /// The MCP servers of `agent`'s other accounts follow the main one's as its radio is turned on
    /// or off, whether the agent is on or not (Pitwall taken out while it is off leaves no entry
    /// behind): each as well as its CLI lets it, what one says doesn't hold the others back.
    fn radio_accounts(&self, agent: Agent, on: bool) {
        for account in self.accounts_of(agent).others {
            let _ = self.radio_account(agent, &account.dir, on);
        }
    }

    /// Pitwall among the MCP servers of `agent`'s account whose folder is `dir` (another than the
    /// main one), through the agent's CLI given that folder: added (`on`) or taken out. A folder that
    /// is gone isn't made again for this.
    pub fn radio_account(&self, agent: Agent, dir: &str, on: bool) -> Result<(), String> {
        let dir = Path::new(dir);
        if !agent.module().is_other(&self.agent_folder(agent), dir) {
            return Ok(());
        }
        if on {
            agent.module().radio_put(Some(dir))
        } else {
            agent.module().radio_take(Some(dir))
        }
    }

    /// Asks `agent`'s CLI how its radio stands, in the main account.
    fn radio_ask(self: &Arc<Self>, agent: Agent) -> RadioState {
        let on = agent.module().radio(&self.lock().settings);
        let listed = agent.module().radio_listed();
        if !on {
            // Left there when the radio was turned off and it couldn't be taken out: it is now, and
            // nothing is said of it. Another copy's is not this one's to take.
            if listed == Listed::Own {
                let _ = agent.module().radio_take(None);
            }
            return RadioState::off(listed == Listed::Missing);
        }

        match listed {
            // Taken out of the agent by hand: nothing can call any more, so the radio is off here
            // too.
            Listed::No => {
                let _ = self.radio_switch(agent, false);
                RadioState::off(false)
            }
            // The app it named is gone (it moved, a build folder was cleaned): this one is put in
            // its place, the other accounts' too.
            Listed::Gone => {
                let _ = agent.module().radio_put(None);
                self.radio_accounts(agent, true);
                RadioState::on(agent, false)
            }
            listed => RadioState::on(agent, listed == Listed::Missing),
        }
    }

    /// Whether `agent`'s sessions can call `tool` over the radio now.
    pub(super) fn radio_lets(&self, agent: Agent, tool: &str) -> bool {
        let inner = self.lock();
        answers(&inner, agent) && inner.settings.radio.allows(tool)
    }

    /// Whether Codex's radio answers now: its switch on, and Codex on.
    fn codex_radio_on(&self) -> bool {
        answers(&self.lock(), Agent::Codex)
    }

    /// One tool's switch.
    pub fn radio_tool(&self, name: &str, on: bool) -> Result<(), String> {
        if !TOOLS.iter().any(|tool| tool.name == name) {
            return Err(format!("Unknown tool: {name}"));
        }

        self.lock().settings.radio.tools.insert(name.to_string(), on);
        self.save_settings();
        // The list Claude Code is given follows the switches.
        let _ = self.radio_publish();
        self.notify();
        Ok(())
    }

    /// Every tool's switch at once (the list's "All"): written and published once.
    pub fn radio_tools_all(&self, on: bool) {
        {
            let mut inner = self.lock();
            for tool in TOOLS {
                inner.settings.radio.tools.insert(tool.name.to_string(), on);
            }
        }
        self.save_settings();
        let _ = self.radio_publish();
        self.notify();
    }

    /// Notes a call for its session's details; one whose session can't be told is noted nowhere.
    fn radio_note(&self, session: Option<&str>, tool: &'static str, result: CallResult) {
        let Some(session) = session else {
            return;
        };

        {
            let mut inner = self.lock();
            let radio = &mut inner.radio;
            // Room for one more session: the one quiet the longest goes.
            if !radio.calls.contains_key(session) && radio.calls.len() >= SESSIONS_KEPT {
                let quietest = radio.calls.iter().min_by_key(|(_, calls)| calls.back().map_or(0, |call| call.at)).map(|(id, _)| id.clone());
                if let Some(id) = quietest {
                    radio.calls.remove(&id);
                }
            }

            let calls = radio.calls.entry(session.to_string()).or_default();
            calls.push_back(RadioCall { at: now_ms(), tool, result });
            while calls.len() > CALLS_KEPT {
                calls.pop_front();
            }
            radio.noted += 1;
        }
        self.notify();
    }

    /// Today's calls of `session`, the newest first.
    pub fn radio_calls(&self, session: &str) -> Vec<RadioCall> {
        let (midnight, _, _) = crate::clock::local_day(now_ms());
        let inner = self.lock();
        inner.radio.calls.get(session).map(|calls| calls.iter().rev().filter(|call| call.at >= midnight).cloned().collect()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests;
