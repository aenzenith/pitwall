//! What a phone is shown of the Mac (`pitwall_link::view::PhoneView`), made from what the windows
//! are shown already and cut to what a phone may see: no folder, command line, session id or
//! text of an agent's or the user's (a card's title alone, as the radio's `team_status` hands it,
//! and a session's name, as its tab on the Mac shows it).
//! The tabs only while the phone's terminal right is on; a shell's only while Settings › Telefon
//! lets shells go to the phone; never a tab of the laps', an administrator's or Delta's own chat.

use std::collections::HashMap;
use std::sync::Arc;

use pitwall_link::rights::{Level, Terminal};
use pitwall_link::view::{CommandRow, FuelRow, LapsRow, NoticesRow, PhoneView, ProjectRow, RunRow, SessionRow, TabRow, WaitRow};
use serde_json::Value;

use super::conn::Conn;
use super::{mac_name, project_key};
use crate::agent::Agent;
use crate::claude::{SessionPhase, TurnKind};
use crate::core::board::{tab_name, Column};
use crate::core::snapshot::LiveSession;
use crate::core::Core;

/// A session as the view holds it before a connection names it by its handle.
pub(super) struct RawSession {
    pub agent: Agent,
    pub id: String,
    pub row: SessionRow,
}

pub(super) struct RawWait {
    pub agent: Agent,
    pub id: String,
    pub row: WaitRow,
}

/// What every phone's view is made of; each connection's is cut from it.
pub(super) struct Base {
    pub view: PhoneView,
    pub sessions: Vec<Vec<RawSession>>,
    pub waits: Vec<RawWait>,
    pub tabs: Vec<(TabRow, bool)>,
    pub shells: bool,
}

/// Where a session stands, in the view's words.
fn state_word(session: &LiveSession) -> &'static str {
    match session.phase {
        SessionPhase::Working => "working",
        SessionPhase::Waiting => match session.turn.map(|turn| turn.kind) {
            Some(TurnKind::Asking) => "asking",
            Some(TurnKind::Permission) => "permission",
            _ => "finished",
        },
        SessionPhase::Idle if session.background.is_some() => "background",
        SessionPhase::Idle => "idle",
    }
}

fn agent_word(agent: Agent) -> String {
    agent.id().to_string()
}

/// Milliseconds, whether a reading gave seconds or milliseconds.
fn ms(at: Option<i64>) -> Option<u64> {
    let at = u64::try_from(at?).ok()?;
    Some(if at < 1_000_000_000_000 { at * 1000 } else { at })
}

/// One agent's reading of the Fuel page (`fuel.rs`'s `FuelView`, as JSON) as the phone's rows.
fn fuel_rows(agent: &str, part: &Value) -> Option<FuelRow> {
    let limits = part.get("limits")?;
    let windows = limits.get("usage").and_then(|usage| usage.get("windows")).and_then(Value::as_array).cloned().unwrap_or_default();
    let field = |window: &Value, names: &[&str]| names.iter().find_map(|name| window.get(*name)).cloned();
    let mut row = FuelRow { agent: agent.into(), ..FuelRow::default() };
    for window in &windows {
        let id = window.get("id").and_then(Value::as_str).unwrap_or("");
        let used = field(window, &["used"]).and_then(|used| used.as_f64());
        let refill = ms(field(window, &["resetsAt", "resets_at"]).and_then(|at| at.as_i64()));
        // The account's own two windows by their ids, never a model's week (`seven_day_sonnet`).
        match id {
            "five_hour" => {
                row.session = used;
                row.session_refill = refill;
            }
            "seven_day" => {
                row.week = used;
                row.week_refill = refill;
            }
            _ => {}
        }
    }
    row.read = ms(field(limits, &["fetchedAt", "fetched_at"]).and_then(|at| at.as_i64()));
    let accounts = part.get("accounts").and_then(Value::as_array).cloned().unwrap_or_default();
    let in_use = accounts.iter().find(|account| account.get("inUse").or_else(|| account.get("in_use")).and_then(Value::as_bool) == Some(true));
    row.account = in_use.and_then(|account| account.get("name")).and_then(Value::as_str).unwrap_or("").to_string();
    Some(row)
}

