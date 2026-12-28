//! What each verb does (`docs/PROTOCOL.md` of the phone app): the door's connection checked its
//! right, its signature and its grant before it comes here. Every act goes through the same
//! functions as the window's own clicks, with their guards: a command marked "ask first" never
//! runs, a pinned tab never closes, nothing is written into a tab whose agent shows a dialog.

use std::sync::Arc;

use pitwall_link::rights::{Level, Terminal};
use pitwall_link::view::TabRow;
use serde_json::{json, Value};

use super::conn::Conn;
use super::{project_key, screen};
use crate::agent::Agent;
use crate::chat::wire::{ChatOutgoing, OutImage};
use crate::core::board::{decode_image, Card, Column, Give};
use crate::core::laps::{Place, When};
use crate::core::output::MARKER;
use crate::core::prompt_images;
use crate::core::routing::Origin;
use crate::core::send::KeysFor;
use crate::core::Core;

/// What one reply of a chat's carries to a phone at most, in bytes of its frames' text: well under
/// what a message may be (`pitwall_link::wire::MAX_MESSAGE`) and what may wait for a phone
/// (`conn::QUEUE_MAX`), both 8 MB. A long chat (it holds 16 MB, its log's pages 8 MB) comes a page
/// at a time, never in one reply that would cut the line.
const CHAT_PAGE: usize = 3 << 20;
/// A frame heavier than a page goes on one of its own up to this; one heavier still never reaches
/// a phone.
const CHAT_FRAME_MAX: usize = 5 << 20;

/// The part of a log's page (`frames`, oldest first) that goes to a phone, the newest `skip` of it
/// given already: the newest of the rest that fit on a page, and how many of the newest the next
/// part leaves out while some of it is left.
fn log_part(mut frames: Vec<Value>, skip: usize) -> (Vec<Value>, Option<usize>) {
    let all = frames.len();
    frames.truncate(all.saturating_sub(skip));
    let weights: Vec<usize> = frames.iter().map(|frame| serde_json::to_vec(frame).map_or(usize::MAX, |text| text.len())).collect();
    let (kept, next) = crate::core::chat::newest_fitting(&weights, CHAT_PAGE, CHAT_FRAME_MAX);
    let part = kept.into_iter().map(|at| std::mem::take(&mut frames[at])).collect();
    (part, next.map(|end| all - end))
}

/// A page of a chat's frames as a phone gets them: no picture's data among them.
fn light<F: serde::Serialize>(frames: Vec<F>) -> Vec<Value> {
    frames.into_iter().filter_map(|frame| serde_json::to_value(frame).ok()).map(super::conn::without_pictures).collect()
}

/// What a phone gives back for the page before the one it got: the frames the chat holds still
/// (`{"held": n}`), else its log's own cursor, else nothing (the conversation's start).
fn held_cursor(rest: Option<u64>, log: Option<Value>) -> Option<Value> {
    rest.map(|before| json!({ "held": before })).or(log)
}

type Answer = Result<Value, (&'static str, String)>;

fn fail(code: &'static str) -> (&'static str, String) {
    (code, String::new())
}

fn failed(code: &'static str, text: String) -> (&'static str, String) {
    (code, text)
}

fn str_arg<'a>(args: &'a Value, name: &str) -> Result<&'a str, (&'static str, String)> {
    args.get(name).and_then(Value::as_str).ok_or_else(|| fail("bad"))
}

fn u64_arg(args: &Value, name: &str) -> Result<u64, (&'static str, String)> {
    args.get(name).and_then(Value::as_u64).ok_or_else(|| fail("bad"))
}

fn bool_arg(args: &Value, name: &str) -> Result<bool, (&'static str, String)> {
    args.get(name).and_then(Value::as_bool).ok_or_else(|| fail("bad"))
}

/// Images one message or one paste of a phone's carries at most.
const IMAGES_MAX: usize = 4;
/// What they weigh together at most, as base64: well under a message of the line
/// (`pitwall_link::wire::MAX_MESSAGE`). The phone scales them before it sends them.
const IMAGES_BYTES: usize = 6 << 20;

/// The images (`data:` URLs) a phone gave under `images`; none without the word.
fn images_arg(args: &Value) -> Result<Vec<String>, (&'static str, String)> {
    let Some(given) = args.get("images") else {
        return Ok(Vec::new());
    };
    let given = given.as_array().ok_or_else(|| fail("bad"))?;
    if given.len() > IMAGES_MAX {
        return Err(fail("limit"));
    }
    let images = given.iter().map(|each| each.as_str().map(str::to_string).ok_or_else(|| fail("bad"))).collect::<Result<Vec<_>, _>>()?;
    if images.iter().map(String::len).sum::<usize>() > IMAGES_BYTES {
        return Err(fail("limit"));
    }
    Ok(images)
}

/// An image as a chat's message carries it: what its bytes say it is, never what the phone said.
fn chat_image(data: &str) -> Result<OutImage, (&'static str, String)> {
    let (kind, _) = decode_image(data).map_err(|_| fail("bad"))?;
    let (_, encoded) = data.split_once(";base64,").ok_or_else(|| fail("bad"))?;
    Ok(OutImage { media_type: kind.mime().into(), data: encoded.to_string() })
}

/// A line of text a phone gave: no control character, `max` characters at most.
fn line(text: &str, max: usize) -> Result<String, (&'static str, String)> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > max || text.chars().any(char::is_control) {
        return Err(fail("bad"));
    }
    Ok(text.to_string())
}

/// An output's lines as a phone sees them: no line the core wrote itself (its markers), and of a
/// run's head neither its command line nor its folder (`$ …` and the folder under it), which the
/// window's pane shows and the phone never.
pub(super) fn phone_lines<'a>(lines: &'a [String], launch: &[String]) -> Vec<&'a str> {
    let mut shown = Vec::with_capacity(lines.len());
    let mut head = 0;
    for line in lines {
        // A run's own launch lines, as its start wrote them (`Core::phone_launch`): a first run
        // has no marker over them, and the live output brings them one by one.
        if launch.iter().any(|said| said == line) {
            continue;
        }
        if let Some(rest) = line.strip_prefix(MARKER) {
            head = if rest.starts_with("started\t") { 2 } else { 0 };
            continue;
        }
        if head == 2 && line.starts_with("$ ") {
            head = 1;
            continue;
        }
        if head == 1 && line.starts_with("  ") && line.trim_start().starts_with(['/', '~']) {
            head = 0;
            continue;
        }
        head = 0;
        shown.push(line.as_str());
    }
    shown
}

/// A card as the phone sees it: its title, a short note, where it stands; never its session.
fn card_row(card: &Card, whole: bool) -> Value {
    let column = match card.column {
        Column::Queued => "next",
        Column::Claude => "work",
        Column::Review => "review",
        Column::Done => "done",
    };
    let note: String = if whole { card.note.clone() } else { card.note.chars().take(400).collect() };
    let agent = card.start.as_ref().map(|start| start.agent).unwrap_or_default();
    json!({
        "id": card.id,
        "project": project_key(&card.path),
        "title": card.title,
        "column": column,
        "agent": agent.id(),
        "by": card.by.map(Agent::id),
        "note": note,
        "images": card.images.len(),
        "state": if card.starting { Some("starting") } else if card.schedule.is_some() { Some("scheduled") } else { None },
    })
}

impl Core {
    fn phone_path(&self, args: &Value) -> Result<String, (&'static str, String)> {
        let key = str_arg(args, "project")?;
        self.phone_project(key).ok_or_else(|| fail("gone"))
    }

    fn phone_tab(self: &Arc<Self>, args: &Value) -> Result<(u64, TabRow), (&'static str, String)> {
        let tab = u64_arg(args, "tab")?;
        let row = self.phone_tab_visible(tab).ok_or_else(|| fail("gone"))?;
        Ok((tab, row))
    }

