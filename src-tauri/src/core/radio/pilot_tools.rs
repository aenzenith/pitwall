//! Delta's calls, over its own line (`mcp::PILOT_FLAG`, `core/assistant.rs`). Unlike any other
//! session's, a call of Delta's names the listed project it acts on: the line's word that the
//! caller is Delta is believed of Delta's own process alone (`Core::assistant_caller`), and every
//! call goes through Settings › Asistan's rows (`AssistantAllow`) in place of the radio's
//! switches. An act whose kind must be asked about is refused, to come back on Pitwall's own card
//! (`propose`), where only what the user ticks runs (`Core::assistant_answer`). Every guard of the
//! radio's tools stands: a pinned tab, an administrator's, one that shows a dialog or whose agent
//! is at work is never closed (Delta's `force` is dropped), a command marked "ask first" never runs.
//!
//! What Delta reads of the integrations (ClickUp, the calendar, the mail) goes through a gate of its
//! own (`read_source`): each source only while Settings › Asistan's switch for it is on and the
//! integration itself is on; else the tool reads nothing and answers with a fixed sentence. It
//! makes cards of a task or a mail (`clickup_card`, `mail_card`, the board's kind of act), and
//! writes to the task a card holds only what the user ticked (`clickup_tools.rs`, `ALWAYS_ASKED`):
//! nothing there is deleted, and no mail is sent, moved or marked.

use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value};

use super::super::activity::DayFigures;
use super::super::assistant::undo;
use super::super::board::Column;
use super::super::gchat::Reach;
use super::super::laps::RunResult;
use super::tools::{refused, text, Outcome};
use super::*;
use crate::claude::{SessionPhase, TurnKind};

const NOT_DELTA: &str = "Only Delta, Pitwall's assistant, can call over this line.";
const SWITCHED_OFF: &str =
    "The user has switched this kind of act off for Delta in Pitwall (Settings › Asistan). Tell them so, and don't try it another way.";
const ASK_FIRST: &str =
    "The user wants to be asked before this kind of act. Put it, with the other acts of this request, in one propose card; nothing was done.";
const ONE_CARD: &str = "A propose card needs a `title` of one short line and 1 to 20 `actions`.";
const OVER: &str = "The user started a new conversation meanwhile: nothing was put in front of them.";
const FOREIGN_PROJECT: &str = "This project names an agent this Pitwall doesn't know: pass `agent` to pick the one it goes to.";
const LEFT: &str = "The user started a new conversation, or turned Delta off, meanwhile: nothing was done.";
const WATCHED: &str = " Pitwall follows it: once its agent is done or asks the user something, you are told in a message that starts with [Pitwall/watch].";
const UNWATCHED: &str = " Pitwall follows as many tabs as it can for this conversation already, so it doesn't follow this one: look at it with tab_list.";
/// The longest title and label of a card.
const LINE_MAX: usize = 120;
/// The most acts on one card.
const ACTS_MAX: usize = 20;
/// The longest piece of an act's words (a prompt, a note, a title) on the card, and the longest
/// any other argument may be: what the act acts on is shown whole, or the act is refused.
const DETAIL_VALUE: usize = 120;
const DETAIL_WHOLE: usize = 600;
/// The arguments that are words for someone to read, cut on the card; the rest name what an act
/// acts on.
const DETAIL_WORDS: [&str; 4] = ["note", "prompt", "text", "title"];
/// What an act of a card did, as Delta is told it, at most.
const CAME_MAX: usize = 800;
/// The most commits and uncommitted paths `git_log` tells of.
const GIT_COMMITS: usize = 100;
const GIT_PATHS: usize = 60;
/// The pages `app_show` brings up.
const PAGES: [&str; 7] = ["overview", "board", "sessions", "laps", "fuel", "today", "checkpoint"];
/// How far ahead a meeting waits on the user, as the window's list has it (assistant/waiting.ts).
const MEETING_AHEAD_MS: u64 = 60 * 60_000;
/// The tasks `clickup_tasks` tells of a list at most, and the longest description `clickup_task`
/// hands over.
const TASKS_MOST: usize = 100;
const DESCRIPTION_MOST: usize = 8_000;
/// The mails `mail_list` hands over when Delta names no number.
const MAILS_SHOWN: usize = 20;

/// An integration Delta reads (Settings › Asistan › Entegrasyonlar).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Source {
    ClickUp,
    Calendar,
    Mail,
    GChat,
}

/// The integration tool `name` reads, its cards too; none for the others.
fn read_source(name: &str) -> Option<Source> {
    match name {
        "clickup_tasks" | "clickup_task" | "clickup_card" | "clickup_create" | "clickup_read" | "clickup_comment" | "clickup_subtask" | "clickup_check" | "clickup_set" => Some(Source::ClickUp),
        "calendar_events" => Some(Source::Calendar),
        "mail_list" | "mail_read" | "mail_card" => Some(Source::Mail),
        name if name.starts_with("gchat_") => Some(Source::GChat),
        _ => None,
    }
}

/// Why `source` reads nothing: Delta's switch for it is off (`own`), or the integration itself.
fn read_off(source: Source, own: bool) -> &'static str {
    match (source, own) {
        (Source::ClickUp, true) => "The user hasn't let you read ClickUp in Pitwall (Settings › Asistan › Integrations). Tell them so; nothing was read.",
        (Source::Calendar, true) => "The user hasn't let you read the calendar in Pitwall (Settings › Asistan › Integrations). Tell them so; nothing was read.",
        (Source::Mail, true) => "The user hasn't let you read the mail in Pitwall (Settings › Asistan › Integrations). Tell them so; nothing was read.",
        (Source::GChat, true) => "The user hasn't let you use Google Chat in Pitwall (Settings › Asistan › Integrations). Tell them so; nothing was read.",
        (Source::GChat, false) => "Google Chat is off in Pitwall (Settings › Integrations), so nothing of it is read. Tell the user so.",
        (Source::ClickUp, false) => "ClickUp is off in Pitwall (Settings › Integrations), so nothing of it is read. Tell the user so.",
        (Source::Calendar, false) => "The calendar is off in Pitwall (Settings › Integrations), so nothing of it is read. Tell the user so.",
        (Source::Mail, false) => "Posta, Pitwall's mail, is off (Settings › Integrations), so nothing of it is read. Tell the user so.",
    }
}

/// What a ClickUp request came to, in fixed words: never ClickUp's own.
fn clickup_said(kind: &str, until: Option<u64>) -> String {
    match kind {
        "off" => "ClickUp is off or not connected in Pitwall (Settings › Integrations). Tell the user so.".into(),
        "token" => "ClickUp turned Pitwall's token down: the user can give a new one in Settings › Integrations › ClickUp.".into(),
        "team" => "ClickUp didn't let Pitwall's token into that workspace.".into(),
        "limit" => format!("ClickUp asked Pitwall to wait until {}; nothing was asked meanwhile. Try again then.", until.map(|at| crate::clock::clock(i64::try_from(at).unwrap_or(i64::MAX))).unwrap_or_default()),
        "notFound" => "ClickUp has no such task, or Pitwall's token can't see it.".into(),
        "noList" => "That task isn't one of a list bound in Pitwall: call clickup_tasks first. You read only the tasks of the lists the user bound.".into(),
        "link" => "`task` is a task's id, as clickup_tasks gives it.".into(),
        "onBoard" => "A card on the board holds that task already.".into(),
        "card" => "The board didn't take the card.".into(),
        _ => "ClickUp didn't answer as it should. Try again later.".into(),
    }
}

/// What reading the mail came to, in fixed words: never a server's own.
fn mail_said(problem: crate::mail::Problem) -> &'static str {
    use crate::mail::Problem;
    match problem {
        Problem::NotFound => "No mail of the inboxes Pitwall holds has that id, or no account of that name is on: list them again with mail_list.",
        Problem::Refused => "Posta, Pitwall's mail, is off (Settings › Integrations), so nothing of it is read.",
        Problem::Offline | Problem::Timeout => "The mail server couldn't be reached. Try again later.",
        Problem::Auth | Problem::Expired => "The account's sign-in no longer holds: the user can sign in again in Settings › Integrations › Posta.",
        _ => "The mail server didn't give the mail. Try again later.",
    }
}

/// A moment as Delta reads it: the time on today, else the day and the time.
fn when(at: i64) -> String {
    let today = crate::clock::day_name(now_ms());
    let day = crate::clock::day_name(u64::try_from(at).unwrap_or(0));
    if day == today {
        crate::clock::clock(at)
    } else {
        format!("{day} {}", crate::clock::clock(at))
    }
}

/// A sender as Delta is told of them: the name and the address.
fn sender_of(from: &crate::mail::Addr) -> String {
    let (name, address) = (from.name.trim(), from.address.trim());
    match (name.is_empty(), address.is_empty()) {
        (false, false) => format!("{name} <{address}>"),
        (true, _) => address.to_string(),
        (false, true) => name.to_string(),
    }
}

/// A sender as the user's card shows them: the name, else the address.
fn sender_name(from: &crate::mail::Addr) -> String {
    let name = from.name.trim();
    if name.is_empty() { from.address.trim().to_string() } else { name.to_string() }
}

/// A text on one line, cut.
fn one_line(text: &str, most: usize) -> String {
    cut(&text.split_whitespace().collect::<Vec<_>>().join(" "), most)
}

/// `text` whole, as the card shows what an act acts on: a character the page wouldn't show as it is
/// (a line break, a space beside another one or at an end, one with no shape) is written out, so
/// that no two names look alike there.
fn written_out(text: &str) -> String {
    let mut out = String::new();
    let mut chars = text.chars().peekable();
    let mut after_space = true;
    while let Some(c) = chars.next() {
        match c {
            ' ' if after_space || chars.peek().is_none() => out.push_str("\\u{20}"),
            ' ' | '"' | '\'' | '\\' => out.push(c),
            c => out.extend(c.escape_debug()),
        }
        after_space = c == ' ';
    }
    out
}

/// Where `checkpoint_give`'s act keeps the host's own ids of its run and step: not shown, and not
/// Delta's to give (`known_args`).
const RUN_IDS: &str = "_run";

/// A project's red run and the step that failed first, by name and by the host's own ids.
struct Red {
    run: String,
    step: String,
    ids: (String, String),
}

