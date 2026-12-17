//! The terminal panel over the radio: a session lists the tabs of its project's panel, the
//! user's too, opens Claude, Codex and chat tabs in it, closes them, sends their agents a message,
//! starts a session that ended in its tab again, waits for an agent to be done, reads what an
//! agent last said, renames and pins a tab, and keeps a chat from falling asleep. A tab is opened
//! with any of Pitwall's accounts of its agent, named as Pitwall names it (the user's word,
//! 2026-12-02: no switch of its own, `tab_open`'s covers it); no folder of one is ever told. The user's word, 2026-11-26: any tab of the
//! project, the user's own included ("ben bir oturumdan şu şu oturumları kapat komutu vermek
//! isterim"); no shell tab is opened over the radio and no shell is written to; a tab opened over
//! the radio may open more, bounded by how many stand at once and how many a session opens a
//! minute; a tab's name and its session's id may be told.
//!
//! What is never done: a dialog answered (a permission, a question: `send.rs` writes nothing to
//! an agent that shows one), an administrator's tab or one of the laps' touched, a tab of another
//! project reached, Pitwall brought to the front or the panel opened (a tab opened here is
//! `unasked`). A pinned tab and the caller's own are never closed. A message or a prompt is passed
//! on and dropped, never kept or logged; the list of calls keeps a tab's name and counts alone.

use serde_json::Value;

use super::super::board::{tab_name, Column};
use super::super::chat::{chat_program, ChatOpen, UNTRUSTED};
use super::super::reveal::Liveness;
use super::super::send::SendSkip;
use super::super::terminal::{first_prompt, tab_sessions, Launch};
use super::team_tools::{cut, one_line, state_of};
use super::tools::{fitted, refused, text, Outcome};
use super::*;
use crate::accounts::MAIN;
use crate::agent::HookState;
use crate::chat::wire::ChatOutgoing;
use crate::chat::ChatState;
use crate::claude::TurnKind;
use crate::codex::HookWord;
use crate::settings::AccountSettings;
use crate::start::{ChatMode, ChatStart, CodexChatMode, CodexChatStart, CodexMode, CodexModel, Mode, Model};

/// Tabs opened over the radio that stand in one project at once, and tabs one session opens
/// within `OPENS_SPAN`: a session that opens sessions that open sessions stops there.
const RADIO_TABS_MAX: usize = 8;
const OPENS_MAX: usize = 4;
const OPENS_SPAN: Duration = Duration::from_secs(60);
/// The tabs `tab_list` names at most, and how much of a name or a card's title it says.
const TABS_LISTED_MAX: usize = 40;
const NAME_CHARS: usize = 120;
/// How long a session started again (`tab_wake`) is waited for before its message goes.
const WAKE_WAIT: Duration = Duration::from_secs(30);
/// How long `tab_wait` waits when it is given no time, and at most: under the line's own wait for
/// an answer (`mcp::ANSWER_LIMIT`, a minute) and Codex's for a tool's (its `tool_timeout_sec`,
/// a minute unless the user set it). How often it looks meanwhile.
const WAIT_DEFAULT: u64 = 30;
const WAIT_MAX: u64 = 45;
const WAIT_EVERY: Duration = Duration::from_millis(750);

const NO_TAB: &str = "There is no such tab in this project's terminal panel. tab_list gives the tabs' ids.";
const ADMIN: &str = "That is an administrator's shell: nothing is done to it over the radio.";
/// The acting tools need a session Pitwall can tell, and not one of the laps'.
const UNTOLD: &str = "Pitwall can't tell which session this call comes from, or it is one of the laps' own: it acts on no tab for it.";

/// A tab of the project's panel, as the radio tells of it.
struct Seen {
    view: TerminalView,
    /// The agent's session that runs in it now: a chat's own, else the one under its shell.
    session: Option<(Agent, String)>,
    /// Where it stands, in plain words.
    state: String,
    /// Its agent is at work, starts, or shows a dialog: closed only with `force`.
    busy: bool,
    /// Its agent is at work or starts (a shell: it runs a program): what `tab_wait` waits out.
    working: bool,
    /// Its agent shows a dialog the user answers (a permission, a question).
    dialog: bool,
    /// Its agent is starting (or a rested session wakes): not at work yet.
    starting: bool,
    /// The dialog it shows is a question, not a permission; the permission's tool by its name.
    asking: bool,
    tool: Option<String>,
    /// Its agent ended: a terminal's agent gone from its shell, a chat's process gone.
    ended: bool,
}

/// Where the agent's session under a terminal tab's shell stands, by the last scan (`read`): its
/// words, whether it is at work and whether it shows a dialog. A Codex session only its rollout
/// tells of (tied by Codex's own report, not the hook) reads a turn that ended there but no dialog,
/// and a quiet turn as idle: it is never taken for done or idle. Nor is one the scan has by the
/// hook's word when the hook has none now (`CodexWatch::hook_word`), nor a Codex turn still open
/// that went quiet (`SessionState::turn_open`): Persistent mode sleeps inside a turn for hours,
/// and closing its tab, or taking it for done, would cut the work it sleeps on. `status` is Claude
/// Code's own word, read now, and `word` the Codex hook's latest: a dialog they tell of is one
/// whatever the scan says, as `tab_send` takes it (`Core::judge`), and they alone tell of a session
/// the scan left out, as it does one quiet for a while once its project was looked at. The scan is
/// of a moment ago: a Claude that calls itself busy is at work, whatever turn over or dialog the
/// scan still holds (one on screen is `waiting`), and so is a Codex whose hook told of work begun
/// since the turn the scan holds. One whose turn is over while a subagent goes on began nothing
/// since: there the scan's word stands, which lets a subagent that went quiet go.
pub(super) fn agent_stand(agent: Agent, read: Option<&SessionState>, status: Option<&str>, word: Option<HookWord>) -> (String, bool, bool) {
    let asks = |read: &SessionState| read.phase == SessionPhase::Waiting && read.turn.is_some_and(|turn| matches!(turn.kind, TurnKind::Asking | TurnKind::Permission));
    if (status == Some("waiting") || word == Some(HookWord::Dialog)) && !read.is_some_and(asks) {
        return ("waiting for the user to answer a dialog".to_string(), false, true);
    }
    let begun = match word {
        Some(HookWord::Working(since)) => Some(since),
        _ => None,
    };
    match read {
        Some(read) if status == Some("busy") && read.phase != SessionPhase::Working => ("working".to_string(), true, false),
        Some(read) if read.phase != SessionPhase::Working && begun.is_some_and(|begun| begun > read.turn.map(|turn| turn.at).or(read.since).unwrap_or(0)) => {
            (state_of(SessionPhase::Working, None, begun, None), true, false)
        }
        Some(read) if agent == Agent::Codex && read.hooked && word.is_none() => ("running; where it stands can't be read without Pitwall's hook".to_string(), true, false),
        Some(read) if agent == Agent::Codex && !read.hooked && !(read.phase == SessionPhase::Waiting && read.turn.is_some_and(|turn| turn.kind == TurnKind::Finished)) => {
            let state = if read.phase == SessionPhase::Working { state_of(read.phase, read.turn, read.since, read.tool.as_deref()) } else { "running; whether it waits on a dialog can't be read without Pitwall's hook".to_string() };
            (state, true, false)
        }
        Some(read) if read.turn_open && read.phase == SessionPhase::Idle => {
            (format!("{}, quiet: its turn is still open (Codex may sleep inside a turn in Persistent mode)", state_of(SessionPhase::Working, None, read.since, None)), true, false)
        }
        Some(read) => (state_of(read.phase, read.turn, read.since, read.tool.as_deref()), read.phase == SessionPhase::Working, asks(read)),
        None => match (status, word) {
            (Some("idle" | "shell"), _) | (_, Some(HookWord::Idle)) => ("idle".to_string(), false, false),
            (Some("busy"), _) | (_, Some(HookWord::Working(_))) => ("working".to_string(), true, false),
            _ if agent == Agent::Codex => ("running; where it stands can't be read without Pitwall's hook".to_string(), true, false),
            _ => ("running; where it stands can't be read".to_string(), true, false),
        },
    }
}

