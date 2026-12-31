//! An agent's first job where its command line can't hold it: Windows, whose `cmd.exe /K` takes no
//! free text safely (`terminal::start_command`). The tab opens without it and the core holds it, in
//! memory only, until the agent can take it: then it is pasted and its Return follows, as a message
//! goes into an open tab (`send.rs`), judged right before each of the two (`Core::judge_in`). Every
//! way a tab is given a job comes through here (the empty panel's box, a board card, the radio,
//! Delta, a lap), since all of them open their tab through `Core::open_terminal_with`.
//!
//! No Return ever goes on a guess: into a dialog it would answer it (Claude's folder trust says
//! "No, exit" by default). An agent that can't be read (a Codex before its first turn, whose hook
//! has said nothing yet) is given the text without its Return, which waits in its input for the
//! user's; the tab says so (`TerminalView::first`). Even that only while the agent's own program
//! is what reads the tab (`own_alone`): in the console of an update it started, the text's lines
//! would be left to `cmd.exe`, which runs them. Nothing is pasted beside what the user is typing
//! there: it waits until they sent or cleared that. A job that waits longer than a start takes is
//! said too, and the user can take its text.

use std::sync::atomic::Ordering;
use std::sync::Weak;

use super::rest::is_report;
use super::send::{message, pasted, Reads, SendSkip, Way, ENTER_AFTER};
use super::*;

/// How long a tab draws nothing new before its agent counts as up, and as one that shows what it is
/// going to show where it can't be read.
const QUIET: Duration = Duration::from_millis(1000);
const QUIET_UNREAD: Duration = Duration::from_millis(1500);
/// An agent at its prompt that keeps drawing is given its job all the same after this long.
const DRAWS_ON: Duration = Duration::from_secs(8);
/// How long an agent stays unread before its job is only pasted: one that starts is unread too.
/// Longer in the tests, whose machine may be busy enough to stretch a short start past it.
const UNREAD: Duration = Duration::from_secs(if cfg!(test) { 15 } else { 5 });
/// How long no agent is found in the tab before its job is let go: a slow start isn't an end.
const NEVER_CAME: Duration = Duration::from_secs(20);
/// How long a job waits before the tab says so.
const HELD: Duration = Duration::from_secs(if cfg!(test) { 25 } else { 12 });
/// What stands in the command line of a program that installs or updates another.
const INSTALLS: [&str; 11] = ["install", "update", "upgrade", "npm-cli", "npm.cmd", "pnpm", "yarn", "brew", "winget", "scoop", "choco"];

/// Where a first job stands, as the tab's view says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FirstStand {
    /// Held until its agent can take it.
    Waiting,
    /// Held still, longer than a start takes or beside what the user typed: the tab says so.
    Held,
    /// In its agent's input, without its Return.
    Pasted,
}

/// A tab's first job (`Core::first_jobs`).
pub(super) struct FirstJob {
    text: String,
    /// `Waiting` or `Pasted`.
    stand: FirstStand,
    /// No agent came to take it: only the user takes it now.
    over: bool,
    /// What the user typed there may still stand in the agent's input.
    typing: bool,
    /// It ends with a `\\`, after which a Return is a new line.
    slash: bool,
    /// How many times the user typed there.
    keys: u64,
}

/// What the thread that hands a job over has seen of its tab.
struct Watch {
    began: Instant,
    drawn: (u64, usize),
    since: Instant,
    ready: Option<Instant>,
    unread: Option<Instant>,
    ended: Option<Instant>,
}

/// Whether what is typed sends or clears what stands in the agent's input: a Return or Ctrl+C. Not
/// one with Alt or after a `\` (`slash`: the input ended with one), which is a new line there.
fn sends(data: &str, slash: bool) -> bool {
    data.ends_with('\u{3}') || data.strip_suffix('\r').is_some_and(|before| !before.ends_with(['\x1b', '\\']) && !(before.is_empty() && slash))
}

