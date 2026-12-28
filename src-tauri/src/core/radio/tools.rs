//! What Claude can ask over the radio, tool by tool. Each acts on the caller's own project (the
//! gates are passed in `radio_call`), answers in plain words for Claude, and says what came of
//! it for the session's list of calls.

use serde_json::Value;

use super::super::board::Column;
use super::super::output::MARKER;
use super::super::routing::{start_done, to_stop};
use super::super::sessions::{lineage, Running};
use super::super::signals::Signal;
use super::team_tools;
use super::*;
use crate::claude::inside;

/// Lines of output answered when Claude names no count, and at most.
const OUTPUT_LINES_DEFAULT: usize = 40;
const OUTPUT_LINES_MAX: usize = 200;
/// A line of output is answered cut to this many characters, and the lines together to this many
/// bytes: a minified bundle on one line is nothing Claude reads, and the line to it has an end
/// (`mcp::LINE_MAX`).
const LINE_CHARS: usize = 2_000;
const ANSWER_BYTES: usize = 60_000;
/// A start, stop or restart is waited for as its spinner is (`routing.rs`), and never longer
/// than this.
const ACT_LIMIT: Duration = Duration::from_secs(40);
/// A command that ends by itself is given this long to, so its result comes with the answer.
const RUN_LIMIT: Duration = Duration::from_secs(10);
/// The end of such a command's output that comes with it.
const RUN_LINES: usize = 20;
/// A card's title is one line of this many characters at most; what Claude writes into a note
/// at once is bounded too, and a card's whole note is as long as its dialog's field takes
/// (`CardDialog.vue`: the note's `maxlength`), or the user could add nothing to it there.
pub(super) const TITLE_MAX: usize = 120;
pub(super) const NOTE_MAX: usize = 4_000;
pub(super) const CARD_NOTE_MAX: usize = 8_000;

const NO_PROJECT: &str = "This folder isn't one of Pitwall's projects, so there is nothing here to ask Pitwall about.";
const SWITCHED_OFF: &str = "The user has switched this tool off in Pitwall (Settings › Claude).";
const NO_CARD: &str = "This session was given no card on Pitwall's board, so there is none to note on.";
/// Codex's own words: its radio is its own switch, in its own part of Settings.
const CODEX_SWITCHED_OFF: &str = "The user has switched this tool off in Pitwall (Settings › Agents › Codex).";

pub(super) type Outcome = (Reply, CallResult);

pub(super) fn refused(text: impl Into<String>) -> Outcome {
    (Reply::refused(text), CallResult::Refused)
}

/// The server's state in a few lines, and the same for the list of calls.
fn status(project: &ProjectView) -> Outcome {
    let mut lines = vec![match project.phase {
        Some(phase) => format!("status: busy ({phase})"),
        None => format!("status: {}", project.status),
    }];
    if let Some(url) = &project.url {
        lines.push(format!("url: {url}"));
    }
    if let Some(port) = project.port {
        lines.push(format!("port: {port}"));
    }
    if let Some(issue) = &project.issue {
        lines.push(format!("issue: {}", issue.text));
    }
    if let Some(owner) = &project.owner {
        lines.push(format!("run by: {}", owner.title));
    }
    if !project.commands.is_empty() {
        let commands: Vec<String> = project.commands.iter().map(|command| format!("{} ({})", command.name, command.status)).collect();
        lines.push(format!("saved commands: {}", commands.join(", ")));
    }

    let result = CallResult::Status { status: project.status, port: project.port, issue: project.issue.as_ref().map(|issue| issue.text.clone()) };
    (Reply::ok(lines.join("\n")), result)
}

/// The project's saved command of that name, as the user wrote it or in any letter case.
pub(in crate::core) fn saved<'a>(project: &'a ProjectView, name: &str) -> Option<&'a CommandView> {
    let name = name.trim();
    project.commands.iter().find(|command| command.name == name).or_else(|| project.commands.iter().find(|command| command.name.eq_ignore_ascii_case(name)))
}