/// A tab as Delta's watch and its undo read it (`core/assistant/watch.rs`, `undo.rs`): its view,
/// the agent's session in it, and where that stands.
pub(in crate::core) struct TabNow {
    pub(in crate::core) view: TerminalView,
    pub(in crate::core) session: Option<(Agent, String)>,
    pub(in crate::core) starting: bool,
    pub(in crate::core) working: bool,
    pub(in crate::core) dialog: bool,
    pub(in crate::core) asking: bool,
    pub(in crate::core) tool: Option<String>,
    pub(in crate::core) ended: bool,
}

/// The account a tab the radio opens runs with when the call names none: of the caller's own
/// agent, the account of the tab the caller runs in (`own`), the main one named as such, since a
/// tab given none takes the one in use; else none, the one in use. An agent in a tab of the other
/// agent's runs with its main account.
pub(super) fn caller_account(agent: Agent, tab_agent: Agent, own: Option<&TerminalView>) -> Option<String> {
    if tab_agent != agent {
        return None;
    }
    let own = own?;
    let its_own = (own.kind == Agent::Codex.tab_kind()) == (agent == Agent::Codex);
    Some(own.account.clone().filter(|_| its_own).unwrap_or_else(|| MAIN.to_string()))
}

/// An account as the radio names it: `main` for the main one, else its name in Pitwall.
fn account_word(accounts: &AccountSettings, id: Option<&str>) -> String {
    match id.filter(|id| *id != MAIN).and_then(|id| accounts.others.iter().find(|account| account.id == id)) {
        Some(account) => account.name.clone(),
        None => MAIN.to_string(),
    }
}

/// The agent a chat tab talks to.
pub(in crate::core) fn chat_agent(view: &TerminalView) -> Agent {
    view.chat.as_ref().map(|chat| chat.agent).unwrap_or_default()
}

/// What a tab is, in a word or two.
fn kind_of(view: &TerminalView) -> &'static str {
    match view.kind.as_str() {
        "chat" if chat_agent(view) == Agent::Codex => "Codex chat",
        "chat" => "Claude chat",
        "claude" => "Claude terminal",
        "codex" => "Codex terminal",
        _ if view.elevated => "administrator's shell",
        _ => "shell",
    }
}

/// A tab's name as an answer says it: on one line, cut.
fn named(view: &TerminalView) -> String {
    cut(&one_line(&view.name), NAME_CHARS)
}

/// Tab ids as the call gives them: a list, or one alone.
fn ids(args: &Value, name: &str) -> Vec<u64> {
    match args.get(name) {
        Some(Value::Array(ids)) => ids.iter().filter_map(Value::as_u64).collect(),
        Some(id) => id.as_u64().into_iter().collect(),
        None => Vec::new(),
    }
}

/// Why a message reached no tab, in plain words.
fn skipped(skip: SendSkip) -> &'static str {
    match skip {
        SendSkip::Gone => "it closed",
        SendSkip::Laps => "it is one of the laps' own",
        SendSkip::Admin => "it is an administrator's",
        SendSkip::Dialog => "its agent shows a dialog the user answers",
        SendSkip::Unknown => "whether its Claude shows a dialog can't be read: Claude Code gives no status for its session, and Pitwall's hook told nothing of it",
        SendSkip::Unhooked => "whether its Codex shows a dialog can't be read: Pitwall's hook says nothing of where its session stands now (it is only starting, the hook isn't trusted or is off in Codex's /hooks, or Pitwall started again since its last turn)",
        SendSkip::Starting => "its Claude has no session yet: it is starting, or asks something first (whether to trust the folder, a sign-in)",
        SendSkip::Ended => "its agent ended (tab_wake starts its session again)",
        SendSkip::Busy => "its shell runs a program",
        SendSkip::Failed => "its chat couldn't take it",
        SendSkip::Resting => "its session rests to free memory (tab_wake starts it again)",
    }
}

/// A chat's state in plain words.
fn chat_words(state: ChatState, asleep: bool) -> &'static str {
    match state {
        _ if asleep => "idle, asleep: it wakes as soon as it is sent something",
        ChatState::Starting => "starting",
        ChatState::Idle => "idle",
        ChatState::Running => "working",
        ChatState::RequiresAction => "waiting for the user to answer a dialog",
        ChatState::Exited => "its process ended (tab_wake starts it again)",
    }
}

impl Core {
    /// One of the tab tools, its gates of the radio passed: on the caller's project alone.
    pub(super) fn radio_tab(self: &Arc<Self>, agent: Agent, project: &ProjectView, name: &str, session: Option<&str>, args: &Value) -> Outcome {
        let acts = TOOLS.iter().any(|tool| tool.name == name && tool.acts);
        let told = session.filter(|session| !self.radio_lap_layer(agent, Some(session)));
        if acts && told.is_none() {
            return refused(UNTOLD);
        }
        match name {
            "tab_list" => self.radio_tab_list(agent, project, session),
            "tab_open" => self.radio_tab_open(agent, project, told.unwrap_or_default(), args),
            "tab_close" => self.radio_tab_close(agent, project, session, args),
            "tab_send" => self.radio_tab_send(agent, project, session, args),
            "tab_wake" => self.radio_tab_wake(project, args),
            "tab_wait" => self.radio_tab_wait(project, args),
            "tab_result" => self.radio_tab_result(project, args),
            "tab_rename" => self.radio_tab_rename(project, args),
            "tab_pin" => self.radio_tab_pin(project, args),
            "tab_keep_awake" => self.radio_tab_awake(agent, project, session, args),
            _ => refused(format!("Unknown tool: {name}")),
        }
    }