    fn phone_card(&self, id: &str) -> Result<Card, (&'static str, String)> {
        let card = self.board_state().into_iter().find(|card| card.id == id).ok_or_else(|| fail("gone"))?;
        // Only a listed project's card.
        self.phone_project(&project_key(&card.path)).ok_or_else(|| fail("gone"))?;
        Ok(card)
    }

    /// The tab a session waits in, when it is one of Pitwall's the phone may see.
    fn phone_session_tab(self: &Arc<Self>, agent: Agent, session: &str) -> Option<(u64, crate::core::radio::TabNow)> {
        let tabs = self.lock().terminal_list.iter().filter(|view| !view.apart && !view.elevated).map(|view| (view.path.clone(), view.id)).collect::<Vec<_>>();
        let mut by_path: std::collections::HashMap<String, Vec<u64>> = std::collections::HashMap::new();
        for (path, id) in tabs {
            by_path.entry(path).or_default().push(id);
        }
        for (path, ids) in by_path {
            for now in self.tabs_now(&path, &ids) {
                if now.session.as_ref().is_some_and(|(a, s)| *a == agent && s == session) {
                    return Some((now.view.id, now));
                }
            }
        }
        None
    }

    /// Whether tab `id`'s own screen waits for one of its choices to be picked.
    pub(in crate::core) fn shows_choices(&self, id: u64) -> bool {
        self.screen_rows(id).is_some_and(|rows| screen::choosing(&rows))
    }

    /// The dialog on a tab's screen.
    fn phone_dialog(&self, tab: u64, permission: bool) -> Option<screen::Dialog> {
        screen::dialog(&self.screen_rows(tab)?, permission)
    }

    fn screen_rows(&self, tab: u64) -> Option<Vec<String>> {
        let (cols, rows) = self.terminal_facts(tab)?.size?;
        // All the tab drew, what is held for a window not showing it too.
        let data = self.terminal_drawn(tab)?;
        Some(screen::rows_of(&data, cols, rows))
    }

    /// A write grant's minutes: with no key, and in all (Settings › Telefon).
    pub(super) fn phone_grant_limits(&self) -> (Option<u32>, Option<u32>) {
        let settings = &self.lock().settings.phone_door;
        (settings.grant_idle, settings.grant_max)
    }

    /// Whether keys may go into tab `tab` now (`judge_keys`): a shell that runs a program too.
    fn phone_keys_judge(self: &Arc<Self>, tab: u64) -> Option<KeysFor> {
        let shells = self.lock().settings.phone_door.shells;
        self.judge_keys(tab, shells)
    }
}

/// Whether tab `tab` may be written to at this very moment (`Conn::agent_reads`), looked at right
/// before each key: a yes of a moment ago (`keys_ok`) may be older than its agent's end.
fn phone_agent_reads(core: &Arc<Core>, conn: &Conn, tab: u64) -> Result<(), (&'static str, String)> {
    match conn.agent_reads(tab) {
        Ok(()) => Ok(()),
        Err("busy") => Err(fail("busy")),
        Err(code) => {
            conn.tab_exit(tab);
            core.phone_shown();
            core.phone_marks();
            Err(fail(code))
        }
    }
}

/// A tab whose session rests is woken by a phone's keys, which are dropped: the Mac would hold
/// them for the agent until it is up (`rest_typed`), past a grant that may end meanwhile, so the
/// phone types again once the agent is there, under its grant then.
fn phone_unrest(core: &Arc<Core>, tab: u64) -> Result<(), (&'static str, String)> {
    if core.resting(tab) {
        core.wake_rest(tab);
        return Err(fail("busy"));
    }
    Ok(())
}

