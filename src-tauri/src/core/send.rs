//! One message to several tabs: what the terminal panel's send box (`TerminalSend.vue`) typed
//! once, written into each of the project's tabs picked. A message is never an answer: each tab is
//! judged right before it is written to (`Core::judge`), from what the core holds of it then, and
//! nothing reaches one whose agent shows a dialog (a permission prompt, a question, Claude Code's
//! own `waiting`), whose agent's state can't be read (Codex's hook unheard, an agent starting),
//! whose agent ended (a shell now, for words meant for the agent), whose shell runs a program, or
//! that is an administrator's or the laps' own. A Return that lands in a dialog approves what it
//! asks, silently and for good.
//!
//! The agent a tab runs is told by the session that runs in it (its process under the tab's
//! shell), not by the tab's kind: Claude's from `~/.claude/sessions` read afresh, Codex's as its
//! hook tied it. An agent takes the text as a paste and its Return a moment later, judged again
//! first; a shell takes it as lines, each run as the empty box runs one; a chat as its next
//! message. The text is held by nothing here: written and dropped, never kept or logged, and what
//! comes back names each tab and why it was left out, never the text.

use std::thread;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use pitwall_hold::proto::Owner;

use super::sessions::Running;
use super::*;
use crate::chat::wire::{ChatOutgoing, OutImage};
use crate::claude::TurnKind;

/// How long after its paste an agent is given its Return: in the same read as the paste it would
/// be taken as part of the paste (and no message sent).
pub(super) const ENTER_AFTER: Duration = Duration::from_millis(200);
/// How many times more Codex's processes are read when its hook told of something meanwhile.
const HEARD_AGAIN: usize = 3;
/// The most of a message that is sent, as of the empty box's first prompt.
pub(super) const SEND_BYTES: usize = 100_000;

/// Why a tab was given nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SendSkip {
    /// The tab closed.
    Gone,
    /// One of the laps' own (`TerminalView::apart`).
    Laps,
    /// An administrator's shell.
    Admin,
    /// Its agent shows a dialog: a permission prompt, a question, a plan to approve.
    Dialog,
    /// Where its Claude stands can't be read: Claude Code tells no status and no hook does.
    Unknown,
    /// Where its Codex stands can't be read: Pitwall's hook says nothing of it now
    /// (`CodexWatch::hook_word`), so a dialog of its would go unseen. The window says it as
    /// `Unknown`.
    #[serde(rename = "unknown")]
    Unhooked,
    /// Its Claude runs with no session yet: it is starting, or asks something before one begins
    /// (the folder's trust, a sign-in). The window says it as `Unknown`.
    #[serde(rename = "unknown")]
    Starting,
    /// The agent it was opened for ended: its shell is at its prompt, or runs something else.
    Ended,
    /// Its shell runs a program.
    Busy,
    /// It couldn't take it: a chat whose process doesn't run.
    Failed,
    /// Its agent's session rests (`rest.rs`): its process was ended to free memory, and a key
    /// typed into the tab starts it again.
    Resting,
}

/// What became of one tab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SendResult {
    pub id: u64,
    /// Why it was given nothing; none: it was written to.
    pub skipped: Option<SendSkip>,
    /// Its text stands in the agent's input without its Return (a dialog opened in between): it is
    /// never written a second time (`canvas.rs`).
    #[serde(skip)]
    pub pasted: bool,
}

/// How a tab takes the message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Way {
    /// An agent at its prompt, or at work (it queues what comes): a paste, then a Return.
    Paste,
    /// A shell at its prompt: each line, then a Return.
    Lines,
    /// A chat: its next message.
    Chat,
}

/// What a tab is judged by: the running sessions as just read.
pub(super) struct Reads {
    /// Each agent's running sessions; one that is off, or whose can't be told, isn't there.
    running: HashMap<Agent, HashMap<String, Running>>,
    /// The process table, read once for the tabs that need it.
    pass: process::PassTable,
}

impl Reads {
    /// The sessions that run under `shell`, each with its agent.
    pub(super) fn running_under(&self, shell: u32) -> impl Iterator<Item = (Agent, &Running)> {
        self.running.iter().flat_map(move |(agent, running)| running.values().filter(move |run| run.lineage.contains(&shell)).map(move |run| (*agent, run)))
    }
}

/// Whom keys judged able to go into a tab are for (`Core::judge_keys`): its agent, which held the
/// terminal then, or the tab as it stands (its shell, or a program run in it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum KeysFor {
    Agent(Owner),
    Tab,
}