/// Whether what is typed into a tab leaves something of the user's in the agent's input, `before`
/// being whether something stood there. A lone digit, `y` or `n` answers a dialog on the screen
/// (`asks`); one Esc clears nothing, and what is rubbed out isn't followed: it still counts.
fn leaves_typed(data: &str, before: bool, slash: bool, asks: bool) -> bool {
    if sends(data, slash) {
        return false;
    }
    let new_line = data == "\x1b\r" || data.starts_with("\x1b[13;");
    if data.starts_with('\x1b') && !data.starts_with("\x1b[200~") && !new_line {
        return before;
    }
    before || !(asks && answers(data))
}

/// A lone digit, `y` or `n`.
fn answers(data: &str) -> bool {
    let mut signs = data.chars();
    matches!((signs.next(), signs.next()), (Some('0'..='9' | 'y' | 'n'), None))
}

/// Whether `agent`'s own program is what reads the terminal of `shell`: it runs there, and nothing
/// else does but what started it and the console's host. What it started itself (an MCP server)
/// passes only while the user `touched` nothing there, and never an installer: Codex's own update,
/// picked with a key, runs under it and reads the same console.
fn own_alone(table: &HashMap<u32, process::ProcessInfo>, shell: u32, agent: Agent, touched: bool) -> bool {
    use super::sessions::lineage;

    let under: Vec<(u32, Vec<u32>)> = table.keys().filter(|pid| **pid != shell).map(|pid| (*pid, lineage(table, *pid))).filter(|(_, line)| line.contains(&shell)).collect();
    let owned: Vec<u32> = under.iter().map(|(pid, _)| *pid).filter(|pid| agent.module().is_own(&table[pid])).collect();
    // What the first of them runs under, up to the shell, started it.
    let Some(starters) = under.iter().filter(|(pid, _)| owned.contains(pid)).map(|(_, line)| line).min_by_key(|line| line.len()) else {
        return false;
    };
    under.iter().filter(|(pid, _)| !owned.contains(pid) && !starters.contains(pid)).all(|(pid, line)| {
        let process = &table[pid];
        let name = process.name.to_lowercase();
        if name.starts_with("conhost") || name.starts_with("openconsole") {
            return true;
        }
        let words = process.line.to_lowercase();
        !touched && line.iter().any(|above| owned.contains(above)) && !INSTALLS.iter().any(|word| words.contains(word))
    })
}

/// The text as the agent's input takes it. A `!` at its start would turn Claude's input into a
/// shell's, so the text begins with a word there.
fn plain(text: &str) -> Option<String> {
    let text = message(text)?;
    Some(if text.starts_with('!') { led(&text) } else { text })
}

/// `text` under a word of its own, so that nothing it begins with is read as a command.
pub(super) fn led(text: &str) -> String {
    format!("{}\n{text}", t!("terminal.firstJob.lead"))
}

/// Whether the rows of a tab show a choice to be made: its text would go nowhere there.
fn shows_choice(rows: &[String]) -> bool {
    rows.iter().any(|row| {
        let row = row.trim_start_matches([' ', '│', '┃']);
        let marked = row.strip_prefix(['❯', '›', '>']).map(str::trim_start).is_some_and(|rest| {
            let digits = rest.chars().take_while(char::is_ascii_digit).count();
            digits > 0 && rest[digits..].starts_with(['.', ')'])
        });
        let row = row.to_lowercase();
        marked || row.contains("enter to confirm") || row.contains("enter to continue")
    })
}

/// How long until the next look: often while the agent starts, then less.
fn pace(age: Duration) -> Duration {
    match age.as_secs() {
        0..=60 => Duration::from_millis(300),
        61..=600 => Duration::from_secs(1),
        _ => Duration::from_secs(4),
    }
}

impl Core {
    fn first_jobs(&self) -> MutexGuard<'_, HashMap<u64, FirstJob>> {
        self.first_jobs.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// An agent's first job is typed into its tab rather than given on its command line.
    pub(super) fn types_first(&self) -> bool {
        self.first_typed.load(Ordering::SeqCst)
    }

    /// A tab of `agent` begins its first job by itself, with nobody at the machine: everywhere but
    /// where the job is typed and its agent says nothing of itself before its first turn.
    pub(super) fn begins_alone(&self, agent: Agent) -> bool {
        !self.types_first() || agent.profile().tells_early
    }