pub(super) fn run(core: &Arc<Core>, conn: &Arc<Conn>, verb: &str, args: &Value, level: Level, terminal: Terminal) -> Answer {
    match verb {
        "hello" => {
            let settings = core.lock().settings.phone_door.clone();
            let lang = core.snapshot().language;
            Ok(json!({
                "mac": super::mac_name(),
                "level": level,
                "terminal": terminal,
                "shells": settings.shells,
                "grant": { "idle": settings.grant_idle, "max": settings.grant_max },
                "lang": lang,
                "proto": pitwall_link::PROTO,
                "voice": core.phone_voice_on(&conn.device),
                // The agents a new tab may be opened with, as the Mac has them on (an older phone
                // skips it and offers Claude and Codex as before).
                "agents": Agent::ALL.into_iter().filter(|agent| agent.caps().start && core.agent_on(*agent)).map(Agent::id).collect::<Vec<_>>(),
                // Those of them a new chat may be opened with.
                "chats": Agent::ALL.into_iter().filter(|agent| agent.caps().chat && core.agent_on(*agent)).map(Agent::id).collect::<Vec<_>>(),
                // Where the Mac is reached now: the phone keeps them beside its QR's.
                "hosts": super::reach(settings.lan, settings.tailscale),
                // What it takes of the phone's answers: 1, every answer the window's own gives
                // (a chat card's whole, a terminal dialog's every seen choice and free words); 2, a
                // multiple choice's own words apart too (`annotations`).
                "asks": 2,
                // It takes images with a chat's message and into an agent's terminal
                // (`chat.send`'s `images`, `tab.image`).
                "images": 1,
                // It shows the canvases, takes their answers (`canvas.*`) and wakes the phone for a
                // new one (the box `canvas`).
                "canvases": 1,
                // It wakes the phone once a night shift is over (the box `night`).
                "night": 1,
                // It takes "Seen" on a finished turn (`session.seen`).
                "seen": 1,
            }))
        }
        "ping" => Ok(json!({})),
        "view.sub" => {
            conn.subscribe_view();
            let turn = conn.view_turn();
            let base = core.phone_view_base();
            let view = core.phone_view_for(&base, conn, level, terminal);
            let reply = conn.view_reply(view, turn);
            // What changed while it was read goes out at the loop's next look.
            core.door.shared.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
            Ok(reply)
        }
        "project.get" => {
            let path = core.phone_path(args)?;
            let base = core.phone_view_base();
            let view = core.phone_view_for(&base, conn, level, terminal);
            let key = project_key(&path);
            let project = view.projects.into_iter().find(|project| project.key == key).ok_or_else(|| fail("gone"))?;
            let cards: Vec<Value> = core.board_state().iter().filter(|card| card.path == path).map(|card| card_row(card, false)).collect();
            Ok(json!({ "project": project, "cards": cards }))
        }
        "output.tail" => {
            let path = core.phone_path(args)?;
            let job = args.get("job").and_then(Value::as_str);
            let key = match job {
                Some(job) => {
                    core.snapshot().projects.iter().find(|project| project.path == path).and_then(|project| project.commands.iter().find(|command| command.id == job)).ok_or_else(|| fail("gone"))?;
                    crate::core::jobs::job_key(&path, job)
                }
                None => path.clone(),
            };
            let lines = core.read_output(&key);
            let run = lines.iter().rposition(|line| line.starts_with(&format!("{MARKER}started\t"))).unwrap_or(0);
            let shown = phone_lines(&lines[run..], &core.door.shared.launch_lines(&key));
            Ok(json!({ "lines": &shown[shown.len().saturating_sub(200)..] }))
        }
        "output.sub" | "output.unsub" => {
            let path = core.phone_path(args)?;
            let job = args.get("job").and_then(Value::as_str).map(str::to_string);
            if !conn.subscribe_output(path, job, verb == "output.sub") {
                return Err(fail("limit"));
            }
            Ok(json!({}))
        }
        "wait.get" => {
            let base = core.phone_view_base();
            // A page left open over a reconnect may ask before the view named its sessions.
            for wait in &base.waits {
                conn.handle_of(wait.agent, &wait.id);
            }
            let (agent, session) = conn.session_of(str_arg(args, "handle")?).ok_or_else(|| fail("gone"))?;
            let wait = base.waits.iter().find(|wait| wait.agent == agent && wait.id == session).ok_or_else(|| fail("gone"))?;
            let tab = core.phone_session_tab(agent, &session);
            let mut dialog = Value::Null;
            let mut chat = Value::Null;
            if let Some((tab, now)) = &tab {
                if now.view.kind == "chat" {
                    let buffer = core.chat_buffer(*tab, u64::MAX).map_err(|error| failed("gone", error))?;
                    chat = json!({ "tab": tab, "pending": buffer.pending, "modes": buffer.info.map(|info| info.modes).unwrap_or_default() });
                } else if wait.row.kind != "finished" && now.dialog {
                    // Only while `wait.answer` would take its answer (`now.dialog` there too).
                    if let Some(found) = core.phone_dialog(*tab, wait.row.kind != "question") {
                        dialog = json!({ "tab": tab, "rows": found.rows, "print": found.print, "barred": found.barred, "free": found.free, "choices": found.choices, "multi": found.multi, "seen": found.seen });
                    }
                }
            }
            let last = (wait.row.kind == "finished").then(|| core.last_message(&session)).flatten();
            Ok(json!({
                "handle": str_arg(args, "handle")?,
                "kind": wait.row.kind,
                "agent": wait.row.agent,
                "project": wait.row.project,
                "projectName": wait.row.project_name,
                "tool": wait.row.tool,
                "tab": tab.map(|(tab, _)| tab),
                "dialog": dialog,
                "chat": chat,
                "last": last,
            }))
        }
        "session.last" => {
            let (_, session) = conn.session_of(str_arg(args, "handle")?).ok_or_else(|| fail("gone"))?;
            Ok(json!({ "text": core.last_message(&session) }))
        }
        "board.list" => {
            let path = core.phone_path(args)?;
            let cards: Vec<Value> = core.board_state().iter().filter(|card| card.path == path).map(|card| card_row(card, false)).collect();
            Ok(json!({ "cards": cards }))
        }
        "card.get" => Ok(card_row(&core.phone_card(str_arg(args, "id")?)?, true)),
        "laps.list" => {
            let state = core.laps_state();
            let jobs: Vec<Value> = state
                .laps
                .iter()
                .map(|lap| {
                    let last = lap.last.iter().max_by_key(|mark| mark.due).map(|mark| json!({ "at": mark.due, "result": mark.result, "unread": mark.unread }));
                    json!({
                        "id": lap.lap.id,
                        "name": lap.lap.name,
                        // `LapView::project` is the listed project's name; its key is its folder's.
                        "project": lap.project.as_ref().and_then(|_| match &lap.lap.place { Place::Project { path } => Some(project_key(path)), Place::Folder { .. } => None }),
                        "projectName": lap.project,
                        "kind": lap.lap.kind,
                        "agent": lap.lap.start.agent,
                        // The project whose event it waits for is kept by its folder, which no phone is told.
                        "when": match &lap.lap.when { When::Event { event, .. } => json!({ "kind": "event", "event": event }), when => json!(when) },
                        "paused": lap.lap.paused.is_some(),
                        "held": lap.lap.review,
                        "off": !lap.lap.on,
                        "running": lap.running.is_some(),
                        "last": last,
                        "next": lap.lap.next_at,
                    })
                })
                .collect();
            Ok(json!({ "jobs": jobs }))
        }
        "lap.result" => {
            let id = str_arg(args, "id")?;
            let state = core.laps_state();
            let lap = state.laps.iter().find(|lap| lap.lap.id == id).ok_or_else(|| fail("gone"))?;
            let mark = lap.last.iter().max_by_key(|mark| mark.due).ok_or_else(|| fail("gone"))?;
            let result = core.lap_result(&mark.id).map_err(|error| failed("gone", error))?;
            // A script's kept output, its last lines as the Mac's dialog shows them; never the
            // command line it ran (`LapResult::command`).
            let output: Option<Vec<String>> = result.script.map(|lines| {
                let lines: Vec<String> = lines.into_iter().filter(|line| !line.starts_with(MARKER)).map(|line| line.chars().take(400).collect()).collect();
                lines[lines.len().saturating_sub(80)..].to_vec()
            });
            Ok(json!({ "at": mark.due, "result": mark.result, "text": result.message, "output": output }))
        }
        "fuel.get" => {
            let base = core.phone_view_base();
            Ok(json!(base.view.fuel))
        }
        "day.get" => {
            let date = args.get("date").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| chrono::Local::now().format("%Y-%m-%d").to_string());
            if chrono::NaiveDate::parse_from_str(&date, "%Y-%m-%d").is_err() {
                return Err(fail("bad"));
            }
            let names: std::collections::HashMap<String, String> = core.snapshot().projects.into_iter().map(|project| (project.path, project.name)).collect();
            let listed: Vec<String> = names.keys().cloned().collect();
            let minutes = |ms: u64| (ms + 30_000) / 60_000;
            let rows: Vec<Value> = core
                .day_figures(&date, &listed)
                .into_iter()
                .filter(|figure| figure.work + figure.wait > 0 || figure.turns > 0 || figure.tokens.is_some_and(|tokens| tokens > 0))
                .map(|figure| {
                    json!({
                        "project": names.get(&figure.path).cloned().unwrap_or_default(),
                        "agent": figure.agent.id(),
                        "work": minutes(figure.work),
                        "wait": minutes(figure.wait),
                        "turns": figure.turns,
                        "tokens": figure.tokens.unwrap_or(0),
                        "cost": figure.cost.unwrap_or(0.0),
                    })
                })
                .collect();
            Ok(json!({ "rows": rows }))
        }
        "checkpoint.get" => {
            let base = core.phone_view_base();
            Ok(json!(base.view.runs))
        }
        "delta.get" => {
            let snapshot = core.snapshot();
            if !core.phone_view_base().view.delta {
                return Ok(json!({ "messages": [], "cards": [], "working": false }));
            }
            let messages = match snapshot.assistant.tab.and_then(|tab| core.chat_buffer(tab, 0).ok()) {
                Some(buffer) => delta_messages(&buffer.frames),
                None => Vec::new(),
            };
            let cards: Vec<Value> = snapshot
                .assistant
                .proposal
                .iter()
                // Each act as Pitwall reads it (`detail_of`: its tool and arguments), under the words
                // Delta gave it: the phone shows both, as the Mac's card does.
                .map(|proposal| json!({ "id": proposal.id.to_string(), "title": proposal.title, "acts": proposal.items.iter().enumerate().map(|(n, item)| json!({ "n": n, "text": item.label, "tool": item.tool, "project": item.project, "detail": item.detail })).collect::<Vec<_>>() }))
                .collect();
            // Whether it is at work, for the phone's waiting line: never on what, as its tools aren't told.
            let working = snapshot.assistant.tab.and_then(|tab| core.chat_pilot_state(tab)).is_some_and(|state| state.working);
            Ok(json!({ "messages": messages, "cards": cards, "working": working }))
        }
        "delta.send" => {
            if !core.phone_view_base().view.delta {
                return Err(fail("refused"));
            }
            let text = line(str_arg(args, "text")?, 4000).or_else(|_| {
                // A message may hold lines.
                let text = str_arg(args, "text")?.trim().to_string();
                if text.is_empty() || text.chars().count() > 4000 || text.chars().any(|c| c.is_control() && c != '\n') {
                    Err(fail("bad"))
                } else {
                    Ok(text)
                }
            })?;
            let message = ChatOutgoing { text, images: Vec::new(), documents: Vec::new(), priority: "next".into(), pasted: false, words: None, mode: None };
            let tab = core.assistant_send(message).map_err(|error| failed("refused", error))?;
            Ok(json!({ "tab": tab }))
        }
        "delta.answer" => {
            if !core.phone_view_base().view.delta {
                return Err(fail("refused"));
            }
            let card = args.get("card").and_then(|card| card.as_u64().or_else(|| card.as_str().and_then(|text| text.parse().ok()))).ok_or_else(|| fail("bad"))?;
            let picked: Vec<usize> = args.get("picked").and_then(Value::as_array).ok_or_else(|| fail("bad"))?.iter().filter_map(Value::as_u64).map(|n| n as usize).collect();
            core.assistant_answer(card, picked).map_err(|error| failed("refused", error))?;
            Ok(json!({}))
        }
        "canvas.get" => super::canvas::get(core, conn, args),
        "canvas.read" => super::canvas::read(conn, args),
        "canvas.close" => super::canvas::close(conn, args),
        "canvas.send" => super::canvas::send(core, args),
        "canvas.takeBack" => super::canvas::take_back(core, args),
        "canvas.resume" => super::canvas::resume(core, args),
        "push.set" => {
            let endpoint = args.get("endpoint").and_then(Value::as_str).map(str::to_string);
            if endpoint.as_deref().is_some_and(|url| !super::push::address_ok(url)) {
                return Err(fail("bad"));
            }
            // The boxes a phone may tick alone (`relay::is_box`), each once: the wakes go by them.
            let mut events: Vec<String> = Vec::new();
            for event in args.get("events").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
                if crate::core::relay::is_box(event) && !events.iter().any(|kept| kept == event) {
                    events.push(event.to_string());
                }
            }
            core.door.shared.store().set_push(&conn.device, endpoint, events).map_err(|error| failed("gone", error))?;
            core.door.shared.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
            Ok(json!({}))
        }
        "news.set" => {
            // The phone's news key, its public half (`notice.rs`), or null to forget it.
            let key = match args.get("key") {
                None | Some(Value::Null) => None,
                Some(Value::String(text)) => Some(pitwall_link::unb64(text).and_then(|bytes| <[u8; 32]>::try_from(bytes).ok()).ok_or_else(|| fail("bad"))?),
                Some(_) => return Err(fail("bad")),
            };
            core.door.shared.store().set_news(&conn.device, key.as_ref()).map_err(|error| if error == "bad" { fail("bad") } else { failed("gone", error) })?;
            core.phone_notices_kept();
            core.door.shared.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
            Ok(json!({}))
        }
        "unpair" => {
            let device = conn.device.clone();
            let core = Arc::clone(core);
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(200));
                let _ = core.phone_device_remove(&device);
            });
            Ok(json!({}))
        }
        "wait.answer" | "question.answer" => wait_answer(core, conn, args),
        "session.reply" => {
            let (agent, session) = conn.session_of(str_arg(args, "handle")?).ok_or_else(|| fail("gone"))?;
            let text = str_arg(args, "text")?;
            if text.trim().is_empty() || text.chars().count() > 8000 {
                return Err(fail("bad"));
            }
            let (tab, _) = core.phone_session_tab(agent, &session).ok_or_else(|| fail("refused"))?;
            // To the agent alone: one that ended meanwhile leaves its shell with no line of it.
            let sent = core.send_to_agent(tab, text).ok_or_else(|| fail("bad"))?;
            match sent.skipped {
                None => Ok(json!({ "tab": tab })),
                Some(skip) => Err(failed("refused", format!("{skip:?}"))),
            }
        }
        "session.seen" => {
            let (_, session) = conn.session_of(str_arg(args, "handle")?).ok_or_else(|| fail("gone"))?;
            let since = args.get("since").and_then(Value::as_u64).ok_or_else(|| fail("bad"))?;
            // The turn the phone showed alone: one that ended after it wasn't looked at.
            if !core.finished_by(&session, since) {
                return Err(fail("stale"));
            }
            core.mark_session_seen(&session);
            Ok(json!({}))
        }
        "voice.begin" | "voice.chunk" => super::voice::run(core, conn, verb, args),
        "card.done" => {
            let card = core.phone_card(str_arg(args, "id")?)?;
            if card.column != Column::Review {
                return Err(fail("refused"));
            }
            core.board_move(&card.id, "done", 0).map_err(|error| failed("refused", error))?;
            Ok(json!({}))
        }
        "server.start" | "server.stop" | "server.restart" => {
            let path = core.phone_path(args)?;
            // As the window's buttons do: a server a VS Code window runs is asked of that window.
            use crate::core::routing::Action;
            let action = match verb {
                "server.start" => Action::Start,
                "server.stop" => Action::Stop,
                _ => Action::Restart,
            };
            if !core.route(&path, action, false, Origin::Phone) {
                return Err(fail("refused"));
            }
            Ok(json!({}))
        }
        "command.run" | "command.stop" => {
            let path = core.phone_path(args)?;
            let id = str_arg(args, "id")?;
            let command = core.snapshot().projects.into_iter().find(|project| project.path == path).and_then(|project| project.commands.into_iter().find(|command| command.id == id)).ok_or_else(|| fail("gone"))?;
            if verb == "command.run" {
                if command.confirm {
                    return Err(fail("refused"));
                }
                if !core.run_command(&path, id) {
                    return Err(fail("busy"));
                }
            } else {
                core.stop_command(&path, id);
            }
            Ok(json!({}))
        }
        "card.add" => {
            let path = core.phone_path(args)?;
            let title = line(str_arg(args, "title")?, 200)?;
            let note = args.get("note").and_then(Value::as_str).unwrap_or("");
            if note.chars().count() > 8000 {
                return Err(fail("bad"));
            }
            let card = core.board_add(&path, &title, note, &[]).map_err(|error| failed("refused", error))?;
            Ok(card_row(&card, false))
        }
        "card.give" => {
            let card = core.phone_card(str_arg(args, "id")?)?;
            if card.column != Column::Queued {
                return Err(fail("refused"));
            }
            core.board_give(&card.id, Give::New, None).map_err(|error| failed("refused", error))?;
            Ok(json!({}))
        }
        "run.give" => {
            let path = core.phone_path(args)?;
            // Asked again once its agent has it (a tap tried again): it is given already.
            if let Some(card) = core.hosts_card_at_work(&path) {
                return Ok(card_row(&card, false));
            }
            let card = core.hosts_card(&path).map_err(|error| failed("refused", error))?;
            core.board_give(&card.id, Give::New, None).map_err(|error| failed("refused", error))?;
            Ok(card_row(&card, false))
        }
        "lap.pause" | "lap.resume" => {
            let id = str_arg(args, "id")?;
            let paused = if verb == "lap.resume" { false } else { args.get("paused").and_then(Value::as_bool).unwrap_or(true) };
            // A job an agent's script holds is let go in the Laps page alone, beside its script:
            // `lap_pause_unheld` refuses it under the laps' lock.
            core.lap_pause_unheld(id, paused).map_err(|error| failed("refused", error))?;
            Ok(json!({}))
        }
        "lap.run" => {
            // Never a job an agent's script holds: the Laps page lets it go, beside its script.
            core.lap_run_now_unheld(str_arg(args, "id")?).map_err(|error| failed("refused", error))?;
            Ok(json!({}))
        }
        "quiet.set" => {
            use crate::core::signals::QuietFor;
            let span = args.get("span").and_then(Value::as_str);
            let minutes = args.get("minutes").and_then(Value::as_u64);
            match (span, minutes) {
                (Some("hour"), _) => core.quiet_start(QuietFor::Hour),
                (Some("morning"), _) => core.quiet_start(QuietFor::Morning),
                (Some("open"), _) => core.quiet_start(QuietFor::Open),
                (None, Some(minutes)) if minutes <= 60 => core.quiet_start(QuietFor::Hour),
                (None, Some(_)) => core.quiet_start(QuietFor::Morning),
                _ => core.quiet_end(),
            }
            Ok(json!({}))
        }
        "tabs.list" => {
            let base = core.phone_view_base();
            Ok(json!(core.phone_view_for(&base, conn, level, terminal).tabs))
        }
        "tab.watch" => {
            let (tab, row) = core.phone_tab(args)?;
            if Agent::of_chat(&row.kind).is_some() {
                return Err(fail("bad"));
            }
            let facts = core.terminal_facts(tab).ok_or_else(|| fail("gone"))?;
            let size = facts.size.ok_or_else(|| fail("gone"))?;
            // An agent's tab, to a phone that may see no shell: only while its agent holds the
            // terminal, and its output stops the moment anything else does.
            let shells = core.lock().settings.phone_door.shells;
            let guard = if row.kind != "shell" && !shells { Some(core.phone_agent_guard(tab, &row.kind).map_err(|()| fail("refused"))?) } else { None };
            conn.watch_tab(tab, guard);
            let mut buffer = if guard.is_some() { core.terminal_agent_buffer(tab) } else { core.terminal_buffer(tab) };
            // The agent found may have ended before its screen was read: what it holds then is its
            // shell's (Codex's fifth review).
            if guard.is_some_and(|guard| guard.lost()) {
                conn.unwatch_tab(tab);
                return Err(fail("refused"));
            }
            // A tab just opened, its agent not up yet: nothing of it is shown until it is, since one
            // that never comes leaves the tab to its shell. A rest shows what its agent left.
            if guard.is_some_and(|guard| guard.waits() && guard.until.is_some()) && conn.hold_shown(tab, buffer.seq, &buffer.data).ok_or_else(|| fail("refused"))? {
                buffer.data.clear();
                buffer.seq = 0;
            }
            conn.tab_ready(tab, buffer.seq, size);
            core.phone_shown();
            core.phone_marks();
            Ok(json!({ "data": buffer.data, "seq": buffer.seq, "cols": size.0, "rows": size.1, "kind": row.kind, "answers": buffer.answers }))
        }
        "tab.unwatch" | "chat.unwatch" => {
            let tab = u64_arg(args, "tab")?;
            if conn.grant_tab() == Some(tab) {
                conn.end_grant("off");
            }
            conn.unwatch_tab(tab);
            core.phone_shown();
            core.phone_unfit_all();
            core.phone_marks();
            Ok(json!({}))
        }
        "tab.history" => {
            let path = core.phone_path(args)?;
            let mut past: Vec<_> = Agent::ALL.into_iter().flat_map(|agent| agent.module().past(core, &path)).collect();
            past.sort_by_key(|session| std::cmp::Reverse(session.at));
            past.truncate(60);
            let sessions: Vec<Value> = past
                .iter()
                .map(|session| json!({ "session": conn.handle_of(session.agent, &session.id), "agent": session.agent.id(), "title": session.title, "at": session.at }))
                .collect();
            Ok(json!({ "sessions": sessions }))
        }
        "tab.resume" => {
            let path = core.phone_path(args)?;
            let (agent, session) = conn.session_of(str_arg(args, "session")?).ok_or_else(|| fail("gone"))?;
            let cols = args.get("cols").and_then(Value::as_u64).filter(|cols| (20..=400).contains(cols)).unwrap_or(48) as u16;
            let rows = args.get("rows").and_then(Value::as_u64).filter(|rows| (5..=200).contains(rows)).unwrap_or(30) as u16;
            // Only a session of this project's history, as `tab.history` listed it.
            let listed = agent.module().past(core, &path);
            if !listed.iter().any(|past| past.agent == agent && past.id == session) {
                return Err(fail("gone"));
            }
            if !conn.rate_open() {
                return Err(fail("limit"));
            }
            let tab = core.resume_for_phone(&path, &session, agent, Some((cols, rows))).map_err(fail)?;
            core.door.shared.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
            Ok(json!({ "tab": tab }))
        }
        "chat.open" => {
            let (tab, row) = core.phone_tab(args)?;
            if Agent::of_chat(&row.kind).is_none() {
                return Err(fail("bad"));
            }
            conn.watch_chat(tab);
            // Its newest frames, a page of them: what is still before them comes back by `chat.older`.
            let page = core.chat_page(tab, None, CHAT_PAGE, CHAT_FRAME_MAX).map_err(|error| failed("gone", error))?;
            let buffer = page.buffer;
            conn.chat_ready(tab, buffer.seq);
            core.phone_shown();
            core.phone_marks();
            let cursor = held_cursor(page.rest, page.log);
            Ok(json!({ "frames": light(buffer.frames), "seq": buffer.seq, "state": buffer.state, "info": buffer.info, "pending": buffer.pending, "title": row.name, "agent": Agent::of_chat(&row.kind).unwrap_or_default().id(), "cursor": cursor, "turnBegan": buffer.turn_began }))
        }
        "chat.older" => {
            let (tab, row) = core.phone_tab(args)?;
            let cursor = args.get("cursor").cloned().unwrap_or(Value::Null);
            // A page of the frames the chat holds still, before those the phone was given.
            if let Some(before) = cursor.get("held") {
                let before = before.as_u64().ok_or_else(|| fail("bad"))?;
                let page = core.chat_page(tab, Some(before), CHAT_PAGE, CHAT_FRAME_MAX).map_err(|error| failed("gone", error))?;
                return Ok(json!({ "frames": light(page.buffer.frames), "cursor": held_cursor(page.rest, page.log) }));
            }
            // A chat asleep would be woken for turns its agent is asked for.
            let asked = Agent::of_chat(&row.kind).is_some_and(|agent| agent.module().chat().asks_for_older());
            if asked && core.chat_is_up(tab) != Some(true) {
                return Err(fail("asleep"));
            }
            // A page of the session's log, from its newest turns back: one too heavy for a phone's
            // message comes in parts, the newest it was given (`skip`) left out of the next.
            let (log, skip) = match cursor.get("log") {
                Some(log) => (log.clone(), cursor.get("skip").and_then(Value::as_u64).and_then(|skip| usize::try_from(skip).ok()).ok_or_else(|| fail("bad"))?),
                None => (cursor, 0),
            };
            let older = core.chat_older(tab, &log).map_err(|error| failed("refused", error))?;
            let (frames, left) = log_part(older.frames, skip);
            let cursor = match left {
                Some(skip) => Some(json!({ "log": log, "skip": skip })),
                None => older.older.and_then(|older| older.get("cursor").cloned()),
            };
            Ok(json!({ "frames": light(frames), "cursor": cursor }))
        }
        "tab.write" => {
            let (tab, row) = core.phone_tab(args)?;
            if bool_arg(args, "on")? {
                let _ = row;
                if !conn.open_grant(tab) {
                    return Err(fail("bad"));
                }
                core.phone_marks();
                let settings = core.lock().settings.phone_door.clone();
                Ok(json!({ "idle": settings.grant_idle, "max": settings.grant_max }))
            } else {
                if conn.grant_tab() == Some(tab) {
                    conn.end_grant("off");
                    core.phone_unfit_all();
                    core.phone_marks();
                }
                Ok(json!({}))
            }
        }
        "tab.input" => {
            let tab = u64_arg(args, "tab")?;
            let data = str_arg(args, "data")?;
            if data.is_empty() || data.len() > 16 * 1024 {
                return Err(fail("bad"));
            }
            if !conn.rate_keys(data.len()) {
                return Err(fail("limit"));
            }
            let (idle, max) = core.phone_grant_limits();
            // A resting tab is woken under a live grant, before any judgment: keys it drops never
            // keep the grant awake.
            conn.live_grant(tab, idle, max).map_err(fail)?;
            phone_unrest(core, tab)?;
            let keys = conn.keys_ok(tab, idle, max, || core.phone_keys_judge(tab)).map_err(fail)?;
            phone_agent_reads(core, conn, tab)?;
            if !core.phone_write(tab, data, keys) {
                return Err(fail("busy"));
            }
            Ok(json!({}))
        }
        "tab.paste" => {
            let tab = u64_arg(args, "tab")?;
            let text = str_arg(args, "text")?;
            if text.is_empty() || text.len() > 64 * 1024 {
                return Err(fail("bad"));
            }
            if !conn.rate_keys(text.len().min(16 * 1024)) {
                return Err(fail("limit"));
            }
            let (idle, max) = core.phone_grant_limits();
            // A resting tab is woken under a live grant, before any judgment: keys it drops never
            // keep the grant awake.
            conn.live_grant(tab, idle, max).map_err(fail)?;
            phone_unrest(core, tab)?;
            let keys = conn.keys_ok(tab, idle, max, || core.phone_keys_judge(tab)).map_err(fail)?;
            // In brackets, with nothing in it that could end them early.
            let clean: String = text.replace("\r\n", "\n").chars().filter(|c| *c == '\n' || *c == '\t' || !c.is_control()).collect();
            let pasted = format!("\x1b[200~{}\x1b[201~", clean.replace('\n', "\r"));
            phone_agent_reads(core, conn, tab)?;
            if !core.phone_write(tab, &pasted, keys) {
                return Err(fail("busy"));
            }
            Ok(json!({}))
        }
        // Pictures for the agent in a terminal, which sees one only as a file: written beside the
        // settings for a day (`prompt_images`), their paths pasted into its box with no Return.
        "tab.image" => {
            let images = images_arg(args)?;
            if images.is_empty() {
                return Err(fail("bad"));
            }
            let (tab, row) = core.phone_tab(args)?;
            let agent = Agent::of_tab(&row.kind).ok_or_else(|| fail("bad"))?;
            // Half the second's keys, so that the Return typed right after them still goes.
            if !conn.rate_keys(8 * 1024) {
                return Err(fail("limit"));
            }
            let (idle, max) = core.phone_grant_limits();
            conn.live_grant(tab, idle, max).map_err(fail)?;
            phone_unrest(core, tab)?;
            let (dir, files) = core.save_images(&images).map_err(|_| fail("bad"))?;
            // Judged after the files are written, right before the paste.
            let put = conn.keys_ok(tab, idle, max, || core.phone_keys_judge(tab)).map_err(fail).and_then(|keys| phone_agent_reads(core, conn, tab).map(|()| keys)).and_then(|keys| {
                if core.phone_write(tab, &prompt_images::pasted(agent, &files), keys) {
                    Ok(json!({}))
                } else {
                    Err(fail("busy"))
                }
            });
            if put.is_err() {
                let _ = std::fs::remove_dir_all(&dir);
            }
            put
        }
        "tab.fit" => {
            let tab = u64_arg(args, "tab")?;
            // The user's fit turned off: the Mac's own size again.
            if args.get("off").and_then(Value::as_bool) == Some(true) {
                let (idle, max) = core.phone_grant_limits();
                conn.live_grant(tab, idle, max).map_err(fail)?;
                core.phone_unfit(tab);
                return Ok(json!({}));
            }
            let cols = u64_arg(args, "cols")?;
            let rows = u64_arg(args, "rows")?;
            if !(20..=400).contains(&cols) || !(5..=200).contains(&rows) {
                return Err(fail("bad"));
            }
            let (idle, max) = core.phone_grant_limits();
            conn.live_grant(tab, idle, max).map_err(fail)?;
            let size = core.terminal_facts(tab).and_then(|facts| facts.size).ok_or_else(|| fail("gone"))?;
            {
                let mut fitted = core.door.shared.fitted.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
                let opened_here = core.door.shared.phone_tabs.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).contains(&tab);
                if !opened_here {
                    fitted.entry(tab).or_insert(size);
                }
            }
            core.resize_terminal(tab, cols as u16, rows as u16);
            Ok(json!({}))
        }
        "chat.send" => {
            let tab = u64_arg(args, "tab")?;
            let text = str_arg(args, "text")?;
            let images = images_arg(args)?;
            if (text.trim().is_empty() && images.is_empty()) || text.chars().count() > 16_000 {
                return Err(fail("bad"));
            }
            // A chat's own way: its tab must be a chat, and nothing of it is kept as a terminal's
            // judgment (`keys_ok`), so no key rides on it into a dialog.
            let (_, row) = core.phone_tab(args)?;
            if Agent::of_chat(&row.kind).is_none() {
                return Err(fail("bad"));
            }
            if !conn.rate_keys(if images.is_empty() { text.len().min(16 * 1024) } else { 16 * 1024 }) {
                return Err(fail("limit"));
            }
            let (idle, max) = core.phone_grant_limits();
            conn.live_grant(tab, idle, max).map_err(fail)?;
            let images = images.iter().map(|data| chat_image(data)).collect::<Result<Vec<_>, _>>()?;
            let message = ChatOutgoing { text: text.to_string(), images, documents: Vec::new(), priority: "next".into(), pasted: false, words: None, mode: None };
            core.chat_send(tab, message).map_err(|error| failed("refused", error))?;
            // Only a message the chat took counts against the grant's idle minutes.
            let _ = conn.grant_holds(tab, idle, max);
            Ok(json!({}))
        }
        "chat.stop" => {
            let tab = u64_arg(args, "tab")?;
            let (idle, max) = core.phone_grant_limits();
            conn.live_grant(tab, idle, max).map_err(fail)?;
            core.chat_interrupt(tab, false).map_err(|error| failed("refused", error))?;
            Ok(json!({}))
        }
        "chat.answer" => {
            let (tab, row) = core.phone_tab(args)?;
            if Agent::of_chat(&row.kind).is_none() {
                return Err(fail("bad"));
            }
            let request = str_arg(args, "request")?;
            let answer = phone_chat_answer(args, open_request(core, tab, request).as_ref())?;
            core.chat_answer(tab, request, &answer).map_err(|error| failed("refused", error))?;
            Ok(json!({}))
        }
        "tab.new" => tab_new(core, conn, args),
        "tab.close" => {
            let (tab, row) = core.phone_tab(args)?;
            if row.pinned {
                return Err(fail("refused"));
            }
            let force = args.get("force").and_then(Value::as_bool) == Some(true);
            if !force && matches!(row.state.as_deref(), Some("working" | "asking" | "permission")) {
                return Err(fail("busy"));
            }
            core.close_terminal(tab);
            Ok(json!({}))
        }
        "tab.rename" => {
            let (tab, _) = core.phone_tab(args)?;
            let name = line(str_arg(args, "name")?, 60)?;
            core.rename_terminal(tab, &name);
            Ok(json!({}))
        }
        "tab.pin" => {
            let (tab, _) = core.phone_tab(args)?;
            core.pin_terminal(tab, bool_arg(args, "pinned")?);
            Ok(json!({}))
        }
        _ => Err(fail("bad")),
    }
}