impl KeysFor {
    pub(super) fn owner(self) -> Option<Owner> {
        match self {
            KeysFor::Agent(owner) => Some(owner),
            KeysFor::Tab => None,
        }
    }
}

/// The message as it is written: line ends as `\n`, no control character but a tab, trimmed and
/// cut to `SEND_BYTES` on a character's boundary; none when nothing is left.
pub(super) fn message(text: &str) -> Option<String> {
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let text: String = text.chars().filter(|&c| c == '\n' || c == '\t' || !c.is_control()).collect();
    let mut text = text.trim().to_string();
    if text.is_empty() {
        return None;
    }
    if text.len() > SEND_BYTES {
        let mut end = SEND_BYTES;
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        text.truncate(end);
    }
    Some(text)
}

/// A paste as a terminal app's own is: its lines in brackets (the text holds no escape that could
/// end them early: `message` took every control character out).
pub(super) fn pasted(text: &str) -> String {
    format!("\x1b[200~{}\x1b[201~", text.replace('\n', "\r"))
}

/// Lines a shell runs, as the empty box gives it one: a tab character would complete there.
fn lines(text: &str) -> String {
    format!("{}\r", text.replace('\t', " ").replace('\n', "\r"))
}

/// A session waits on the user with a dialog open: a question or a permission prompt.
pub(super) fn asks(state: &SessionState) -> bool {
    state.phase == SessionPhase::Waiting && state.turn.is_some_and(|turn| matches!(turn.kind, TurnKind::Asking | TurnKind::Permission))
}

impl Core {
    /// Writes `text` into each of tabs `ids` that may take it, and says of each what became of it,
    /// in the order asked. Off the main thread: an agent's Return waits a moment.
    pub fn send_to_tabs(self: &Arc<Self>, ids: &[u64], text: &str) -> Result<Vec<SendResult>, String> {
        let text = message(text).ok_or_else(|| t!("terminal.send.nothing"))?;
        Ok(self.send_with(ids, &text, || self.reads_now()))
    }

    /// `text` into tab `id` for the agent that runs in it, and for nothing else: a tab whose agent
    /// ended, whatever it was opened as, is told as `Ended`, its shell given no line of it. None
    /// when there is nothing to write. Off the main thread, as `send_to_tabs`.
    pub(super) fn send_to_agent(self: &Arc<Self>, id: u64, text: &str) -> Option<SendResult> {
        let text = message(text)?;
        self.send_as(&[id], &text, false, || self.reads_now()).pop()
    }

    /// `text` and the picture `image` (a `data:` address) into tab `id` for the agent that runs in
    /// it (`captures.rs`): in a chat inside its message, in a terminal as a file whose path is
    /// pasted before the text, as a phone's images are (`prompt_images::pasted`). Never into a
    /// shell, nor to any session but `wanted`, which must run there both before the paste and before
    /// the Return: another agent may have been started in the tab since. A tab that takes nothing now
    /// is given nothing and no file is left; judged again before the Return as `send_as` does. Off
    /// the main thread.
    pub(super) fn send_picture(self: &Arc<Self>, id: u64, wanted: (Agent, &str), text: &str, image: &str, read: impl Fn() -> Reads) -> Result<SendResult, String> {
        let text = message(text).unwrap_or_default();
        let (kind, bytes) = board::decode_image(image)?;
        let result = |skipped, typed| Ok(SendResult { id, skipped, pasted: typed });
        let judged = |reads: &mut Reads| match self.judge(id, reads) {
            Ok(Way::Paste | Way::Chat) if !self.runs_only(id, wanted, reads) => Err(SendSkip::Ended),
            way => way,
        };
        let mut reads = read();
        match judged(&mut reads) {
            Err(skip) => return result(Some(skip), false),
            Ok(Way::Lines) => return result(Some(SendSkip::Ended), false),
            Ok(Way::Chat) => {
                let images = vec![OutImage { media_type: kind.mime().into(), data: BASE64.encode(bytes) }];
                let message = ChatOutgoing { text, images, documents: Vec::new(), priority: "next".into(), pasted: false, words: None, mode: None };
                return result(self.chat_send(id, message).err().map(|_| SendSkip::Failed), false);
            }
            Ok(Way::Paste) => {}
        }
        let (dir, files) = self.save_images(&[image.to_string()])?;
        if !self.write_agent(id, &format!("{}{}", prompt_images::pasted(wanted.0, &files), pasted(&text)), &reads) {
            let _ = std::fs::remove_dir_all(dir);
            return result(Some(SendSkip::Ended), false);
        }
        thread::sleep(ENTER_AFTER);
        let mut reads = read();
        match judged(&mut reads) {
            Ok(Way::Paste) if self.write_agent(id, "\r", &reads) => result(None, false),
            Ok(Way::Paste) => result(Some(SendSkip::Ended), true),
            // What was pasted waits in its input, its file with it.
            other => result(Some(other.err().unwrap_or(SendSkip::Unknown)), true),
        }
    }