    /// Holds `text` for the agent of tab `id`, just opened, and hands it over once it can take it.
    /// `lap`: the tab is a lap's own, whose run gives it.
    pub(super) fn first_hold(self: &Arc<Self>, id: u64, text: &str, lap: bool) {
        let Some(text) = plain(text) else {
            return;
        };
        self.first_jobs().insert(id, FirstJob { text, stand: FirstStand::Waiting, over: false, typing: false, slash: false, keys: 0 });
        self.first_show(id, Some(FirstStand::Waiting));
        let core: Weak<Core> = Arc::downgrade(self);
        thread::spawn(move || {
            let began = Instant::now();
            let mut watch = Watch { began, drawn: (0, 0), since: began, ready: None, unread: None, ended: None };
            loop {
                thread::sleep(pace(began.elapsed()));
                let Some(core) = core.upgrade() else {
                    return;
                };
                if !core.first_step(id, lap, &mut watch) {
                    return;
                }
            }
        });
    }

    /// One look at the tab: its job given, pasted or let go. False once nothing is left to do.
    fn first_step(self: &Arc<Self>, id: u64, lap: bool, watch: &mut Watch) -> bool {
        let Some((text, typing, keys)) = self.first_jobs().get(&id).filter(|job| job.stand == FirstStand::Waiting).map(|job| (job.text.clone(), job.typing, job.keys)) else {
            return false;
        };
        let Some(drawn) = self.terminal_drew(id) else {
            return false;
        };
        if drawn != watch.drawn {
            watch.drawn = drawn;
            watch.since = Instant::now();
        }
        let quiet = |least: Duration| watch.drawn != (0, 0) && watch.since.elapsed() >= least;

        let mut reads = self.reads_now();
        let judged = self.judge_in(id, &mut reads, lap);
        // Only an agent that says itself where it stands is sent its job.
        let ready = matches!(judged, Ok(Way::Paste)) && self.first_told(id, &reads);
        watch.ready = watch.ready.filter(|_| ready).or(ready.then(Instant::now));
        let unread = !ready && matches!(judged, Ok(Way::Paste) | Err(SendSkip::Unhooked | SendSkip::Unknown));
        watch.unread = watch.unread.filter(|_| unread).or(unread.then(Instant::now));
        let ended = matches!(judged, Ok(Way::Lines | Way::Chat) | Err(SendSkip::Ended));
        watch.ended = watch.ended.filter(|_| ended).or(ended.then(Instant::now));

        if watch.ended.is_some_and(|since| since.elapsed() >= NEVER_CAME) {
            // Nothing of it went anywhere: a card given with it goes back, any other text stays
            // the user's to take.
            if self.board_first_lost(id) || lap {
                self.first_let_go(id);
            } else {
                if let Some(job) = self.first_jobs().get_mut(&id) {
                    job.over = true;
                }
                self.first_show(id, Some(FirstStand::Held));
            }
            return false;
        }
        self.first_show(id, Some(if typing || watch.began.elapsed() >= HELD { FirstStand::Held } else { FirstStand::Waiting }));
        if typing {
            return true;
        }
        if watch.ready.is_some_and(|since| quiet(QUIET) || since.elapsed() >= DRAWS_ON) {
            if !self.first_paste(id, &text, keys) {
                return true;
            }
            // A long text is still being read when a short one's Return would come.
            thread::sleep(ENTER_AFTER + Duration::from_millis(text.len() as u64 / 100));
            let mut reads = self.reads_now();
            let sent = matches!(self.judge_in(id, &mut reads, lap), Ok(Way::Paste)) && self.first_told(id, &reads) && self.first_enter(id, keys);
            if !sent {
                let stand = self.first_jobs().get(&id).map(|job| job.stand);
                self.first_show(id, stand);
            }
            return false;
        }
        let shows = || self.terminal_rows(id).is_some_and(|rows| shows_choice(&rows));
        if watch.unread.is_some_and(|since| since.elapsed() >= UNREAD) && quiet(QUIET_UNREAD) && !shows() && self.first_own(id, keys > 0) && self.first_paste(id, &text, keys) {
            self.first_show(id, Some(FirstStand::Pasted));
            return false;
        }
        true
    }