    /// The project's tabs, the laps' own left out, in the panel's order.
    fn radio_tabs(&self, project: &ProjectView) -> Vec<TerminalView> {
        self.lock().terminal_list.iter().filter(|view| view.path == project.path && !view.apart).cloned().collect()
    }

    /// One tab of the project, by its id.
    fn radio_tab_of(&self, project: &ProjectView, id: u64) -> Option<TerminalView> {
        self.radio_tabs(project).into_iter().find(|view| view.id == id)
    }

    /// The tabs `ids` of the project at `path`, the laps' left out, as the radio sees them: for
    /// what Delta follows (`assistant/watch.rs`) and what its card's undo opens again
    /// (`assistant/undo.rs`). A tab not there isn't among them.
    pub(in crate::core) fn tabs_now(self: &Arc<Self>, path: &str, ids: &[u64]) -> Vec<TabNow> {
        let tabs: Vec<TerminalView> = self.lock().terminal_list.iter().filter(|view| view.path == path && !view.apart && ids.contains(&view.id)).cloned().collect();
        self.radio_seen(tabs)
            .into_iter()
            .map(|seen| TabNow {
                view: seen.view,
                session: seen.session,
                starting: seen.starting,
                working: seen.working,
                dialog: seen.dialog,
                asking: seen.asking,
                tool: seen.tool,
                ended: seen.ended,
            })
            .collect()
    }

    /// The tab the calling session runs in, one of Pitwall's.
    fn radio_own_tab(&self, agent: Agent, session: Option<&str>) -> Option<u64> {
        let session = session?;
        let running = match agent {
            Agent::Claude => self.running_cached(),
            Agent::Codex => self.codex_running(),
        }?;
        let lineage = running.get(session)?.lineage.clone();
        self.pitwall_terminal(&lineage).map(|(tab, _)| tab)
    }

    /// Each tab of `tabs` as the radio tells of it: what runs in it now and where it stands. An
    /// agent that is off is read for nothing. What Codex's hook just wrote is heard first
    /// (`hear_codex`), so never with the core or a watch locked.
    fn radio_seen(self: &Arc<Self>, tabs: Vec<TerminalView>) -> Vec<Seen> {
        self.hear_codex();
        let terminals: Vec<u64> = tabs.iter().filter(|view| view.kind != "chat").map(|view| view.id).collect();
        let shells = self.terminal_shells();
        // The session nearest each terminal's shell, of the tab's own agent first.
        let mut runs: HashMap<u64, (Agent, String)> = HashMap::new();
        // Claude Code's own word for where each of them stands, as of now: a wait right after a
        // message would end on the `idle` of before it.
        let mut statuses: HashMap<u64, String> = HashMap::new();
        for agent in Agent::ALL {
            if terminals.is_empty() || !self.agent_on(agent) {
                continue;
            }
            let running = match agent {
                Agent::Claude => self.running_cached(),
                Agent::Codex => self.codex_running(),
            };
            let Some(running) = running else {
                continue;
            };
            for (tab, (session, _)) in tab_sessions(&running, &shells, &terminals) {
                let own = tabs.iter().any(|view| view.id == tab && Agent::of_tab(&view.kind) == Some(agent));
                if own || !runs.contains_key(&tab) {
                    runs.insert(tab, (agent, session.clone()));
                    let status = running.get(session).filter(|_| agent == Agent::Claude).and_then(|run| self.status_now(session, run));
                    match status {
                        Some(status) => statuses.insert(tab, status),
                        None => statuses.remove(&tab),
                    };
                }
            }
        }
        let scanned = self.lock().scanned.clone();
        let mut pass = None;

        tabs.into_iter()
            .map(|view| {
                let state_now = |agent: Agent, id: &str| scanned.iter().find(|state| state.agent == agent && state.id == id).cloned();
                if view.kind == "chat" {
                    let session = view.chat.as_ref().and_then(|chat| chat.session.clone()).map(|id| (chat_agent(&view), id));
                    let (state, asleep, awake) = self.chat_rest_of(view.id).unwrap_or((ChatState::Exited, false, false));
                    let read = session.as_ref().and_then(|(agent, id)| state_now(*agent, id)).filter(|_| !asleep && state != ChatState::Exited);
                    let mut words = match &read {
                        Some(read) if read.phase != SessionPhase::Idle => state_of(read.phase, read.turn, read.since, read.tool.as_deref()),
                        _ => chat_words(state, asleep).to_string(),
                    };
                    if awake {
                        words.push_str(", kept awake");
                    }
                    let busy = matches!(state, ChatState::Starting | ChatState::Running | ChatState::RequiresAction) && !asleep;
                    let working = matches!(state, ChatState::Starting | ChatState::Running) && !asleep;
                    let dialog = state == ChatState::RequiresAction && !asleep;
                    let starting = state == ChatState::Starting && !asleep;
                    let asking = dialog && read.as_ref().is_some_and(|read| read.turn.is_some_and(|turn| turn.kind == TurnKind::Asking));
                    let tool = read.as_ref().filter(|_| dialog && !asking).and_then(|read| read.tool.clone());
                    let ended = state == ChatState::Exited && !asleep;
                    return Seen { view, session, state: words, busy, working, dialog, starting, asking, tool, ended };
                }
                if view.elevated {
                    return Seen { view, session: None, state: "an administrator's shell".into(), busy: false, working: false, dialog: false, starting: false, asking: false, tool: None, ended: false };
                }
                if let Some(rest) = view.rest {
                    let state = match rest {
                        RestState::Resting => "idle, resting: Pitwall ended its process to free memory; tab_wake starts its session again",
                        RestState::Waking => "its session is starting again after a rest",
                    };
                    let waking = rest == RestState::Waking;
                    return Seen {
                        session: runs.get(&view.id).cloned().or_else(|| self.tab_seen(view.id)),
                        view,
                        state: state.into(),
                        busy: waking,
                        working: waking,
                        dialog: false,
                        starting: waking,
                        asking: false,
                        tool: None,
                        ended: false,
                    };
                }
                if let Some((agent, id)) = runs.get(&view.id).cloned() {
                    let read_now = state_now(agent, &id);
                    let asking = read_now.as_ref().is_some_and(|read| read.phase == SessionPhase::Waiting && read.turn.is_some_and(|turn| turn.kind == TurnKind::Asking));
                    let tool = read_now.as_ref().filter(|read| read.phase == SessionPhase::Waiting && read.turn.is_some_and(|turn| turn.kind == TurnKind::Permission)).and_then(|read| read.tool.clone());
                    let word = if agent == Agent::Codex { self.codex_hook_word(&id) } else { None };
                    let (state, working, dialog) = agent_stand(agent, read_now.as_ref(), statuses.get(&view.id).map(String::as_str), word);
                    let state = if Agent::of_tab(&view.kind) == Some(agent) { state } else { format!("{} runs in it: {state}", agent.name()) };
                    let (asking, tool) = if dialog { (asking, tool) } else { (false, None) };
                    return Seen { view, session: Some((agent, id)), state, busy: working || dialog, working, dialog, starting: false, asking, tool, ended: false };
                }
                let program = self.terminal_busy(view.id, &mut pass);
                if Agent::of_tab(&view.kind).is_some() {
                    if self.agent_may_run_with(view.id, &mut pass) {
                        return Seen { view, session: None, state: "its agent is starting".into(), busy: true, working: true, dialog: false, starting: true, asking: false, tool: None, ended: false };
                    }
                    let seen = self.tab_seen(view.id);
                    let state = match (program, &seen) {
                        (true, _) => "its agent ended; its shell runs a program",
                        (false, Some(_)) => "its agent ended; the shell is at its prompt (tab_wake starts its session again)",
                        (false, None) => "its agent ended; the shell is at its prompt",
                    };
                    return Seen { view, session: seen, state: state.into(), busy: program, working: program, dialog: false, starting: false, asking: false, tool: None, ended: true };
                }
                let state = if program { "runs a program" } else { "at its prompt" };
                Seen { view, session: None, state: state.into(), busy: program, working: program, dialog: false, starting: false, asking: false, tool: None, ended: false }
            })
            .collect()
    }