    /// Whether tab `id` runs the session `wanted` and no other, as `reads` says.
    fn runs_only(&self, id: u64, (agent, session): (Agent, &str), reads: &Reads) -> bool {
        let chat = self.lock().terminal_list.iter().find(|view| view.id == id).and_then(|view| view.chat.clone());
        if let Some(chat) = chat {
            return chat.agent == agent && chat.session.as_deref() == Some(session);
        }
        let Some(shell) = self.terminal_shells().into_iter().find(|(_, tab, _)| *tab == id).map(|(shell, ..)| shell) else {
            return false;
        };
        let mut runs = false;
        for (theirs, running) in &reads.running {
            for (held, _) in running.iter().filter(|(_, run)| run.lineage.contains(&shell)) {
                if *theirs != agent || held != session {
                    return false;
                }
                runs = true;
            }
        }
        runs
    }

    /// The running sessions now, read afresh (`running_afresh`), and again once what Codex's hook
    /// just wrote was heard, which the watcher takes in only a moment later.
    /// Codex runs its hook before it shows a permission's dialog, so one on screen is heard here,
    /// a new session's of the same process too; heard again after the processes were read, for one
    /// that opened meanwhile. Not with the core or a watch locked.
    pub(super) fn reads_now(self: &Arc<Self>) -> Reads {
        let read = || self.running_by(|_| true, Self::running_afresh);
        self.hear_codex();
        let mut running = read();
        for _ in 0..HEARD_AGAIN {
            if !self.hear_codex() {
                break;
            }
            running = read();
        }
        Reads { running, pass: None }
    }

    /// `send_to_tabs` with the readings `read` gives: once before the tabs are written to, and once
    /// more before the agents' Return.
    pub(super) fn send_with(self: &Arc<Self>, ids: &[u64], text: &str, read: impl Fn() -> Reads) -> Vec<SendResult> {
        self.send_as(ids, text, true, read)
    }

    /// `send_with`, a shell given its lines only while `shells`.
    fn send_as(self: &Arc<Self>, ids: &[u64], text: &str, shells: bool, read: impl Fn() -> Reads) -> Vec<SendResult> {
        let mut seen = HashSet::new();
        let ids: Vec<u64> = ids.iter().copied().filter(|id| seen.insert(*id)).collect();
        let mut results = Vec::with_capacity(ids.len());
        let mut reads = read();
        let mut waiting = Vec::new();

        for id in ids {
            let skipped = match self.judge(id, &mut reads) {
                Ok(Way::Paste) if self.write_agent(id, &pasted(text), &reads) => {
                    waiting.push(id);
                    None
                }
                Ok(Way::Paste) => Some(SendSkip::Ended),
                Ok(Way::Lines) if !shells => Some(SendSkip::Ended),
                Ok(Way::Lines) => {
                    self.write_terminal(id, &lines(text));
                    None
                }
                Ok(Way::Chat) => {
                    let message = ChatOutgoing { text: text.to_string(), images: Vec::new(), documents: Vec::new(), priority: "next".into(), pasted: false, words: None, mode: None };
                    self.chat_send(id, message).err().map(|_| SendSkip::Failed)
                }
                Err(skip) => Some(skip),
            };
            results.push(SendResult { id, skipped, pasted: false });
        }

        // The agents' Return, once the paste was read apart; judged again, so that a dialog that
        // opened meanwhile never takes it. The paste then waits in its input.
        if !waiting.is_empty() {
            thread::sleep(ENTER_AFTER);
            let mut reads = read();
            for id in waiting {
                match self.judge(id, &mut reads) {
                    Ok(Way::Paste) if self.write_agent(id, "\r", &reads) => {}
                    other => {
                        if let Some(result) = results.iter_mut().find(|result| result.id == id) {
                            result.pasted = true;
                            result.skipped = Some(match other {
                                Ok(Way::Paste) => SendSkip::Ended,
                                other => other.err().unwrap_or(SendSkip::Unknown),
                            });
                        }
                    }
                }
            }
        }
        results
    }