    /// The agent in tab `id` tells itself where it stands: Claude by its session's `status`, which
    /// its hook alone doesn't stand for (it speaks before Claude draws its input).
    fn first_told(&self, id: u64, reads: &Reads) -> bool {
        let Some(shell) = self.terminal_shells().into_iter().find(|(_, tab, _)| *tab == id).map(|(shell, ..)| shell) else {
            return false;
        };
        reads.running_under(shell).all(|(agent, run)| !agent.profile().tells_early || run.status.is_some())
    }

    /// The own program of tab `id`'s agent reads what is typed there (`own_alone`), as the processes
    /// stand now; not when they can't be read.
    fn first_own(&self, id: u64, touched: bool) -> bool {
        let agent = self.lock().terminal_list.iter().find(|view| view.id == id).and_then(TerminalView::agent);
        let shell = self.terminal_shells().into_iter().find(|(_, tab, _)| *tab == id).map(|(shell, ..)| shell);
        let (Some(agent), Some(shell), Some(table)) = (agent, shell, process::process_table()) else {
            return false;
        };
        own_alone(&table, shell, agent, touched)
    }

    /// `text` pasted into tab `id`'s input, unless the user typed there since the look (`keys`).
    fn first_paste(&self, id: u64, text: &str, keys: u64) -> bool {
        let mut jobs = self.first_jobs();
        let Some(job) = jobs.get_mut(&id).filter(|job| job.keys == keys) else {
            return false;
        };
        job.stand = FirstStand::Pasted;
        self.tab_input(id, &pasted(text));
        true
    }

    /// Its Return, unless the user typed there since: the job is given.
    fn first_enter(&self, id: u64, keys: u64) -> bool {
        {
            let mut jobs = self.first_jobs();
            if jobs.get(&id).is_none_or(|job| job.keys != keys) {
                return false;
            }
            jobs.remove(&id);
            self.tab_input(id, "\r");
        }
        self.first_show(id, None);
        true
    }

    /// `data` is typed into tab `id`: what the user has there holds its first job back, and their
    /// Return sends one that was only pasted.
    pub(super) fn first_keys(&self, id: u64, data: &str) {
        if is_report(data) || !self.first_jobs().contains_key(&id) {
            return;
        }
        let asks = answers(data) && self.terminal_rows(id).is_some_and(|rows| shows_choice(&rows));
        let sent = {
            let mut jobs = self.first_jobs();
            let Some(job) = jobs.get_mut(&id) else {
                return;
            };
            job.keys += 1;
            let sent = job.stand == FirstStand::Pasted && sends(data, job.slash);
            job.typing = leaves_typed(data, job.typing, job.slash, asks);
            job.slash = data.ends_with('\\');
            if sent {
                jobs.remove(&id);
            }
            sent
        };
        if sent {
            self.first_show(id, None);
        }
    }

    /// Tab `id`'s first job is still held (`Waiting`).
    pub(super) fn first_waits(&self, id: u64) -> bool {
        self.first_jobs().get(&id).is_some_and(|job| job.stand == FirstStand::Waiting)
    }

    /// Tab `id` holds nothing but a first job not given yet: no one typed there.
    pub(super) fn first_untouched(&self, id: u64) -> bool {
        self.first_jobs().get(&id).is_some_and(|job| job.stand == FirstStand::Waiting && job.keys == 0)
    }

    /// No agent came for tab `id`'s first job: only its text is left there.
    pub(super) fn first_over(&self, id: u64) -> bool {
        self.first_jobs().get(&id).is_some_and(|job| job.over)
    }

    /// The text of tab `id`'s first job, taken by the user to paste it where they want: Pitwall
    /// gives it no more.
    pub fn take_first_job(&self, id: u64) -> Option<String> {
        let job = {
            let mut jobs = self.first_jobs();
            jobs.get(&id).filter(|job| job.stand == FirstStand::Waiting)?;
            jobs.remove(&id)
        };
        self.first_show(id, None);
        job.map(|job| job.text)
    }