    /// The project's tabs, each on a line: its id, kind, name and state, the account its agent
    /// runs with (by its name), its session's id, who opened it, whether it is pinned, the
    /// caller's own and the board card it holds.
    fn radio_tab_list(self: &Arc<Self>, agent: Agent, project: &ProjectView, session: Option<&str>) -> Outcome {
        let own = self.radio_own_tab(agent, session);
        let seen = self.radio_seen(self.radio_tabs(project));
        let (claudes, codexes) = (self.accounts(), self.codex_accounts());
        let cards: HashMap<u64, String> = {
            let board = self.board();
            board
                .cards
                .iter()
                .filter(|card| card.path == project.path && matches!(card.column, Column::Claude | Column::Review))
                .filter_map(|card| Some((card.terminal?, cut(&one_line(&card.title), NAME_CHARS))))
                .collect()
        };

        let count = seen.len();
        let mut lines = vec![match count {
            0 => "This project's terminal panel has no tabs open.".to_string(),
            1 => "One tab in this project's terminal panel:".to_string(),
            _ => format!("{count} tabs in this project's terminal panel, in their order:"),
        }];
        for tab in seen.iter().take(TABS_LISTED_MAX) {
            let view = &tab.view;
            let mut line = format!("- tab {}: {} \"{}\", {}", view.id, kind_of(view), named(view), tab.state);
            let accounts = match view.kind.as_str() {
                "chat" if chat_agent(view) == Agent::Codex => Some((Agent::Codex, &codexes)),
                "claude" | "chat" => Some((Agent::Claude, &claudes)),
                "codex" => Some((Agent::Codex, &codexes)),
                _ => None,
            };
            if let Some((tab_agent, accounts)) = accounts {
                line.push_str(&format!(", {}'s account {}", tab_agent.name(), account_word(accounts, view.account.as_deref())));
            }
            if let Some((_, id)) = &tab.session {
                line.push_str(&format!(", session {id}"));
            }
            line.push_str(&match (view.by, view.unasked) {
                (Some(by), _) => format!(", opened by {} over the radio", by.name()),
                (None, true) => ", opened by Pitwall at a board card's moment".to_string(),
                (None, false) => ", opened by the user".to_string(),
            });
            if view.pinned {
                line.push_str(", pinned");
            }
            if let Some(title) = cards.get(&view.id) {
                line.push_str(&format!(", on the board card \"{title}\""));
            }
            if Some(view.id) == own {
                line.push_str(" (this session's own tab)");
            }
            lines.push(line);
        }
        if count > TABS_LISTED_MAX {
            lines.push(format!("- and {} more", count - TABS_LISTED_MAX));
        }
        (Reply::ok(lines.join("\n")), CallResult::Tabs { count })
    }