impl Core {
    /// The parts of the view every phone shares.
    pub(super) fn phone_view_base(self: &Arc<Self>) -> Base {
        let snapshot = self.snapshot();
        let settings = &snapshot.settings;
        let delta_tab = snapshot.assistant.tab;
        // The tabs and where their agents stand, as the radio reads them.
        let mut tab_states: HashMap<u64, crate::core::radio::TabNow> = HashMap::new();
        for project in &snapshot.projects {
            let ids: Vec<u64> = project.terminals.iter().map(|view| view.id).collect();
            if !ids.is_empty() {
                for now in self.tabs_now(&project.path, &ids) {
                    tab_states.insert(now.view.id, now);
                }
            }
        }
        let tab_of_session = |agent: Agent, id: &str| tab_states.values().find(|now| now.session.as_ref().is_some_and(|(a, s)| *a == agent && s == id)).map(|now| now.view.id);
        // The sessions' names, as the last scan read them.
        let titles: HashMap<(Agent, String), String> = self.lock().scanned.iter().filter_map(|state| Some(((state.agent, state.id.clone()), state.title.clone()?))).collect();
        // Where the sessions in no tab of Pitwall's run, of an agent that has one, as the radio's
        // `team_status` reads it.
        let outside = |agent: Agent| snapshot.projects.iter().flat_map(|project| &project.claude_sessions).any(|session| session.agent == agent && tab_of_session(agent, &session.id).is_none());
        let runs = self.running_by(outside, Self::running_of);
        let in_vscode = |agent: Agent, id: &str| runs.get(&agent).and_then(|runs| runs.get(id)).is_some_and(|run| run.in_vscode());
        let board = self.board_state();
        let mut projects = Vec::new();
        let mut sessions = Vec::new();
        let mut waits = Vec::new();
        for project in &snapshot.projects {
            let key = project_key(&project.path);
            let cards: Vec<_> = board.iter().filter(|card| card.path == project.path).collect();
            let mut raw = Vec::new();
            for session in &project.claude_sessions {
                let tab = tab_of_session(session.agent, &session.id);
                let given = cards.iter().find(|card| card.session.as_deref() == Some(session.id.as_str()));
                let card = given.map(|card| card.title.clone());
                let card_id = given.map(|card| card.id.clone());
                let state = state_word(session);
                let in_tab = tab.and_then(|id| tab_states.get(&id));
                let place = match in_tab {
                    Some(now) if now.view.kind == "chat" => "chat",
                    Some(_) => "pitwall",
                    None if in_vscode(session.agent, &session.id) => "vscode",
                    None => "terminal",
                };
                // The name the user gave its tab, else the session's own (a chat's, as it was told).
                let title = || titles.get(&(session.agent, session.id.clone())).cloned();
                let name = match in_tab {
                    Some(now) if now.view.renamed => Some(now.view.name.clone()),
                    Some(now) => now.view.chat.as_ref().and_then(|chat| chat.title.clone()).or_else(title),
                    None => title(),
                }
                .map(|name| tab_name(&name))
                .filter(|name| !name.is_empty());
                let row = SessionRow { handle: String::new(), agent: agent_word(session.agent), state: state.into(), since: session.since.or(session.turn.map(|turn| turn.at)), tool: session.tool.clone(), place: place.into(), card, card_id, tab, name: name.clone() };
                if session.phase == SessionPhase::Waiting {
                    let kind = match state {
                        "asking" => "question",
                        "permission" => "permission",
                        _ => "finished",
                    };
                    waits.push(RawWait {
                        agent: session.agent,
                        id: session.id.clone(),
                        row: WaitRow { handle: String::new(), project: key.clone(), project_name: project.name.clone(), agent: agent_word(session.agent), kind: kind.into(), tool: session.tool.clone(), since: session.turn.map(|turn| turn.at).unwrap_or(0), tab, name },
                    });
                }
                raw.push(RawSession { agent: session.agent, id: session.id.clone(), row });
            }
            let count = |column: Column| cards.iter().filter(|card| card.column == column).count() as u32;
            let git = project.git.as_ref();
            projects.push(ProjectRow {
                key: key.clone(),
                name: project.name.clone(),
                favourite: project.favourite,
                server: project.status.into(),
                port: project.port,
                started_at: project.started_at,
                issue: project.issue.as_ref().map(|issue| issue.kind.clone()),
                branch: git.map(|git| git.branch.clone()),
                ahead: git.map_or(0, |git| git.ahead),
                behind: git.map_or(0, |git| git.behind),
                changed: git.map_or(0, |git| git.changes),
                sessions: Vec::new(),
                commands: project.commands.iter().map(|command| CommandRow { id: command.id.clone(), name: command.name.clone(), status: command.status.into(), ask_first: command.confirm }).collect(),
                up_next: count(Column::Queued),
                at_work: count(Column::Claude),
                review: count(Column::Review),
                tabs: project.terminals.iter().filter(|view| !view.apart && !view.elevated).count() as u32,
                muted: project.muted,
            });
            sessions.push(raw);
        }
        // A tab whose agent shows a dialog its session's own state doesn't tell of (Antigravity's
        // hook says nothing of one): it waits too, else its phone could neither type nor answer.
        for (project, raw) in snapshot.projects.iter().zip(&sessions) {
            for session in raw {
                let Some(now) = session.row.tab.and_then(|id| tab_states.get(&id)).filter(|now| now.dialog) else {
                    continue;
                };
                let kind = if now.asking { "question" } else { "permission" };
                match waits.iter_mut().find(|wait| wait.agent == session.agent && wait.id == session.id) {
                    Some(wait) if wait.row.kind == "finished" => {
                        wait.row.kind = kind.into();
                        wait.row.tool = now.tool.clone();
                    }
                    Some(_) => {}
                    None => waits.push(RawWait {
                        agent: session.agent,
                        id: session.id.clone(),
                        row: WaitRow {
                            handle: String::new(),
                            project: project_key(&project.path),
                            project_name: project.name.clone(),
                            agent: agent_word(session.agent),
                            kind: kind.into(),
                            tool: now.tool.clone(),
                            since: session.row.since.unwrap_or(0),
                            tab: session.row.tab,
                            name: session.row.name.clone(),
                        },
                    }),
                }
            }
        }
        waits.sort_by_key(|wait| std::cmp::Reverse(wait.row.since));

        let mut tabs = Vec::new();
        for project in &snapshot.projects {
            for view in project.terminals.iter().filter(|view| !view.apart && !view.elevated && Some(view.id) != delta_tab) {
                let now = tab_states.get(&view.id);
                let shell = view.kind == "shell" || (view.kind != "chat" && now.is_some_and(|now| now.ended));
                let state = now.and_then(|now| {
                    if now.view.rest.is_some() {
                        Some("resting")
                    } else if now.dialog && now.asking {
                        Some("asking")
                    } else if now.dialog {
                        Some("permission")
                    } else if now.working || now.starting {
                        Some("working")
                    } else if now.session.is_some() {
                        Some("idle")
                    } else {
                        None
                    }
                });
                let kind = match (view.kind.as_str(), view.chat.as_ref().map(|chat| chat.agent)) {
                    ("chat", Some(agent)) => agent.profile().chat_kind.to_string(),
                    (kind, _) => kind.to_string(),
                };
                tabs.push((
                    TabRow {
                        id: view.id,
                        project: project_key(&project.path),
                        project_name: project.name.clone(),
                        kind,
                        name: view.name.clone(),
                        pinned: view.pinned,
                        state: state.map(str::to_string),
                        tool: now.and_then(|now| now.tool.clone()),
                        by_phone: self.door.shared.phone_tabs.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).contains(&view.id),
                        resting: view.rest.is_some(),
                    },
                    shell,
                ));
            }
        }