pub(super) fn no_such_command(project: &ProjectView) -> Outcome {
    let names: Vec<&str> = project.commands.iter().map(|command| command.name.as_str()).collect();
    if names.is_empty() {
        refused("This project has no saved commands in Pitwall.")
    } else {
        refused(format!("This project has no saved command of that name. It has: {}.", names.join(", ")))
    }
}

/// The last `count` of `lines`, the core's own markers left out, and of the current run only: a
/// launch leaves the run before in the output, over a marker that this one started
/// (`output.rs`: `mark_run`). Answered with both, a run that passes would read as the one that
/// failed before it.
pub(in crate::core) fn last_lines(lines: &[String], count: usize) -> Vec<&str> {
    let started = format!("{MARKER}started\t");
    let run = lines.iter().rposition(|line| line.starts_with(&started)).map_or(0, |at| at + 1);
    let shown: Vec<&str> = lines[run..].iter().filter(|line| !line.starts_with(MARKER)).map(String::as_str).collect();
    shown[shown.len().saturating_sub(count)..].to_vec()
}

/// `lines` as one answer, and how many of them are in it: each cut to `LINE_CHARS`, and of the
/// lot the last that fit `ANSWER_BYTES` as they are sent (a control character goes as six,
/// `\u0001`). What was cut is said where it was.
pub(super) fn fitted(lines: &[&str]) -> (String, usize) {
    let mut kept: Vec<String> = Vec::new();
    let mut bytes = 0;
    for line in lines.iter().rev() {
        let line = match line.char_indices().nth(LINE_CHARS) {
            Some((end, _)) => format!("{} [cut here: {} more characters]", &line[..end], line[end..].chars().count()),
            None => line.to_string(),
        };
        // As it is sent: its quotes count for the `\n` it ends with.
        bytes += serde_json::to_string(&line).map_or(line.len() + 2, |sent| sent.len());
        if bytes > ANSWER_BYTES {
            break;
        }
        kept.push(line);
    }

    let count = kept.len();
    let before = lines.len() - count;
    if before > 0 {
        let lines = if before == 1 { "line" } else { "lines" };
        kept.push(format!("[left out: {before} earlier {lines}; an answer is {} KB at most]", ANSWER_BYTES / 1000));
    }
    kept.reverse();
    (kept.join("\n"), count)
}

/// An argument's text; an empty one counts as left out.
pub(super) fn text<'a>(args: &'a Value, name: &str) -> Option<&'a str> {
    args.get(name).and_then(Value::as_str).map(str::trim).filter(|text| !text.is_empty())
}

/// `note` under `before`, a card's note, with `agent`'s name, the day and the time over it and a
/// blank line between: how the radio writes on a card, the user's too.
pub(super) fn signed(agent: Agent, before: &str, note: &str, now: u64) -> String {
    let signed = format!("{} · {} {}\n{note}", agent.name(), crate::clock::day_name(now), crate::clock::clock(now as i64));
    if before.is_empty() {
        signed
    } else {
        format!("{before}\n\n{signed}")
    }
}

/// The one session of `running` whose agent started the server that calls (`pid`, the server's
/// parent): the session that runs as that process, or, with `between`, under it through a
/// process in between (Codex's). None when no session, or more than one, is tied to it.
fn tied_session(running: HashMap<String, Running>, pid: u32, between: bool) -> Option<String> {
    let mut tied = running.into_iter().filter(|(_, run)| run.pid == pid || (between && run.lineage.iter().take(2).any(|own| *own == pid)));
    let (session, _) = tied.next()?;
    if tied.next().is_some() {
        return None;
    }
    Some(session)
}