    /// A new Claude or Codex terminal, or a Claude chat, in the project's panel, in the background
    /// (`unasked`: it takes neither the view nor the keyboard): with the account `account` names,
    /// else the caller's own for its own agent, else the one in use. Never a shell.
    fn radio_tab_open(self: &Arc<Self>, agent: Agent, project: &ProjectView, session: &str, args: &Value) -> Outcome {
        let kind = text(args, "kind").unwrap_or_default();
        let (tab_agent, chat) = match kind {
            "claude" => (Agent::Claude, false),
            "codex" => (Agent::Codex, false),
            "chat" => (Agent::Claude, true),
            "codex-chat" => (Agent::Codex, true),
            _ => return refused("`kind` is one of: claude, codex, chat, codex-chat. No shell tab is opened over the radio."),
        };
        if !self.agent_on(tab_agent) {
            return refused(format!("{} is off in Pitwall: no tab of it is opened.", tab_agent.name()));
        }
        let path = project.path.as_str();

        // The bounds: tabs of the radio's standing in the project, and this session's opens.
        let standing = self.radio_tabs(project).iter().filter(|view| view.by.is_some()).count();
        if standing >= RADIO_TABS_MAX {
            return refused(format!("{RADIO_TABS_MAX} tabs opened over the radio stand in this project already: close one first (tab_close)."));
        }
        let recent = {
            let mut inner = self.lock();
            // Only a session that opened tabs within the span is kept.
            inner.radio.opens.retain(|_, opens| opens.back().is_some_and(|at| at.elapsed() < OPENS_SPAN));
            let opens = inner.radio.opens.entry(session.to_string()).or_default();
            opens.retain(|at| at.elapsed() < OPENS_SPAN);
            opens.len()
        };
        if recent >= OPENS_MAX {
            return refused(format!("This session opened {OPENS_MAX} tabs within the last minute: wait a moment before opening another."));
        }

        // The model and the mode, each one of its agent's list; the project's own where left out.
        let model = text(args, "model");
        let mode = text(args, "mode");
        let prompt = text(args, "prompt").map(str::to_string);
        let name = text(args, "name").map(tab_name).filter(|name| !name.is_empty());
        let renamed = name.is_some();
        // The account it runs with: the one `account` names, else the caller's own (`caller_account`).
        let account = match text(args, "account") {
            Some(word) => match self.tab_account(tab_agent, word) {
                Ok(id) => Some(id),
                Err(why) => return refused(why),
            },
            None => {
                let own = (tab_agent == agent).then(|| self.radio_own_tab(agent, Some(session))).flatten();
                let own = own.and_then(|own| self.lock().terminal_list.iter().find(|view| view.id == own).cloned());
                caller_account(agent, tab_agent, own.as_ref())
            }
        };

        let opened = if chat && tab_agent == Agent::Codex {
            let model = match model.map(|model| CodexModel::parse(model).ok_or(model)) {
                Some(Err(_)) => return refused("A Codex chat's `model` is one of: gpt-6.1-sol, gpt-6.1-terra, gpt-6-astra, gpt-6-luna."),
                other => other.and_then(Result::ok),
            };
            let mode = match mode.map(|mode| CodexChatMode::parse(mode).ok_or(mode)) {
                Some(Err(_)) => return refused("A Codex chat's `mode` is one of: readOnly, default, auto, plan."),
                other => other.and_then(Result::ok),
            };
            let own = self.lock().settings.project(path).start_with(Agent::Codex).codex;
            let mut start = CodexChatStart::from_start(own);
            start.model = model.or(start.model);
            start.mode = mode.unwrap_or(start.mode);
            let prompt = prompt.map(|text| ChatOutgoing { text, images: Vec::new(), documents: Vec::new(), priority: "next".into(), pasted: false });
            let open = ChatOpen { agent: Agent::Codex, codex: Some(start), account, prompt, exact: mode.is_some(), ..ChatOpen::default() };
            match crate::chat::codex::program() {
                Some(program) => self.open_chat_as(path, open, program, name, renamed, true),
                None => Err(t!("chatCore.error.noClaude.codex")),
            }
        } else if chat {
            let model = match model.map(|model| Model::parse(model).ok_or(model)) {
                Some(Err(_)) => return refused("A chat's `model` is one of: fable, opus, sonnet, haiku."),
                other => other.and_then(Result::ok),
            };
            let mode = match mode.map(|mode| ChatMode::parse(mode).filter(|mode| mode.at_start()).ok_or(mode)) {
                Some(Err(_)) => return refused("A chat's `mode` is one of: normal, plan, acceptEdits, auto."),
                other => other.and_then(Result::ok),
            };
            let start = (model.is_some() || mode.is_some()).then(|| ChatStart { model, mode: mode.unwrap_or_default(), effort: None });
            let prompt = prompt.map(|text| ChatOutgoing { text, images: Vec::new(), documents: Vec::new(), priority: "next".into(), pasted: false });
            let open = ChatOpen { start, account, prompt, exact: mode.is_some(), ..ChatOpen::default() };
            match chat_program() {
                Some(program) => self.open_chat_as(path, open, program, name, renamed, true),
                None => Err(t!("chatCore.error.noClaude")),
            }
        } else {
            let mut start = self.lock().settings.project(path).start_with(tab_agent);
            match tab_agent {
                Agent::Claude => {
                    if let Some(model) = model {
                        let Some(model) = Model::parse(model) else {
                            return refused("Claude's `model` is one of: fable, opus, sonnet, haiku.");
                        };
                        start.model = Some(model);
                    }
                    if let Some(mode) = mode {
                        let Some(mode) = Mode::parse(mode) else {
                            return refused("Claude's `mode` is one of: normal, plan, acceptEdits.");
                        };
                        start.mode = mode;
                    }
                }
                Agent::Codex => {
                    if let Some(model) = model {
                        let Some(model) = CodexModel::parse(model) else {
                            return refused("Codex's `model` is one of: gpt-6.1-sol, gpt-6.1-terra, gpt-6-astra, gpt-6-luna.");
                        };
                        start.codex.model = Some(model);
                    }
                    if let Some(mode) = mode {
                        let Some(mode) = CodexMode::parse(mode) else {
                            return refused("Codex's `mode` is one of: normal, readOnly.");
                        };
                        start.codex.mode = mode;
                    }
                }
            }
            let prompt = first_prompt(prompt);
            let launch = match tab_agent {
                Agent::Claude => Launch::Claude { prompt, start, images: None, session: None },
                Agent::Codex => Launch::Codex { prompt, start, images: None },
            };
            self.open_terminal_with(path, &launch, name, renamed, None, true, account.as_deref())
        };

        let view = match opened {
            Ok(view) => view,
            // The window asks the user once per project before its first chat; the radio doesn't.
            Err(error) if error == UNTRUSTED => {
                return refused("The user hasn't allowed chats in this project yet: Pitwall asks them as they open its first chat. Open a claude tab instead, or ask them to.")
            }
            Err(error) => return refused(error),
        };
        {
            let mut inner = self.lock();
            if let Some(tab) = inner.terminal_list.iter_mut().find(|tab| tab.id == view.id) {
                tab.by = Some(agent);
            }
            inner.radio.opens.entry(session.to_string()).or_default().push_back(Instant::now());
        }
        self.notify();

        let accounts = self.tab_accounts(tab_agent);
        let mut said = format!(
            "Opened tab {}: a {} \"{}\" with {}'s account {}, in this project's terminal panel, in the background. Wait for it with tab_wait, and read its answer with tab_result once its turn is over.",
            view.id,
            kind_of(&view),
            named(&view),
            tab_agent.name(),
            account_word(&accounts, view.account.as_deref()),
        );
        // A Codex session is told of by Pitwall's hook in its account's Codex, and by a Codex of
        // 0.176.0 on itself on the main account (`codex_report.rs`), which the hook covers too.
        if tab_agent == Agent::Codex {
            let home = view.account.as_deref().and_then(|id| accounts.others.iter().find(|account| account.id == id)).map_or_else(|| self.codex_main_home(), |account| PathBuf::from(&account.dir));
            match self.codex_hook_in(&home) {
                HookState::Missing => said.push_str(
                    " Pitwall's hook isn't in that account's Codex, so Pitwall may not follow this tab: unless its Codex tells Pitwall its session itself (Codex 0.176.0 or later on macOS or Linux, with its home at ~/.codex, not read-only), tab_wait, tab_list and tab_result won't see it, and even then Pitwall can't see its dialogs. The user adds the hook in Pitwall: Settings › Agents › Codex.",
                ),
                HookState::Waiting => said.push_str(
                    " Pitwall hasn't heard from its hook in that account's Codex yet: until the user trusts it there (Codex's /hooks), tab_wait, tab_list and tab_result may not follow this tab.",
                ),
                HookState::Working => {}
            }
        }
        // On Windows a terminal's agent starts without its first prompt (`claude_command`).
        if cfg!(windows) && !chat && text(args, "prompt").is_some() {
            said.push_str(" On Windows its prompt isn't given to it as it starts: send it with tab_send once the agent is up.");
        }
        (Reply::ok(said), CallResult::TabOpened { name: view.name, id: view.id })
    }