/// A chat card's answer as a phone may give it: what the window's card gives (the user's word,
/// 20 Dec 2026: "macte yapılabilen şeyleri burada da"), checked against the request still open
/// (`request`, the chat's own; none is `stale`). An allow, "always" of the request's own
/// suggestions and a mode go as the card's do (`answer_body` checks them against the request); a
/// question's answers, its only input the phone writes, only to the questions it asked; a form's
/// answer to a form. Never an edit of another tool's input (the phone shows the input, it doesn't
/// edit it), a yes to a command tool with no command (K3: nothing allowed blind), or a dialog of
/// Claude Code's own.
fn phone_chat_answer(args: &Value, request: Option<&Value>) -> Result<crate::chat::control::ChatAnswer, (&'static str, String)> {
    use crate::chat::control::ChatAnswer;
    let answer: ChatAnswer = serde_json::from_value(args.get("answer").cloned().unwrap_or(Value::Null)).map_err(|_| fail("bad"))?;
    let request = request.ok_or_else(|| fail("stale"))?;
    let subtype = request.get("subtype").and_then(Value::as_str).unwrap_or_default();
    let tool = request.get("tool_name").and_then(Value::as_str).unwrap_or_default();
    match (&answer, subtype) {
        (ChatAnswer::Deny { .. }, _) => Ok(answer),
        (ChatAnswer::Allow { input, .. }, "can_use_tool") => {
            if let Some(input) = input.as_ref().filter(|input| !input.is_empty()) {
                if tool != "AskUserQuestion" || !phone_answers(request, input) {
                    return Err(fail("barred"));
                }
            }
            let asked = request.get("input").cloned().unwrap_or(Value::Null);
            let command = asked.get("command").or_else(|| asked.get("cmd")).map(|command| match command {
                Value::String(text) => text.trim().to_string(),
                Value::Array(parts) => parts.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" ").trim().to_string(),
                _ => String::new(),
            });
            if matches!(tool, "Bash" | "Shell" | "shell" | "local_shell" | "exec_command") && command.unwrap_or_default().is_empty() {
                return Err(fail("barred"));
            }
            Ok(answer)
        }
        (ChatAnswer::Elicitation { .. }, "elicitation") => Ok(answer),
        _ => Err(fail("barred")),
    }
}