        let fuel_value = self.door.shared.fuel();
        let mut fuel = Vec::new();
        if let Some(row) = fuel_rows("claude", &fuel_value) {
            fuel.push(row);
        }
        if let Some(row) = fuel_value.get("codex").filter(|codex| !codex.is_null()).and_then(|codex| fuel_rows("codex", codex)) {
            fuel.push(row);
        }
        if let Some(row) = fuel_value.get("antigravity").filter(|part| !part.is_null()).and_then(|part| fuel_rows("antigravity", part)) {
            fuel.push(row);
        }

        let laps = {
            let state = self.laps_state();
            LapsRow { jobs: state.laps.len() as u32, running: state.laps.iter().filter(|lap| lap.running.is_some()).count() as u32, unread: state.unread as u32, failed: state.failing as u32 }
        };

        let runs = snapshot
            .code
            .iter()
            .map(|code| {
                let name = snapshot.projects.iter().find(|project| project.path == code.path).map(|project| project.name.clone()).unwrap_or_default();
                let run = match code.run.as_ref().map(|run| run.state) {
                    // One that waits for someone goes as running: the phone knows no other word for a
                    // run that isn't over.
                    Some(crate::hosts::RunState::Running | crate::hosts::RunState::Waiting) => "running",
                    Some(crate::hosts::RunState::Ok) => "passed",
                    Some(crate::hosts::RunState::Failed | crate::hosts::RunState::Nostart) => "failed",
                    Some(crate::hosts::RunState::Stopped) => "stopped",
                    None => "none",
                };
                let pull = match code.pr.as_ref() {
                    None => "none",
                    Some(pr) if pr.draft => "draft",
                    Some(pr) if pr.changes > 0 => "changes",
                    Some(pr) if pr.approvals > 0 => "approved",
                    Some(_) => "open",
                };
                let host = match code.host {
                    crate::hosts::Host::Github => "github",
                    crate::hosts::Host::Bitbucket => "bitbucket",
                };
                RunRow { project: project_key(&code.path), project_name: name, host: host.into(), run: run.into(), pull: pull.into(), hidden: code.hidden }
            })
            .collect();