impl Core {
    /// One call, through the gates (see the top of `radio`): the radio on, a tool there is, a
    /// folder of a listed project, the tool's switch.
    pub(in crate::core) fn radio_call(self: &Arc<Self>, caller: &Caller, tool: &str, args: &Value) -> Reply {
        if let Some(daemon) = self.radio_codex_parent(caller.ppid) {
            return self.radio_codex_call(caller, daemon, tool, args);
        }
        // A server Antigravity started is Antigravity's, through its own switch. One whose parent
        // can't be told (no process table) is answered only while Antigravity's switch would let
        // it be too.
        let parent = self.radio_antigravity_parent(caller.ppid);
        let agent = if parent == Some(true) { Agent::Antigravity } else { Agent::Claude };
        let (on, allowed) = {
            let inner = self.lock();
            let antigravity_lets = || !super::super::agents::agent_on(&inner, Agent::Antigravity) || super::answers(&inner, Agent::Antigravity);
            let on = match agent {
                Agent::Claude => inner.settings.radio.on && super::super::agents::agent_on(&inner, Agent::Claude) && (parent.is_some() || antigravity_lets()),
                other => super::answers(&inner, other),
            };
            (on, inner.settings.radio.allows(tool))
        };
        if !on {
            return Reply::refused(if agent == Agent::Claude { mcp::RADIO_OFF } else { mcp::ANTIGRAVITY_RADIO_OFF });
        }
        let Some(tool) = TOOLS.iter().find(|known| known.name == tool) else {
            return Reply::refused(format!("Unknown tool: {tool}"));
        };

        // Antigravity's session is the one its hook (or a chat of Pitwall's) tied to the very `agy`
        // that started the server, never one of an `agy` under it; tied to none, the call is
        // answered all the same and noted nowhere, as an untied Codex call is.
        let session = match agent {
            Agent::Claude => self.radio_session(caller.ppid),
            _ => self.antigravity_running().and_then(|running| tied_session(running, caller.ppid, false)),
        };
        // Who reads an output, for `since_read`: the session, else the agent's own process.
        let reader = team_tools::reader(session.as_deref(), caller.ppid, false);
        let (reply, result) = match self.radio_project(&caller.cwd) {
            None => refused(NO_PROJECT),
            Some(_) if !allowed => refused(SWITCHED_OFF),
            Some(project) => self.radio_dispatch(agent, &project, tool.name, session.as_deref(), args, reader.as_deref()),
        };

        self.radio_note(session.as_deref(), tool.name, result);
        reply
    }

    /// The tool `name` for `agent`'s session, its gates passed. `reader`: who reads an output, for
    /// `server_output`'s `since_read` (`team_tools::reader`).
    pub(super) fn radio_dispatch(self: &Arc<Self>, agent: Agent, project: &ProjectView, name: &str, session: Option<&str>, args: &Value, reader: Option<&str>) -> Outcome {
        match name {
            "server_status" => status(project),
            "server_output" => self.radio_output(agent, project, args, reader),
            "server_restart" => self.radio_act(agent, project, args),
            "run_command" => self.radio_run(project, args),
            "board_add" => {
                let added = self.radio_card(agent, project, args);
                if let CallResult::Card { id, .. } = &added.1 {
                    self.radio_lap_card(agent, project, session, id);
                }
                added
            }
            "board_note" => self.radio_card_note(agent, project, session, args),
            "page_shots" => self.radio_page_shots(agent, project, session, args),
            // [seam A board dispatch]
            "board_list" => self.radio_board_list(project, session, args),
            "board_edit" => self.radio_board_edit(agent, project, session, args),
            "board_move" => self.radio_board_move(project, args),
            "board_delete" => self.radio_board_delete(project, args),
            "board_take" => self.radio_board_take(agent, project, session, args),
            "clickup_create" => self.radio_clickup_create(agent, project, session, args, false, &|| None),
            "clickup_read" | "clickup_comment" | "clickup_subtask" | "clickup_check" => self.radio_clickup_work(project, name, args, &|| None),
            // [seam B lap dispatch]
            "lap_list" | "lap_add" | "lap_edit" | "lap_pause" | "lap_delete" => self.radio_lap(agent, project, name, session, args),
            // [seam C server and team dispatch]
            "stop_command" => self.radio_stop(project, args),
            "team_status" => self.radio_team(project, session),
            "fuel_status" => self.radio_fuel(agent),
            // [seam D tab dispatch]
            name if name.starts_with("tab_") => self.radio_tab(agent, project, name, session, args),
            name if name.starts_with("gchat_") => self.radio_gchat(agent, project, name, session, args, false),
            "canvas_show" => self.radio_canvas_show(agent, project, session, args),
            "canvas_answers" => self.radio_canvas_answers(agent, session),
            _ => refused(format!("Unknown tool: {name}")),
        }
    }