    /// Whether a phone's raw keys (its write grant, `phone/`) may go into tab `id` now: as a
    /// message may (`judge`), and a shell that runs a program too, since the keys are for it; an
    /// agent's tab whose agent ended, now a shell, only while `shells` lets shells go to the
    /// phone. Never a dialog, an agent that can't be told or is starting, a chat (its messages go
    /// as a chat's), an administrator's tab or one of the laps'.
    ///
    /// Whom they are for, none when they may not go: keys for an agent never reach the shell it
    /// leaves (`Held::write_for`).
    pub(super) fn judge_keys(self: &Arc<Self>, id: u64, shells: bool) -> Option<KeysFor> {
        let mut reads = self.reads_now();
        match self.judge(id, &mut reads) {
            Ok(Way::Paste) => self.keys_for(id, &reads),
            Ok(Way::Lines) | Err(SendSkip::Busy | SendSkip::Resting) => Some(KeysFor::Tab),
            Err(SendSkip::Ended) => shells.then_some(KeysFor::Tab),
            _ => None,
        }
    }

    /// The agent that runs in tab `id` now, read afresh, when it shows a dialog: whom its answer is
    /// for.
    pub(super) fn dialog_keys(self: &Arc<Self>, id: u64) -> Option<KeysFor> {
        let mut reads = self.reads_now();
        (self.judge(id, &mut reads) == Err(SendSkip::Dialog)).then(|| self.keys_for(id, &reads)).flatten()
    }

    /// `data` typed into tab `id` for the agent of `reads` that holds its terminal, and for nothing
    /// else; false, nothing written, once its shell holds it again.
    fn write_agent(&self, id: u64, data: &str, reads: &Reads) -> bool {
        let Some(keys) = self.keys_for(id, reads) else {
            return false;
        };
        self.write_terminal_for(id, data, keys.owner());
        true
    }

    /// The agent of `reads` that holds tab `id`'s terminal: its process group in the foreground, or
    /// on Windows its process, which the shell waits for. None when the shell holds it again. One
    /// run in its shell's place (`exec`) ends the tab with it, so its keys need no owner.
    fn keys_for(&self, id: u64, reads: &Reads) -> Option<KeysFor> {
        let shell = self.terminal_shells().into_iter().find(|(_, tab, _)| *tab == id).map(|(shell, ..)| shell)?;
        #[cfg(unix)]
        {
            let group = process::terminal_group(shell).filter(|group| *group > 1)?;
            if group != shell {
                return Some(KeysFor::Agent(Owner { pid: group, stamp: None }));
            }
            reads.running_under(shell).any(|(_, run)| run.pid == shell).then_some(KeysFor::Tab)
        }
        #[cfg(not(unix))]
        {
            let (_, run) = reads.running_under(shell).min_by_key(|(_, run)| run.lineage.iter().position(|pid| *pid == shell))?;
            let stamp = pitwall_hold::meta::stamp(run.pid).ok().flatten()?;
            Some(KeysFor::Agent(Owner { pid: run.pid, stamp: Some(stamp) }))
        }
    }

    /// How tab `id` takes a message now, or why it takes none.
    fn judge(&self, id: u64, reads: &mut Reads) -> Result<Way, SendSkip> {
        self.judge_in(id, reads, false)
    }