/// A question's answers as the phone writes them: `answers`, each one a question the request asked,
/// answered in one line of plain words, and with them only a multiple choice's own words apart
/// (`annotations`, `{question: {notes}}`, as the window's card gives them to a shim).
fn phone_answers(request: &Value, input: &serde_json::Map<String, Value>) -> bool {
    let asked: Vec<&str> = request.pointer("/input/questions").and_then(Value::as_array).map(|list| list.iter().filter_map(|each| each.get("question").and_then(Value::as_str)).collect()).unwrap_or_default();
    let Some(answers) = input.get("answers").and_then(Value::as_object) else {
        return false;
    };
    let plain = |words: &Value| words.as_str().is_some_and(|words| !words.trim().is_empty() && words.chars().count() <= 2000 && !words.chars().any(char::is_control));
    let notes = match input.get("annotations") {
        None => true,
        Some(notes) => notes.as_object().is_some_and(|notes| notes.iter().all(|(question, note)| answers.contains_key(question) && note.as_object().is_some_and(|note| note.len() == 1 && note.get("notes").is_some_and(plain)))),
    };
    input.keys().all(|key| key == "answers" || key == "annotations") && notes && !answers.is_empty() && answers.iter().all(|(question, words)| asked.contains(&question.as_str()) && plain(words))
}