    /// Whether the server that calls was started by Codex (its parent is Codex's program), and
    /// then whether by its shared server; none for any other caller, Claude's as before. A Claude
    /// Code session's own pid among those read already is Claude's without a look at the
    /// processes.
    pub(super) fn radio_codex_parent(&self, ppid: u32) -> Option<bool> {
        if ppid == 0 || self.running_cached().is_some_and(|running| running.values().any(|run| run.pid == ppid)) {
            return None;
        }
        let table = process::process_table()?;
        let parent = table.get(&ppid).filter(|parent| process::is_codex(parent))?;
        Some(register::is_codex_daemon(parent))
    }

    /// Whether the server that calls was started by Antigravity (its parent is `agy`). A Claude
    /// Code session's own pid among those read already is Claude's without a look;
    /// None when the process table can't be read.
    pub(super) fn radio_antigravity_parent(&self, ppid: u32) -> Option<bool> {
        if ppid == 0 || self.running_cached().is_some_and(|running| running.values().any(|run| run.pid == ppid)) {
            return Some(false);
        }
        process::process_table().map(|table| table.get(&ppid).is_some_and(process::is_antigravity))
    }

    /// A Codex call, through its own gates: Codex's radio on (and Codex), a tool there is, the
    /// folder of a listed project, the tool's switch. Codex starts a server with no folder of its
    /// own (Pitwall's entry has none) in its session's folder, under its shared server too
    /// (`local_process_cwd` in Codex's `codex-mcp`, 0.166): the folder says the project as a
    /// Claude call's does. Its session, for the list of calls and the card's note, is the one
    /// the hook ties it to; tied to none, the call is answered all the same and noted nowhere.
    fn radio_codex_call(self: &Arc<Self>, caller: &Caller, daemon: bool, tool: &str, args: &Value) -> Reply {
        if !self.codex_radio_on() {
            return Reply::refused(mcp::CODEX_RADIO_OFF);
        }
        let allowed = self.lock().settings.radio.allows(tool);
        let Some(tool) = TOOLS.iter().find(|known| known.name == tool) else {
            return Reply::refused(format!("Unknown tool: {tool}"));
        };

        let session = self.radio_codex_session(caller, daemon);
        // Who reads an output: the session, else Codex's own process, but its shared server's.
        let reader = team_tools::reader(session.as_deref(), caller.ppid, daemon);
        let (reply, result) = match self.radio_project(&caller.cwd) {
            None => refused(NO_PROJECT),
            Some(_) if !allowed => refused(CODEX_SWITCHED_OFF),
            Some(project) => self.radio_dispatch(Agent::Codex, &project, tool.name, session.as_deref(), args, reader.as_deref()),
        };

        self.radio_note(session.as_deref(), tool.name, result);
        reply
    }

    /// The one Codex session the call comes from, as the hook told it (`codex_running`): the one
    /// that runs as the server's parent, or under it through a process in between; of those
    /// Codex's shared server runs, the one whose folder is the server's.
    fn radio_codex_session(&self, caller: &Caller, daemon: bool) -> Option<String> {
        let running = self.codex_running()?;
        let pid = caller.ppid;
        if !daemon {
            return tied_session(running, pid, true);
        }
        let real = |path: &str| fs::canonicalize(path).ok();
        let here = real(&caller.cwd);
        let mut tied = running.into_iter().filter(|(_, run)| run.pid == pid && here.is_some() && run.cwd.as_deref().and_then(real) == here);
        let (session, _) = tied.next()?;
        if tied.next().is_some() {
            return None;
        }
        Some(session)
    }