        let delta = settings.assistant.on && settings.assistant.agent().is_some_and(|agent| agent.module().chat().delta_on_phone() && self.agent_on(agent));
        let view = PhoneView {
            mac: mac_name(),
            lang: snapshot.language.to_string(),
            projects,
            waits: Vec::new(),
            fuel,
            laps,
            quiet: snapshot.quiet.as_ref().map(|quiet| quiet.until.unwrap_or(0)),
            tabs: Vec::new(),
            runs,
            delta,
            canvases: super::canvas::rows(&snapshot),
            notices: Default::default(),
            seq: 0,
        };
        Base { view, sessions, waits, tabs, shells: settings.phone_door.shells }
    }

    /// The view of `base` for one connection: its sessions by its own handles, the tabs only as
    /// its terminal right lets it see them.
    pub(super) fn phone_view_for(&self, base: &Base, conn: &Conn, _level: Level, terminal: Terminal) -> PhoneView {
        let mut view = base.view.clone();
        for (project, raw) in view.projects.iter_mut().zip(&base.sessions) {
            project.sessions = raw
                .iter()
                .map(|session| {
                    let mut row = session.row.clone();
                    row.handle = conn.handle_of(session.agent, &session.id);
                    if terminal == Terminal::Off {
                        row.tab = None;
                    }
                    row
                })
                .collect();
        }
        view.waits = base
            .waits
            .iter()
            .map(|wait| {
                let mut row = wait.row.clone();
                row.handle = conn.handle_of(wait.agent, &wait.id);
                row
            })
            .collect();
        if terminal >= Terminal::Watch {
            view.tabs = base.tabs.iter().filter(|(_, shell)| !*shell || base.shells).map(|(row, _)| row.clone()).collect();
        }
        // What the Mac holds of this phone's wakes and news, never the address.
        if let Some(device) = self.door.shared.store().device(&conn.device) {
            view.notices = NoticesRow { wake: device.push.is_some(), events: device.push_events.clone(), news: device.news.is_some(), names: device.names };
        }
        view
    }

    /// A tab the phone may see now: one of the view's, a shell only while shells go to the phone.
    pub(super) fn phone_tab_visible(self: &Arc<Self>, tab: u64) -> Option<TabRow> {
        let base = self.phone_view_base();
        base.tabs.into_iter().find(|(row, shell)| row.id == tab && (!*shell || base.shells)).map(|(row, _)| row)
    }

    /// A listed project's folder, by the key the phone knows it by.
    pub(super) fn phone_project(&self, key: &str) -> Option<String> {
        self.snapshot().projects.into_iter().map(|project| project.path).find(|path| project_key(path) == key)
    }
}