/// The acts that always come to the user on Delta's card, whatever their kind's row says short of
/// off: a line added to Delta's own instructions stays with every conversation after it, and
/// what is written to ClickUp or Google Chat is there for everyone who sees the list or the chat.
const ALWAYS_ASKED: [&str; 8] = ["remember", "clickup_create", "clickup_comment", "clickup_subtask", "clickup_check", "clickup_set", "gchat_send", "gchat_react"];
/// The most days `day_summary` tells of at once.
const SUMMARY_DAYS: usize = 7;
/// The longest line `remember` adds.
const REMEMBER_MAX: usize = 300;

/// `args` without the names Delta's line adds (`project`) and those it may never give (`force`).
fn own_args(args: &Value) -> Value {
    let mut kept: Map<String, Value> = args.as_object().cloned().unwrap_or_default();
    kept.remove("project");
    kept.remove("force");
    Value::Object(kept)
}

/// `own_args` with only the arguments tool `tool` takes: a name it doesn't know is no part of the
/// act, so nothing stands beside what runs on the card.
fn known_args(tool: &mcp::Tool, args: &Value) -> Value {
    let takes = (tool.arguments)();
    let mut kept = own_args(args);
    if let Some(kept) = kept.as_object_mut() {
        kept.retain(|name, _| takes.get(name).is_some());
    }
    kept
}

/// One line of the card, cut to its length.
fn line_of(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    line.chars().take(LINE_MAX).collect()
}

/// What an act of a card will run, made by Pitwall from the act itself (its tool and every
/// argument it runs with: its words cut, what it acts on whole), so that the user ticks what runs
/// and not only the label Delta wrote for it. Why not, when an argument is too long to be shown.
/// One Pitwall put there for itself (`_run`) isn't the user's to read.
fn detail_of(tool: &str, args: &Value) -> Result<String, String> {
    let mut parts = vec![tool.to_string()];
    if let Some(args) = args.as_object() {
        let mut keys: Vec<&String> = args.keys().filter(|key| !key.starts_with('_')).collect();
        keys.sort();
        for key in keys {
            let words = DETAIL_WORDS.contains(&key.as_str());
            let value = match &args[key] {
                Value::String(text) if words => format!("\"{}\"", one_line(text, DETAIL_VALUE)),
                Value::String(text) => format!("\"{}\"", written_out(text)),
                other => other.to_string(),
            };
            if !words && value.chars().count() > DETAIL_WHOLE {
                return Err(format!("`{key}` is too long to show the user whole on the card: say it shorter, or split it over several acts."));
            }
            parts.push(format!("{key}: {value}"));
        }
    }
    Ok(parts.join(" · "))
}

/// A day `git_log` takes: `YYYY-MM-DD`, a day of its month; its local midnight and the next one.
fn git_day(day: &str) -> Option<(u64, u64)> {
    let digits = day.bytes().enumerate().all(|(at, byte)| if at == 4 || at == 7 { byte == b'-' } else { byte.is_ascii_digit() });
    if day.len() != 10 || !digits {
        return None;
    }
    let (year, month, date) = (day[..4].parse().ok()?, day[5..7].parse().ok()?, day[8..].parse().ok()?);
    chrono::NaiveDate::from_ymd_opt(year, month, date)?;
    Some((crate::clock::local_midnight(year, month, date)?, crate::clock::local_midnight(year, month, date + 1)?))
}

/// `text` cut to `most` characters, an ellipsis saying so.
fn cut(text: &str, most: usize) -> String {
    if text.chars().count() <= most {
        return text.to_string();
    }
    let mut kept: String = text.chars().take(most.saturating_sub(1)).collect();
    kept.push('…');
    kept
}

/// A session's state in a few words, for `projects` and `attention`.
fn standing(session: &super::super::snapshot::LiveSession) -> String {
    match (session.phase, session.turn.map(|turn| turn.kind)) {
        (SessionPhase::Working, _) => "at work".into(),
        (_, Some(TurnKind::Permission)) => format!("waits on a permission ({})", session.tool.as_deref().unwrap_or("a tool")),
        (_, Some(TurnKind::Asking)) => "asks the user a question".into(),
        (_, Some(TurnKind::Finished)) => "its turn ended, not looked at yet".into(),
        _ => "idle".into(),
    }
}

/// The projects' names as Delta is told them, in their order: a name two of them share comes with
/// the folder it is in, and with its whole path when that is the same too.
fn names_apart(projects: &[ProjectView]) -> Vec<String> {
    let shared = |of: &dyn Fn(&ProjectView) -> String, project: &ProjectView| {
        let own = of(project).to_lowercase();
        projects.iter().filter(|other| of(other).to_lowercase() == own).count() > 1
    };
    let placed = |project: &ProjectView| {
        let parent = std::path::Path::new(&project.path).parent().and_then(|parent| parent.file_name()).map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        format!("{parent}/{}", project.name)
    };
    projects
        .iter()
        .map(|project| {
            if !shared(&|each| each.name.clone(), project) {
                project.name.clone()
            } else if !shared(&placed, project) {
                placed(project)
            } else {
                project.path.clone()
            }
        })
        .collect()
}

/// The line `remember` adds, as the user will read it: one line of words with no control
/// character, `REMEMBER_MAX` characters at most.
fn remember_line(args: &Value) -> Result<String, String> {
    let given = text(args, "line").unwrap_or_default();
    if given.chars().any(char::is_control) {
        return Err("`line` is one line, with no line break or control character.".into());
    }
    let line = given.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.is_empty() {
        return Err("`line` is the line to remember, in a few words.".into());
    }
    if line.chars().count() > REMEMBER_MAX {
        return Err(format!("`line` is {REMEMBER_MAX} characters at most: say it shorter."));
    }
    Ok(line)
}

/// A day's figures, or a stretch's summed, as `day_summary` tells them: minutes (ms), turns,
/// tokens and the API-equivalent cost of the models that have a price.
#[derive(Debug, Default)]
struct Figures {
    work: u64,
    wait: u64,
    turns: u32,
    tokens: u64,
    cost: f64,
}

impl Figures {
    fn of(figure: &DayFigures) -> Self {
        Self { work: figure.work, wait: figure.wait, turns: figure.turns, tokens: figure.tokens.unwrap_or(0), cost: figure.cost.unwrap_or(0.0) }
    }

    fn add(&mut self, other: &Figures) {
        self.work += other.work;
        self.wait += other.wait;
        self.turns += other.turns;
        self.tokens += other.tokens;
        self.cost += other.cost;
    }

    /// In words, with the share of its week each agent took where it is known (`weeks`: the agent,
    /// in percent, and whether part of it was worked out).
    fn line(&self, weeks: &[(Agent, f64, bool)]) -> String {
        let minutes = |ms: u64| (ms + 30_000) / 60_000;
        let mut parts = Vec::new();
        if self.work + self.wait > 0 || self.turns > 0 {
            parts.push(format!("{} min worked, {} min waited on the user, {} turns", minutes(self.work), minutes(self.wait), self.turns));
        }
        if self.tokens > 0 {
            parts.push(format!("{} tokens", self.tokens));
        }
        for (agent, week, estimated) in weeks.iter().filter(|(_, week, _)| *week > 0.0) {
            parts.push(format!("{}{week:.1}% of {}'s week", if *estimated { "about " } else { "" }, agent.name()));
        }
        if self.cost > 0.0 {
            parts.push(format!("${:.2} at API prices", self.cost));
        }
        if parts.is_empty() {
            "nothing counted".into()
        } else {
            parts.join(", ")
        }
    }
}

impl Core {
    /// One call over Delta's line, through its gates: the caller Delta's own, Delta on, a tool it
    /// has, its kind allowed.
    pub(super) fn radio_pilot_call(self: &Arc<Self>, caller: &Caller, tool: &str, args: &Value) -> Reply {
        // The conversation the call is believed of, taken before the caller is: one that ends
        // meanwhile leaves the call to an older one, whose card never runs.
        let epoch = self.lock().assistant.epoch;
        let Some(session) = self.assistant_caller(caller.ppid) else {
            return Reply::refused(NOT_DELTA);
        };
        let (on, agent) = {
            let inner = self.lock();
            let agent = inner.settings.assistant.agent();
            (inner.settings.assistant.on && agent.is_some_and(|agent| super::super::agents::agent_on(&inner, agent)), agent)
        };
        let (true, Some(agent)) = (on, agent) else {
            return Reply::refused(mcp::PILOT_OFF);
        };
        let Some(known) = mcp::pilot_tool(tool) else {
            return Reply::refused(format!("Unknown tool: {tool}"));
        };
        let (reply, result) = self.pilot_run_in(agent, known.name, &session, epoch, args, false);
        self.radio_note(Some(&session), known.name, result);
        reply
    }