    /// `judge`, for a first job (`first_job.rs`): `lap`, that of a lap's run, goes into the run's
    /// own tab, which no other message reaches.
    pub(super) fn judge_in(&self, id: u64, reads: &mut Reads, lap: bool) -> Result<Way, SendSkip> {
        let (kind, apart, elevated, resting, blocked) = {
            let inner = self.lock();
            let view = inner.terminal_list.iter().find(|view| view.id == id).ok_or(SendSkip::Gone)?;
            // Antigravity's hook tells of no dialog: its own word of one counts at once, before it
            // stood long enough to be told and before its conversation is known.
            let blocked = Agent::of_tab(&view.kind) == Some(Agent::Antigravity) && view.program.as_ref().is_some_and(|said| said.state == "blocked");
            (view.kind.clone(), view.apart, view.elevated, view.rest.is_some(), blocked)
        };
        if blocked {
            return Err(SendSkip::Dialog);
        }
        if apart && !lap {
            return Err(SendSkip::Laps);
        }
        if elevated {
            return Err(SendSkip::Admin);
        }
        if resting {
            return Err(SendSkip::Resting);
        }
        if kind == "chat" {
            return match self.chat_asks(id) {
                None => Err(SendSkip::Gone),
                Some(true) => Err(SendSkip::Dialog),
                Some(false) => Ok(Way::Chat),
            };
        }
        if !self.terminal_sessions().contains_key(&id) {
            return Err(SendSkip::Gone);
        }
        // Its shell, a holder's child too (`Session::pid_entry` leaves those out on purpose).
        let shell = self.terminal_shells().into_iter().find(|(_, tab, _)| *tab == id).map(|(shell, ..)| shell);

        // The sessions that run under the tab's shell, whatever the tab was opened for.
        if let Some(shell) = shell {
            let scanned: Vec<SessionState> = self.lock().scanned.clone();
            let mut found = false;
            let mut unknown = None;
            for agent in Agent::ALL {
                for (session, run) in reads.running.get(&agent).into_iter().flatten().filter(|(_, run)| run.lineage.contains(&shell)) {
                    found = true;
                    let state = scanned.iter().find(|state| state.id == *session && state.agent == agent);
                    match agent.module().takes(self, session, run, state) {
                        Ok(()) => {}
                        Err(SendSkip::Dialog) => return Err(SendSkip::Dialog),
                        Err(skip) => unknown = Some(skip),
                    }
                }
            }
            if found {
                return unknown.map_or(Ok(Way::Paste), Err);
            }
        }

        // No session of its: an agent's tab whose agent is only starting, can't be told, or ended.
        if let Some(agent) = Agent::of_tab(&kind) {
            return Err(match self.agent_may_run_with(id, &mut reads.pass) {
                true => agent.module().untold(),
                false => SendSkip::Ended,
            });
        }
        if self.terminal_busy(id, &mut reads.pass) {
            return Err(SendSkip::Busy);
        }
        Ok(Way::Lines)
    }
}