    /// The call can't be told from one of the laps' own, a layer of its own that adds, changes or
    /// takes no lap and takes no card: its session is one their runs hold (`Core::lap_sessions`),
    /// or runs in one of their tabs before its run has tied it (a Codex session is tied once the
    /// hook tells of it), or Pitwall can't tell its session at all (a lap's Codex in the
    /// background, `codex exec`, is no session it follows).
    pub(super) fn radio_lap_layer(&self, agent: Agent, session: Option<&str>) -> bool {
        let Some(session) = session else {
            return true;
        };
        // Delta's own, set apart as theirs, acts as Settings › Asistan says (`pilot_tools.rs`).
        if self.assistant_session().as_deref() == Some(session) {
            return false;
        }
        if self.lap_sessions().contains(session) {
            return true;
        }
        let lineage = self.running_of(agent).and_then(|running| running.get(session).map(|run| run.lineage.clone()));
        lineage.is_some_and(|lineage| self.pitwall_terminal(&lineage).is_some_and(|(tab, _)| self.terminal_apart(tab)))
    }

    /// A session added the card `id`: one of the laps', or one Pitwall can't tell while a lap runs in
    /// the project, makes it the laps' own work (`Core::lap_card_added`).
    pub(super) fn radio_lap_card(&self, agent: Agent, project: &ProjectView, session: Option<&str>, id: &str) {
        if self.radio_lap_layer(agent, session) && (session.is_some() || self.lap_works_in(&project.path)) {
            self.lap_card_added(id);
        }
    }

    /// The listed project that holds `cwd`: the longest match, each folder taken as the file
    /// system names it (a project listed through a link is the folder it leads to). A folder
    /// that isn't on disk is in no project, and holds none: its text alone
    /// (`<project>/gone/../../<another>`) doesn't say where it is.
    pub(in crate::core) fn radio_project(&self, cwd: &str) -> Option<ProjectView> {
        let real = |path: &str| fs::canonicalize(path).ok().map(|real| real.to_string_lossy().into_owned());
        let cwd = real(cwd)?;

        self.snapshot()
            .projects
            .into_iter()
            .filter_map(|project| Some((real(&project.path)?, project)))
            .filter(|(folder, _)| inside(&cwd, folder))
            .max_by_key(|(folder, _)| folder.len())
            .map(|(_, project)| project)
    }

    /// The project as it is now.
    fn radio_view(&self, path: &str) -> Option<ProjectView> {
        self.snapshot().projects.into_iter().find(|project| project.path == path)
    }

    /// The Claude Code session that runs as process `pid` or, started through something in
    /// between, as the nearest of its parents.
    fn radio_session(&self, pid: u32) -> Option<String> {
        let among = |running: &HashMap<String, Running>, pid: u32| running.iter().find(|(_, run)| run.pid == pid).map(|(id, _)| id.clone());
        if let Some(id) = self.running_cached().and_then(|running| among(&running, pid)) {
            return Some(id);
        }

        // Not among the sessions as last read: one that began since, so they are read again.
        let running = self.read_running().filter(|running| !running.is_empty())?;
        among(&running, pid).or_else(|| lineage(&process::process_table()?, pid).into_iter().skip(1).find_map(|parent| among(&running, parent)))
    }

    /// Waits, a quarter of a second at a time and never under the lock, until `done` or `limit`.
    fn radio_wait(&self, limit: Duration, done: impl Fn(&Inner) -> bool) -> bool {
        let deadline = Instant::now() + limit;
        loop {
            if done(&self.lock()) {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(250));
        }
    }