    /// Lets go of tab `id`'s first job (its tab closed, its run over); true when it never went.
    pub(super) fn first_let_go(&self, id: u64) -> bool {
        let job = self.first_jobs().remove(&id);
        if job.is_some() {
            self.first_show(id, None);
        }
        job.is_some_and(|job| job.stand == FirstStand::Waiting)
    }

    fn first_show(&self, id: u64, stand: Option<FirstStand>) {
        let changed = {
            let mut inner = self.lock();
            match inner.terminal_list.iter_mut().find(|view| view.id == id && view.first != stand) {
                Some(view) => {
                    view.first = stand;
                    true
                }
                None => false,
            }
        };
        if changed {
            self.notify();
        }
    }

    #[cfg(all(test, unix))]
    pub(super) fn type_first_in_tests(&self) {
        self.first_typed.store(true, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod word_tests {
    use super::*;

    /// What a card or a prompt begins with never runs as a command, and what the user typed is
    /// told from what the terminal says of itself.
    #[test]
    fn a_first_job_runs_no_command_and_waits_for_what_is_typed() {
        assert!(!plain("  !rm -rf x").unwrap().starts_with('!'));
        assert!(!led("/clear").starts_with('/'));
        assert_eq!(plain("a \"b\" %PATH% & | ç\r\n\u{1b}[201~d\0").unwrap(), "a \"b\" %PATH% & | ç\n[201~d");
        assert_eq!(plain(" \n"), None);

        for (data, before, after) in [("a", false, true), ("1", false, true), ("y", true, true), ("\x1b[A", false, false), ("\x1b[A", true, true), ("\r", true, false), ("\u{3}", true, false), ("\x1b", true, true), ("\x1b", false, false), ("\x1b\r", true, true), ("\x1b\r", false, true), ("\u{7f}", true, true), ("\x1b[200~a\x1b[201~", false, true), ("ab\r", false, false), ("ab\\\r", false, true)] {
            assert_eq!(leaves_typed(data, before, false, false), after, "{data:?} {before}");
        }
        assert!(!leaves_typed("1", false, false, true), "a dialog's answer");
        assert!(leaves_typed("\r", true, true, false), "a new line after a backslash");
        assert!(!sends("\x1b\r", false) && !sends("\r", true) && sends("\r", false));
    }

    /// Text pasted into the console of an agent's own update would be left to `cmd.exe`, which runs
    /// its lines: only the agent's own program, reading its tab, is given one.
    #[test]
    fn only_the_agents_own_program_is_pasted_into() {
        let table = |rows: &[(u32, u32, &str, &str)]| -> HashMap<u32, process::ProcessInfo> {
            rows.iter().map(|&(pid, parent, name, line)| (pid, process::ProcessInfo { parent, line: line.into(), name: name.into(), program: name.into() })).collect()
        };
        let shell = (10, 5, "cmd.exe", "cmd.exe /K codex");
        let shim = (11, 10, "node.exe", r"node C:\npm\node_modules\@openai\codex\bin\codex.js");
        let own = (12, 11, "codex.exe", r"C:\npm\codex.exe");
        let host = (13, 12, "conhost.exe", "conhost.exe 0x4");
        let server = (14, 12, "node.exe", "node mcp-server.js");
        let update = (15, 12, "node.exe", "node npm-cli.js install -g @openai/codex");
        let alone = |rows: &[(u32, u32, &str, &str)], touched| own_alone(&table(rows), 10, Agent::Codex, touched);
        assert!(alone(&[shell, shim, own, host], true) && alone(&[shell, shim, own, server], false));
        assert!(!alone(&[shell, shim, own, server], true), "what it runs after a key can't be told");
        assert!(!alone(&[shell, shim, own, update], false) && !alone(&[shell, shim, own, update], true));
        assert!(!alone(&[shell, shim], false), "still starting");
        assert!(!alone(&[shell, (15, 10, "node.exe", "node npm-cli.js install -g @openai/codex")], false), "the update alone");
        assert!(!alone(&[shell, shim, own, (16, 10, "python.exe", "python")], false), "another program");
        assert!(!alone(&[(9, 5, "cmd.exe", ""), (12, 9, "codex.exe", "codex.exe")], false), "another tab's");
    }

    #[test]
    fn a_choice_on_the_screen_is_told_from_an_input() {
        let rows = |text: &str| text.lines().map(str::to_string).collect::<Vec<_>>();
        assert!(shows_choice(&rows("Do you trust this folder?\n› 1. Yes, continue\n  2. No, quit")));
        assert!(shows_choice(&rows("│ ❯ 1. Yes │")) && shows_choice(&rows("❯ No, exit\nEnter to confirm · Esc to cancel")));
        assert!(!shows_choice(&rows("› Ask Codex to do anything\n  ? for shortcuts")) && !shows_choice(&rows("1. first\n> 24 hours")));
    }
}

// Real tabs (a login shell each) with a stand-in for the agent in them, Windows' way switched on.
#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// Takes its input as an agent does (a paste in its brackets, sent by the Return after it) and
    /// says what it was sent.
    const STAND_IN: &str = "stty -echo; echo up; while IFS= read -r line; do case \"$line\" in *\"[200~\"*\"[201~\"*) echo \"cg-$((40+2))\";; *) echo \"key-$((40+2))\";; esac; done";
    const TEXT: &str = "do the first job";

    fn wait_for(limit: u64, done: impl FnMut() -> bool) -> bool {
        process::wait_until(Duration::from_secs(limit), done)
    }

    /// The Return of a first job goes only to an agent that says it is at its prompt: never while
    /// it starts or asks (its folder's trust, a permission that opened right after the paste), and
    /// never where it can't be read, where the text waits for the user's own Return. Nothing is
    /// pasted beside what the user is typing. All silent, and a Return in a dialog can't be taken
    /// back.
    #[test]
    fn a_typed_first_job_is_sent_only_to_an_agent_at_its_prompt() {
        let tmp = tempfile::tempdir().unwrap();
        let (project, bin) = (tmp.path().join("paddock"), tmp.path().join("bin"));
        let sessions = tmp.path().join("claude").join("sessions");
        for dir in [&project, &bin, &sessions, &tmp.path().join("codex")] {
            fs::create_dir_all(dir).unwrap();
        }
        for name in ["claude", "codex", "npm"] {
            std::os::unix::fs::symlink("/bin/sh", bin.join(name)).unwrap();
        }
        let project_dir = project.clone();
        let project = project.to_string_lossy().into_owned();
        let core = Core::new(
            CoreConfig {
                registry_dir: tmp.path().join("registry"),
                claude_dir: tmp.path().join("claude").join("projects"),
                codex_home: tmp.path().join("codex"),
                antigravity_home: tmp.path().join("antigravity"),
                settings_file: tmp.path().join("config").join("settings.json"),
                claude_settings: tmp.path().join("claude").join("settings.json"),
                legacy_registries: Vec::new(),
                title: "Pitwall".into(),
            },
            Arc::new(|_| {}),
        );
        core.holds.detach_in_tests();
        core.type_first_in_tests();
        core.add_project(&project).unwrap();
        core.claude.lock().unwrap().rescan();
        core.follow_codex(std::slice::from_ref(&project));

        // plain: starts, asks, then at its prompt; typing: the user types meanwhile; asked: a dialog
        // opens between the paste and its Return; lap: a lap's own tab; unread: Codex; update:
        // Codex's own, reading the tab in its place.
        let cases = ["plain", "typing", "asked", "lap", "unread", "update"];
        let tabs: Vec<u64> = cases.iter().map(|_| core.open_terminal(&project, false, Some((120, 24))).unwrap().id).collect();
        assert!(wait_for(60, || tabs.iter().all(|id| !core.terminal_buffer(*id).data.is_empty() && !core.terminal_busy(*id, &mut None))), "the shells never came to rest");
        for (case, id) in cases.iter().zip(&tabs) {
            let agent = if matches!(*case, "unread" | "update") { "codex" } else { "claude" };
            {
                let mut inner = core.lock();
                let view = inner.terminal_list.iter_mut().find(|view| view.id == *id).unwrap();
                view.kind = agent.into();
                view.apart = *case == "lap";
            }
            let line = if *case == "update" {
                fs::write(project_dir.join("update.sh"), STAND_IN).unwrap();
                format!("'{}' -c \"'{}' update.sh install -g @openai/codex; :\"\r", bin.join(agent).display(), bin.join("npm").display())
            } else {
                format!("'{}' -c '{STAND_IN}'\r", bin.join(agent).display())
            };
            core.write_terminal(*id, &line);
        }
        let shows = |at: usize, text: &str| core.terminal_buffer(tabs[at]).data.contains(text);
        // The stand-in's own words, whole: a shell's prompt may hold a "-42" of its machine's name.
        let sent = |at: usize| shows(at, "cg-42") || shows(at, "key-42");
        assert!(wait_for(60, || (0..tabs.len()).all(|at| core.terminal_buffer(tabs[at]).data.lines().any(|line| line.rsplit('\r').next().is_some_and(|line| line.trim() == "up")))), "the stand-ins never started");
        let shells = core.terminal_shells();
        let table = process::process_table().unwrap();
        let pids: Vec<u32> = tabs.iter().map(|id| {
            let shell = shells.iter().find(|(_, tab, _)| tab == id).unwrap().0;
            *table.iter().find(|(_, info)| info.parent == shell).unwrap().0
        }).collect();
        let says = |at: usize, status: &str| {
            let id = format!("00000000-0000-4000-8000-{:012}", pids[at]);
            let now = now_ms();
            fs::write(sessions.join(format!("{}.json", pids[at])), format!(r#"{{"pid":{},"sessionId":"{id}","cwd":"{project}","startedAt":{now},"entrypoint":"cli","status":"{status}","statusUpdatedAt":{now}}}"#, pids[at])).unwrap();
        };
        let stand = |at: usize| core.lock().terminal_list.iter().find(|view| view.id == tabs[at]).unwrap().first;

        for (at, id) in tabs.iter().enumerate() {
            core.first_hold(*id, TEXT, cases[at] == "lap");
        }
        // No session of theirs yet, then a dialog: nothing goes in.
        thread::sleep(Duration::from_secs(2));
        (0..4).for_each(|at| says(at, "waiting"));
        thread::sleep(Duration::from_millis(1500));
        let held: Vec<_> = (0..4).map(|at| (sent(at), stand(at))).collect();
        assert!(held.iter().all(|one| *one == (false, Some(FirstStand::Waiting))), "written to while it started or asked: {held:?}");

        core.write_terminal(tabs[1], "half a thought");
        (0..4).for_each(|at| says(at, "idle"));
        // The third asks as soon as its job was pasted.
        assert!(wait_for(60, || core.first_jobs().get(&tabs[2]).is_some_and(|job| job.stand == FirstStand::Pasted)));
        says(2, "waiting");
        assert!(wait_for(60, || shows(0, "cg-42") && shows(3, "cg-42")), "an agent at its prompt never got its job");
        assert_eq!((stand(0), stand(3)), (None, None));
        assert!(wait_for(60, || stand(2) == Some(FirstStand::Pasted)));
        assert!(!sent(2), "a Return went into a dialog");
        // The user's own words are sent by them alone, and the job follows once they are gone.
        assert!(wait_for(60, || stand(1) == Some(FirstStand::Held)) && !sent(1), "pasted beside what the user typed");
        core.write_terminal(tabs[1], "\r");
        assert!(wait_for(60, || shows(1, "key-42") && shows(1, "cg-42")));

        // Unread: only pasted, until the user's Return.
        assert!(wait_for(60, || stand(4) == Some(FirstStand::Pasted)));
        thread::sleep(Duration::from_millis(500));
        assert!(!sent(4), "a Return went to an agent that can't be read");
        core.write_terminal(tabs[4], "\r");
        assert!(wait_for(60, || shows(4, "cg-42")) && stand(4).is_none());

        // Codex's update in its place: nothing is pasted, the tab says so and the text is the user's.
        assert!(wait_for(60, || stand(5) == Some(FirstStand::Held)));
        assert!(!sent(5) && !shows(5, TEXT), "pasted into an update's console");
        assert_eq!(core.take_first_job(tabs[5]).as_deref(), Some(TEXT));
        assert_eq!(stand(5), None);
        core.dispose();
    }
}