/// The chat's card still open under `request`, the request as the CLI sent it.
fn open_request(core: &Arc<Core>, tab: u64, request: &str) -> Option<Value> {
    core.chat_buffer(tab, u64::MAX).ok()?.pending.into_iter().find(|pending| pending.request_id == request).map(|pending| pending.request)
}

/// An answer to a dialog: a terminal tab's (its keys, checked against the dialog that is on the
/// Mac's screen now) or a chat's card (its request, never "always").
fn wait_answer(core: &Arc<Core>, conn: &Arc<Conn>, args: &Value) -> Answer {
    let (agent, session) = conn.session_of(str_arg(args, "handle")?).ok_or_else(|| fail("gone"))?;
    let (tab, now) = core.phone_session_tab(agent, &session).ok_or_else(|| fail("gone"))?;
    if u64_arg(args, "tab")? != tab {
        return Err(fail("stale"));
    }
    if now.view.kind == "chat" {
        let request = str_arg(args, "request")?;
        let answer = phone_chat_answer(args, open_request(core, tab, request).as_ref())?;
        core.chat_answer(tab, request, &answer).map_err(|error| failed("refused", error))?;
        return Ok(json!({}));
    }
    // The dialog must still be up, and still the one the phone read.
    if !now.dialog {
        return Err(fail("stale"));
    }
    // Anything but a question is guarded as a permission: a yes only when its operation is seen.
    let question = core.phone_view_base().waits.iter().any(|wait| wait.agent == agent && wait.id == session && wait.row.kind == "question");
    let dialog = core.phone_dialog(tab, !question).ok_or_else(|| fail("stale"))?;
    if str_arg(args, "print")? != dialog.print {
        return Err(fail("stale"));
    }
    let keys = match args.get("keys") {
        Some(Value::Array(keys)) => keys.clone(),
        Some(Value::String(typed)) => keys_of(typed).ok_or_else(|| fail("bad"))?,
        _ => return Err(fail("bad")),
    };
    let bytes = screen::answer_bytes(&dialog, &keys).map_err(fail)?;
    // One answer to a dialog: a second one to the same print, from any phone, is stale.
    if !core.door.shared.answer_once(tab, &dialog.print) {
        return Err(fail("stale"));
    }
    // Its agent, read afresh, still shows that very dialog right before the keys go: the shell of
    // one that ended meanwhile gets none, nor does a dialog that came after it.
    let Some(keys) = core.dialog_keys(tab).filter(|_| core.phone_dialog(tab, !question).is_some_and(|now| now.print == dialog.print)) else {
        core.door.shared.answered_gone(tab, &dialog.print);
        return Err(fail("stale"));
    };
    core.write_terminal_for(tab, &bytes, keys.owner());
    phone_answer_follow(core, tab, dialog.print, !question);
    Ok(json!({}))
}