    /// The server's output, or a saved command's: its current run's last lines, or with
    /// `since_read` what came since `reader` last read it (`team_tools.rs`). Every read moves the
    /// reader's place to the end.
    fn radio_output(&self, agent: Agent, project: &ProjectView, args: &Value, reader: Option<&str>) -> Outcome {
        let count = args.get("lines").and_then(Value::as_u64).map_or(OUTPUT_LINES_DEFAULT, |count| (count as usize).clamp(1, OUTPUT_LINES_MAX));
        let since = args.get("since_read").and_then(Value::as_bool).unwrap_or(false);

        let command = match text(args, "command") {
            Some(name) => match saved(project, name) {
                Some(command) => Some(command),
                None => return no_such_command(project),
            },
            None => None,
        };
        let key = command.map_or_else(|| project.path.clone(), |command| job_key(&project.path, &command.id));
        let (lines, unread) = self.radio_read(&project.path, &key, reader);
        // Marked in the server's output Claude read, each time: of several in a row the output
        // keeps the last (`output.rs`: `keep_line`). The marks say Claude: Codex's reading leaves
        // none.
        if command.is_none() && !lines.is_empty() && agent.profile().marks {
            self.push_marker(&project.path, "claude-read", None);
        }
        if since {
            return team_tools::unread_answer(unread, &lines, count);
        }

        let (text, count) = fitted(&last_lines(&lines, count));
        let reply = if count == 0 { Reply::ok("(no output)") } else { Reply::ok(text) };
        (reply, CallResult::Lines { count })
    }

    /// Start, stop or restart, routed as a click on the project's button is, and answered once
    /// its spinner would stop.
    fn radio_act(self: &Arc<Self>, agent: Agent, project: &ProjectView, args: &Value) -> Outcome {
        let Some(action) = text(args, "action").and_then(Action::parse) else {
            return refused("`action` is one of: start, stop, restart.");
        };
        let path = project.path.as_str();

        // Nothing to do leaves no mark in the output.
        let idle = match action {
            Action::Start => project.status == "running",
            Action::Stop => !to_stop(&self.lock(), path),
            Action::Restart => false,
        };
        if idle {
            let (reply, result) = status(project);
            let said = if action == Action::Start { "It is running already." } else { "There is nothing to stop." };
            return (Reply::ok(format!("{said}\n{}", reply.text)), result);
        }

        let kind = match action {
            Action::Start => "claude-start",
            Action::Stop => "claude-stop",
            Action::Restart => "claude-restart",
        };
        // As a click is, but for the browser: nobody asked to see this start's address. Marked
        // in the output where it happens: a stop once it is under way, a start where its run
        // begins (`output.rs`: `mark_run`). A start the core refuses leaves no mark, and nor does
        // Codex's: the marks say Claude. Its start is routed as Claude's over the radio is, the
        // commands marked "ask first" held the same way, as that agent's (`Origin::Radio`).
        let marked = agent.profile().marks;
        self.mark_pending(path, action);
        if action != Action::Stop && marked {
            self.lock().asked_by_claude.insert(path.to_string(), kind);
        }
        if self.route(path, action, false, Origin::Radio(agent)) && action == Action::Stop && marked {
            self.push_marker(path, kind, None);
        }
        self.radio_wait(ACT_LIMIT, |inner| start_done(inner, path));
        // A run that didn't begin here (refused, or a window's to start) takes no mark later.
        self.lock().asked_by_claude.remove(path);
        // Its spinner goes with the next look at the state.
        self.notify();

        match self.radio_view(path) {
            Some(project) => status(&project),
            None => (Reply::ok("status: stopped"), CallResult::Status { status: "stopped", port: None, issue: None }),
        }
    }