    /// Tabs of the project closed, what runs in them ended, as their × closes them: never a pinned
    /// one, an administrator's or the caller's own; one at work only with `force`.
    fn radio_tab_close(self: &Arc<Self>, agent: Agent, project: &ProjectView, session: Option<&str>, args: &Value) -> Outcome {
        let asked = ids(args, "tabs");
        if asked.is_empty() {
            return refused("`tabs` lists the ids of the tabs to close, as tab_list gives them.");
        }
        let force = args.get("force").and_then(Value::as_bool).unwrap_or(false);
        let own = self.radio_own_tab(agent, session);
        let seen = self.radio_seen(self.radio_tabs(project));

        let mut lines = Vec::new();
        let mut closed = 0;
        for id in asked {
            let Some(tab) = seen.iter().find(|tab| tab.view.id == id) else {
                lines.push(format!("- tab {id}: no such tab in this project"));
                continue;
            };
            let name = named(&tab.view);
            let left = if tab.view.pinned {
                Some("it is pinned (tab_pin unpins it)")
            } else if tab.view.elevated {
                Some("it is an administrator's")
            } else if Some(id) == own {
                Some("it is this session's own")
            } else if tab.busy && !force {
                Some("its agent is at work, starting or waiting on a dialog, or its shell runs a program; `force` closes it all the same")
            } else {
                None
            };
            match left {
                Some(why) => lines.push(format!("- tab {id} \"{name}\": left open, {why}")),
                None => {
                    self.close_terminal(id);
                    closed += 1;
                    lines.push(format!("- tab {id} \"{name}\": closed"));
                }
            }
        }
        (Reply::ok(lines.join("\n")), CallResult::TabsClosed { count: closed })
    }

    /// A message to the agents of tabs of the project, as the send window gives one
    /// (`send_to_tabs`, which writes nothing to an agent that shows a dialog): never to a shell or
    /// to the caller's own tab.
    fn radio_tab_send(self: &Arc<Self>, agent: Agent, project: &ProjectView, session: Option<&str>, args: &Value) -> Outcome {
        let asked = ids(args, "tabs");
        if asked.is_empty() {
            return refused("`tabs` lists the ids of the tabs to send to, as tab_list gives them.");
        }
        let Some(message) = args.get("text").and_then(Value::as_str).filter(|message| !message.trim().is_empty()) else {
            return refused("`text` is the message to send.");
        };
        let own = self.radio_own_tab(agent, session);
        let tabs = self.radio_tabs(project);

        let mut lines = Vec::new();
        let mut sendable = Vec::new();
        for id in asked {
            match tabs.iter().find(|view| view.id == id) {
                None => lines.push((id, format!("- tab {id}: no such tab in this project"))),
                Some(view) if view.kind == "shell" => lines.push((id, format!("- tab {id} \"{}\": nothing sent, a shell takes no message over the radio", named(view)))),
                Some(view) if Some(id) == own => lines.push((id, format!("- tab {id} \"{}\": nothing sent, it is this session's own", named(view)))),
                Some(_) => sendable.push(id),
            }
        }

        let mut sent = 0;
        if !sendable.is_empty() {
            let results = match self.send_to_tabs(&sendable, message) {
                Ok(results) => results,
                Err(error) => return refused(error),
            };
            for result in results {
                let name = tabs.iter().find(|view| view.id == result.id).map(named).unwrap_or_default();
                let line = match result.skipped {
                    None => {
                        sent += 1;
                        format!("- tab {} \"{name}\": sent", result.id)
                    }
                    Some(skip) => format!("- tab {} \"{name}\": nothing sent, {}", result.id, skipped(skip)),
                };
                lines.push((result.id, line));
            }
        }
        let lines: Vec<String> = lines.into_iter().map(|(_, line)| line).collect();
        (Reply::ok(lines.join("\n")), CallResult::TabsSent { count: sent })
    }

    /// The session of a tab whose agent ended there, the tab still open, started again in it: a
    /// terminal's with `claude --resume` (`codex resume`) at its shell's prompt, a chat whose
    /// process ended as its Restart does. Never a session that runs elsewhere, nor into a shell
    /// that runs a program. With `text`, that message once the agent is up.
    fn radio_tab_wake(self: &Arc<Self>, project: &ProjectView, args: &Value) -> Outcome {
        let Some(id) = args.get("tab").and_then(Value::as_u64) else {
            return refused("`tab` is the tab's id, as tab_list gives it.");
        };
        let Some(view) = self.radio_tab_of(project, id) else {
            return refused(NO_TAB);
        };
        if view.elevated {
            return refused(ADMIN);
        }
        let message = args.get("text").and_then(Value::as_str).filter(|message| !message.trim().is_empty());
        let name = named(&view);

        if view.kind == "chat" {
            let (state, asleep, _) = self.chat_rest_of(id).unwrap_or((ChatState::Exited, false, false));
            if state != ChatState::Exited || asleep {
                let why = if asleep { "it is only asleep, and wakes as soon as it is sent something (tab_send)" } else { "its process runs" };
                return refused(format!("Tab {id} \"{name}\" needs no waking: {why}."));
            }
            if let Err(error) = self.chat_restart(id) {
                return refused(error);
            }
        } else {
            let Some(agent) = Agent::of_tab(&view.kind) else {
                return refused(format!("Tab {id} \"{name}\" is a shell: there is no agent's session in it to start again."));
            };
            if !self.agent_on(agent) {
                return refused(format!("{} is off in Pitwall: none of its sessions is started.", agent.name()));
            }
            // Its session rests (`rest.rs`): it wakes as a key typed into the tab wakes it.
            if self.resting(id) {
                if !self.wake_rest(id) {
                    return refused(format!("The session of tab {id} \"{name}\" runs elsewhere: it isn't started a second time."));
                }
            } else {
                if self.agent_may_run_in(id) {
                    return refused(format!("Tab {id} \"{name}\" needs no waking: its agent runs in it, or is starting."));
                }
                if self.terminal_busy(id, &mut None) {
                    return refused(format!("Tab {id} \"{name}\": its shell runs a program, so nothing is typed into it."));
                }
                let Some((_, session)) = self.tab_seen(id).filter(|(seen, _)| *seen == agent) else {
                    return refused(format!("Pitwall saw no session in tab {id} \"{name}\", so there is none to start again in it."));
                };
                let elsewhere = match agent {
                    Agent::Claude => self.liveness(&session),
                    Agent::Codex => self.codex_liveness(&session),
                };
                if let Liveness::Running { .. } = elsewhere {
                    return refused(format!("The session of tab {id} \"{name}\" runs elsewhere: it isn't started a second time."));
                }
                let held = {
                    let cache = self.sessions_cache();
                    cache.reopened.get(&session).copied().filter(|tab| *tab != id)
                };
                if held.is_some_and(|tab| self.agent_may_run_in(tab)) {
                    return refused(format!("The session of tab {id} \"{name}\" was opened again in another tab: it isn't started a second time."));
                }
                if !self.wake_terminal(id, agent, &session) {
                    return refused(NO_TAB);
                }
                self.sessions_cache().reopened.insert(session.clone(), id);
                self.board_resumed(&session, id);
            }
        }

        let Some(message) = message else {
            return (Reply::ok(format!("Tab {id} \"{name}\": its session is starting again.")), CallResult::TabWoken { name: view.name });
        };
        // The message goes once the agent takes one; nothing is written while it can't.
        let deadline = Instant::now() + WAKE_WAIT;
        loop {
            thread::sleep(Duration::from_millis(500));
            let result = match self.send_to_tabs(&[id], message) {
                Ok(results) => results.into_iter().next().and_then(|result| result.skipped),
                Err(error) => return refused(error),
            };
            match result {
                None => return (Reply::ok(format!("Tab {id} \"{name}\": its session started again, and was sent the message.")), CallResult::TabWoken { name: view.name }),
                Some(SendSkip::Dialog) => {
                    return (Reply::ok(format!("Tab {id} \"{name}\": its session started again, but shows a dialog the user answers; the message wasn't sent.")), CallResult::TabWoken { name: view.name })
                }
                Some(SendSkip::Gone) => return refused(NO_TAB),
                Some(_) if Instant::now() < deadline => continue,
                Some(skip) => {
                    return (
                        Reply::ok(format!("Tab {id} \"{name}\": its session is starting again; the message wasn't sent, as {}. Send it with tab_send.", skipped(skip))),
                        CallResult::TabWoken { name: view.name },
                    )
                }
            }
        }
    }