/// Watches the answered dialog leave the screen, while its answer is held to be given once.
fn phone_answer_follow(core: &Arc<Core>, tab: u64, print: String, permission: bool) {
    let core = Arc::downgrade(core);
    let _ = std::thread::Builder::new().name("phone-answered".into()).spawn(move || {
        for _ in 0..50 {
            std::thread::sleep(std::time::Duration::from_millis(100));
            let Some(core) = core.upgrade() else {
                return;
            };
            if core.phone_dialog(tab, permission).is_none_or(|dialog| dialog.print != print) {
                core.door.shared.answered_gone(tab, &print);
                return;
            }
        }
    });
}

/// Keys as the phone typed them (`keysFor` of `screenAsk.ts`) as the tokens `answer_bytes`
/// checks: Esc, a digit, or the digit of "Type something" with its words and Return.
fn keys_of(typed: &str) -> Option<Vec<Value>> {
    if typed == "\x1b" {
        return Some(vec![json!("esc")]);
    }
    let mut chars = typed.chars();
    let digit = chars.next().filter(char::is_ascii_digit)?;
    let rest: String = chars.collect();
    if rest.is_empty() {
        return Some(vec![json!(digit.to_string())]);
    }
    let words = rest.strip_suffix('\r')?;
    Some(vec![json!(digit.to_string()), json!(format!("text:{words}"))])
}

/// Delta's conversation as the phone shows it: what the user said and Delta's text, nothing of
/// its tools.
fn delta_messages(frames: &[Box<serde_json::value::RawValue>]) -> Vec<Value> {
    let text_of = |content: &Value| -> String {
        match content {
            Value::String(text) => text.clone(),
            Value::Array(blocks) => blocks.iter().filter(|block| block.get("type").and_then(Value::as_str) == Some("text")).filter_map(|block| block.get("text").and_then(Value::as_str)).collect::<Vec<_>>().join("\n"),
            _ => String::new(),
        }
    };
    let mut out: Vec<Value> = Vec::new();
    for frame in frames.iter().filter_map(|raw| serde_json::from_str::<Value>(raw.get()).ok()) {
        let role = match frame.get("type").and_then(Value::as_str) {
            Some("user") => "user",
            Some("assistant") => "delta",
            _ => continue,
        };
        let text = frame.get("message").and_then(|message| message.get("content")).map(text_of).unwrap_or_default();
        if text.trim().is_empty() {
            continue;
        }
        let at = frame.get("timestamp").and_then(Value::as_str).and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok()).map(|at| at.timestamp_millis()).unwrap_or(0);
        out.push(json!({ "role": role, "text": text, "at": at }));
    }
    let keep = out.len().saturating_sub(80);
    out.split_off(keep)
}