    /// One of the project's saved commands. Never one the user wants to be asked about first.
    fn radio_run(self: &Arc<Self>, project: &ProjectView, args: &Value) -> Outcome {
        let Some(command) = text(args, "name").and_then(|name| saved(project, name)) else {
            return no_such_command(project);
        };
        let name = command.name.as_str();

        if command.confirm {
            return refused(format!("\"{name}\" is marked \"ask first\" in Pitwall: only the user runs it. Ask them to."));
        }
        if command.status == "running" || command.status == "busy" {
            return refused(format!("\"{name}\" is running already. Read its output with server_output."));
        }

        let key = job_key(&project.path, &command.id);
        let began = now_ms();
        self.run_command(&project.path, &command.id);
        let ran = CallResult::Ran { name: name.to_string() };

        // This run's result, not the one before's: that one stays until this one is written,
        // a moment after the command is gone from the running ones.
        let over = |inner: &Inner| inner.job_results.get(&key).is_some_and(|result| result.finished_at >= began);
        if command.keep_running || !self.radio_wait(RUN_LIMIT, over) {
            return (Reply::ok(format!("\"{name}\" is running. Read its output with server_output.")), ran);
        }

        let code = self.lock().job_results.get(&key).and_then(|result| result.code);
        let code = code.map_or_else(|| "none".to_string(), |code| code.to_string());
        let output = self.command_output(&project.path, &command.id);
        (Reply::ok(format!("\"{name}\" ended (exit code {code}).\n{}", fitted(&last_lines(&output, RUN_LINES)).0)), ran)
    }

    /// A card in the first column of the project's board, marked as `agent`'s (`Card::by`).
    fn radio_card(&self, agent: Agent, project: &ProjectView, args: &Value) -> Outcome {
        let title = text(args, "title").map(|title| title.split_whitespace().collect::<Vec<_>>().join(" ")).unwrap_or_default();
        let note = text(args, "note").unwrap_or_default();
        if title.is_empty() || title.chars().count() > TITLE_MAX {
            return refused(format!("A card needs a `title` of one short line ({TITLE_MAX} characters at most)."));
        }
        if note.chars().count() > NOTE_MAX {
            return refused(format!("A card's `note` is {NOTE_MAX} characters at most."));
        }

        match self.board_add_by(&project.path, &title, note, &[], Some(agent)) {
            Ok(card) => (Reply::ok(format!("Added to the board's first column: {}", card.title)), CallResult::Card { title: card.title, id: card.id }),
            Err(error) => refused(error),
        }
    }