// Real tabs (a login shell each, as the panel opens them) and stand-ins for what runs in them.
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::claude::Turn;

    fn core_in(tmp: &Path) -> Arc<Core> {
        Core::new(
            CoreConfig {
                registry_dir: tmp.join("registry"),
                claude_dir: tmp.join("claude").join("projects"),
                codex_home: tmp.join("codex"),
                antigravity_home: tmp.join("antigravity"),
                settings_file: tmp.join("config").join("settings.json"),
                claude_settings: tmp.join("claude").join("settings.json"),
                legacy_registries: Vec::new(),
                title: "Pitwall".into(),
            },
            Arc::new(|_| {}),
        )
    }

    /// What an agent's stand-in runs, which takes its input as Claude Code does: a paste in its
    /// brackets, sent by the Return after it. The tab's shell itself can't stand in: bash 3.2 (the
    /// login shell of GitHub's macOS runners) knows no bracketed paste.
    const STAND_IN: &str = "'stty -echo; while IFS= read -r line; do case \"$line\" in *\"[200~\"*\"[201~\"*) echo \"cg-$((40+2))\";; esac; done'";

    fn wait_for(mut done: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if done() {
                return true;
            }
            thread::sleep(Duration::from_millis(50));
        }
        false
    }

    /// A session of `agent` running under `shell`, as the readings give one.
    fn running(shell: u32, status: Option<&str>) -> Running {
        Running { pid: 1, entrypoint: Some("cli".into()), cwd: None, started_at: None, status: status.map(str::to_string), status_at: None, lineage: vec![1, shell], app: None }
    }

    /// What the scan holds of a session: waiting with `turn`, or at work.
    fn scanned(id: &str, agent: Agent, turn: Option<TurnKind>, hooked: bool) -> SessionState {
        SessionState {
            id: id.into(),
            agent,
            path: String::new(),
            folder: None,
            title: None,
            phase: if turn.is_some() { SessionPhase::Waiting } else { SessionPhase::Working },
            turn: turn.map(|kind| Turn { kind, at: 1 }),
            since: None,
            hooked,
            ended: false,
            tool: None,
            subagents: 0,
            helping: 0,
            interrupted: false,
            background: None,
            turn_open: false,
        }
    }

    /// A message never reaches a tab whose agent could take it for an answer, or whose shell runs
    /// something: a Return in a dialog approves it for good, and nobody sees it happen. Each case
    /// is a real tab that echoes whatever comes to it, so "nothing written" is what its screen
    /// shows; an idle shell and an agent at its prompt (or at work) do take it, the agent's paste
    /// followed by its Return.
    #[test]
    fn a_message_reaches_only_tabs_that_can_take_it() {
        // (case, the tab's kind, Claude's session in it, Codex's, what the scan says, what it does
        // first, what must come of it)
        type Case = (&'static str, &'static str, Option<Option<&'static str>>, bool, Option<(Agent, Option<TurnKind>, bool)>, &'static str, Option<SendSkip>);
        let cases: [Case; 13] = [
            ("permission", "claude", Some(Some("busy")), false, Some((Agent::Claude, Some(TurnKind::Permission), true)), "", Some(SendSkip::Dialog)),
            ("question", "claude", Some(Some("idle")), false, Some((Agent::Claude, Some(TurnKind::Asking), true)), "", Some(SendSkip::Dialog)),
            ("status waiting", "claude", Some(Some("waiting")), false, None, "", Some(SendSkip::Dialog)),
            ("claude unread", "claude", Some(None), false, None, "", Some(SendSkip::Unknown)),
            ("codex asking", "codex", None, true, Some((Agent::Codex, Some(TurnKind::Permission), true)), "", Some(SendSkip::Dialog)),
            ("codex unhooked", "codex", None, true, None, "", Some(SendSkip::Unhooked)),
            ("codex untied", "codex", None, false, None, "codex", Some(SendSkip::Unhooked)),
            ("agent ended", "claude", None, false, None, "", Some(SendSkip::Ended)),
            ("shell busy", "shell", None, false, None, "sleep", Some(SendSkip::Busy)),
            ("admin", "shell", None, false, None, "admin", Some(SendSkip::Admin)),
            ("laps", "shell", None, false, None, "apart", Some(SendSkip::Laps)),
            ("claude idle", "claude", Some(Some("idle")), false, Some((Agent::Claude, Some(TurnKind::Finished), true)), "agent", None),
            ("claude at work", "claude", Some(Some("busy")), false, None, "agent", None),
        ];
        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path().join("paddock");
        fs::create_dir_all(&project).unwrap();
        let project = project.to_string_lossy().into_owned();

        let core = core_in(tmp.path());
        // Each in a holder of its own, as the app's tabs run on macOS and Linux.
        core.holds.detach_in_tests();
        core.add_project(&project).unwrap();
        let mut tabs = Vec::new();
        for (case, kind, ..) in &cases {
            let tab = core.open_terminal(&project, false, Some((120, 24))).unwrap();
            let shell = core.terminal_shells().into_iter().find(|(_, id, _)| *id == tab.id).map(|(shell, ..)| shell);
            tabs.push((case, tab.id, shell.unwrap()));
            core.lock().terminal_list.iter_mut().find(|view| view.id == tab.id).unwrap().kind = kind.to_string();
        }
        let shell = core.open_terminal(&project, false, Some((120, 24))).unwrap().id;
        let opened = Instant::now();
        let all: Vec<u64> = tabs.iter().map(|(_, id, _)| *id).chain([shell]).collect();
        // Every shell at its prompt, and what each case does first.
        assert!(wait_for(|| all.iter().all(|id| !core.terminal_buffer(*id).data.is_empty() && !core.terminal_busy(*id, &mut None))), "the shells never came to rest");
        for ((_, _, _, _, _, first, _), (_, id, _)) in cases.iter().zip(&tabs) {
            match *first {
                "sleep" => core.write_terminal(*id, "sleep 60\r"),
                "agent" => core.write_terminal(*id, &format!("sh -c {STAND_IN}\r")),
                // A stand-in whose command line names Codex, for a Codex tab its hook never tied.
                "codex" => core.write_terminal(*id, "sh -c 'sleep 60; :' codex-stand-in\r"),
                "admin" => core.mark_elevated(*id),
                "apart" => core.lock().terminal_list.iter_mut().find(|view| view.id == *id).unwrap().apart = true,
                _ => {}
            }
        }
        assert!(wait_for(|| cases.iter().zip(&tabs).filter(|(case, _)| matches!(case.5, "sleep" | "codex" | "agent")).all(|(_, (_, id, _))| core.terminal_busy(*id, &mut None))), "the programs never started");
        // A tab is taken for one whose agent is still starting for a moment after it opens
        // (`STARTING`); only after that is an agent that ended told apart. A shell that comes up
        // fast must not beat it.
        thread::sleep(crate::core::terminal::STARTING.saturating_sub(opened.elapsed()) + Duration::from_millis(50));

        let mut claude = HashMap::new();
        let mut codex_running = HashMap::new();
        let mut states = Vec::new();
        for ((_, _, in_claude, in_codex, state, ..), (_, _, pid)) in cases.iter().zip(&tabs) {
            let session = format!("00000000-0000-4000-8000-{:012}", pid);
            if let Some(status) = in_claude {
                claude.insert(session.clone(), running(*pid, *status));
            }
            if *in_codex {
                codex_running.insert(session.clone(), running(*pid, None));
            }
            if let Some((agent, turn, hooked)) = state {
                states.push(scanned(&session, *agent, *turn, *hooked));
            }
        }
        core.lock().scanned = states;
        let read = || Reads { running: HashMap::from([(Agent::Claude, claude.clone()), (Agent::Codex, codex_running.clone())]), pass: None };

        // Each line a command that leaves its mark when it runs.
        let results = core.send_with(&all, "echo cg-$((6*7))", read);

        let ran = |id: u64| core.terminal_buffer(id).data.contains("cg-42");
        assert!(wait_for(|| ran(shell)), "the idle shell never ran it");
        for ((case, .., want), (_, id, _)) in cases.iter().zip(&tabs) {
            let got = results.iter().find(|result| result.id == *id).unwrap().skipped;
            assert_eq!(got, *want, "{case}");
            if want.is_none() {
                assert!(wait_for(|| ran(*id)), "{case}: the paste and its Return never ran");
            }
        }
        assert_eq!(results.iter().find(|result| result.id == shell).unwrap().skipped, None);
        // What was skipped shows nothing of it, a while after the others ran it.
        thread::sleep(Duration::from_millis(500));
        for ((case, .., want), (_, id, _)) in cases.iter().zip(&tabs) {
            if want.is_some() {
                assert!(!core.terminal_buffer(*id).data.contains("cg-"), "{case}: written to");
            }
        }

        // Nor does a marked picture (`captures.rs`) reach any of them, or a shell at its prompt,
        // and no file of one is left behind; an agent at its prompt takes it.
        let picture = "data:image/png;base64,iVBORw0KGgo=";
        let folder = tmp.path().join("config").join("prompt-images");
        let files = || fs::read_dir(&folder).map(|entries| entries.count()).unwrap_or(0);
        let session = |id: u64| tabs.iter().find(|(_, tab, _)| *tab == id).map(|(_, _, pid)| format!("00000000-0000-4000-8000-{pid:012}")).unwrap_or_default();
        let give_to = |id: u64, agent, session: &str| core.send_picture(id, (agent, session), "picture-mark", picture, read).unwrap();
        let give = |id: u64| give_to(id, Agent::Claude, &session(id));
        for ((case, .., want), (_, id, _)) in cases.iter().zip(&tabs).filter(|((.., want), _)| want.is_some()) {
            assert_eq!((give(*id).skipped, core.terminal_buffer(*id).data.contains("mark")), (*want, false), "{case}: the picture");
        }
        assert_eq!((give(shell).skipped, core.terminal_buffer(shell).data.contains("mark")), (Some(SendSkip::Ended), false), "a shell takes no picture");
        assert_eq!(files(), 0);
        let idle = cases.iter().zip(&tabs).find(|(case, _)| case.0 == "claude idle").unwrap().1 .1;
        // Nor an agent at its prompt that isn't the one it is for.
        for (agent, theirs) in [(Agent::Claude, session(shell)), (Agent::Codex, session(idle))] {
            assert_eq!((give_to(idle, agent, &theirs).skipped, core.terminal_buffer(idle).data.contains("mark"), files()), (Some(SendSkip::Ended), false, 0));
        }
        assert_eq!((give(idle).skipped, files()), (None, 1));

        core.dispose();
    }

    /// A Codex tab is judged by what Pitwall's hook says now of the process that runs in it, at
    /// each of the two looks. What the scan still holds of a session that ended says nothing of
    /// the Codex that opened it again unheard (its hook not trusted), and a permission asked for
    /// between the paste and its Return, by the session there or by a new one of the same process,
    /// is heard before the Return, which would approve it: all silent, and none can be taken back.
    /// What is heard then is told as the watcher tells it, whose event is gone with its file. The
    /// tabs are real, a stand-in named `codex` in each, which says so once a paste was sent by its
    /// Return.
    #[test]
    fn a_codex_tab_takes_a_message_on_its_hooks_word_now() {
        let tmp = tempfile::tempdir().unwrap();
        let (project, bin) = (tmp.path().join("paddock"), tmp.path().join("bin"));
        for dir in [&project, &bin, &tmp.path().join("codex")] {
            fs::create_dir_all(dir).unwrap();
        }
        let codex = bin.join("codex");
        std::os::unix::fs::symlink("/bin/sh", &codex).unwrap();
        let project = project.to_string_lossy().into_owned();

        let core = core_in(tmp.path());
        core.holds.detach_in_tests();
        core.add_project(&project).unwrap();
        core.claude.lock().unwrap().rescan();
        core.follow_codex(std::slice::from_ref(&project));
        let events = core.codex.lock().unwrap().events_dir().to_path_buf();
        let heard = |session: &str, pid: u32, event: &str| {
            crate::hooks::write_event(&events, &format!("event={event}\nsession_id={session}\nppid={pid}\ncwd={project}\ntool_name=shell\n")).unwrap();
        };

        let ids: Vec<u64> = (0..4).map(|_| core.open_terminal(&project, false, Some((120, 24))).unwrap().id).collect();
        for view in core.lock().terminal_list.iter_mut() {
            view.kind = "codex".into();
        }
        assert!(wait_for(|| ids.iter().all(|id| !core.terminal_buffer(*id).data.is_empty() && !core.terminal_busy(*id, &mut None))), "the shells never came to rest");
        for id in &ids {
            core.write_terminal(*id, &format!("'{}' -c {STAND_IN}\r", codex.display()));
        }
        let shells = core.terminal_shells();
        // Each tab's session and the process of its stand-in.
        let mut tabs: Vec<(String, u32)> = Vec::new();
        assert!(
            wait_for(|| {
                let table = process::process_table().unwrap_or_default();
                let under = |shell: u32| table.iter().find(|(_, info)| info.parent == shell && process::is_codex(info)).map(|(pid, _)| *pid);
                tabs = ids.iter().filter_map(|id| under(shells.iter().find(|(_, tab, _)| tab == id)?.0)).map(|pid| (format!("00000000-0000-4000-8000-{pid:012}"), pid)).collect();
                tabs.len() == ids.len()
            }),
            "the stand-ins never started"
        );
        let scanned = |session: &str| core.lock().scanned.iter().find(|state| state.id == session).cloned();

        // All at their prompt, a turn over.
        for (session, pid) in &tabs {
            for event in ["SessionStart", "UserPromptSubmit", "Stop"] {
                heard(session, *pid, event);
            }
        }
        // The second ended, and is open again in a Codex whose hook says nothing: only Codex's own
        // report ties it, after the last scan.
        heard(&tabs[1].0, tabs[1].1, "SessionEnd");
        core.codex_take_events();
        core.refresh_claude();
        assert!(scanned(&tabs[1].0).is_some_and(|state| state.hooked && state.ended), "the scan holds the session that ended");
        assert!(core.codex.lock().unwrap().tie_reported(&tabs[1].0, tabs[1].1));

        // Right after the pastes the third asks for a permission, and so does a new session of the
        // fourth's process (`/new`).
        let other = "00000000-0000-4000-9000-000000000000";
        let looks = std::cell::Cell::new(0);
        let read = || {
            looks.set(looks.get() + 1);
            if looks.get() == 2 {
                heard(&tabs[2].0, tabs[2].1, "PermissionRequest");
                for event in ["SessionStart", "UserPromptSubmit", "PermissionRequest"] {
                    heard(other, tabs[3].1, event);
                }
            }
            core.reads_now()
        };
        let results: Vec<Option<SendSkip>> = core.send_with(&ids, "echo cg-$((6*7))", read).into_iter().map(|result| result.skipped).collect();

        let ran = |id: u64| core.terminal_buffer(id).data.contains("cg-42");
        assert!(wait_for(|| ran(ids[0])), "the idle one never got its message");
        thread::sleep(Duration::from_millis(500));
        let sent: Vec<bool> = ids.iter().map(|id| ran(*id)).collect();
        assert_eq!((results, sent), (vec![None, Some(SendSkip::Unhooked), Some(SendSkip::Dialog), Some(SendSkip::Dialog)], vec![true, false, false, false]));
        // Its file is gone before the watcher looked: what follows a permission request (its
        // notification, its card) follows this read.
        let told: Vec<bool> = [tabs[2].0.as_str(), other].into_iter().map(|session| scanned(session).is_some_and(|state| asks(&state))).collect();
        assert_eq!(told, [true, true], "the requests heard here were told to nobody");
        core.dispose();
    }
}