    /// `agent`'s accounts as the settings hold them.
    fn tab_accounts(&self, agent: Agent) -> AccountSettings {
        match agent {
            Agent::Claude => self.accounts(),
            Agent::Codex => self.codex_accounts(),
        }
    }

    /// The accounts of each agent that is on, by the names `account` takes: `main`, then each
    /// other whose folder is there.
    fn tab_account_names(&self) -> String {
        let mut parts = Vec::new();
        for agent in Agent::ALL {
            if !self.agent_on(agent) {
                continue;
            }
            let accounts = self.tab_accounts(agent);
            let names: Vec<String> = std::iter::once(MAIN.to_string()).chain(accounts.others.iter().filter(|account| Path::new(&account.dir).is_dir()).map(|account| account.name.clone())).collect();
            parts.push(format!("{}'s {}", agent.name(), names.join(", ")));
        }
        format!("Pitwall's accounts: {}.", parts.join("; "))
    }

    /// The account of `agent` that `word` names (`main`, or the main one's own name, or another
    /// one's name, as written or in any letter case), as its id (`MAIN` for the main one).
    /// Refused when there is none of that name, its folder is gone, its claude.ai sign-in is over
    /// (Claude's, as Claude Code says it) or it isn't signed in (Codex's). An answer names
    /// accounts by their names alone, never a folder.
    pub(super) fn tab_account(&self, agent: Agent, word: &str) -> Result<String, String> {
        let accounts = self.tab_accounts(agent);
        let name = agent.name();
        let main = word.eq_ignore_ascii_case(MAIN) || accounts.main_name.as_deref().is_some_and(|own| own.trim().eq_ignore_ascii_case(word));
        let other = match main {
            true => None,
            false => {
                let mut alike = accounts.others.iter().filter(|account| account.name.eq_ignore_ascii_case(word));
                match accounts.others.iter().find(|account| account.name == word) {
                    Some(account) => Some(account),
                    None => match (alike.next(), alike.next()) {
                        (Some(account), None) => Some(account),
                        _ => return Err(format!("{name} has no account named \"{}\". {}", cut(&one_line(word), NAME_CHARS), self.tab_account_names())),
                    },
                }
            }
        };
        let (id, dir, shown) = match other {
            Some(account) => (account.id.clone(), Some(account.dir.clone()), account.name.clone()),
            None => (MAIN.to_string(), None, MAIN.to_string()),
        };
        if dir.as_deref().is_some_and(|dir| !Path::new(dir).is_dir()) {
            return Err(format!("The folder of {name}'s account \"{shown}\" isn't there any more, so no tab is opened with it. {}", self.tab_account_names()));
        }
        match agent {
            Agent::Claude => {
                let now = now_ms() as i64;
                if let Some(end) = self.login_end_of(&id, dir.as_deref()).filter(|end| end.logged_in == Some(false) || end.ends_at.is_some_and(|at| at <= now)) {
                    let said = match end.ends_at.filter(|at| *at <= now && end.logged_in != Some(false)) {
                        Some(at) => {
                            let (year, month, day) = crate::clock::local_date(at as u64);
                            format!("The claude.ai sign-in of Claude's account \"{shown}\" ended on {year}-{month:02}-{day:02}")
                        }
                        None => format!("Claude's account \"{shown}\" isn't signed in"),
                    };
                    return Err(format!(
                        "{said}, so a tab opened with it couldn't work. The user signs it in again in Pitwall: Settings › Claude › Accounts. {}",
                        self.tab_account_names()
                    ));
                }
            }
            Agent::Codex => {
                let home = dir.as_ref().map_or_else(|| self.codex_main_home(), PathBuf::from);
                if !crate::codex_usage::signed_in(&home) {
                    return Err(format!(
                        "Codex's account \"{shown}\" isn't signed in, so a tab opened with it couldn't work. The user signs it in in Pitwall: Settings › Agents › Codex. {}",
                        self.tab_account_names()
                    ));
                }
            }
        }
        Ok(id)
    }

    /// Waits until the agent of one of the tabs asked for is no longer at work (its turn over, a
    /// dialog shown, its agent ended, the tab closed) or `seconds` passed (`WAIT_MAX` at most), and
    /// tells where each stands. Looked at every `WAIT_EVERY`, never under the lock.
    fn radio_tab_wait(self: &Arc<Self>, project: &ProjectView, args: &Value) -> Outcome {
        let mut asked = ids(args, "tabs");
        if asked.is_empty() {
            asked = ids(args, "tab");
        }
        let mut once = std::collections::HashSet::new();
        asked.retain(|id| once.insert(*id));
        asked.truncate(TABS_LISTED_MAX);
        if asked.is_empty() {
            return refused("`tabs` lists the ids of the tabs to wait for, as tab_list gives them.");
        }
        let seconds = args.get("seconds").and_then(Value::as_u64).unwrap_or(WAIT_DEFAULT).clamp(1, WAIT_MAX);
        let started = Instant::now();
        let deadline = started + Duration::from_secs(seconds);
        loop {
            let tabs: Vec<TerminalView> = self.radio_tabs(project).into_iter().filter(|view| asked.contains(&view.id)).collect();
            let gone: Vec<u64> = asked.iter().copied().filter(|id| !tabs.iter().any(|view| view.id == *id)).collect();
            let seen = self.radio_seen(tabs);
            let done = !gone.is_empty() || seen.iter().any(|tab| !tab.working);
            if done || Instant::now() >= deadline {
                return waited(&asked, &gone, &seen, done, started.elapsed());
            }
            thread::sleep(WAIT_EVERY);
        }
    }