    /// `page_shots`: the pages the caller's card is about to change, taken as they are now for the
    /// before and after in its review (`captures_named`). For the session's own card alone; a
    /// session no card names yet (Codex's, before it is tied) has the one card its agent works on in
    /// the project, when that is the only one. A page is a path of the project's own address.
    fn radio_page_shots(self: &Arc<Self>, agent: Agent, project: &ProjectView, session: Option<&str>, args: &Value) -> Outcome {
        let asked: Vec<String> = args.get("pages").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).map(str::to_string).collect();
        let pages = crate::settings::ProjectCapture { pages: asked, ..Default::default() }.checked().pages;
        if pages.is_empty() || pages.len() > super::super::captures::NAMED_ONCE {
            return refused(format!("`pages` are 1 to {} paths of this project's site, each from / on, such as /laps.", super::super::captures::NAMED_ONCE));
        }
        let card = {
            let board = self.board();
            let here: Vec<&Card> = board.cards.iter().filter(|card| card.path == project.path && matches!(card.column, Column::Claude | Column::Review)).collect();
            let own = session.and_then(|session| here.iter().filter(|card| card.session.as_deref() == Some(session)).max_by_key(|card| card.given_at.unwrap_or(card.moved_at)));
            let only = || {
                let mut untied = here.iter().filter(|card| card.column == Column::Claude && card.agent() == agent && card.session.is_none());
                untied.next().filter(|_| untied.next().is_none())
            };
            own.or_else(only).map(|card| (*card).clone())
        };
        let Some(card) = card else {
            return refused("This session was given no card, so there is no before and after to take pictures for. Go on with the work.");
        };
        match self.captures_named(&card, pages) {
            Ok(gave) => {
                let count = gave.iter().filter(|page| page.missed.is_none()).count();
                let missed: Vec<&str> = gave.iter().filter(|page| page.missed.is_some()).map(|page| page.page.as_str()).collect();
                let rest = if missed.is_empty() { String::new() } else { format!(" No picture could be taken of {}; the user is told why, there is nothing for you to do about it.", missed.join(", ")) };
                (Reply::ok(format!("Done: the pages are kept as they were before your change.{rest} Go on with the work.")), CallResult::Pages { count })
            }
            Err(super::super::captures::Unnamed::Off) => refused("This project takes no pictures of its pages. Go on with the work."),
            Err(super::super::captures::Unnamed::Full) => refused("This card has as many pages as it can hold. Go on with the work."),
            Err(super::super::captures::Unnamed::Busy) => refused("The pages couldn't be taken just now. Go on with the work without them."),
        }
    }

    /// A note under the text of the card this session was given (the one given last, of several),
    /// with Claude's name, the day and the time over it; the card goes to review, which is told
    /// as it is of a card the board moves there itself. Only a card of this project that is with
    /// Claude or in review: one the user put elsewhere stays theirs.
    fn radio_card_note(&self, agent: Agent, project: &ProjectView, session: Option<&str>, args: &Value) -> Outcome {
        let Some(note) = text(args, "note").filter(|note| note.chars().count() <= NOTE_MAX) else {
            return refused(format!("`note` is what to write on the card ({NOTE_MAX} characters at most)."));
        };
        let Some(session) = session else {
            return refused(NO_CARD);
        };

        let now = now_ms();
        let mut board = self.board();
        let held = board
            .cards
            .iter()
            .filter(|card| card.session.as_deref() == Some(session) && card.path == project.path && matches!(card.column, Column::Claude | Column::Review))
            .max_by_key(|card| card.given_at.unwrap_or(card.moved_at))
            .map(|card| (card.id.clone(), card.column, card.note.clone()));
        let Some((id, column, before)) = held else {
            return refused(NO_CARD);
        };
        let noted = signed(agent, &before, note, now);
        // Counted as the dialog's field counts.
        let over = noted.encode_utf16().count().saturating_sub(CARD_NOTE_MAX);
        if over > 0 {
            return refused(format!("That card's note holds {CARD_NOTE_MAX} characters at most, and this would be {over} too many. Write a shorter note."));
        }

        // Already in review, it keeps its place there.
        let moved = column != Column::Review;
        if moved {
            board.place(&id, Column::Review, usize::MAX, now);
        }
        let Some(card) = board.cards.iter_mut().find(|card| card.id == id) else {
            return refused(NO_CARD);
        };
        card.note = noted;
        let title = card.title.clone();
        self.board_changed(board);
        // Once, where it got there; the board's own pass tells only of the cards it moves.
        if moved && !self.night_holds_card(&id) {
            self.signal(Signal { kind: SignalKind::CardReview, path: project.path.clone(), name: project.name.clone(), detail: None, agent });
        }

        (Reply::ok(format!("Noted on the card \"{title}\", which is in review now.")), CallResult::Noted)
    }
}

#[cfg(test)]
mod tied_tests {
    use super::*;

    fn run(lineage: Vec<u32>) -> Running {
        Running { pid: lineage[0], entrypoint: Some("cli".into()), cwd: None, started_at: None, status: None, status_at: None, app: None, lineage }
    }

    /// An Antigravity call names its session: the one tied to the very `agy` that started the
    /// server, never another `agy`'s nor that of an `agy` it started, and none while two sessions
    /// claim it. A Codex call takes the session under a process in between, as before.
    #[test]
    fn a_call_is_tied_to_the_session_of_the_process_that_started_its_server() {
        let running = HashMap::from([("mine".to_string(), run(vec![200, 100])), ("other".to_string(), run(vec![300, 101]))]);
        assert_eq!(tied_session(running.clone(), 200, false).as_deref(), Some("mine"));
        assert_eq!(tied_session(running.clone(), 999, false), None);
        // An unhooked `agy` (100) whose hooked child (200) runs "mine": its calls are no one's.
        assert_eq!(tied_session(running.clone(), 100, false), None);
        assert_eq!(tied_session(running.clone(), 100, true).as_deref(), Some("mine"));
        let mut twice = running;
        twice.insert("again".to_string(), run(vec![200, 100]));
        assert_eq!(tied_session(twice, 200, false), None);
    }
}