/// A new tab of the phone's: four a minute, a shell only while shells go to the phone.
fn tab_new(core: &Arc<Core>, conn: &Arc<Conn>, args: &Value) -> Answer {
    let path = core.phone_path(args)?;
    let kind = str_arg(args, "kind")?;
    let cols = args.get("cols").and_then(Value::as_u64).filter(|cols| (20..=400).contains(cols)).unwrap_or(48) as u16;
    let rows = args.get("rows").and_then(Value::as_u64).filter(|rows| (5..=200).contains(rows)).unwrap_or(30) as u16;
    let size = Some((cols, rows));
    let shells = core.lock().settings.phone_door.shells;
    if kind == "shell" && !shells {
        return Err(fail("level"));
    }
    if !conn.rate_open() {
        return Err(fail("limit"));
    }
    let tab = match kind {
        "shell" => match core.open_shell(&path, None, false, size).map_err(|error| failed("refused", error))? {
            crate::core::shells::TerminalOpened::Tab { view } => view.id,
            _ => return Err(fail("refused")),
        },
        kind => match (Agent::of_tab(kind), Agent::of_chat(kind)) {
            (Some(agent), _) => core.open_agent_terminal_with(&path, agent, None, size, None, None, &[]).map_err(|error| failed("refused", error))?.id,
            (None, Some(agent)) => core.open_chat(&path, crate::core::chat::ChatOpen { agent, ..Default::default() }).map_err(|error| failed("refused", error))?.id,
            (None, None) => return Err(fail("bad")),
        },
    };
    core.door.shared.phone_tabs.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(tab);
    core.door.shared.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
    Ok(json!({ "tab": tab }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_phone_answers_a_chat_card_as_the_window_does_and_nothing_blind() {
        let answer = |request: Option<Value>, answer: Value| phone_chat_answer(&json!({ "answer": answer }), request.as_ref()).map(|_| ()).map_err(|(code, _)| code);
        let tool = |name: &str, input: Value| Some(json!({ "subtype": "can_use_tool", "tool_name": name, "input": input }));
        let bash = || tool("Bash", json!({ "command": "npm test" }));
        // Once, refused, stopped, "always" and a mode: as the card gives them (`answer_body`
        // checks "always" and the mode against the request itself).
        assert_eq!(answer(bash(), json!({ "kind": "allow" })), Ok(()));
        assert_eq!(answer(bash(), json!({ "kind": "deny", "message": "not yet", "interrupt": false })), Ok(()));
        assert_eq!(answer(bash(), json!({ "kind": "deny", "message": "", "interrupt": true })), Ok(()));
        assert_eq!(answer(bash(), json!({ "kind": "allow", "always": { "suggestions": [0], "destination": "localSettings" } })), Ok(()));
        let plan = tool("ExitPlanMode", json!({ "plan": "# Plan" }));
        assert_eq!(answer(plan.clone(), json!({ "kind": "allow", "mode": "acceptEdits" })), Ok(()));
        // A card no longer open: stale, whatever the answer.
        assert_eq!(answer(None, json!({ "kind": "allow" })), Err("stale"));
        // Nothing allowed blind: a command tool with no command.
        for blank in [json!({ "command": "   " }), json!({}), json!({ "cmd": [] })] {
            assert_eq!(answer(tool("Bash", blank.clone()), json!({ "kind": "allow" })), Err("barred"), "{blank}");
            assert_eq!(answer(tool("exec_command", blank), json!({ "kind": "deny", "message": "", "interrupt": false })), Ok(()));
        }
        // The input is the request's own: never an edit of a tool's input, the plan's neither.
        assert_eq!(answer(bash(), json!({ "kind": "allow", "input": { "command": "rm -rf /" } })), Err("barred"));
        assert_eq!(answer(plan, json!({ "kind": "allow", "input": { "plan": "# Another" } })), Err("barred"));
        // A question's answers, to the questions it asked alone, in plain words.
        let question = tool("AskUserQuestion", json!({ "questions": [{ "question": "Which list?", "options": [] }, { "question": "Which colour?", "options": [] }] }));
        assert_eq!(answer(question.clone(), json!({ "kind": "allow", "input": { "answers": { "Which list?": "Drafts", "Which colour?": "Red, my own words" } } })), Ok(()));
        assert_eq!(answer(question.clone(), json!({ "kind": "allow", "input": { "answers": { "Another?": "x" } } })), Err("barred"));
        assert_eq!(answer(question.clone(), json!({ "kind": "allow", "input": { "answers": { "Which list?": "a\u{1b}[2J" } } })), Err("barred"));
        assert_eq!(answer(question.clone(), json!({ "kind": "allow", "input": { "answers": { "Which list?": "x".repeat(2001) } } })), Err("barred"));
        assert_eq!(answer(question.clone(), json!({ "kind": "allow", "input": { "answers": { "Which list?": 3 } } })), Err("barred"));
        assert_eq!(answer(question.clone(), json!({ "kind": "allow", "input": { "answers": { "Which list?": "Drafts" }, "questions": [] } })), Err("barred"));
        // A multiple choice's own words apart, to a question answered alone and in plain words.
        let noted = |notes: Value| json!({ "kind": "allow", "input": { "answers": { "Which list?": "Drafts, mine" }, "annotations": notes } });
        assert_eq!(answer(question.clone(), noted(json!({ "Which list?": { "notes": "mine" } }))), Ok(()));
        assert_eq!(answer(question.clone(), noted(json!({ "Another?": { "notes": "mine" } }))), Err("barred"));
        assert_eq!(answer(question.clone(), noted(json!({ "Which list?": { "notes": "a\u{1b}[2J" } }))), Err("barred"));
        assert_eq!(answer(question.clone(), noted(json!({ "Which list?": { "notes": "mine", "preview": "x" } }))), Err("barred"));
        assert_eq!(answer(question, json!({ "kind": "deny", "message": "", "interrupt": false })), Ok(()));
        // A form's answer goes to a form alone; a dialog of Claude Code's own is the Mac's.
        let form = Some(json!({ "subtype": "elicitation", "mcp_server_name": "clickup", "message": "Which list?" }));
        assert_eq!(answer(form.clone(), json!({ "kind": "elicitation", "action": "accept", "content": { "list": "Sprint 42" } })), Ok(()));
        assert_eq!(answer(form, json!({ "kind": "allow" })), Err("barred"));
        assert_eq!(answer(bash(), json!({ "kind": "elicitation", "action": "accept" })), Err("barred"));
        assert_eq!(answer(bash(), json!({ "kind": "dialog", "response": {} })), Err("barred"));
        assert_eq!(answer(bash(), json!({ "kind": "nope" })), Err("bad"));
    }

    #[test]
    fn a_phone_never_reads_a_runs_command_or_folder() {
        let lines: Vec<String> = ["\u{1e}started\t1\tx", "$ API_KEY=secret npm run dev", "  /Users/me/projects/app", "ready on 5173", "\u{1e}ended\t2\tstopped", "bye"].iter().map(|line| line.to_string()).collect();
        assert_eq!(phone_lines(&lines, &[]), ["ready on 5173", "bye"]);
        // A first run has no marker over its launch lines, and the live output brings them one
        // batch at a time: the lines its start wrote are known by themselves.
        let launch: Vec<String> = ["$ API_KEY=secret npm run dev", "  /Users/me/projects/app"].iter().map(|line| line.to_string()).collect();
        for batch in [&lines[1..2], &lines[2..3], &lines[1..4]] {
            assert!(phone_lines(batch, &launch).iter().all(|line| !line.contains("secret") && !line.contains("/Users/")));
        }
    }

    /// A phone's file is taken only for a picture by its own bytes, few and light enough for the
    /// line, whatever type the phone gives it.
    #[test]
    fn only_a_few_real_pictures_come_from_a_phone() {
        let code = |args: Value| images_arg(&args).map(|images| images.len()).map_err(|(code, _)| code);
        assert_eq!(code(json!({})), Ok(0));
        assert_eq!(code(json!({ "images": ["a", "b", "c", "d"] })), Ok(4));
        assert_eq!(code(json!({ "images": ["a", "b", "c", "d", "e"] })), Err("limit"));
        assert_eq!(code(json!({ "images": ["x".repeat(IMAGES_BYTES + 1)] })), Err("limit"));
        assert_eq!(code(json!({ "images": [1] })), Err("bad"));
        // A script that says it is a picture.
        assert_eq!(chat_image("data:image/png;base64,IyEvYmluL3NoCg==").unwrap_err().0, "bad");
        let jpeg = chat_image("data:image/png;base64,/9j/4AAQSkZJRg==").unwrap();
        assert_eq!((jpeg.media_type.as_str(), jpeg.data.as_str()), ("image/jpeg", "/9j/4AAQSkZJRg=="));
    }
}