    /// Tool `name` for Delta's `session`, in the conversation that stands now; `ticked`, the user
    /// ticked it on Delta's card, which an act its kind must ask about needs.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(in crate::core) fn pilot_run(self: &Arc<Self>, agent: Agent, name: &'static str, session: &str, args: &Value, ticked: bool) -> Outcome {
        let epoch = self.lock().assistant.epoch;
        self.pilot_run_in(agent, name, session, epoch, args, ticked)
    }

    /// `pilot_run` for the conversation `epoch`: a card it puts up runs only in it, and a tab it
    /// opens is followed in it (`assistant/watch.rs`).
    pub(in crate::core) fn pilot_run_in(self: &Arc<Self>, agent: Agent, name: &'static str, session: &str, epoch: u64, args: &Value, ticked: bool) -> Outcome {
        // An integration is read only while its switch and the integration itself are on: else
        // nothing of it is asked, read or held for the call.
        if let Some(why) = read_source(name).and_then(|source| self.pilot_read_off(source)) {
            return refused(why);
        }
        if let Some(why) = self.pilot_act_off(name, ticked) {
            return refused(why);
        }
        // An act that reads before it writes asks again right before it writes: the conversation
        // that asked for it may be over by then, Delta or its agent off, the act's kind switched.
        let still = || {
            let lasts = {
                let inner = self.lock();
                inner.assistant.epoch == epoch && inner.settings.assistant.on && super::super::agents::agent_on(&inner, agent)
            };
            if lasts { self.pilot_act_off(name, ticked) } else { Some(LEFT) }
        };
        let outcome = match name {
            "projects" => self.pilot_projects(),
            "attention" => self.pilot_attention(),
            "show_waiting" => self.pilot_show_waiting(),
            "checkpoint_status" => self.pilot_checkpoint(args),
            "git_log" => self.pilot_git(args),
            "day_summary" => self.pilot_day(args),
            "propose" => self.pilot_propose(args, epoch),
            "app_show" => self.pilot_show(args),
            "quiet" => self.pilot_quiet(args),
            "checkpoint_give" => self.pilot_give(args),
            "remember" => self.pilot_remember(args),
            "fuel_status" => self.radio_fuel(agent),
            "clickup_tasks" => self.pilot_clickup_tasks(args),
            "clickup_task" => self.pilot_clickup_task(args),
            "clickup_card" => self.pilot_clickup_card(args, &still),
            "clickup_create" => match self.pilot_project(args) {
                Ok(project) => self.radio_clickup_create(agent, &project, Some(session), args, true, &still),
                Err(outcome) => outcome,
            },
            "clickup_read" | "clickup_comment" | "clickup_subtask" | "clickup_check" | "clickup_set" => match self.pilot_project(args) {
                Ok(project) => self.radio_clickup_work(&project, name, args, &|| still().or_else(|| self.pilot_read_off(Source::ClickUp))),
                Err(outcome) => outcome,
            },
            name if name.starts_with("gchat_") => match self.pilot_project(args) {
                Ok(project) => match still() {
                    Some(why) => refused(why),
                    None => self.radio_gchat(agent, &project, name, Some(session), args, ticked),
                },
                Err(outcome) => outcome,
            },
            "calendar_events" => self.pilot_calendar(args),
            "mail_list" => self.pilot_mail_list(args),
            "mail_read" => self.pilot_mail_read(args),
            "mail_card" => self.pilot_mail_card(args, &still),
            _ => match self.pilot_project(args) {
                Err(outcome) => outcome,
                Ok(project) => {
                    let reader = team_tools::reader(Some(session), 0, false);
                    let (mut reply, result) = self.radio_dispatch(agent, &project, name, Some(session), &own_args(args), reader.as_deref());
                    // A tab Delta opened is followed until its agent is done or asks.
                    if let CallResult::TabOpened { id, .. } = &result {
                        // A prompt that waits for the user's Return begins nothing yet (`first_job.rs`).
                        let alone = self.lock().terminal_list.iter().find(|view| view.id == *id).and_then(|view| view.agent()).is_none_or(|agent| self.begins_alone(agent));
                        let prompted = text(args, "prompt").is_some() && (alone || text(args, "kind").is_some_and(|kind| kind.ends_with("chat")));
                        reply.text.push_str(if self.assistant_watch(epoch, *id, &project.name, &project.path, prompted) { WATCHED } else { UNWATCHED });
                    }
                    (reply, result)
                }
            },
        };
        // Its switch turned off while it was read: what was read is handed to no one.
        match read_source(name).filter(|_| mcp::pilot_group(name).is_none()).and_then(|source| self.pilot_read_off(source)) {
            Some(why) => refused(why),
            None => outcome,
        }
    }

    /// Why tool `name` isn't Delta's to run now: its kind of act is off, or comes to the user first
    /// and wasn't ticked on Delta's card (`ticked`).
    fn pilot_act_off(&self, name: &str, ticked: bool) -> Option<&'static str> {
        let group = mcp::pilot_group(name)?;
        match self.lock().settings.assistant.allow.of(group) {
            "off" => Some(SWITCHED_OFF),
            "ask" if !ticked => Some(ASK_FIRST),
            _ if !ticked && ALWAYS_ASKED.contains(&name) => Some(ASK_FIRST),
            _ => None,
        }
    }

    /// Whether Delta may still read ClickUp: asked again before each request of one call.
    fn pilot_clickup_on(&self) -> bool {
        self.pilot_read_off(Source::ClickUp).is_none()
    }

    /// The listed project `args` names: its folder (a card's act names it so), its name as
    /// `projects` gives it (`names_apart`), else in any letter case, else the only one whose name
    /// begins so. A name two projects share names neither.
    fn pilot_project(&self, args: &Value) -> Result<ProjectView, Outcome> {
        let projects = self.snapshot().projects;
        let apart = names_apart(&projects);
        let names = || apart.join(", ");
        let Some(name) = text(args, "project") else {
            return Err(refused(format!("Name the project with `project`. The projects are: {}.", names())));
        };
        let lower = name.to_lowercase();
        if let Some(at) = projects.iter().position(|project| project.path == name).or_else(|| apart.iter().position(|known| known == name)) {
            return Ok(projects[at].clone());
        }
        // Each way of naming one, the surest first: the first that finds any must find one.
        let ways: [&dyn Fn(&str) -> bool; 3] = [&|known| known == name, &|known| known.to_lowercase() == lower, &|known| known.to_lowercase().starts_with(&lower)];
        let found = ways.iter().map(|way| (0..projects.len()).filter(|&at| way(&projects[at].name)).collect::<Vec<_>>()).find(|found| !found.is_empty()).unwrap_or_default();
        match found.as_slice() {
            [one] => Ok(projects[*one].clone()),
            [_, ..] => Err(refused(format!("More than one project is called \"{name}\": name one of {}.", found.iter().map(|&at| apart[at].as_str()).collect::<Vec<_>>().join(", ")))),
            [] => Err(refused(format!("No project is called \"{name}\". The projects are: {}.", names()))),
        }
    }

    /// Every listed project in a line or two: its server, its sessions, its tabs, its cards in
    /// review.
    fn pilot_projects(&self) -> Outcome {
        let snapshot = self.snapshot();
        let names = names_apart(&snapshot.projects);
        // Git is asked before the board's lock is taken: nothing waits on it.
        let ages: Vec<crate::git::Ages> = snapshot.projects.iter().map(|project| project.git.as_ref().filter(|info| info.changes > 0 || info.ahead > 0).map(|info| crate::git::ages(&project.path, info)).unwrap_or_default()).collect();
        let board = self.board();
        let mut lines = Vec::new();
        for ((project, name), ages) in snapshot.projects.iter().zip(&names).zip(&ages) {
            let mut parts = vec![match (project.status, project.port) {
                ("running", Some(port)) => format!("server running on port {port}"),
                (status, _) => format!("server {status}"),
            }];
            for agent in Agent::ALL {
                let sessions: Vec<String> = project.claude_sessions.iter().filter(|session| session.agent == agent).map(standing).collect();
                if !sessions.is_empty() {
                    parts.push(format!("{}: {}", agent.name(), sessions.join("; ")));
                }
            }
            if let Some(info) = project.git.as_ref().filter(|info| info.changes > 0 || info.ahead > 0) {
                let waits = |count: u32, what: &str, since: Option<u64>| {
                    let days = since.map(|since| now_ms().saturating_sub(since) / 86_400_000);
                    format!("{count} {what}{}", days.map(|days| if days == 0 { ", since today".to_string() } else { format!(", the oldest {days} days old") }).unwrap_or_default())
                };
                if info.changes > 0 {
                    parts.push(waits(info.changes, "files not committed", ages.commit));
                }
                if info.ahead > 0 {
                    parts.push(waits(info.ahead, "commits not pushed", ages.push));
                }
            }
            if !project.terminals.is_empty() {
                parts.push(format!("{} tabs", project.terminals.len()));
            }
            let review = board.cards.iter().filter(|card| card.path == project.path && card.column == Column::Review).count();
            if review > 0 {
                parts.push(format!("{review} cards in review"));
            }
            lines.push(format!("{name} — {}", parts.join(" · ")));
        }
        let count = lines.len();
        let text = if lines.is_empty() { "Pitwall lists no projects.".to_string() } else { lines.join("\n") };
        (Reply::ok(text), CallResult::Pilot { count })
    }

    /// What waits on the user, project by project.
    fn pilot_attention(&self) -> Outcome {
        let snapshot = self.snapshot();
        let mut names = names_apart(&snapshot.projects);
        let board = self.board();
        // A turn that ended and whose card stands in review is that card's alone, as in the list.
        let reviewed: HashSet<&str> = board.cards.iter().filter(|card| card.column == Column::Review).filter_map(|card| card.session.as_deref()).collect();
        let mut lines = Vec::new();
        let mut count = 0;
        // The projects folder's own sessions wait as a project's do.
        let root = snapshot.root.as_ref().map(|root| &root.view);
        names.extend(root.map(|root| format!("{} (the projects folder)", root.name)));
        for (project, name) in snapshot.projects.iter().chain(root).zip(&names) {
            let mut parts: Vec<String> = Vec::new();
            for session in &project.claude_sessions {
                if session.phase == SessionPhase::Working {
                    continue;
                }
                match session.turn.map(|turn| turn.kind) {
                    Some(TurnKind::Finished) if reviewed.contains(session.id.as_str()) => {}
                    Some(TurnKind::Permission | TurnKind::Asking | TurnKind::Finished) => {
                        count += 1;
                        parts.push(format!("{} {}", session.agent.name(), standing(session)));
                    }
                    None => {}
                }
            }
            if project.status == "crashed" {
                count += 1;
                parts.push("its server crashed".into());
            }
            let held = project.commands.iter().filter(|command| command.held.is_some()).count();
            count += held;
            if held > 0 {
                parts.push(format!("{held} commands wait for the user's go-ahead"));
            }
            let review = board.cards.iter().filter(|card| card.path == project.path && card.column == Column::Review).count();
            count += review;
            if review > 0 {
                parts.push(format!("{review} cards in review"));
            }
            // The checkpoint's, as its page counts them: a red run the user didn't hide, and the
            // reviews asked of the user.
            if let Some(code) = snapshot.code.iter().find(|code| code.path == project.path) {
                let red = match code.run.as_ref().map(|run| run.state) {
                    Some(crate::hosts::RunState::Failed) if !code.hidden => Some("its CI run is red"),
                    Some(crate::hosts::RunState::Nostart) if !code.hidden => Some("its CI run didn't start"),
                    _ => None,
                };
                count += usize::from(red.is_some()) + code.asks.len();
                parts.extend(red.map(String::from));
                if !code.asks.is_empty() {
                    parts.push(format!("{} reviews asked of the user", code.asks.len()));
                }
            }
            if !parts.is_empty() {
                lines.push(format!("{name} — {}", parts.join(" · ")));
            }
        }
        // The laps are apart from every project: one that waits on the user, and one whose newest
        // result not looked at is a failure.
        for lap in &self.laps_state().laps {
            let what = match &lap.running {
                Some(run) => match &run.permission {
                    Some(tool) => format!("waits on a permission ({tool})"),
                    None if run.asking => "asks the user a question".into(),
                    None => continue,
                },
                None => match lap.last.iter().rev().find(|run| run.unread && run.result.is_some()) {
                    Some(run) if run.result == Some(RunResult::Failed) => "its last run failed, not looked at yet".into(),
                    _ => continue,
                },
            };
            count += 1;
            lines.push(format!("The lap \"{}\" ({}) — {what}", lap.lap.name, lap.project.as_deref().unwrap_or(&lap.folder)));
        }
        // An agent's message that waits for a yes is the user's to answer whatever Delta may read;
        // the meetings, the mail and the chat only while its switch for each is on.
        let gchat = snapshot.gchat.as_ref().filter(|_| snapshot.settings.integrations.gchat.on);
        if let Some(chat) = gchat.filter(|chat| chat.asks > 0) {
            count += 1;
            lines.push(format!("Google Chat — {} messages of an agent's wait for the user's yes", chat.asks));
        }
        if self.pilot_read_off(Source::Calendar).is_none() {
            let now = crate::registry::now_ms();
            for meeting in snapshot.meetings.iter().filter(|meeting| meeting.end > now && meeting.start <= now + MEETING_AHEAD_MS) {
                count += 1;
                let when = if meeting.start <= now { "under way".to_string() } else { format!("in {} min", (meeting.start - now).div_ceil(60_000)) };
                lines.push(format!("The calendar — a meeting {when}: {}", meeting.title));
            }
        }
        if let Some(fresh) = snapshot.mail.as_ref().map(|mail| mail.fresh).filter(|fresh| *fresh > 0 && self.pilot_read_off(Source::Mail).is_none()) {
            count += 1;
            lines.push(format!("Mail — {fresh} new"));
        }
        if let Some(fresh) = gchat.map(|chat| chat.fresh).filter(|fresh| *fresh > 0 && self.pilot_read_off(Source::GChat).is_none()) {
            count += 1;
            lines.push(format!("Google Chat — {fresh} new messages for the user"));
        }
        let text = if lines.is_empty() { "Nothing waits on the user.".to_string() } else { format!("{count} in all.\n{}", lines.join("\n")) };
        (Reply::ok(text), CallResult::Pilot { count })
    }

    /// What waits on the user, as `attention` tells it, while the window draws the same as a list
    /// of its own under Delta's answer (the bar sees this call; nothing is kept for it).
    fn pilot_show_waiting(&self) -> Outcome {
        let (reply, result) = self.pilot_attention();
        let text = format!(
            "{}\n\nThe user sees this as a list under your answer, each row taking them to its place. Say in one short line how many things wait and which is the most pressing; don't list them.",
            reply.text
        );
        (Reply::ok(text), result)
    }

    /// The checkpoint's states of each project, or of one: the newest run's and the pull
    /// request's, never a title, a name or a log.
    fn pilot_checkpoint(&self, args: &Value) -> Outcome {
        let snapshot = self.snapshot();
        if !(snapshot.hosts.bitbucket || snapshot.hosts.github) {
            return refused("Pitwall's checkpoint is off: Bitbucket and GitHub are off in Settings › Integrations.");
        }
        let only = match text(args, "project") {
            Some(_) => match self.pilot_project(args) {
                Ok(project) => Some(project.path),
                Err(outcome) => return outcome,
            },
            None => None,
        };
        let names: HashMap<&str, String> = snapshot.projects.iter().map(|project| project.path.as_str()).zip(names_apart(&snapshot.projects)).collect();
        let mut lines = Vec::new();
        for code in snapshot.code.iter().filter(|code| !code.hidden && only.as_ref().is_none_or(|path| *path == code.path)) {
            let Some(name) = names.get(code.path.as_str()) else {
                continue;
            };
            let run = code.run.as_ref().map(|run| {
                let state = match run.state {
                    crate::hosts::RunState::Running => "running",
                    crate::hosts::RunState::Waiting => "waiting for someone's go-ahead",
                    crate::hosts::RunState::Ok => "passed",
                    crate::hosts::RunState::Failed => "failed",
                    crate::hosts::RunState::Nostart => "failed to start",
                    crate::hosts::RunState::Stopped => "stopped",
                };
                format!("CI {state}")
            });
            let pr = code.pr.as_ref().map(|pr| match (pr.draft, pr.changes, pr.approvals) {
                (true, _, _) => "pull request: draft".to_string(),
                (_, changes, _) if changes > 0 => "pull request: changes asked".to_string(),
                (_, _, approvals) if approvals > 0 => format!("pull request: approved ({approvals})"),
                _ => "pull request: open".to_string(),
            });
            let parts: Vec<String> = run.into_iter().chain(pr).collect();
            if !parts.is_empty() {
                lines.push(format!("{name} — {}", parts.join(" · ")));
            }
        }
        let count = lines.len();
        let text = if lines.is_empty() { "The checkpoint has nothing to tell of.".to_string() } else { lines.join("\n") };
        (Reply::ok(text), CallResult::Pilot { count })
    }

    /// A project's Git state and the commits of one day, read as the Files window's Source control
    /// reads them (`git::read_command`: no program the repository names runs, no lock is taken,
    /// nothing is fetched): its branch and its upstream's counts, its uncommitted paths, and each
    /// commit's time, author and first line. Nothing of it is kept.
    fn pilot_git(&self, args: &Value) -> Outcome {
        let project = match self.pilot_project(args) {
            Ok(project) => project,
            Err(outcome) => return outcome,
        };
        let (start, end, day) = match text(args, "day") {
            Some(day) => match git_day(day) {
                Some((start, end)) => (start, end, day.to_string()),
                None => return refused("Give `day` as YYYY-MM-DD, or leave it out for today."),
            },
            None => crate::clock::local_day(crate::registry::now_ms()),
        };
        let Some(state) = crate::git::status(&project.path) else {
            return refused(format!("{} is no Git repository, or Git didn't answer in time.", project.name));
        };
        let mut lines = vec![match (state.upstream, state.ahead, state.behind) {
            (false, ..) => format!("{} — branch {}, no upstream", project.name, state.branch),
            (true, ahead, behind) => format!("{} — branch {}, {ahead} ahead of its upstream and {behind} behind", project.name, state.branch),
        }];

        let mut command = crate::git::read_command(&project.path);
        command.args(["status", "--porcelain=v1", "-z", "--untracked-files=normal"]);
        let changed = crate::process::output_within(&mut command, crate::git::STATUS_LIMIT)
            .ok()
            .filter(|output| output.status.success())
            .map(|output| super::super::explorer::parse_marks(&String::from_utf8_lossy(&output.stdout)))
            .unwrap_or_default();
        if changed.is_empty() {
            lines.push("No uncommitted changes.".into());
        } else {
            lines.push(format!("Uncommitted changes: {}", changed.len()));
            lines.extend(changed.iter().take(GIT_PATHS).map(|mark| format!("{} {}", mark.mark, mark.path)));
            if changed.len() > GIT_PATHS {
                lines.push(format!("… and {} more", changed.len() - GIT_PATHS));
            }
        }

        let to_secs = |ms: u64| i64::try_from(ms / 1000).unwrap_or(i64::MAX);
        let Some(mut commits) = crate::git::day_log(&project.path, to_secs(start), to_secs(end), GIT_COMMITS + 1) else {
            lines.push(format!("The commits of {day} couldn't be read: Git didn't answer in time."));
            return (Reply::ok(lines.join("\n")), CallResult::Pilot { count: 0 });
        };
        let more = commits.len() > GIT_COMMITS;
        commits.truncate(GIT_COMMITS);
        let count = commits.len();
        lines.push(match (count, more) {
            (0, _) => format!("No commits on {day}."),
            (_, true) => format!("Commits on {day}, the newest {GIT_COMMITS}:"),
            _ => format!("Commits on {day}: {count}"),
        });
        lines.extend(commits.iter().map(|commit| format!("{} {} — {}", crate::clock::clock(commit.time.saturating_mul(1000)), commit.author, commit.subject)));
        (Reply::ok(lines.join("\n")), CallResult::Pilot { count })
    }

    /// Pitwall's card with Delta's acts: each checked now (a tool of Delta's that acts, of a kind
    /// not switched off, in a listed project), the card taking the place of one before.
    fn pilot_propose(&self, args: &Value, epoch: u64) -> Outcome {
        let Some(title) = text(args, "title").map(line_of).filter(|title| !title.is_empty()) else {
            return refused(ONE_CARD);
        };
        let Some(actions) = args.get("actions").and_then(Value::as_array).filter(|actions| !actions.is_empty() && actions.len() <= ACTS_MAX) else {
            return refused(ONE_CARD);
        };
        let allow = self.lock().settings.assistant.allow.clone();
        let mut items = Vec::new();
        for (at, action) in actions.iter().enumerate() {
            let place = at + 1;
            let Some(tool) = action.get("tool").and_then(Value::as_str).and_then(mcp::pilot_tool) else {
                return refused(format!("Act {place}: `tool` is the name of one of your acting tools."));
            };
            let Some(group) = mcp::pilot_group(tool.name) else {
                return refused(format!("Act {place}: {} only reads; call it yourself instead.", tool.name));
            };
            if allow.of(group) == "off" {
                return refused(format!("Act {place}: {SWITCHED_OFF}"));
            }
            if let Some(why) = read_source(tool.name).and_then(|source| self.pilot_read_off(source)) {
                return refused(format!("Act {place}: {why}"));
            }
            let project = match (tool.name, self.pilot_project(action)) {
                ("app_show" | "quiet" | "remember", Err(_)) if text(action, "project").is_none() => None,
                (_, Ok(project)) => Some(project),
                (_, Err(outcome)) => return (Reply::refused(format!("Act {place}: {}", outcome.0.text)), outcome.1),
            };
            let label = text(action, "label").map(line_of).filter(|label| !label.is_empty()).unwrap_or_else(|| tool.name.to_string());
            let mut args = action.get("args").map(|args| known_args(tool, args)).unwrap_or_else(|| Value::Object(Map::new()));
            // What the act will run with, made sure of now, so the card shows it as it will run.
            let made = match (tool.name, &project) {
                ("checkpoint_give", Some(project)) => self.give_args(project, &args),
                ("clickup_comment" | "clickup_subtask" | "clickup_check" | "clickup_set", Some(project)) => self.clickup_bound_args(&project.path, &args),
                // The chat by its id, so that what the card named is where it goes.
                ("gchat_send", Some(project)) if text(&args, "under").is_none() => self.gchat_chat_of(&project.path, text(&args, "chat"), Reach::Write).map(|chat| {
                    let mut args = args.clone();
                    args["chat"] = Value::String(chat.id);
                    args
                }),
                ("remember", _) => remember_line(&args).map(|line| serde_json::json!({ "line": line })),
                _ => Ok(args.clone()),
            };
            match made {
                Ok(made) => args = made,
                Err(why) => return refused(format!("Act {place}: {why}")),
            }
            let detail = match self.pilot_detail(tool.name, &args, project.as_ref()) {
                Ok(detail) => detail,
                Err(why) => return refused(format!("Act {place}: {why}")),
            };
            items.push(super::super::assistant::ProposalItem {
                tool: tool.name.to_string(),
                group,
                project: project.as_ref().map(|project| self.pilot_name(project)).unwrap_or_default(),
                path: project.map(|project| project.path).unwrap_or_default(),
                detail,
                edits: super::super::assistant::edit_fields(tool.name, &args),
                edited: Vec::new(),
                args,
                label,
            });
        }
        let count = items.len();
        {
            let mut inner = self.lock();
            // A conversation over since the call was believed puts up no card.
            if inner.assistant.epoch != epoch {
                return refused(OVER);
            }
            inner.assistant.next += 1;
            let id = inner.assistant.next;
            inner.assistant.proposal = Some(super::super::assistant::Proposal { id, title, items, at: now_ms(), epoch });
        }
        self.notify();
        (Reply::ok("The card is in front of the user now. Their answer comes as their next message, starting with [Pitwall]: wait for it."), CallResult::Proposed { count })
    }

    /// The project's name as Delta and the user are told it (`names_apart`).
    fn pilot_name(&self, project: &ProjectView) -> String {
        let projects = self.snapshot().projects;
        let at = projects.iter().position(|each| each.path == project.path);
        at.map_or_else(|| project.name.clone(), |at| names_apart(&projects).swap_remove(at))
    }

    /// What each act of Delta's card `id` shows beside its detail: for a card of a mail, the mail's
    /// sender, time and subject, read of the INBOX held as the card asks for them and while Delta
    /// may read the mail; they are in no snapshot, and held nowhere for the card. None for any
    /// other act, and for a card that is no longer there.
    pub fn assistant_card_details(&self, id: u64) -> Vec<Option<String>> {
        let card = self.lock().assistant.proposal.clone().filter(|card| card.id == id);
        card.map(|card| card.items).unwrap_or_default().iter().map(|item| (item.tool == "mail_card").then(|| self.mail_detail(&item.args)).flatten()).collect()
    }

    fn mail_detail(&self, args: &Value) -> Option<String> {
        if self.pilot_read_off(Source::Mail).is_some() {
            return None;
        }
        let (_, mail) = self.mail_pilot_find(text(args, "mail")?).ok()?;
        let subject = if mail.subject.trim().is_empty() { "(no subject)".to_string() } else { one_line(&mail.subject, DETAIL_VALUE) };
        Some(format!("{}, {} · \"{subject}\"", one_line(&sender_name(&mail.from), DETAIL_VALUE), when(mail.date)))
    }

    /// What an act of a card runs, as the user reads it under Delta's label: the tool and its
    /// arguments (`detail_of`), and for a task's card the list Pitwall read it in, checked now: a
    /// mail or a task it can't find is no act. What a mail's card says of the mail itself is asked
    /// for apart (`assistant_card_details`).
    fn pilot_detail(&self, tool: &str, args: &Value, project: Option<&ProjectView>) -> Result<String, String> {
        match tool {
            "mail_card" => {
                let short = text(args, "mail").unwrap_or_default();
                let (_, mail) = self.mail_pilot_find(short).map_err(|problem| mail_said(problem).to_string())?;
                let with_text = if args.get("with_text").and_then(Value::as_bool) == Some(true) { " · with its text" } else { "" };
                Ok(format!("mail_card · mail: {}{with_text}", mail.id))
            }
            "clickup_card" => {
                let task = text(args, "task").unwrap_or_default();
                let path = project.map(|project| project.path.clone()).unwrap_or_default();
                if self.clickup_bound_list(task, std::slice::from_ref(&path)).is_none() {
                    return Err("that task isn't one clickup_tasks listed for that project's ClickUp list.".into());
                }
                let list = self.clickup_list_name(task).map(|list| format!(" · list: {}", one_line(&list, DETAIL_VALUE))).unwrap_or_default();
                Ok(format!("clickup_card · task: {task}{list}"))
            }
            "clickup_create" => {
                let path = project.map(|project| project.path.clone()).unwrap_or_default();
                let list = self.lock().settings.clickup_of(&path).map(|bound| bound.name).ok_or_else(|| "that project is bound to no ClickUp list in Pitwall.".to_string())?;
                let mut parts = vec!["clickup_create".to_string()];
                // What goes, as it would go: the card by its title and id, and each of what it
                // holds with whether it goes (the tool's own defaults), never left to be guessed.
                let flag = |key: &str, left_out: bool| match args.get(key) {
                    None | Some(Value::Null) => Ok(left_out),
                    Some(Value::Bool(on)) => Ok(*on),
                    Some(_) => Err(format!("`{key}` is true or false.")),
                };
                let (with_note, with_images, assign) = (flag("with_note", true)?, flag("with_images", true)?, flag("assign", false)?);
                let (has_note, images) = match text(args, "card").map(str::trim) {
                    Some(id) => {
                        let board = self.board();
                        let card = board.cards.iter().find(|card| card.id == id && card.path == path).ok_or_else(|| "there is no such card on that project's board.".to_string())?;
                        parts.push(format!("card: \"{}\" ({})", one_line(&card.title, DETAIL_VALUE), card.id));
                        (!card.note.trim().is_empty(), card.images.len())
                    }
                    None => {
                        parts.push(format!("new card: \"{}\"", one_line(text(args, "title").unwrap_or_default(), DETAIL_VALUE)));
                        let note = text(args, "note").filter(|note| !note.trim().is_empty());
                        if let Some(note) = note {
                            parts.push(format!("note: \"{}\"", one_line(note, DETAIL_VALUE)));
                        }
                        (note.is_some(), 0)
                    }
                };
                parts.push(format!("list: {}", one_line(&list, DETAIL_VALUE)));
                if has_note {
                    parts.push(if with_note { "its note as the description" } else { "without its note" }.to_string());
                }
                if images > 0 {
                    parts.push(if with_images { format!("its {images} images attached") } else { "without its images".to_string() });
                }
                parts.push(if assign { "assigned to you" } else { "assigned to no one" }.to_string());
                Ok(parts.join(" · "))
            }
            "clickup_comment" | "clickup_subtask" | "clickup_check" | "clickup_set" => {
                // What people will read is shown whole, never cut; an id by the name it has.
                let mut parts = vec![tool.to_string()];
                parts.extend(self.clickup_work_detail(&project.map(|project| project.path.clone()).unwrap_or_default(), args)?);
                for key in ["name", "text", "status"] {
                    if let Some(words) = text(args, key) {
                        if words.chars().count() > DETAIL_WHOLE {
                            return Err(format!("`{key}` is too long to show the user whole on the card: say it in {DETAIL_WHOLE} characters at most."));
                        }
                        parts.push(format!("{key}: \"{}\"", written_out(words)));
                    }
                }
                for key in ["done", "mine"] {
                    if let Some(on) = args.get(key).and_then(Value::as_bool) {
                        parts.push(format!("{key}: {on}"));
                    }
                }
                Ok(parts.join(" · "))
            }
            "gchat_send" | "gchat_react" => {
                // The chat by its name, and what people will read whole, never cut.
                let path = project.map(|project| project.path.clone()).unwrap_or_default();
                let named = ["under", "message"].iter().find_map(|key| text(args, key)).map(|id| self.gchat_message_of(&path, id)).transpose()?;
                let chat = match &named {
                    Some((_, space)) => self.gchat_chat_by(&path, space, Reach::Write)?,
                    None => self.gchat_chat_of(&path, text(args, "chat"), Reach::Write)?,
                };
                let mut parts = vec![tool.to_string(), format!("chat: \"{}\"", one_line(&chat.name, DETAIL_VALUE))];
                if let Some((message, _)) = &named {
                    parts.push(format!("under: \"{}\"", one_line(&self.gchat_words_of(message)?, DETAIL_VALUE)));
                }
                for key in ["text", "emoji"] {
                    if let Some(words) = text(args, key) {
                        if words.chars().count() > DETAIL_WHOLE {
                            return Err(format!("`{key}` is too long to show the user whole on the card: say it in {DETAIL_WHOLE} characters at most."));
                        }
                        parts.push(format!("{key}: \"{}\"", written_out(words)));
                    }
                }
                if let Some(files) = args.get("files").and_then(Value::as_array).filter(|files| !files.is_empty()) {
                    parts.push(format!("files: {}", files.iter().filter_map(Value::as_str).map(written_out).collect::<Vec<_>>().join(", ")));
                }
                Ok(parts.join(" · "))
            }
            _ => detail_of(tool, args),
        }
    }

    /// Why `source` reads nothing now, while it doesn't.
    fn pilot_read_off(&self, source: Source) -> Option<&'static str> {
        let inner = self.lock();
        let (own, on) = {
            let (reads, integrations) = (&inner.settings.assistant.reads, &inner.settings.integrations);
            match source {
                Source::ClickUp => (reads.clickup, integrations.clickup.on),
                Source::Calendar => (reads.calendar, integrations.calendar.on),
                Source::Mail => (reads.mail, integrations.mail.on),
                Source::GChat => (reads.gchat, integrations.gchat.on && integrations.gchat.account.is_some()),
            }
        };
        match (own, on) {
            (false, _) => Some(read_off(source, true)),
            (true, false) => Some(read_off(source, false)),
            (true, true) => None,
        }
    }

    /// The listed projects' paths.
    fn pilot_paths(&self) -> Vec<String> {
        self.snapshot().projects.into_iter().map(|project| project.path).collect()
    }

    /// The open tasks of the ClickUp lists bound in Pitwall (the one of `project`, else every
    /// listed project's), list by list with the projects bound to it: each one's id, name,
    /// status, due day, whether it is the user's and whether a card holds it. No description.
    fn pilot_clickup_tasks(&self, args: &Value) -> Outcome {
        let projects = match text(args, "project") {
            Some(_) => match self.pilot_project(args) {
                Ok(project) => vec![project],
                Err(outcome) => return outcome,
            },
            None => self.snapshot().projects,
        };
        let mine_only = args.get("mine").and_then(Value::as_bool).unwrap_or(false);
        // The projects bound alike (a team's list) read their list once.
        let mut groups: Vec<(crate::settings::ProjectClickUp, Vec<ProjectView>)> = Vec::new();
        for project in projects {
            let Some(bound) = self.lock().settings.clickup_of(&project.path) else {
                continue;
            };
            match groups.iter_mut().find(|(known, _)| *known == bound) {
                Some((_, members)) => members.push(project),
                None => groups.push((bound, vec![project])),
            }
        }
        if groups.is_empty() {
            return refused(match text(args, "project") {
                Some(name) => format!("{name} is bound to no ClickUp list in Pitwall (its settings, or its team's)."),
                None => "No project is bound to a ClickUp list in Pitwall (a project's settings, or its team's).".to_string(),
            });
        }
        let mut lines = Vec::new();
        let mut count = 0;
        for (_, members) in groups {
            let names = members.iter().map(|project| project.name.as_str()).collect::<Vec<_>>().join(", ");
            let (bound, mut tasks) = match self.clickup_bound_tasks(&members[0].path, mine_only, &|| self.pilot_clickup_on()) {
                Ok(read) => read,
                Err(problem @ (super::super::clickup::Problem::Off | super::super::clickup::Problem::Token | super::super::clickup::Problem::Limited(_))) => {
                    let failure = super::super::clickup::ClickUpFailure::from(problem);
                    return refused(clickup_said(failure.kind, failure.until));
                }
                Err(problem) => {
                    lines.push(format!("The list of {names} couldn't be read: {}", clickup_said(problem.code(), None)));
                    continue;
                }
            };
            // The user's first, then the soonest due, then ClickUp's order.
            tasks.sort_by_key(|held| (!held.mine, held.task.due.unwrap_or(u64::MAX)));
            let mine = tasks.iter().filter(|held| held.mine).count();
            let list = if bound.name.trim().is_empty() { bound.list.clone() } else { one_line(&bound.name, LINE_MAX) };
            lines.push(match mine_only {
                true => format!("List \"{list}\" ({names}): {} open tasks assigned to the user", tasks.len()),
                false => format!("List \"{list}\" ({names}): {} open tasks, {mine} assigned to the user", tasks.len()),
            });
            for held in tasks.iter().take(TASKS_MOST) {
                let mut parts = vec![held.task.id.clone(), one_line(&held.task.name, LINE_MAX), format!("status: {}", if held.task.status.is_empty() { "none" } else { &held.task.status })];
                if let Some(due) = held.task.due {
                    parts.push(format!("due {}", crate::clock::day_name(due)));
                }
                if held.mine && !mine_only {
                    parts.push("assigned to the user".into());
                }
                if held.board {
                    parts.push("a board card holds it".into());
                }
                lines.push(format!("- {}", parts.join(" · ")));
            }
            if tasks.len() > TASKS_MOST {
                lines.push(format!("… and {} more", tasks.len() - TASKS_MOST));
            }
            count += tasks.len();
        }
        (Reply::ok(lines.join("\n")), CallResult::Pilot { count })
    }

    /// One task of a bound list read whole, with its description, cut.
    fn pilot_clickup_task(&self, args: &Value) -> Outcome {
        let Some(task) = text(args, "task") else {
            return refused(clickup_said("link", None));
        };
        let (held, description) = match self.clickup_pilot_task(task.trim(), &self.pilot_paths(), &|| self.pilot_clickup_on()) {
            Ok(read) => read,
            Err(problem) => {
                let failure = super::super::clickup::ClickUpFailure::from(problem);
                return refused(clickup_said(failure.kind, failure.until));
            }
        };
        let mut facts = vec![format!("status: {}", if held.task.status.is_empty() { "none" } else { &held.task.status })];
        if !held.task.list_name.is_empty() {
            facts.push(format!("list: {}", one_line(&held.task.list_name, LINE_MAX)));
        }
        if let Some(due) = held.task.due {
            facts.push(format!("due {}", crate::clock::day_name(due)));
        }
        if held.board {
            facts.push("a board card holds it".into());
        }
        let description = description.trim();
        let mut lines = vec![format!("{} · {}", held.task.id, one_line(&held.task.name, LINE_MAX)), facts.join(" · ")];
        lines.push(if description.is_empty() { "No description.".to_string() } else { format!("Description:\n{}", cut(description, DESCRIPTION_MOST)) });
        (Reply::ok(lines.join("\n")), CallResult::Pilot { count: 1 })
    }

    /// A task of the project's bound list made a card up next, bound to it, as the board's "From
    /// ClickUp" makes it (`clickup_take`): its name the title, its description the note.
    /// `still`: why it may not be made any more, asked again right before it is.
    fn pilot_clickup_card(&self, args: &Value, still: &dyn Fn() -> Option<&'static str>) -> Outcome {
        let project = match self.pilot_project(args) {
            Ok(project) => project,
            Err(outcome) => return outcome,
        };
        let Some(task) = text(args, "task").map(str::trim) else {
            return refused(clickup_said("link", None));
        };
        if self.lock().settings.clickup_of(&project.path).is_none() {
            return refused(format!("{} is bound to no ClickUp list in Pitwall.", project.name));
        }
        if self.clickup_bound_list(task, std::slice::from_ref(&project.path)).is_none() {
            return refused(format!("That task isn't one clickup_tasks listed for the ClickUp list of {}: call clickup_tasks first.", project.name));
        }
        match self.clickup_pilot_take(&project.path, task, &|| self.pilot_clickup_on() && still().is_none()) {
            Ok(cards) => match cards.into_iter().next() {
                Some(card) => (Reply::ok(format!("The card \"{}\" is at the end of {}'s \"Up next\", bound to the task.", card.title, project.name)), CallResult::Card { title: card.title, id: card.id }),
                None => refused(clickup_said("onBoard", None)),
            },
            Err(failure) => refused(still().map_or_else(|| clickup_said(failure.kind, failure.until), str::to_string)),
        }
    }

    /// The calendar's events of today, tomorrow or both, as last read for Delta: no link,
    /// location or notes; declined and cancelled ones left out.
    fn pilot_calendar(self: &Arc<Self>, args: &Value) -> Outcome {
        let days: &[(&str, u64)] = &[("Today", now_ms()), ("Tomorrow", super::super::calendar::day_after(now_ms()))];
        let picked: Vec<(&str, u64)> = match text(args, "day").unwrap_or("both") {
            "today" => days[..1].to_vec(),
            "tomorrow" => days[1..].to_vec(),
            "both" => days.to_vec(),
            _ => return refused("`day` is one of: today, tomorrow, both."),
        };
        let events = match self.calendar_days() {
            Ok(events) => events,
            Err(true) => return refused("The calendar hasn't been read yet. Try again in a moment."),
            Err(false) => return refused(read_off(Source::Calendar, true)),
        };
        let mut lines = Vec::new();
        let mut count = 0;
        for (name, at) in picked {
            let (start, end, date) = crate::clock::local_day(at);
            let held = super::super::calendar::events_of_day(&events, at);
            count += held.len();
            lines.push(match held.len() {
                0 => format!("{name}, {date}: no events."),
                1 => format!("{name}, {date}: 1 event"),
                n => format!("{name}, {date}: {n} events"),
            });
            for event in held {
                // A time on another day than this one says its day too.
                let time = |moment: u64| {
                    let at = i64::try_from(moment).unwrap_or(i64::MAX);
                    if (start..end).contains(&moment) || moment == end { crate::clock::clock(at) } else { format!("{} {}", crate::clock::day_name(moment), crate::clock::clock(at)) }
                };
                let mut parts = vec![if event.all_day { "all day".to_string() } else { format!("{}–{}", time(event.start), time(event.end)) }];
                parts.push(if event.title.is_empty() { "(no title)".to_string() } else { event.title.clone() });
                if !event.calendar.is_empty() {
                    parts.push(format!("calendar: {}", event.calendar));
                }
                if let Some(service) = event.service {
                    let name = match service {
                        crate::calendar::Service::Meet => "Meet",
                        crate::calendar::Service::Zoom => "Zoom",
                        crate::calendar::Service::Teams => "Teams",
                    };
                    parts.push(format!("meeting on {name}"));
                }
                lines.push(format!("- {}", parts.join(" · ")));
            }
        }
        (Reply::ok(lines.join("\n")), CallResult::Pilot { count })
    }

    /// The newest mails of the inboxes held: no body, the first 200 characters alone.
    fn pilot_mail_list(&self, args: &Value) -> Outcome {
        let unread = args.get("unread").and_then(Value::as_bool).unwrap_or(false);
        let most = args.get("most").and_then(Value::as_u64).map_or(MAILS_SHOWN, |most| usize::try_from(most).unwrap_or(MAILS_SHOWN)).clamp(1, super::super::mail::PILOT_MAILS);
        let (mails, all) = match self.mail_pilot_list(text(args, "account"), unread, most) {
            Ok(read) => read,
            Err(problem) => return refused(mail_said(problem)),
        };
        let what = if unread { "unread mails" } else { "mails" };
        let mut lines = vec![match (all, mails.len()) {
            (0, _) => format!("No {what} in the inboxes Pitwall holds now."),
            (all, shown) if shown < all => format!("{all} {what} in the inboxes held; the newest {shown}:"),
            (all, _) => format!("{all} {what} in the inboxes held:"),
        }];
        for mail in &mails {
            let mut parts = vec![mail.id.clone(), sender_of(&mail.from), if mail.subject.trim().is_empty() { "(no subject)".to_string() } else { one_line(&mail.subject, LINE_MAX) }, when(mail.date)];
            parts.push(if mail.seen { "read".into() } else { "unread".into() });
            parts.push(format!("account: {}", mail.account));
            if let Some(project) = &mail.project {
                parts.push(format!("bound to {project}"));
            }
            parts.push(
                match mail.kind {
                    crate::mail::Kind::Person => "a person's",
                    crate::mail::Kind::News => "a newsletter",
                    crate::mail::Kind::Notice => "a notice",
                }
                .into(),
            );
            if mail.attachments {
                parts.push("attachments".into());
            }
            lines.push(format!("- {}", parts.join(" · ")));
            let snippet = one_line(&mail.snippet, 200);
            if !snippet.is_empty() {
                lines.push(format!("  {snippet}"));
            }
        }
        let count = mails.len();
        (Reply::ok(lines.join("\n")), CallResult::Pilot { count })
    }

    /// One mail read whole: its text, cut, and its attachments by name. Never marked read.
    fn pilot_mail_read(&self, args: &Value) -> Outcome {
        let Some(short) = text(args, "mail") else {
            return refused("`mail` is a mail's id, as mail_list gives it.");
        };
        let body = match self.mail_pilot_read(short) {
            Ok(body) => body,
            Err(problem) => return refused(mail_said(problem)),
        };
        let mail = &body.mail;
        let subject = if mail.subject.trim().is_empty() { "(no subject)".to_string() } else { one_line(&mail.subject, LINE_MAX) };
        let mut lines = vec![format!("{} · From: {} · {} · {subject}", mail.id, sender_of(&mail.from), when(mail.date))];
        if !body.attachments.is_empty() {
            lines.push(format!("Attachments: {}", body.attachments.iter().map(|name| one_line(name, LINE_MAX)).collect::<Vec<_>>().join(", ")));
        }
        let text = body.text.trim();
        lines.push(if text.is_empty() { "It has no text.".to_string() } else { format!("Text:\n{text}") });
        if body.cut {
            lines.push("(The rest of its text was cut.)".into());
        }
        (Reply::ok(lines.join("\n")), CallResult::Pilot { count: 1 })
    }

    /// A mail of the inboxes held made a card up next in the project, bound to it, as Posta's
    /// "Make a card" makes it: its subject the title, its text in the note only when asked.
    /// `still`: why it may not be made any more, asked again right before it is.
    fn pilot_mail_card(&self, args: &Value, still: &dyn Fn() -> Option<&'static str>) -> Outcome {
        let project = match self.pilot_project(args) {
            Ok(project) => project,
            Err(outcome) => return outcome,
        };
        let Some(short) = text(args, "mail") else {
            return refused("`mail` is a mail's id, as mail_list gives it.");
        };
        let with_text = args.get("with_text").and_then(Value::as_bool).unwrap_or(false);
        match self.mail_pilot_card(short, &project.path, with_text, || self.pilot_read_off(Source::Mail).is_none() && still().is_none()) {
            Ok(Some(card)) => (Reply::ok(format!("The card \"{}\" is at the end of {}'s \"Up next\", bound to the mail.", card.title, project.name)), CallResult::Pilot { count: 1 }),
            Ok(None) => refused("A card on the board holds that mail already."),
            Err(problem) => refused(self.pilot_read_off(Source::Mail).or_else(still).unwrap_or(mail_said(problem))),
        }
    }

    /// A page of the window, or a project in it, brought up.
    fn pilot_show(&self, args: &Value) -> Outcome {
        if text(args, "project").is_some() {
            return match self.pilot_project(args) {
                Ok(project) => {
                    self.emit(CoreEvent::RevealProject { path: project.path, job: None });
                    (Reply::ok(format!("Pitwall shows {} now.", project.name)), CallResult::Shown)
                }
                Err(outcome) => outcome,
            };
        }
        let Some(page) = text(args, "page").and_then(|page| PAGES.iter().find(|known| **known == page)) else {
            return refused(format!("`page` is one of: {}.", PAGES.join(", ")));
        };
        self.emit(CoreEvent::RevealPage(page));
        (Reply::ok(format!("Pitwall shows its {page} page now.")), CallResult::Shown)
    }

    /// Quiet turned on (for an hour, until the morning, until turned off) or off.
    fn pilot_quiet(&self, args: &Value) -> Outcome {
        let Some(on) = args.get("on").and_then(Value::as_bool) else {
            return refused("`on` is true or false.");
        };
        if !on {
            self.quiet_end();
            return (Reply::ok("Quiet is off."), CallResult::Quiet { on });
        }
        let span = text(args, "for").unwrap_or("hour");
        let Some(span) = super::super::signals::QuietFor::parse(span) else {
            return refused("`for` is one of: hour, morning, open.");
        };
        self.quiet_start(span);
        (Reply::ok("Quiet is on: notifications and sounds are held."), CallResult::Quiet { on })
    }

    /// What the agents did on the days `from`..=`to` (`SUMMARY_DAYS` at most), from the day files
    /// as the Today page and its export count it (`day_figures`): per project and agent, the
    /// minutes worked and waited, the turns, the tokens, the share of the agent's week and the
    /// cost; and each agent's share of its week the whole day took, which a day with more than one
    /// account at work has alone.
    /// A project by its name alone: no session's name, no path, nothing an agent or the user
    /// wrote. Nothing is kept.
    fn pilot_day(&self, args: &Value) -> Outcome {
        use super::super::activity::{DAY_MS, KEEP_DAYS};
        let now = now_ms();
        let today = crate::clock::day_name(now);
        let (from, to) = match (text(args, "from"), text(args, "to")) {
            (None, None) => (today.clone(), today.clone()),
            (Some(day), None) | (None, Some(day)) => (day.to_string(), day.to_string()),
            (Some(from), Some(to)) => (from.to_string(), to.to_string()),
        };
        if git_day(&from).is_none() || git_day(&to).is_none() {
            return refused("Give `from` and `to` as YYYY-MM-DD, or leave them out for today.");
        }
        let oldest = crate::clock::day_name(now.saturating_sub(KEEP_DAYS * DAY_MS));
        let to = to.min(today);
        if from > to {
            return refused("`from` comes after `to`, or after today.");
        }
        if from < oldest {
            return refused(format!("Pitwall keeps the days from {oldest} on."));
        }
        let mut days = vec![from];
        while let Some(next) = days.last().and_then(|day| git_day(day)).map(|(_, end)| crate::clock::day_name(end)).filter(|next| *next <= to) {
            if days.len() == SUMMARY_DAYS {
                return refused(format!("{SUMMARY_DAYS} days at most at once."));
            }
            days.push(next);
        }
        let only = match text(args, "project") {
            Some(_) => match self.pilot_project(args) {
                Ok(project) => Some(project.path),
                Err(outcome) => return outcome,
            },
            None => None,
        };
        let agent = match text(args, "agent") {
            Some(word) => match Agent::parse(word) {
                Some(agent) => Some(agent),
                None => return refused("`agent` is claude, codex or antigravity."),
            },
            None => None,
        };

        let names: HashMap<String, String> = self.snapshot().projects.into_iter().map(|project| (project.path, project.name)).collect();
        let listed: Vec<String> = names.keys().cloned().collect();
        let name_of = |path: &str| match names.get(path) {
            Some(name) => name.clone(),
            None if path.is_empty() => "Projects Pitwall doesn't list".to_string(),
            None => super::super::folder_name(path),
        };
        let mut lines = Vec::new();
        let mut total = Figures::default();
        let mut count = 0;
        for day in &days {
            let mut figures: Vec<_> = self
                .day_figures(day, &listed)
                .into_iter()
                .filter(|figure| only.as_ref().is_none_or(|path| *path == figure.path) && agent.is_none_or(|agent| agent == figure.agent))
                .filter(|figure| figure.work + figure.wait > 0 || figure.turns > 0 || figure.tokens.is_some_and(|tokens| tokens > 0))
                .collect();
            figures.sort_by(|a, b| (b.work + b.wait).cmp(&(a.work + a.wait)).then(b.tokens.cmp(&a.tokens)));
            let mut sum = Figures::default();
            let rows: Vec<String> = figures
                .iter()
                .map(|figure| {
                    let mine = Figures::of(figure);
                    sum.add(&mine);
                    format!("- {} · {}: {}", name_of(&figure.path), figure.agent.name(), mine.line(figure.week.map(|week| (figure.agent, week, false)).as_slice()))
                })
                .collect();
            count += rows.len();
            total.add(&sum);
            if rows.is_empty() {
                lines.push(format!("{day}: nothing was recorded."));
            } else {
                // One project's part of a day says nothing of the whole day's share.
                let weeks: Vec<_> = if only.is_none() { self.day_weeks(day).into_iter().filter(|(of, _, _)| agent.is_none_or(|agent| agent == *of)).collect() } else { Vec::new() };
                lines.push(format!("{day}: {}", sum.line(&weeks)));
                lines.extend(rows);
            }
        }
        if days.len() > 1 {
            lines.push(format!("In all: {}", total.line(&[])));
        }
        (Reply::ok(lines.join("\n")), CallResult::Pilot { count })
    }

    /// The arguments `checkpoint_give` runs with on Delta's card: the agent it goes to and the red
    /// run and step it gives as they are now, so the user ticks the run they see; the host's own
    /// ids of both beside their names, for a run made again under the same one.
    fn give_args(&self, project: &ProjectView, args: &Value) -> Result<Value, String> {
        let Red { run, step, ids } = self.red_run(project)?;
        let agent = match text(args, "agent") {
            Some(word) => Agent::parse(word).ok_or("`agent` is claude, codex or antigravity.")?,
            None => self.give_start(&project.path).ok_or(FOREIGN_PROJECT)?.agent,
        };
        Ok(serde_json::json!({ "run": run, "step": step, "agent": agent.id(), RUN_IDS: [ids.0, ids.1] }))
    }

    /// The project's red run and its red step, by the names the checkpoint shows and the host's
    /// own ids; why not, when it has none to give.
    fn red_run(&self, project: &ProjectView) -> Result<Red, String> {
        let snapshot = self.snapshot();
        if !(snapshot.hosts.bitbucket || snapshot.hosts.github) {
            return Err("Pitwall's checkpoint is off: Bitbucket and GitHub are off in Settings › Integrations.".into());
        }
        let code = snapshot.code.iter().find(|code| code.path == project.path).ok_or_else(|| format!("The checkpoint reads no run of {}.", project.name))?;
        if code.hidden {
            return Err(format!("The user hid {}'s red runs on the checkpoint.", project.name));
        }
        let run = code.run.as_ref().filter(|run| matches!(run.state, crate::hosts::RunState::Failed)).ok_or_else(|| format!("{}'s newest run isn't red.", project.name))?;
        let step = run.failed_step().ok_or_else(|| format!("{}'s red run has no red step to give.", project.name))?;
        let label = if run.label.contains('#') { run.label.clone() } else { format!("{} #{}", run.label, run.number) };
        Ok(Red { run: label, step: step.name.clone(), ids: (run.id.clone(), step.id.clone()) })
    }

    /// The project's red run given to an agent, as the checkpoint's button gives it (`hosts_card`,
    /// its log read now), its tab taking neither the view nor the keyboard. From Delta's card, only
    /// the run the user saw there.
    fn pilot_give(self: &Arc<Self>, args: &Value) -> Outcome {
        let project = match self.pilot_project(args) {
            Ok(project) => project,
            Err(outcome) => return outcome,
        };
        let red = match self.red_run(&project) {
            Ok(red) => red,
            Err(why) => return refused(why),
        };
        let seen = args.get(RUN_IDS).and_then(Value::as_array).map(|ids| ids.iter().map(|id| id.as_str().unwrap_or_default()).collect::<Vec<_>>());
        if seen.is_some_and(|seen| seen != [red.ids.0.as_str(), red.ids.1.as_str()]) {
            return refused(format!("{}'s red run is no longer the one on the card: nothing was given.", project.name));
        }
        let agent = match text(args, "agent") {
            Some(word) => match Agent::parse(word) {
                Some(agent) => agent,
                None => return refused("`agent` is claude, codex or antigravity."),
            },
            None => match self.give_start(&project.path) {
                Some(start) => start.agent,
                None => return refused(FOREIGN_PROJECT),
            },
        };
        if !self.agent_on(agent) {
            return refused(format!("{} is off in Pitwall.", agent.name()));
        }
        let card = match self.hosts_card_of(&project.path, Some((&red.ids.0, &red.ids.1))) {
            Ok(card) => card,
            Err(why) => return refused(format!("The run's card couldn't be written: {why}.")),
        };
        if let Err(why) = self.board_give_unasked(&card.id, Some(agent)) {
            return refused(format!("The card \"{}\" is at the top of {}'s Up next, but it couldn't be given: {why}", card.title, project.name));
        }
        (Reply::ok(format!("The card \"{}\" is at the top of {}'s Up next and was given to {} in a new tab.", card.title, project.name, agent.name())), CallResult::Card { title: card.title, id: card.id })
    }

    /// A line added to the user's own words in Delta's instructions (Settings › Asistan), for the
    /// conversations after this one.
    fn pilot_remember(&self, args: &Value) -> Outcome {
        let line = match remember_line(args) {
            Ok(line) => line,
            Err(why) => return refused(why),
        };
        match self.assistant_remember(&line) {
            Ok(()) => (
                Reply::ok("The line is in the user's own words in Settings › Asistan. It holds from the next conversation on, and the user can delete it there."),
                CallResult::Remembered,
            ),
            Err(why) => refused(why),
        }
    }

    /// The user's answer to Delta's card `id`: the acts at `picked` (their places on it) run, each
    /// as Delta's call with the user's tick, and what came of them goes to Delta as the user's
    /// next message. None picked: the card is turned down. A card that is no longer there (a
    /// newer one took its place), or one of a conversation that is over, does nothing.
    pub fn assistant_answer(self: &Arc<Self>, id: u64, picked: Vec<usize>) -> Result<(), String> {
        self.assistant_answer_with(id, picked, &[])
    }

    /// `assistant_answer` with the words the user corrected on the card (`assistant/edit.rs`):
    /// every one checked before anything runs (one refused leaves the card as it was), each applied
    /// to an act the user ticked alone.
    pub fn assistant_answer_with(self: &Arc<Self>, id: u64, picked: Vec<usize>, edits: &[super::super::assistant::CardEdit]) -> Result<(), String> {
        let (proposal, tab, agent) = {
            let mut inner = self.lock();
            let Some(card) = inner.assistant.proposal.as_ref().filter(|proposal| proposal.id == id) else {
                return Ok(());
            };
            let edited = card.edited(&picked, edits)?;
            let agent = inner.settings.assistant.agent();
            // Delta off, or its agent (a newer Pitwall's too), or a card of a conversation that is
            // over: the card goes, and nothing of it runs.
            let on = inner.settings.assistant.on && agent.is_some_and(|agent| super::super::agents::agent_on(&inner, agent)) && edited.epoch == inner.assistant.epoch;
            let agent = agent.unwrap_or_default();
            inner.assistant.proposal = None;
            (on.then_some(edited), inner.assistant.tab, agent)
        };
        self.notify();
        let (Some(mut proposal), Some(tab)) = (proposal, tab) else {
            return Ok(());
        };
        let Some((tab, epoch)) = self.assistant_answer_to(tab, proposal.epoch)? else {
            return Ok(());
        };
        proposal.epoch = epoch;
        let session = self.assistant_session().unwrap_or_default();
        let Some(text) = self.card_run(&proposal, picked, agent, epoch, &session) else {
            return Ok(());
        };
        self.assistant_tell(tab, epoch, text)
    }

    /// What came of the user's answer, as Delta's next message in its chat `tab`: told only to the
    /// conversation it is of (`epoch`), never to one begun there meanwhile.
    pub(in crate::core) fn assistant_tell(self: &Arc<Self>, tab: u64, epoch: u64, text: String) -> Result<(), String> {
        if self.lock().assistant.epoch != epoch {
            return Ok(());
        }
        let message = crate::chat::wire::ChatOutgoing { text, images: Vec::new(), documents: Vec::new(), priority: "next".into(), pasted: false, words: None, mode: None };
        self.chat_send(tab, message).map(|_| ())
    }

    /// Where an answer of the user's to Delta goes (a card's, an undo's) and its conversation, made
    /// sure of before anything runs: Delta's chat `tab` as it is; one whose process ended opened
    /// again on its session, the same conversation under a new counter; one that opens on
    /// another conversation runs nothing. None when there is no chat of Delta's.
    pub(in crate::core) fn assistant_answer_to(self: &Arc<Self>, tab: u64, epoch: u64) -> Result<Option<(u64, u64)>, String> {
        match self.chat_pilot_state(tab) {
            Some(state) if !state.ended => Ok(Some((tab, epoch))),
            Some(state) => {
                let again = self.assistant_open()?;
                if self.assistant_session().as_deref() != Some(state.session.as_str()) {
                    return Err(t!("assistant.bar.failed"));
                }
                Ok(Some((again, self.lock().assistant.epoch)))
            }
            None => Ok(None),
        }
    }

    /// The acts of `proposal` at `picked` run, as Delta's calls in `session` with the user's tick,
    /// while Delta, its agent and its conversation (`epoch`) last; what came of them, as Delta's
    /// next message says it. None when the conversation ended meanwhile: there is no one to tell.
    pub(in crate::core) fn card_run(self: &Arc<Self>, proposal: &super::super::assistant::Proposal, picked: Vec<usize>, agent: Agent, epoch: u64, session: &str) -> Option<String> {
        // A card runs only in the conversation that put it up.
        if proposal.epoch != epoch {
            return None;
        }
        let picked: HashSet<usize> = picked.into_iter().filter(|at| *at < proposal.items.len()).collect();
        let mut lines = Vec::new();
        let mut over = false;
        let mut undone: Vec<undo::Undone> = Vec::new();
        for (at, item) in proposal.items.iter().enumerate() {
            if !picked.contains(&at) {
                lines.push(format!("- not ticked: {}", item.label));
                continue;
            }
            // Each act checks again that Delta is still on, its agent too, and its conversation
            // the one the card came from: one let go meanwhile runs nothing more.
            over = over || {
                let inner = self.lock();
                inner.assistant.epoch != epoch || !inner.settings.assistant.on || !super::super::agents::agent_on(&inner, agent)
            };
            if over {
                continue;
            }
            let Some(tool) = mcp::pilot_tool(&item.tool) else {
                continue;
            };
            let mut args = item.args.clone();
            if !item.project.is_empty() {
                // The card's project by its folder, as the user saw it: one forgotten since runs
                // nothing.
                args["project"] = Value::String(item.path.clone());
                if self.pilot_project(&args).map(|project| project.path).ok().as_deref() != Some(item.path.as_str()) {
                    lines.push(format!("- refused {}: its project is no longer the one on the card", item.label));
                    continue;
                }
            }
            // What the act needs read before it runs, for its way back (`assistant/undo.rs`).
            let before = undo::undoable(tool.name).then(|| self.undo_before(tool.name, &item.path, &args));
            let (reply, result) = self.pilot_run_in(agent, tool.name, session, epoch, &args, true);
            if let (Some(before), false) = (before, reply.error) {
                let reverses = self.undo_after(tool.name, &item.path, before, &result);
                if !reverses.is_empty() {
                    undone.push(undo::Undone { label: item.label.clone(), reverses });
                }
            }
            // An act on several tabs or cards says what came of each: one that reached none of them
            // did nothing.
            let none = matches!(result, CallResult::TabsClosed { count: 0 } | CallResult::TabsSent { count: 0 } | CallResult::MovedCards { count: 0, .. });
            self.radio_note(Some(session), tool.name, result);
            let came: Vec<&str> = reply.text.lines().map(|line| line.trim().trim_start_matches("- ")).filter(|line| !line.is_empty()).collect();
            let said = cut(&came.join("; "), CAME_MAX);
            let corrected = if item.edited.is_empty() { String::new() } else { format!(" (the user corrected its {} on the card)", item.edited.join(" and ")) };
            lines.push(format!("- {} {}{corrected}: {said}", if reply.error { "refused" } else if none { "nothing done" } else { "done" }, item.label));
        }
        if over {
            return None;
        }
        // The last card answered is the one that may be undone, this one's acts or none.
        {
            let mut inner = self.lock();
            if inner.assistant.epoch != epoch {
                return None;
            }
            inner.assistant.undo = (!undone.is_empty()).then(|| undo::Ledger { card: proposal.id, title: proposal.title.clone(), epoch, until: now_ms() + undo::UNDO_FOR, acts: undone });
        }
        self.notify();
        Some(if picked.is_empty() {
            format!("[Pitwall] The user turned down the card \"{}\": nothing was done.", proposal.title)
        } else {
            format!("[Pitwall] The user answered the card \"{}\" ({} of {} ticked):\n{}", proposal.title, picked.len(), proposal.items.len(), lines.join("\n"))
        })
    }
}