    /// What the agent of a tab last said: its last answer, read from its session's log now and
    /// kept nowhere (`Core::last_message`).
    fn radio_tab_result(self: &Arc<Self>, project: &ProjectView, args: &Value) -> Outcome {
        let Some(id) = args.get("tab").and_then(Value::as_u64) else {
            return refused("`tab` is the tab's id, as tab_list gives it.");
        };
        let Some(tab) = self.radio_tab_of(project, id).map(|view| self.radio_seen(vec![view])).and_then(|mut seen| seen.pop()) else {
            return refused(NO_TAB);
        };
        let name = named(&tab.view);
        let Some((_, session)) = tab.session else {
            return refused(format!("No agent's session runs in tab {id} \"{name}\" or ran there while Pitwall watched, so there is no answer to read."));
        };
        let head = format!("Tab {id} \"{name}\", {}.", tab.state);
        let reply = match self.last_message(&session) {
            Some(said) => {
                let lines: Vec<&str> = said.lines().collect();
                format!("{head} Its last answer:\n{}", fitted(&lines).0)
            }
            None => format!("{head} Its session has no answer yet."),
        };
        (Reply::ok(reply), CallResult::TabRead { name: tab.view.name })
    }

    /// A tab renamed, as the user renames one: it keeps that name from then on.
    fn radio_tab_rename(&self, project: &ProjectView, args: &Value) -> Outcome {
        let Some(id) = args.get("tab").and_then(Value::as_u64) else {
            return refused("`tab` is the tab's id, as tab_list gives it.");
        };
        let Some(name) = text(args, "name").map(tab_name).filter(|name| !name.is_empty()) else {
            return refused("`name` is the tab's new name.");
        };
        let Some(view) = self.radio_tab_of(project, id) else {
            return refused(NO_TAB);
        };
        if view.elevated {
            return refused(ADMIN);
        }
        self.rename_terminal(id, &name);
        let name = self.radio_tab_of(project, id).map_or(name, |view| view.name);
        (Reply::ok(format!("Tab {id} is \"{}\" now.", cut(&one_line(&name), NAME_CHARS))), CallResult::TabRenamed { name })
    }

    /// A tab pinned at the start of its row, or unpinned, as its menu does.
    fn radio_tab_pin(&self, project: &ProjectView, args: &Value) -> Outcome {
        let Some(id) = args.get("tab").and_then(Value::as_u64) else {
            return refused("`tab` is the tab's id, as tab_list gives it.");
        };
        let pinned = args.get("pinned").and_then(Value::as_bool).unwrap_or(true);
        let Some(view) = self.radio_tab_of(project, id) else {
            return refused(NO_TAB);
        };
        if view.elevated {
            return refused(ADMIN);
        }
        self.pin_terminal(id, pinned);
        let said = if pinned { "pinned" } else { "unpinned" };
        (Reply::ok(format!("Tab {id} \"{}\" is {said}.", named(&view))), CallResult::TabPinned { name: view.name, pinned })
    }

    /// A chat kept from falling asleep, or let sleep again: the caller's own tab when none is
    /// named. A terminal never sleeps.
    fn radio_tab_awake(self: &Arc<Self>, agent: Agent, project: &ProjectView, session: Option<&str>, args: &Value) -> Outcome {
        let awake = args.get("awake").and_then(Value::as_bool).unwrap_or(true);
        let id = match args.get("tab").and_then(Value::as_u64) {
            Some(id) => id,
            None => match self.radio_own_tab(agent, session) {
                Some(id) => id,
                None => return refused("This session runs in none of Pitwall's tabs: name the tab with `tab`, as tab_list gives it."),
            },
        };
        let Some(view) = self.radio_tab_of(project, id) else {
            return refused(NO_TAB);
        };
        let name = named(&view);
        let Some(done) = self.chat_keep_awake(id, awake) else {
            return (Reply::ok(format!("Tab {id} \"{name}\" is a terminal, and a terminal never sleeps: nothing needed doing.")), CallResult::TabAwake { name: view.name, awake });
        };
        let said = match (awake, done) {
            (true, Ok(true)) => format!("Tab {id} \"{name}\" was asleep: it is awake now, and is kept awake until it is let sleep again."),
            (true, Ok(false)) => format!("Tab {id} \"{name}\" is kept awake until it is let sleep again (tab_keep_awake with awake false)."),
            (false, _) => format!("Tab {id} \"{name}\" may fall asleep again once nothing happens in it for a while."),
            (true, Err(error)) => return refused(format!("Tab {id} \"{name}\" is kept awake, but couldn't be woken now: {error}")),
        };
        (Reply::ok(said), CallResult::TabAwake { name: view.name, awake })
    }
}

/// `tab_wait`'s answer: where each tab stands, and what to do next.
fn waited(asked: &[u64], gone: &[u64], seen: &[Seen], done: bool, waited: Duration) -> Outcome {
    let head = match (done, waited.as_secs()) {
        (true, 0) => "Now:".to_string(),
        (true, secs) => format!("After {secs} s:"),
        (false, secs) => format!("Still at work after {secs} s:"),
    };
    let mut lines = vec![head];
    for id in asked {
        if gone.contains(id) {
            lines.push(format!("- tab {id}: closed, or no such tab in this project"));
        } else if let Some(tab) = seen.iter().find(|tab| tab.view.id == *id) {
            lines.push(format!("- tab {id} \"{}\": {}", named(&tab.view), tab.state));
        }
    }
    if seen.iter().any(|tab| tab.dialog) {
        lines.push("The radio answers no dialog: tell the user, who answers it in Pitwall.".into());
    }
    if seen.iter().any(|tab| !tab.working && !tab.dialog && tab.session.is_some()) {
        lines.push("Read what an agent said with tab_result.".into());
    }
    if seen.iter().any(|tab| tab.view.kind == Agent::Codex.tab_kind() && tab.session.is_none() && tab.working) {
        lines.push("A Codex tab that stays \"starting\" may be one Pitwall can't follow: its hook isn't trusted yet in that account's Codex (/hooks).".into());
    }
    if !done {
        lines.push("Call tab_wait again to go on waiting.".into());
    }
    let name = seen.first().map(|tab| tab.view.name.clone()).unwrap_or_default();
    (Reply::ok(lines.join("\n")), CallResult::TabWaited { name })
}
