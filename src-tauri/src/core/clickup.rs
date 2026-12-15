//! ClickUp (Settings › Integrations › ClickUp and its projects, the board's "Take from
//! ClickUp" and a card's ClickUp row): the tasks of a project's ClickUp list are taken onto its
//! board as cards, and a card bound to a task writes that task's status when it changes column. A
//! project's list is its own, else its team's (`Settings::clickup_of`): a team bound to a list
//! binds each of its projects that has none of its own, its statuses and its switch with it.
//!
//! What goes to ClickUp is the status a bound card's column writes to its task, and nothing else:
//! never a card's title or note, an agent's words, a session's name, a path or a command. What is
//! read of it: the account's name and its workspaces', where a list is and its statuses, and of a
//! task its id, name, status, list and description. The description is read when a task is taken
//! or picked for a card, and copied once into the card's note; nothing of a task is kept but the
//! card's own `CardClickUp` (its id, its list and its status as last read or written).
//!
//! The personal token is kept in `clickup.json` beside the settings, readable by the user alone and
//! part of no backup and no snapshot: it never goes back to the UI, which sees its head masked
//! (`pk_84120377_••••`), and nothing of it is logged. While Settings › Integrations has ClickUp
//! off (`settings.integrations.clickup.on`), nothing is asked of ClickUp and nothing is written to
//! it; the cards keep their tasks. A 429 holds every request back until ClickUp's
//! `X-RateLimit-Reset`. A request fails with a fixed reason (`Problem`), never ClickUp's own text.
//!
//! A status is written in the background, off every lock: a card that changed column is queued
//! with the task it was bound to then and its stamp (`board_told` → `clickup_moved`), and the
//! core's tick hands the queue to a thread of its own (`clickup_tick`). A card linked, unlinked or
//! brought back by a backup gets a new stamp under the board's lock: what was queued or on its way
//! for it before goes neither to ClickUp nor onto it. Whoever moved the card (the user, a give, the core sending it to review, the
//! radio), its column's status is written while its project's switch says so and that column
//! names a status ("Değiştirme" names none). A card a backup or the board's file puts in a column
//! writes nothing.

use std::collections::VecDeque;

use serde::Deserialize;
use serde_json::{json, Value};
use ureq::http::HeaderValue;

use super::board::{CardClickUp, CardWriteFailed, Column};
use super::restore::write_private;
use super::*;
use crate::settings::{is_clickup_id, ColumnStatuses, ProjectClickUp};

const FILE: &str = "clickup.json";
const API: &str = "https://api.clickup.com/api/v2";
/// A task's page in ClickUp's app, its id after it.
const TASK_PAGE: &str = "https://app.clickup.com/t/";
/// Who asks: the app's name, and no version with it.
const USER_AGENT: &str = "Pitwall";
/// A request has this long, all of it.
const TIMEOUT: Duration = Duration::from_secs(20);
/// As much of an answer is read; a list's tasks come 100 to a page.
const REPLY_BYTES: u64 = 16 * 1024 * 1024;
/// A refusal's answer is read this far, for its `ECODE` alone.
const ERROR_BYTES: u64 = 16 * 1024;
/// A list is read this many pages deep at most (100 tasks a page), until ClickUp says the last.
const PAGES_MAX: u32 = 30;
/// A 429 without a usable `X-RateLimit-Reset` holds the requests back this long, and one never
/// longer than the most.
const LIMIT_WAIT_MS: u64 = 60_000;
const LIMIT_WAIT_MAX_MS: u64 = 15 * 60_000;
/// A token longer than this is no token.
const TOKEN_MAX: usize = 200;
/// The tasks last read, kept to bind a card without asking again; dropped past this many.
const KNOWN_MAX: usize = 2000;

/// What `clickup.json` holds.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Stored {
    token: String,
    user: Option<Account>,
    teams: Vec<Named>,
    /// ClickUp turned the token down at the last request (a 401): "Jeton geçmiyor".
    refused: bool,
}

impl Stored {
    fn connected(&self) -> bool {
        !self.token.is_empty()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Account {
    id: u64,
    name: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Named {
    id: String,
    name: String,
}

/// A task as Pitwall last read it, for a card bound to it: no description.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Known {
    status: String,
    list: String,
    list_name: String,
}

struct State {
    stored: Stored,
    /// ClickUp's address. A test puts its own listener's here.
    api: String,
    /// After a 429: no request before this (ms).
    until: u64,
    known: HashMap<String, Known>,
    /// The tasks each list bound in Pitwall was last read to hold (the picker's, Delta's
    /// `clickup_tasks`), by the list's id: a task may be in several. Delta reads or takes no task
    /// that isn't one of them, so it never looks past the bound lists (`clickup_pilot_task`).
    /// Memory only.
    bound: HashMap<String, HashSet<String>>,
}

impl State {
    /// A file that isn't there or doesn't parse is no token.
    fn load(file: &Path) -> Self {
        let stored: Stored = fs::read_to_string(file).ok().and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default();
        Self { stored, api: API.into(), until: 0, known: HashMap::new(), bound: HashMap::new() }
    }
}

/// A write waiting for the thread that makes it: the card, the task it was bound to and the card's
/// stamp when it moved (`Board::clickup_stamp`: a card stamped anew since writes nothing of it),
/// and whether it is "Tekrar dene"'s.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Write {
    pub(super) card: String,
    task: String,
    stamp: u64,
    again: bool,
}

impl Write {
    /// Card `card`, bound to task `task` under stamp `stamp`, changed column.
    pub(super) fn moved(card: &str, task: &str, stamp: u64) -> Self {
        Self { card: card.to_string(), task: task.to_string(), stamp, again: false }
    }
}

#[derive(Default)]
struct Queue {
    writes: VecDeque<Write>,
    /// A thread makes the writes now.
    busy: bool,
}

/// ClickUp as the core holds it: apart from `inner` and the board, never held with either (a
/// leaf), and shared with the thread a request runs on.
pub(super) struct ClickUp {
    state: Mutex<State>,
    queue: Mutex<Queue>,
}

impl ClickUp {
    pub(super) fn load(settings_file: &Path) -> Self {
        Self { state: Mutex::new(State::load(&settings_file.with_file_name(FILE))), queue: Mutex::new(Queue::default()) }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Whether a token is kept, and whether ClickUp turned it down, for the snapshot.
    pub(super) fn summary(&self) -> ClickUpSummary {
        let state = self.state();
        ClickUpSummary { connected: state.stored.connected(), refused: state.stored.refused }
    }
}

/// What the windows know of ClickUp in the snapshot: never the token, the account or anything read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClickUpSummary {
    /// A token is kept.
    pub connected: bool,
    /// ClickUp turned it down at the last request.
    pub refused: bool,
}

/// Why a request to ClickUp didn't give what was asked: a fixed reason, never ClickUp's text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Problem {
    /// ClickUp is off in Settings, or no token is kept: nothing was asked.
    Off,
    /// ClickUp turned the token down (a 401, or a code it names a token it doesn't know by).
    Token,
    /// The token wasn't given the workspace asked about (`coded`).
    Team,
    /// Too many requests (429): none before this moment (ms).
    Limited(u64),
    NotFound,
    /// A write the list has no such status for.
    Status,
    /// Another refusal (400, 403…).
    Refused,
    Server,
    Timeout,
    Network,
    /// An answer that isn't what ClickUp answers.
    Answer,
    /// The project is bound to no list.
    NoList,
    /// A card holds the task already.
    OnBoard,
    /// Pasted text that isn't a task's link.
    Link,
}

impl Problem {
    /// The word the window and a card's failed write tell it by.
    pub(super) fn code(self) -> &'static str {
        match self {
            Problem::Off => "off",
            Problem::Token => "token",
            Problem::Team => "team",
            Problem::Limited(_) => "limit",
            Problem::NotFound => "notFound",
            Problem::Status => "status",
            Problem::Refused => "refused",
            Problem::Server => "server",
            Problem::Timeout => "timeout",
            Problem::Network => "network",
            Problem::Answer => "answer",
            Problem::NoList => "noList",
            Problem::OnBoard => "onBoard",
            Problem::Link => "link",
        }
    }

    fn failure(self) -> ClickUpFailure {
        let until = match self {
            Problem::Limited(at) => Some(at),
            _ => None,
        };
        ClickUpFailure { kind: self.code(), until, text: None }
    }
}

/// A failed ClickUp command as the window gets it: `kind` is `Problem::code`, `until` a 429's
/// moment, `text` the board's own words when the card itself was refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClickUpFailure {
    pub kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

impl From<Problem> for ClickUpFailure {
    fn from(problem: Problem) -> Self {
        problem.failure()
    }
}

/// Settings › Integrations › ClickUp as it is shown: the token's head only, never the token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClickUpView {
    pub connected: bool,
    /// The token's head, the rest hidden: `pk_84120377_••••••••••••`.
    pub token: Option<String>,
    pub user: Option<String>,
    pub teams: Vec<String>,
    pub on: bool,
    pub refused: bool,
}

/// A list a project can be bound to, where it is by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListPlace {
    pub id: String,
    pub name: String,
    pub space: String,
    pub folder: Option<String>,
    /// Its folder's id, for "Güncel sprint" (`ProjectClickUp::sprint`).
    pub folder_id: Option<String>,
    /// When it begins (ms), as a sprint's list has it; none for a list with no start date.
    pub start: Option<u64>,
    pub team: String,
    pub team_name: String,
}

/// A list's statuses in its own order, and the one Pitwall offers for each column.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ListStatuses {
    pub statuses: Vec<StatusInfo>,
    pub suggested: ColumnStatuses,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StatusInfo {
    pub name: String,
    /// ClickUp's type: `open`, `custom`, `done` or `closed`.
    pub kind: String,
}

/// A task of the project's list, as the picker and the card's search show it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskRow {
    pub id: String,
    pub name: String,
    pub status: String,
    /// Assigned to the account whose token is kept.
    pub mine: bool,
    /// A card of the board holds it already: it can't be taken again.
    pub board: bool,
}

/// A task picked for a card: its name and description fill the card, the rest is the card's
/// bond to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskPicked {
    pub id: String,
    pub name: String,
    pub note: String,
    pub status: String,
    pub list_name: String,
    pub board: bool,
}

/// A task's id from its link as ClickUp's app copies it, `https://app.clickup.com/t/<id>`: letters
/// and digits, and nothing of the rest of the link (a query or a fragment is dropped). Anything
/// else is none: another site, a path past the id (a custom id's `/t/<workspace>/<id>`, which
/// ClickUp's reference doesn't describe), an escape, a dot.
pub(super) fn task_of_link(text: &str) -> Option<String> {
    let text = text.trim();
    let rest = text.strip_prefix("https://").unwrap_or(text);
    let rest = rest.strip_prefix("app.clickup.com/t/")?;
    let end = rest.find(['?', '#']).unwrap_or(rest.len());
    let id = &rest[..end];
    let id = id.strip_suffix('/').unwrap_or(id);
    is_clickup_id(id).then(|| id.to_string())
}

/// The token's head, as Settings shows it: `pk_` and the account's number, the rest hidden.
fn masked(token: &str) -> String {
    let head = match token.match_indices('_').nth(1) {
        Some((at, _)) if at <= 24 => &token[..=at],
        _ => token.get(..3).unwrap_or(""),
    };
    format!("{head}••••••••••••")
}

/// When a 429 lets requests go again: `X-RateLimit-Reset`, a Unix time (seconds, or ms when it is
/// that large); a minute when it is missing or past, and never more than the most.
fn reset_at(header: Option<&str>, now: u64) -> u64 {
    let at = header.and_then(|value| value.trim().parse::<u64>().ok()).map(|at| if at > 100_000_000_000 { at } else { at.saturating_mul(1000) });
    let wait = at.filter(|at| *at > now).map_or(LIMIT_WAIT_MS, |at| at - now);
    now + wait.min(LIMIT_WAIT_MAX_MS)
}

enum Method {
    Get,
    Put(Value),
}

/// One request to ClickUp's API, waited for and never made again: `path` after the API's address,
/// with its query. The token is the header ClickUp asks a personal token in (no "Bearer"), marked
/// sensitive. A redirect isn't followed.
fn call(api: &str, token: &str, path: &str, method: Method) -> Result<Value, Problem> {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

    let mut authorization = HeaderValue::from_str(token).map_err(|_| Problem::Token)?;
    authorization.set_sensitive(true);
    // The system's TLS and trust store, as for Claude's limits (`usage.rs`).
    let tls = TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build();
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(TIMEOUT))
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .user_agent(USER_AGENT)
        .build()
        .into();

    let url = format!("{api}{path}");
    let answer = match method {
        Method::Get => agent.get(&url).header("authorization", authorization).header("accept", "application/json").call(),
        Method::Put(body) => agent.put(&url).header("authorization", authorization).header("accept", "application/json").header("content-type", "application/json").send(body.to_string()),
    };
    let mut answer = match answer {
        Ok(answer) => answer,
        Err(ureq::Error::Timeout(_)) => return Err(Problem::Timeout),
        Err(_) => return Err(Problem::Network),
    };
    match answer.status().as_u16() {
        200..=299 => {
            let body = answer.body_mut().with_config().limit(REPLY_BYTES).read_to_string().map_err(|_| Problem::Network)?;
            serde_json::from_str(&body).map_err(|_| Problem::Answer)
        }
        // A 401 is a token turned down, unless its code says a workspace wasn't given to it.
        401 => Err(match coded(&error_code(&mut answer)) {
            Some(Problem::Team) => Problem::Team,
            _ => Problem::Token,
        }),
        404 => Err(Problem::NotFound),
        429 => {
            let header = answer.headers().get("x-ratelimit-reset").and_then(|value| value.to_str().ok());
            Err(Problem::Limited(reset_at(header, now_ms())))
        }
        500..=599 => Err(Problem::Server),
        // Whatever the status, a code that names the token or the workspace says which; anything
        // else is a request turned down.
        _ => Err(coded(&error_code(&mut answer)).unwrap_or(Problem::Refused)),
    }
}

/// A refusal's `ECODE`, read no further than `ERROR_BYTES`; nothing of it is kept.
fn error_code(answer: &mut ureq::http::Response<ureq::Body>) -> String {
    let body = answer.body_mut().with_config().limit(ERROR_BYTES).read_to_string().unwrap_or_default();
    serde_json::from_str::<Value>(&body).ok().and_then(|reply| reply.get("ECODE")?.as_str().map(str::to_owned)).unwrap_or_default()
}

/// What ClickUp's error code names, as its list of them has it
/// (https://developer.clickup.com/docs/common_errors): a token it doesn't know ("Token not found",
/// "Authorization Header Required") or a workspace the token wasn't given ("Team not
/// authorized"). Any other code names neither.
fn coded(code: &str) -> Option<Problem> {
    let number: u16 = code.strip_prefix("OAUTH_")?.parse().ok()?;
    match number {
        17 | 19 | 21 | 25 | 77 => Some(Problem::Token),
        23 | 26 | 27 | 29..=45 => Some(Problem::Team),
        _ => None,
    }
}

/// An id ClickUp gives as a string or a number, as Pitwall takes one (`is_clickup_id`).
fn id_of(value: Option<&Value>) -> Option<String> {
    let id = match value? {
        Value::String(text) => text.clone(),
        Value::Number(number) => number.to_string(),
        _ => return None,
    };
    is_clickup_id(&id).then_some(id)
}

fn text_of(value: Option<&Value>) -> String {
    value.and_then(Value::as_str).map(|text| text.trim().to_string()).unwrap_or_default()
}

/// The items of `field` that have an id and a name.
fn named(value: &Value, field: &str) -> Vec<(String, String, Value)> {
    value.get(field).and_then(Value::as_array).into_iter().flatten().filter_map(|item| Some((id_of(item.get("id"))?, text_of(item.get("name")), item.clone()))).collect()
}

/// When a list begins (`start_date`, ms as a string or a number), none when it has no start date.
fn start_of(list: &Value) -> Option<u64> {
    ms_of(list, "start_date")
}

/// A folder's current sprint among its lists (id, name, start; in the folder's order): the latest
/// that has begun by `now`, else the first to begin after it, else the folder's last list.
fn current_sprint(lists: &[(String, String, Option<u64>)], now: u64) -> Option<(String, String)> {
    let begun = lists.iter().filter(|(_, _, start)| start.is_some_and(|start| start <= now)).max_by_key(|(_, _, start)| *start);
    let next = || lists.iter().filter(|(_, _, start)| start.is_some()).min_by_key(|(_, _, start)| *start);
    begun.or_else(next).or(lists.last()).map(|(id, name, _)| (id.clone(), name.clone()))
}

/// `GET /user`: the account's id and name.
fn parse_user(value: &Value) -> Option<Account> {
    let user = value.get("user")?;
    let id = user.get("id").and_then(Value::as_u64)?;
    let name = text_of(user.get("username"));
    Some(Account { id, name })
}

/// `GET /team`: the workspaces.
fn parse_teams(value: &Value) -> Vec<Named> {
    named(value, "teams").into_iter().map(|(id, name, _)| Named { id, name }).collect()
}

/// `GET /list/{id}`'s statuses, in their order.
fn parse_statuses(value: &Value) -> Vec<StatusInfo> {
    let mut statuses: Vec<(i64, StatusInfo)> = value
        .get("statuses")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|status| {
            let name = text_of(status.get("status"));
            let order = status.get("orderindex").and_then(|order| order.as_i64().or_else(|| order.as_str()?.parse().ok())).unwrap_or(i64::MAX);
            (!name.is_empty()).then(|| (order, StatusInfo { name, kind: text_of(status.get("type")) }))
        })
        .collect();
    statuses.sort_by_key(|(order, _)| *order);
    statuses.into_iter().map(|(_, status)| status).collect()
}

/// The status Pitwall offers for each column of a list's: up next, the first `open` one; done,
/// the first `closed` one. The agent's column and to review change nothing until the user picks
/// one: a card goes back and forth between them with each turn of its session, and its task's
/// status would with it (the user's word, 2026-12-08). A column with none of them changes nothing.
fn suggest(statuses: &[StatusInfo]) -> ColumnStatuses {
    let find = |test: &dyn Fn(&StatusInfo) -> bool| statuses.iter().find(|status| test(status)).map(|status| status.name.clone());
    ColumnStatuses { queued: find(&|status| status.kind == "open"), claude: None, review: None, done: find(&|status| status.kind == "closed") }
}

/// A task of an answer: its id, name, status, list and due moment (ms).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Task {
    pub(super) id: String,
    pub(super) name: String,
    pub(super) status: String,
    list: String,
    pub(super) list_name: String,
    /// The other lists it was added to, as the answer names them (`locations`); none when it
    /// doesn't say.
    others: Vec<String>,
    pub(super) due: Option<u64>,
}

fn parse_task(value: &Value) -> Option<Task> {
    let id = id_of(value.get("id"))?;
    let list = value.get("list");
    Some(Task {
        id,
        name: text_of(value.get("name")),
        status: text_of(value.get("status").and_then(|status| status.get("status"))),
        list: id_of(list.and_then(|list| list.get("id"))).unwrap_or_default(),
        list_name: text_of(list.and_then(|list| list.get("name"))),
        others: value.get("locations").and_then(Value::as_array).into_iter().flatten().filter_map(|list| id_of(list.get("id"))).collect(),
        // ms as a string or a number; none when it has no due date.
        due: ms_of(value, "due_date"),
    })
}

/// A moment ClickUp gives in ms, as a string or a number: none when it is missing or null.
fn ms_of(value: &Value, field: &str) -> Option<u64> {
    let at = value.get(field)?;
    at.as_u64().or_else(|| at.as_str()?.trim().parse().ok())
}

/// A task of a bound list as Delta reads it (`clickup_tasks` in `radio/pilot_tools.rs`): never its
/// description.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct PilotTask {
    pub(super) task: Task,
    /// Assigned to the account whose token is kept.
    pub(super) mine: bool,
    /// A card of the board holds it.
    pub(super) board: bool,
}

/// A task's description as Markdown when ClickUp gave it so, else as plain text.
fn description_of(value: &Value) -> String {
    let markdown = text_of(value.get("markdown_description"));
    if markdown.is_empty() {
        text_of(value.get("description"))
    } else {
        markdown
    }
}

/// The status `column` writes as `bound` says; none: the task's is left alone.
fn status_for(bound: &ProjectClickUp, column: Column) -> Option<String> {
    let statuses = &bound.statuses;
    match column {
        Column::Queued => statuses.queued.clone(),
        Column::Claude => statuses.claude.clone(),
        Column::Review => statuses.review.clone(),
        Column::Done => statuses.done.clone(),
    }
    .filter(|status| !status.is_empty())
}

impl Core {
    fn clickup_file(&self) -> PathBuf {
        self.cfg.settings_file.with_file_name(FILE)
    }

    /// Settings › Integrations has ClickUp on.
    fn clickup_on(&self) -> bool {
        self.lock().settings.integrations.clickup.on
    }

    /// The snapshot's part of ClickUp follows what is kept: told to the windows when it changed.
    fn clickup_told(&self) {
        let summary = self.clickup.summary();
        let changed = {
            let mut inner = self.lock();
            let changed = inner.clickup != summary;
            inner.clickup = summary;
            changed
        };
        if changed {
            self.notify();
        }
    }

    /// What is kept, changed as `change` says (none: nothing changes) and written to its file, both
    /// under the state's lock: the file's writes go one after another, in the order the changes were
    /// made, so an answer that comes late never writes back a token taken away meanwhile. A token
    /// that changes takes what was read with the old one along.
    fn clickup_keep(&self, change: impl FnOnce(&Stored) -> Option<Stored>) -> std::io::Result<bool> {
        let mut state = self.clickup.state();
        let Some(next) = change(&state.stored) else {
            return Ok(false);
        };
        self.clickup_save(&next)?;
        if next.token != state.stored.token {
            state.known.clear();
            state.bound.clear();
        }
        state.stored = next;
        Ok(true)
    }

    /// Writes what is kept, readable by the user alone; no token: no file. Only `clickup_keep`
    /// calls it, under the state's lock.
    fn clickup_save(&self, stored: &Stored) -> std::io::Result<()> {
        let file = self.clickup_file();
        if !stored.connected() {
            return match fs::remove_file(&file) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            };
        }
        let json = serde_json::to_string_pretty(stored).map_err(std::io::Error::other)?;
        write_private(&file, &json)
    }

    /// One request, while ClickUp is on, a token is kept and no 429 holds requests back: else
    /// nothing is asked. What came of it is noted: a 429's moment, a token turned down or taken.
    fn clickup_call(&self, path: &str, method: Method) -> Result<Value, Problem> {
        if !self.clickup_on() {
            return Err(Problem::Off);
        }
        let (api, token) = {
            let state = self.clickup.state();
            if !state.stored.connected() {
                return Err(Problem::Off);
            }
            if now_ms() < state.until {
                return Err(Problem::Limited(state.until));
            }
            (state.api.clone(), state.stored.token.clone())
        };
        let answer = call(&api, &token, path, method);
        self.clickup_heard(&token, &answer);
        answer
    }

    /// Notes what a request with `token` came to: a 429 holds the others back, a 401 marks the
    /// token turned down, an answer marks it good again. A token changed meanwhile is left alone.
    fn clickup_heard(&self, token: &str, answer: &Result<Value, Problem>) {
        let refused = match answer {
            Err(Problem::Limited(at)) => {
                let mut state = self.clickup.state();
                state.until = state.until.max(*at);
                return;
            }
            Err(Problem::Token) => true,
            Ok(_) => false,
            Err(_) => return,
        };
        match self.clickup_keep(|stored| (stored.token == token && stored.refused != refused).then(|| Stored { refused, ..stored.clone() })) {
            Ok(true) => self.clickup_told(),
            Ok(false) => {}
            Err(error) => eprintln!("[pitwall] clickup.json could not be written: {}", error.kind()),
        }
    }

    /// The pages of a list's tasks under `query`, open ones only, each task read as `Task`; no
    /// page is asked for once `go` says no (Delta's switch turned off meanwhile).
    fn clickup_list_tasks(&self, list: &str, query: &str, go: &dyn Fn() -> bool) -> Result<Vec<Task>, Problem> {
        let mut tasks: Vec<Task> = Vec::new();
        for page in 0..PAGES_MAX {
            if !go() {
                return Err(Problem::Off);
            }
            // A task added to the list from another one (a sprint's, from the backlog) is the list's too.
            let answer = self.clickup_call(&format!("/list/{list}/task?archived=false&include_closed=false&include_timl=true&page={page}{query}"), Method::Get)?;
            let found: Vec<Task> = answer.get("tasks").and_then(Value::as_array).into_iter().flatten().filter_map(parse_task).collect();
            let last = answer.get("last_page").and_then(Value::as_bool).unwrap_or(true);
            let empty = found.is_empty();
            tasks.extend(found);
            if last || empty {
                break;
            }
        }
        Ok(tasks)
    }

    /// Notes the tasks read, for a card bound to one of them without asking again.
    fn clickup_know(&self, tasks: &[Task]) {
        let mut state = self.clickup.state();
        if state.known.len() + tasks.len() > KNOWN_MAX {
            state.known.clear();
        }
        for task in tasks {
            state.known.insert(task.id.clone(), Known { status: task.status.clone(), list: task.list.clone(), list_name: task.list_name.clone() });
        }
    }

    /// Task `id` read whole: its name, its description, its status and its list.
    fn clickup_read_task(&self, id: &str) -> Result<(Task, String), Problem> {
        if !is_clickup_id(id) {
            return Err(Problem::Link);
        }
        let answer = self.clickup_call(&format!("/task/{id}?include_markdown_description=true"), Method::Get)?;
        let task = parse_task(&answer).ok_or(Problem::Answer)?;
        self.clickup_know(std::slice::from_ref(&task));
        Ok((task, description_of(&answer)))
    }

    /// Settings › Integrations › ClickUp as it is shown.
    pub fn clickup_view(&self) -> ClickUpView {
        let on = self.clickup_on();
        let state = self.clickup.state();
        let stored = &state.stored;
        ClickUpView {
            connected: stored.connected(),
            token: stored.connected().then(|| masked(&stored.token)),
            user: stored.user.as_ref().map(|user| user.name.clone()),
            teams: stored.teams.iter().map(|team| team.name.clone()).collect(),
            on,
            refused: stored.refused,
        }
    }

    /// "Bağlan": the token is asked of ClickUp (`GET /user`, `GET /team`) and, taken, kept with the
    /// account's name and the workspaces'. Turned down, nothing is kept. Before each request the
    /// switch and a 429 are looked at again: a ClickUp the user turned off meanwhile is asked
    /// nothing more. ClickUp off when "Bağlan" was pressed is turned on, unless the user changed the
    /// switch meanwhile.
    pub fn clickup_connect(&self, token: &str) -> Result<ClickUpView, ClickUpFailure> {
        let token = token.trim();
        if token.is_empty() || token.len() > TOKEN_MAX || !token.bytes().all(|byte| byte.is_ascii_graphic()) {
            return Err(Problem::Token.into());
        }
        let started_on = self.clickup_on();
        let ask = |path: &str| -> Result<Value, Problem> {
            if started_on && !self.clickup_on() {
                return Err(Problem::Off);
            }
            let api = {
                let state = self.clickup.state();
                if now_ms() < state.until {
                    return Err(Problem::Limited(state.until));
                }
                state.api.clone()
            };
            let answer = call(&api, token, path, Method::Get);
            if let Err(Problem::Limited(at)) = answer {
                let mut state = self.clickup.state();
                state.until = state.until.max(at);
            }
            answer
        };
        let user = ask("/user")?;
        let teams = ask("/team")?;
        let user = parse_user(&user).ok_or(Problem::Answer)?;
        let stored = Stored { token: token.to_string(), user: Some(user), teams: parse_teams(&teams), refused: false };
        self.clickup_keep(|_| Some(stored)).map_err(|_| ClickUpFailure { kind: "save", until: None, text: None })?;
        let turned = {
            let mut inner = self.lock();
            let on = &mut inner.settings.integrations.clickup.on;
            let turn = !started_on && !*on;
            if turn {
                *on = true;
            }
            turn
        };
        if turned {
            self.save_settings();
        }
        self.clickup_told();
        self.notify();
        Ok(self.clickup_view())
    }

    /// "Bağlantıyı kes": the token and what was read with it go; the cards keep their tasks.
    pub fn clickup_disconnect(&self) -> Result<ClickUpView, String> {
        self.clickup_keep(|_| Some(Stored::default())).map_err(|error| error.to_string())?;
        self.clickup_told();
        Ok(self.clickup_view())
    }

    /// The switch in Settings › Integrations' list. Off, nothing is asked of ClickUp nor written
    /// to it from then on, and the writes waiting are dropped.
    pub fn clickup_set_on(&self, on: bool) {
        {
            let mut inner = self.lock();
            if inner.settings.integrations.clickup.on == on {
                return;
            }
            inner.settings.integrations.clickup.on = on;
        }
        if !on {
            self.clickup.queue().writes.clear();
        }
        self.save_settings();
        self.notify();
    }

    /// Every list of every workspace the token reaches, for Settings › Integrations › ClickUp, each
    /// with its start date where it has one (a sprint's).
    pub fn clickup_lists(&self) -> Result<Vec<ListPlace>, ClickUpFailure> {
        let teams = self.clickup.state().stored.teams.clone();
        let mut lists: Vec<ListPlace> = Vec::new();
        for team in teams.iter().filter(|team| is_clickup_id(&team.id)) {
            let spaces = self.clickup_call(&format!("/team/{}/space?archived=false", team.id), Method::Get)?;
            for (space, space_name, _) in named(&spaces, "spaces") {
                let place = |(id, name, list): (String, String, Value), folder: Option<(&String, &String)>| ListPlace {
                    start: start_of(&list),
                    id,
                    name,
                    space: space_name.clone(),
                    folder: folder.map(|(_, name)| name.clone()),
                    folder_id: folder.map(|(id, _)| id.clone()),
                    team: team.id.clone(),
                    team_name: team.name.clone(),
                };
                let folders = self.clickup_call(&format!("/space/{space}/folder?archived=false"), Method::Get)?;
                for (folder, folder_name, value) in named(&folders, "folders") {
                    // A folder's answer names its lists; one that doesn't, or not with their dates,
                    // is asked for them.
                    let mut held = named(&value, "lists");
                    if held.is_empty() || held.iter().all(|(_, _, list)| list.get("start_date").is_none()) {
                        held = named(&self.clickup_call(&format!("/folder/{folder}/list?archived=false"), Method::Get)?, "lists");
                    }
                    lists.extend(held.into_iter().map(|list| place(list, Some((&folder, &folder_name)))));
                }
                let loose = self.clickup_call(&format!("/space/{space}/list?archived=false"), Method::Get)?;
                lists.extend(named(&loose, "lists").into_iter().map(|list| place(list, None)));
            }
        }
        Ok(lists)
    }

    /// The list the project at `path` takes its tasks from (its own, else its team's): the one
    /// picked, or its folder's current sprint, kept as the list where it was bound (the project's
    /// or the team's) once it is another one. A project or team unbound or bound anew while the
    /// folder was asked keeps what it is now.
    fn clickup_list_of(&self, path: &str) -> Result<ProjectClickUp, Problem> {
        let bound = self.lock().settings.clickup_of(path).ok_or(Problem::NoList)?;
        let Some(folder) = bound.sprint.clone() else {
            return Ok(bound);
        };
        let answer = self.clickup_call(&format!("/folder/{folder}/list?archived=false"), Method::Get)?;
        let lists: Vec<(String, String, Option<u64>)> = named(&answer, "lists").into_iter().map(|(id, name, list)| (id, name, start_of(&list))).collect();
        let Some((list, name)) = current_sprint(&lists, now_ms()) else {
            return Ok(bound);
        };
        if list == bound.list && name == bound.name {
            return Ok(bound);
        }
        let moved = {
            let mut inner = self.lock();
            let settings = &mut inner.settings;
            let now = match settings.projects.get_mut(path).and_then(|project| project.clickup.as_mut()) {
                Some(own) => Some(own),
                None => settings.teams.iter_mut().find(|team| team.projects.iter().any(|member| member == path)).and_then(|team| team.clickup.as_mut()),
            };
            match now {
                Some(now) if now.sprint.as_deref() == Some(folder.as_str()) && now.list == bound.list => {
                    now.list = list;
                    now.name = name;
                    Some(now.clone())
                }
                _ => None,
            }
        };
        match moved {
            Some(moved) => {
                self.save_settings();
                self.notify();
                Ok(moved)
            }
            None => self.lock().settings.clickup_of(path).ok_or(Problem::NoList),
        }
    }

    /// List `list`'s statuses, and the one offered for each column (`suggest`).
    pub fn clickup_statuses(&self, list: &str) -> Result<ListStatuses, ClickUpFailure> {
        if !is_clickup_id(list) {
            return Err(Problem::NoList.into());
        }
        let answer = self.clickup_call(&format!("/list/{list}"), Method::Get)?;
        let statuses = parse_statuses(&answer);
        let suggested = suggest(&statuses);
        Ok(ListStatuses { statuses, suggested })
    }

    /// The open tasks of the list the project at `path` is bound to, those assigned to the
    /// account marked, those a card holds marked too.
    pub fn clickup_tasks(&self, path: &str) -> Result<Vec<TaskRow>, ClickUpFailure> {
        let (_, tasks) = self.clickup_bound_tasks(path, false, &|| true)?;
        Ok(tasks.into_iter().map(|held| TaskRow { mine: held.mine, board: held.board, id: held.task.id, name: held.task.name, status: held.task.status }).collect())
    }

    /// The open tasks of the list the project at `path` is bound to (`mine_only`: those assigned to
    /// the account alone, one request), each marked as assigned and as held by a card, and noted
    /// as that list's (`State::bound`), nothing more asked once `go` says no. The list as it was
    /// read.
    pub(super) fn clickup_bound_tasks(&self, path: &str, mine_only: bool, go: &dyn Fn() -> bool) -> Result<(ProjectClickUp, Vec<PilotTask>), Problem> {
        let bound = self.clickup_list_of(path)?;
        let user = self.clickup.state().stored.user.as_ref().map(|user| user.id);
        let assigned = |user: u64| self.clickup_list_tasks(&bound.list, &format!("&assignees%5B%5D={user}"), go);
        let (tasks, mine): (Vec<Task>, HashSet<String>) = match (mine_only, user) {
            (true, Some(user)) => {
                let tasks = assigned(user)?;
                let mine = tasks.iter().map(|task| task.id.clone()).collect();
                (tasks, mine)
            }
            (true, None) => (Vec::new(), HashSet::new()),
            (false, user) => {
                let tasks = self.clickup_list_tasks(&bound.list, "", go)?;
                let mine = match user {
                    Some(user) => assigned(user)?.into_iter().map(|task| task.id).collect(),
                    None => HashSet::new(),
                };
                (tasks, mine)
            }
        };
        // Bound to another list, or to none, while it was read: that list isn't the project's.
        if self.lock().settings.clickup_of(path).is_none_or(|now| now.list != bound.list) {
            return Err(Problem::NoList);
        }
        self.clickup_know(&tasks);
        self.clickup_bound_know(&bound.list, &tasks, !mine_only);
        let board = self.board();
        let held = tasks.into_iter().map(|task| PilotTask { mine: mine.contains(&task.id), board: board.holds_task(&task.id), task }).collect();
        Ok((bound, held))
    }

    /// Notes `tasks` as bound list `list`'s (`State::bound`): all of its open ones (`whole`), so
    /// that one that left it is its no more, or some of them.
    fn clickup_bound_know(&self, list: &str, tasks: &[Task], whole: bool) {
        let mut state = self.clickup.state();
        if whole {
            state.bound.remove(list);
        }
        if state.bound.values().map(HashSet::len).sum::<usize>() + tasks.len() > KNOWN_MAX {
            state.bound.clear();
        }
        state.bound.entry(list.to_string()).or_default().extend(tasks.iter().map(|task| task.id.clone()));
    }

    /// A bound list task `id` was read in (`clickup_bound_tasks`), while a listed project is bound
    /// to that list still: Delta reads or takes no other task.
    pub(super) fn clickup_bound_list(&self, id: &str, listed: &[String]) -> Option<String> {
        let lists = self.clickup_lists_of(listed);
        let state = self.clickup.state();
        lists.into_iter().find(|list| state.bound.get(list).is_some_and(|tasks| tasks.contains(id)))
    }

    /// The lists the projects `listed` are bound to.
    fn clickup_lists_of(&self, listed: &[String]) -> Vec<String> {
        let inner = self.lock();
        listed.iter().filter_map(|path| inner.settings.clickup_of(path)).map(|bound| bound.list).collect()
    }

    /// Whether `task`, just read, is still in a list the projects `listed` are bound to: one moved
    /// out of it since its list was read isn't Delta's to read or take. Its answer says so, its own
    /// list or the others it was added to; else its bound list is read again for it.
    fn clickup_still_bound(&self, task: &Task, listed: &[String], go: &dyn Fn() -> bool) -> Result<(), Problem> {
        let lists = self.clickup_lists_of(listed);
        if lists.iter().any(|list| *list == task.list || task.others.contains(list)) {
            return Ok(());
        }
        let list = self.clickup_bound_list(&task.id, listed).ok_or(Problem::NoList)?;
        // The list is the projects' still before each request, and once it was read.
        let theirs = || self.clickup_lists_of(listed).contains(&list);
        let tasks = self.clickup_list_tasks(&list, "", &|| theirs() && go())?;
        if !theirs() {
            return Err(Problem::NoList);
        }
        self.clickup_bound_know(&list, &tasks, true);
        if tasks.iter().any(|held| held.id == task.id) {
            Ok(())
        } else {
            Err(Problem::NoList)
        }
    }

    /// The name of the list task `task` was last read in: for Delta's card.
    pub(super) fn clickup_list_name(&self, task: &str) -> Option<String> {
        self.clickup.state().known.get(task).map(|known| known.list_name.clone()).filter(|name| !name.is_empty())
    }

    /// Task `id` read whole for Delta: its name, status, list, due moment and description, and
    /// whether a card holds it. Only one a bound list was read to hold (`clickup_bound_list`) and
    /// holds still (`clickup_still_bound`).
    pub(super) fn clickup_pilot_task(&self, id: &str, listed: &[String], go: &dyn Fn() -> bool) -> Result<(PilotTask, String), Problem> {
        if !is_clickup_id(id) {
            return Err(Problem::Link);
        }
        if self.clickup_bound_list(id, listed).is_none() {
            return Err(Problem::NoList);
        }
        let (task, description) = self.clickup_read_task(id)?;
        self.clickup_still_bound(&task, listed, go)?;
        let board = self.board().holds_task(&task.id);
        Ok((PilotTask { task, mine: false, board }, description))
    }

    /// The task a card's ClickUp row names: a task's id from the search, or a link pasted there
    /// (`task_of_link`). Read whole: its name and description fill the card.
    pub fn clickup_task(&self, task: &str) -> Result<TaskPicked, ClickUpFailure> {
        let id = if is_clickup_id(task) { task.to_string() } else { task_of_link(task).ok_or(Problem::Link)? };
        let (task, note) = self.clickup_read_task(&id)?;
        let board = self.board().holds_task(&task.id);
        Ok(TaskPicked { id: task.id, name: task.name, note, status: task.status, list_name: task.list_name, board })
    }

    /// The bond of a card to task `id`, as last read (else read now).
    fn clickup_bond(&self, id: &str) -> Result<CardClickUp, Problem> {
        let known = self.clickup.state().known.get(id).cloned();
        let known = match known {
            Some(known) => known,
            None => {
                let (task, _) = self.clickup_read_task(id)?;
                Known { status: task.status, list: task.list, list_name: task.list_name }
            }
        };
        Ok(CardClickUp { id: id.to_string(), list: known.list, list_name: known.list_name, status: known.status, written_at: None, failed: None })
    }

    /// "Y1", "ClickUp'tan al": each task of `ids` read whole and made a card up next on the project's
    /// board, its name the title and its description the note, bound to it. A task a card holds is
    /// left out. Never given to an agent by itself. The cards made, or why the next couldn't be.
    pub fn clickup_take(&self, path: &str, ids: &[String]) -> Result<Vec<Card>, ClickUpFailure> {
        self.clickup_take_if(path, ids, &|_| Ok(()))
    }

    /// `clickup_take` of task `id` for Delta: only while a bound list of the project's holds it
    /// still and `go` says yes.
    pub(super) fn clickup_pilot_take(&self, path: &str, id: &str, go: &dyn Fn() -> bool) -> Result<Vec<Card>, ClickUpFailure> {
        let listed = [path.to_string()];
        self.clickup_take_if(path, &[id.to_string()], &|task| {
            self.clickup_still_bound(task, &listed, go)?;
            if go() { Ok(()) } else { Err(Problem::Off) }
        })
    }

    fn clickup_take_if(&self, path: &str, ids: &[String], allowed: &dyn Fn(&Task) -> Result<(), Problem>) -> Result<Vec<Card>, ClickUpFailure> {
        if self.lock().settings.clickup_of(path).is_none() {
            return Err(Problem::NoList.into());
        }
        let mut cards: Vec<Card> = Vec::new();
        for id in ids {
            if !is_clickup_id(id) || self.board().holds_task(id) {
                continue;
            }
            let (task, note) = self.clickup_read_task(id)?;
            allowed(&task)?;
            let title = if task.name.is_empty() { format!("CU-{}", task.id) } else { task.name.clone() };
            let bond = CardClickUp { id: task.id.clone(), list: task.list, list_name: task.list_name, status: task.status, written_at: None, failed: None };
            match self.board_add_with(path, &title, &note, &[], None, Some(bond)) {
                Ok(card) => cards.push(card),
                Err(text) => return Err(ClickUpFailure { kind: "card", until: None, text: Some(text) }),
            }
        }
        Ok(cards)
    }

    /// "Y3": a new card bound to task `task`, with the title and the note the user left in the
    /// dialog. Refused when a card holds the task already.
    pub fn clickup_add(&self, path: &str, title: &str, note: &str, images: &[NewImage], task: &str) -> Result<Card, ClickUpFailure> {
        if !is_clickup_id(task) {
            return Err(Problem::Link.into());
        }
        if self.board().holds_task(task) {
            return Err(Problem::OnBoard.into());
        }
        let bond = self.clickup_bond(task)?;
        self.board_add_with(path, title, note, images, None, Some(bond)).map_err(|text| ClickUpFailure { kind: "card", until: None, text: Some(text) })
    }

    /// Card `card` bound to task `task` from its dialog: nothing of the card changes but that.
    /// Refused when another card holds the task.
    pub fn clickup_link(&self, card: &str, task: &str) -> Result<(), ClickUpFailure> {
        if !is_clickup_id(task) {
            return Err(Problem::Link.into());
        }
        let bond = self.clickup_bond(task)?;
        let mut board = self.board();
        if board.cards.iter().any(|other| other.id != card && other.clickup.as_ref().is_some_and(|held| held.id == task)) {
            return Err(Problem::OnBoard.into());
        }
        let Some(found) = board.cards.iter_mut().find(|found| found.id == card) else {
            return Err(ClickUpFailure { kind: "card", until: None, text: Some(t!("core.clickup.error.noCard")) });
        };
        if found.clickup.as_ref().is_some_and(|held| held.id == task) {
            return Ok(());
        }
        found.clickup = Some(bond);
        board.clickup_restamp(card);
        self.board_changed(board);
        Ok(())
    }

    /// "ClickUp'ta aç": task `task`'s page in ClickUp's app, in the browser. Nothing is asked of
    /// ClickUp's API for it, whether ClickUp is on or not.
    pub fn clickup_open(self: &Arc<Self>, task: &str) -> Result<(), String> {
        if !is_clickup_id(task) {
            return Err(Problem::Link.code().into());
        }
        self.open_url(&format!("{TASK_PAGE}{task}"))
    }

    /// "ClickUp bağını kaldır": the card stays as it is, bound to no task. Nothing is asked of
    /// ClickUp for it.
    pub fn clickup_unlink(&self, card: &str) {
        let mut board = self.board();
        let Some(found) = board.cards.iter_mut().find(|found| found.id == card) else {
            return;
        };
        if found.clickup.take().is_some() {
            board.clickup_restamp(card);
            self.board_changed(board);
        }
    }

    /// "Tekrar dene": the card's column's status, as its project's settings say now, is written
    /// again to the task it is bound to. A column that writes nothing any more lets the failure go.
    pub fn clickup_retry(&self, card: &str) {
        if !self.clickup_on() {
            return;
        }
        let Some(write) = ({
            let board = self.board();
            board.cards.iter().find(|found| found.id == card).and_then(|found| Some(Write { card: card.to_string(), task: found.clickup.as_ref()?.id.clone(), stamp: board.clickup_stamp(card), again: true }))
        }) else {
            return;
        };
        let mut queue = self.clickup.queue();
        queue.writes.retain(|queued| queued.card != card);
        queue.writes.push_back(write);
    }

    /// Cards bound to a task changed column (`board_told`), each with the task it was bound to and
    /// its stamp: their writes wait for the thread that makes them (`clickup_tick`), one a card at
    /// most. The board tells of its moves once its lock is let go, so one may come after a later
    /// one: stamps only grow, and a write stamped before one that waits already for its card is
    /// dropped, while one of an older stamp gives way to it. Nothing waits while ClickUp is off or
    /// has no token.
    pub(super) fn clickup_moved(&self, writes: Vec<Write>) {
        if !self.clickup_on() || !self.clickup.state().stored.connected() {
            return;
        }
        let mut queue = self.clickup.queue();
        for write in writes {
            if queue.writes.iter().any(|queued| queued.card == write.card && queued.stamp > write.stamp) {
                continue;
            }
            queue.writes.retain(|queued| queued.card != write.card || (queued.task == write.task && queued.stamp == write.stamp));
            if !queue.writes.iter().any(|queued| queued.card == write.card) {
                queue.writes.push_back(write);
            }
        }
    }

    /// Each second: writes wait and no thread makes them, one is started for them.
    pub(super) fn clickup_tick(self: &Arc<Self>) {
        {
            let mut queue = self.clickup.queue();
            if queue.busy || queue.writes.is_empty() {
                return;
            }
            queue.busy = true;
        }
        let core = Arc::clone(self);
        thread::spawn(move || core.clickup_flush());
    }

    /// Makes the writes waiting, one after another, until none is left.
    pub(super) fn clickup_flush(&self) {
        loop {
            let write = {
                let mut queue = self.clickup.queue();
                match queue.writes.pop_front() {
                    Some(write) => write,
                    None => {
                        queue.busy = false;
                        return;
                    }
                }
            };
            self.clickup_write(&write);
        }
    }

    /// One write: card `write.card`'s column's status, as its project's list says now (its own,
    /// else its team's), to the task it moved under. Nothing is asked when the card's stamp is
    /// another now (it was linked, unlinked or brought back by a backup), the project writes
    /// nothing or its column names no status ("Tekrar dene" then lets the failure go). The status
    /// Pitwall last knew isn't looked at: someone may have changed it in ClickUp. What came of it
    /// goes onto the card, unless its stamp changed meanwhile.
    fn clickup_write(&self, write: &Write) {
        let Some((task, column, path)) = ({
            let board = self.board();
            board.cards.iter().find(|card| card.id == write.card && board.clickup_stamp(&card.id) == write.stamp).and_then(|card| Some((card.clickup.clone()?, card.column, card.path.clone())))
        }) else {
            return;
        };
        if task.id != write.task {
            return;
        }
        let bound = self.lock().settings.clickup_of(&path);
        let Some(status) = bound.filter(|bound| bound.write).and_then(|bound| status_for(&bound, column)) else {
            if write.again && task.failed.is_some() {
                let mut board = self.board();
                if board.clickup_stamp(&write.card) != write.stamp {
                    return;
                }
                if let Some(held) = board.cards.iter_mut().find(|card| card.id == write.card).and_then(|card| card.clickup.as_mut()).filter(|held| held.id == task.id) {
                    held.failed = None;
                    self.board_changed(board);
                }
            }
            return;
        };

        let answer = self.clickup_call(&format!("/task/{}", task.id), Method::Put(json!({ "status": status })));
        let outcome = match answer {
            Ok(value) => Ok(text_of(value.get("status").and_then(|status| status.get("status")))),
            // Nothing was asked: ClickUp was turned off or its token taken away meanwhile.
            Err(Problem::Off) => return,
            // Turned down: a status the task's list doesn't have, as its statuses tell.
            Err(Problem::Refused) if !task.list.is_empty() => match self.clickup_call(&format!("/list/{}", task.list), Method::Get) {
                Ok(list) if !parse_statuses(&list).iter().any(|known| known.name.eq_ignore_ascii_case(&status)) => Err(Problem::Status),
                _ => Err(Problem::Refused),
            },
            Err(problem) => Err(problem),
        };

        let mut board = self.board();
        if board.clickup_stamp(&write.card) != write.stamp {
            return;
        }
        let Some(card) = board.cards.iter_mut().find(|card| card.id == write.card) else {
            return;
        };
        let Some(held) = card.clickup.as_mut().filter(|held| held.id == task.id) else {
            return;
        };
        match outcome {
            Ok(written) => {
                held.status = if written.is_empty() { status } else { written };
                held.written_at = Some(now_ms());
                held.failed = None;
            }
            Err(problem) => held.failed = Some(CardWriteFailed { status, why: problem.code().to_string() }),
        }
        self.board_changed(board);
    }

    /// A test's ClickUp at `api`, with `token` kept as if connected, and `until` as a 429 left it.
    #[cfg(test)]
    pub(super) fn clickup_at(&self, api: &str, token: &str, until: u64) {
        let mut state = self.clickup.state();
        state.api = api.to_string();
        state.until = until;
        state.stored = Stored { token: token.to_string(), user: Some(Account { id: 7, name: "Alex".into() }), teams: vec![Named { id: "9001".into(), name: "Gridwall".into() }], refused: false };
        drop(state);
        self.clickup_told();
    }

    /// The moment a 429 holds requests back until, for a test.
    #[cfg(test)]
    pub(super) fn clickup_until(&self) -> u64 {
        self.clickup.state().until
    }
}

#[cfg(test)]
mod tests {
    use std::io::{BufRead, BufReader, Write as _};
    use std::net::TcpListener;
    use std::sync::mpsc::{channel, Receiver};

    use super::*;
    use crate::settings::ProjectSettings;

    const WAIT: Duration = Duration::from_secs(10);
    /// Long enough for a request that was made to arrive.
    const QUIET: Duration = Duration::from_millis(400);
    const TOKEN: &str = "pk_84120377_SECRETPARTOFTHETOKEN";

    fn core_in(tmp: &Path) -> Arc<Core> {
        Core::new(
            CoreConfig {
                registry_dir: tmp.join("registry"),
                claude_dir: tmp.join("claude"),
                codex_home: tmp.join("codex"),
                settings_file: tmp.join("config").join("settings.json"),
                claude_settings: tmp.join("claude").join("settings.json"),
                legacy_registries: Vec::new(),
                title: "Pitwall".into(),
            },
            Arc::new(|_| {}),
        )
    }

    /// A listener on 127.0.0.1 that answers each request with the next of `replies` (the last one
    /// again once they run out: its status, its extra head lines, its body) and hands over what it
    /// was sent, head and body as they came.
    fn listener(replies: Vec<(u16, &'static str, &'static str)>) -> (String, Receiver<String>) {
        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", socket.local_addr().unwrap());
        let (heard, requests) = channel();

        thread::spawn(move || {
            let mut replies = replies.into_iter().peekable();
            let mut last = (200, "", "{}");
            for stream in socket.incoming().flatten() {
                let mut reader = BufReader::new(stream);
                let request = request_of(&mut reader);
                if let Some(next) = replies.next() {
                    last = next;
                }
                let (status, head, reply) = last;
                let _ = write!(reader.get_mut(), "HTTP/1.1 {status} Answer\r\n{head}content-length: {}\r\nconnection: close\r\n\r\n{reply}", reply.len());
                if heard.send(request).is_err() {
                    break;
                }
            }
        });
        (address, requests)
    }

    /// A request as it came, head and body.
    fn request_of(reader: &mut BufReader<std::net::TcpStream>) -> String {
        let mut request = String::new();
        let mut length = 0;
        loop {
            let mut line = String::new();
            let read = reader.read_line(&mut line).unwrap_or(0);
            request.push_str(&line);
            if read == 0 || line == "\r\n" {
                break;
            }
            if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                length = value.trim().parse().unwrap_or(0);
            }
        }
        let mut body = vec![0; length];
        let _ = reader.read_exact(&mut body);
        request.push_str(&String::from_utf8_lossy(&body));
        request
    }

    /// A listener that hands over each request as it comes and answers it with `reply` (a 200)
    /// only once it is told to go.
    fn held_listener(reply: &'static str) -> (String, Receiver<String>, std::sync::mpsc::Sender<()>) {
        let socket = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", socket.local_addr().unwrap());
        let (heard, requests) = channel();
        let (go, gone) = channel::<()>();
        thread::spawn(move || {
            for stream in socket.incoming().flatten() {
                let mut reader = BufReader::new(stream);
                if heard.send(request_of(&mut reader)).is_err() || gone.recv().is_err() {
                    break;
                }
                let _ = write!(reader.get_mut(), "HTTP/1.1 200 Answer\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}", reply.len());
            }
        });
        (address, requests, go)
    }

    /// A project bound to list 901 whose columns write these statuses (`claude`: none).
    fn bind(core: &Arc<Core>, path: &str, write: bool) {
        let statuses = ColumnStatuses { queued: Some("to do".into()), claude: None, review: Some("code review".into()), done: Some("complete".into()) };
        let bound = ProjectClickUp { list: "901".into(), name: "Telemetry API".into(), space: "Platform".into(), team: "9001".into(), team_name: "Gridwall".into(), statuses, write, ..ProjectClickUp::default() };
        core.set_project_settings(path, ProjectSettings { clickup: Some(bound), ..Default::default() });
    }

    fn bound_card(core: &Arc<Core>, path: &str, task: &str) -> Card {
        let bond = CardClickUp { id: task.into(), list: "901".into(), list_name: "Telemetry API".into(), status: "to do".into(), written_at: None, failed: None };
        core.board_add_with(path, "Rate-limit the lap feed", "Secret note of the card", &[], None, Some(bond)).unwrap()
    }

    /// The token goes nowhere but into `clickup.json`, readable by the user alone: never into the
    /// settings, a backup, the snapshot or Settings' view, which shows its head only. Taken away,
    /// the file goes.
    #[test]
    fn the_token_stays_in_its_own_file() {
        let tmp = tempfile::tempdir().unwrap();
        let core = core_in(tmp.path());
        let (api, requests) = listener(vec![(200, "", r#"{"user":{"id":84120377,"username":"Alex Moreno","email":"alex@example.com"}}"#), (200, "", r#"{"teams":[{"id":"9001","name":"Gridwall Racing"},{"id":"9002","name":"Pit Crew Labs"}]}"#)]);
        core.clickup.state().api = api;

        let view = core.clickup_connect(TOKEN).unwrap();
        let first = requests.recv_timeout(WAIT).unwrap();
        assert!(first.starts_with("GET /user "), "{first}");
        assert!(first.to_ascii_lowercase().contains(&format!("authorization: {}", TOKEN.to_ascii_lowercase())), "the token is the header itself, no Bearer");
        assert_eq!(view.user.as_deref(), Some("Alex Moreno"));
        assert_eq!(view.teams, vec!["Gridwall Racing", "Pit Crew Labs"]);
        assert_eq!(view.token.as_deref(), Some("pk_84120377_••••••••••••"));

        let file = tmp.path().join("config").join(FILE);
        assert!(fs::read_to_string(&file).unwrap().contains(TOKEN));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        }

        let secret = "SECRETPARTOFTHETOKEN";
        let backup = tmp.path().join("backup.json");
        core.backup_write(&backup, crate::core::BackupParts { settings: true, projects: true, board: true, activity: true, laps: true }).unwrap();
        let seen = [
            serde_json::to_string(&core.clickup_view()).unwrap(),
            serde_json::to_string(&core.snapshot()).unwrap(),
            fs::read_to_string(tmp.path().join("config").join("settings.json")).unwrap_or_default(),
            fs::read_to_string(&backup).unwrap(),
        ];
        for text in seen {
            assert!(!text.contains(secret), "the token leaked: {text}");
        }

        core.clickup_disconnect().unwrap();
        assert!(!file.exists());
        assert!(!core.clickup_view().connected);
    }

    /// While ClickUp is off nothing is asked of it, whatever is asked of Pitwall: no list, no task,
    /// no write of a card that moves. The cards keep their tasks.
    #[test]
    fn nothing_is_asked_while_it_is_off() {
        let tmp = tempfile::tempdir().unwrap();
        let core = core_in(tmp.path());
        let path = tmp.path().join("paddock").to_string_lossy().to_string();
        let (api, requests) = listener(vec![(200, "", r#"{"tasks":[],"last_page":true}"#)]);
        core.clickup_at(&api, TOKEN, 0);
        bind(&core, &path, true);
        let card = bound_card(&core, &path, "86c2fq1d7");

        core.clickup_set_on(false);
        assert_eq!(core.clickup_tasks(&path).unwrap_err().kind, "off");
        assert_eq!(core.clickup_task("https://app.clickup.com/t/86c2fr7wd").unwrap_err().kind, "off");
        assert_eq!(core.clickup_lists().unwrap_err().kind, "off");
        core.board_move(&card.id, "done", 0).unwrap();
        core.clickup_retry(&card.id);
        core.clickup_flush();
        assert!(requests.recv_timeout(QUIET).is_err(), "something was asked of ClickUp while it was off");
        assert!(core.board_state().iter().any(|held| held.id == card.id && held.clickup.as_ref().is_some_and(|task| task.id == "86c2fq1d7")));

        // On again: the same asks reach it.
        core.clickup_set_on(true);
        core.clickup_tasks(&path).unwrap();
        assert!(requests.recv_timeout(WAIT).is_ok());
    }

    /// A move writes its column's status, and nothing else of the card: only when the project's
    /// switch says so and the column names a status. "Değiştirme" (none) asks nothing.
    #[test]
    fn a_move_writes_the_status_only_where_it_is_asked_for() {
        let tmp = tempfile::tempdir().unwrap();
        let core = core_in(tmp.path());
        let path = tmp.path().join("paddock").to_string_lossy().to_string();
        let (api, requests) = listener(vec![(200, "", r#"{"id":"86c2fq1d7","status":{"status":"code review","type":"custom"}}"#)]);
        core.clickup_at(&api, TOKEN, 0);
        bind(&core, &path, true);
        let card = bound_card(&core, &path, "86c2fq1d7");

        // Into the agent's column, which names no status: nothing goes.
        core.board_move(&card.id, "claude", 0).unwrap();
        core.clickup_flush();
        assert!(requests.recv_timeout(QUIET).is_err(), "\"Değiştirme\" wrote a status");

        // Into review: its status goes, and only that.
        core.board_move(&card.id, "review", 0).unwrap();
        core.clickup_flush();
        let request = requests.recv_timeout(WAIT).expect("the status goes out");
        assert!(request.starts_with("PUT /task/86c2fq1d7 "), "{request}");
        let body = request.split_once("\r\n\r\n").unwrap().1;
        assert_eq!(serde_json::from_str::<Value>(body).unwrap(), json!({ "status": "code review" }));
        assert!(!request.contains("Rate-limit") && !request.contains("Secret note") && !request.contains("paddock"), "{request}");
        let held = core.board_state().into_iter().find(|held| held.id == card.id).unwrap().clickup.unwrap();
        assert_eq!(held.status, "code review");
        assert!(held.written_at.is_some() && held.failed.is_none());

        // The project's switch off: a move asks nothing.
        bind(&core, &path, false);
        core.board_move(&card.id, "done", 0).unwrap();
        core.clickup_flush();
        assert!(requests.recv_timeout(QUIET).is_err(), "the switch was off and a status was written");
    }

    /// A team bound to a list binds each of its projects that has none of its own: a card's move
    /// there writes the team's status. A project's own list wins over it, one that left the team
    /// writes nothing, and a team following a sprint moves on in the team, never into a project. A
    /// list named by anything but letters and digits binds no team.
    #[test]
    fn a_team_binds_its_projects_that_have_no_list_of_their_own() {
        let tmp = tempfile::tempdir().unwrap();
        let core = core_in(tmp.path());
        let paddock = tmp.path().join("paddock").to_string_lossy().to_string();
        let garage = tmp.path().join("garage").to_string_lossy().to_string();
        let (api, requests) = listener(vec![(200, "", r#"{"id":"86c2fq1d7","status":{"status":"code review","type":"custom"}}"#)]);
        core.clickup_at(&api, TOKEN, 0);
        let team = core.team_create("Race", vec![paddock.clone(), garage.clone()]).unwrap();
        let statuses = ColumnStatuses { queued: Some("to do".into()), review: Some("code review".into()), ..ColumnStatuses::default() };
        let bound = ProjectClickUp { list: "901".into(), name: "Sprint 47".into(), space: "Platform".into(), team: "9001".into(), team_name: "Gridwall".into(), sprint: Some("777".into()), statuses, ..ProjectClickUp::default() };
        core.team_clickup(&team.id, Some(bound));
        bind(&core, &garage, false);
        let card = bound_card(&core, &paddock, "86c2fq1d7");
        let own = bound_card(&core, &garage, "86c2fq1d8");

        core.board_move(&card.id, "review", 0).unwrap();
        core.clickup_flush();
        let request = requests.recv_timeout(WAIT).expect("the team's status goes out");
        assert!(request.starts_with("PUT /task/86c2fq1d7 "), "{request}");
        assert_eq!(serde_json::from_str::<Value>(request.split_once("\r\n\r\n").unwrap().1).unwrap(), json!({ "status": "code review" }));

        core.board_move(&own.id, "review", 0).unwrap();
        core.clickup_flush();
        assert!(requests.recv_timeout(QUIET).is_err(), "the team's list wrote over the project's own");

        // The team's sprint moves on: the latest list that has begun is the team's now, and the
        // project still has none of its own.
        let lists = r#"{"lists":[{"id":"901","name":"Sprint 47","start_date":"1000"},{"id":"902","name":"Sprint 48","start_date":"2000"},{"id":"903","name":"Sprint 49","start_date":"99999999999999"}],"tasks":[],"last_page":true}"#;
        let (sprints, asked) = listener(vec![(200, "", lists)]);
        core.clickup_at(&sprints, TOKEN, 0);
        core.clickup_tasks(&paddock).unwrap();
        let held = |core: &Arc<Core>| core.settings().teams.iter().find(|held| held.id == team.id).unwrap().clickup.clone();
        assert_eq!(held(&core).map(|bound| (bound.list, bound.name)), Some(("902".into(), "Sprint 48".into())));
        assert!(core.lock().settings.project(&paddock).clickup.is_none(), "the team's sprint was written into a project");
        let asked: Vec<String> = asked.try_iter().collect();
        assert!(asked.iter().any(|request| request.starts_with("GET /list/902/task?")), "{asked:?}");

        // Out of the team: bound to no list, its move asks nothing.
        core.clickup_at(&api, TOKEN, 0);
        core.team_projects(&team.id, vec![garage.clone()]);
        core.board_move(&card.id, "queued", 0).unwrap();
        core.clickup_flush();
        assert!(requests.recv_timeout(QUIET).is_err(), "a project out of the team wrote the team's status");
        assert_eq!(core.clickup_tasks(&paddock).unwrap_err().kind, "noList");

        core.team_clickup(&team.id, Some(ProjectClickUp { list: "../user".into(), team: "9001".into(), ..ProjectClickUp::default() }));
        assert!(held(&core).is_none(), "a list named by a path bound the team");
    }

    /// A task is one card's: the board's own check refuses a second card for it, however it comes
    /// (taken, added from the dialog, bound from an edit).
    #[test]
    fn a_task_is_taken_once() {
        let tmp = tempfile::tempdir().unwrap();
        let core = core_in(tmp.path());
        let path = tmp.path().join("paddock").to_string_lossy().to_string();
        let (api, requests) = listener(vec![(200, "", r#"{"id":"86c2fq1d7","name":"Rate-limit the lap feed","markdown_description":"60 a minute","status":{"status":"to do"},"list":{"id":"901","name":"Telemetry API"}}"#)]);
        core.clickup_at(&api, TOKEN, 0);
        bind(&core, &path, true);

        let taken = core.clickup_take(&path, &["86c2fq1d7".into()]).unwrap();
        assert_eq!(taken.len(), 1);
        assert_eq!(taken[0].title, "Rate-limit the lap feed");
        assert_eq!(taken[0].note, "60 a minute");
        assert_eq!(taken[0].column, Column::Queued);
        requests.recv_timeout(WAIT).unwrap();

        // Taken again: left out, without asking.
        assert!(core.clickup_take(&path, &["86c2fq1d7".into()]).unwrap().is_empty());
        assert_eq!(core.clickup_add(&path, "Again", "", &[], "86c2fq1d7").unwrap_err().kind, "onBoard");
        let other = core.board_add(&path, "Another card", "", &[]).unwrap();
        assert_eq!(core.clickup_link(&other.id, "86c2fq1d7").unwrap_err().kind, "onBoard");
        let bond = CardClickUp { id: "86c2fq1d7".into(), list: String::new(), list_name: String::new(), status: String::new(), written_at: None, failed: None };
        assert!(core.board_add_with(&path, "Third", "", &[], None, Some(bond)).is_err());
        assert_eq!(core.board_state().iter().filter(|card| card.clickup.is_some()).count(), 1);
        assert!(requests.recv_timeout(QUIET).is_err());
    }

    /// Of a pasted link only a task's id is taken, letters and digits: no path, query or escape
    /// reaches ClickUp's address.
    #[test]
    fn a_link_gives_its_task_id_and_nothing_else() {
        assert_eq!(task_of_link("https://app.clickup.com/t/86c2fr7wd").as_deref(), Some("86c2fr7wd"));
        assert_eq!(task_of_link("  https://app.clickup.com/t/86c2fr7wd/ ").as_deref(), Some("86c2fr7wd"));
        assert_eq!(task_of_link("https://app.clickup.com/t/86c2fr7wd?comment=9#x").as_deref(), Some("86c2fr7wd"));
        assert_eq!(task_of_link("app.clickup.com/t/86c2fr7wd").as_deref(), Some("86c2fr7wd"));
        for bad in [
            "https://app.clickup.com/t/86c2fr7wd/../../user",
            "https://app.clickup.com/t/..%2F..%2Fuser",
            "https://app.clickup.com/t/9001/DEV-123",
            "https://app.clickup.com/t/86c2 fr7wd",
            "https://app.clickup.com/t/",
            "https://evil.example/t/86c2fr7wd",
            "https://app.clickup.com.evil.example/t/86c2fr7wd",
            "http://app.clickup.com/t/86c2fr7wd",
            "https://app.clickup.com/t/86c2fr7wd&team_id=1",
            "86c2fr7wd",
        ] {
            assert_eq!(task_of_link(bad), None, "{bad}");
        }

        let tmp = tempfile::tempdir().unwrap();
        let core = core_in(tmp.path());
        let (api, requests) = listener(vec![(200, "", r#"{"id":"86c2fr7wd","name":"Sector heatmap","status":{"status":"to do"},"list":{"id":"901","name":"Telemetry API"}}"#)]);
        core.clickup_at(&api, TOKEN, 0);
        assert_eq!(core.clickup_task("https://app.clickup.com/t/a/../../user").unwrap_err().kind, "link");
        assert_eq!(core.clickup_task("../user").unwrap_err().kind, "link");
        assert!(requests.recv_timeout(QUIET).is_err());
        core.clickup_task("https://app.clickup.com/t/86c2fr7wd?x=../../user").unwrap();
        let request = requests.recv_timeout(WAIT).unwrap();
        assert!(request.starts_with("GET /task/86c2fr7wd?include_markdown_description=true "), "{request}");
    }

    /// A 429 holds every request back until ClickUp's `X-RateLimit-Reset`: nothing is asked
    /// meanwhile, whatever is asked of Pitwall; after it, requests go again.
    #[test]
    fn a_rate_limit_is_waited_out() {
        let tmp = tempfile::tempdir().unwrap();
        let core = core_in(tmp.path());
        let path = tmp.path().join("paddock").to_string_lossy().to_string();
        let reset = Box::leak(format!("x-ratelimit-reset: {}\r\n", now_ms() / 1000 + 120).into_boxed_str());
        let (api, requests) = listener(vec![(429, reset, r#"{"err":"Rate limit reached","ECODE":"APP_002"}"#), (200, "", r#"{"tasks":[],"last_page":true}"#)]);
        core.clickup_at(&api, TOKEN, 0);
        bind(&core, &path, true);
        let card = bound_card(&core, &path, "86c2fq1d7");

        let failure = core.clickup_tasks(&path).unwrap_err();
        assert_eq!(failure.kind, "limit");
        requests.recv_timeout(WAIT).unwrap();
        let until = core.clickup_until();
        assert!(until > now_ms() + 100_000 && until <= now_ms() + 121_000, "{until}");
        assert_eq!(failure.until, Some(until));

        // Held back: no list, no task, no write, no new token check.
        assert_eq!(core.clickup_tasks(&path).unwrap_err().kind, "limit");
        assert_eq!(core.clickup_task("86c2fr7wd").unwrap_err().kind, "limit");
        assert_eq!(core.clickup_connect(TOKEN).unwrap_err().kind, "limit");
        core.board_move(&card.id, "done", 0).unwrap();
        core.clickup_flush();
        assert!(requests.recv_timeout(QUIET).is_err(), "a request went before the reset");
        let failed = core.board_state().into_iter().find(|held| held.id == card.id).unwrap().clickup.unwrap().failed.unwrap();
        assert_eq!((failed.status.as_str(), failed.why.as_str()), ("complete", "limit"));

        // Past the reset: requests go again.
        core.clickup.state().until = now_ms() - 1;
        core.clickup_tasks(&path).unwrap();
        assert!(requests.recv_timeout(WAIT).is_ok());
    }

    /// "Bağlantıyı kes" while an answer is on its way: what that answer notes (a token turned down)
    /// never writes the token taken away back into `clickup.json`. File and memory agree, whichever
    /// comes first.
    #[test]
    fn a_late_answer_never_brings_a_token_back() {
        let tmp = tempfile::tempdir().unwrap();
        let core = core_in(tmp.path());
        let file = tmp.path().join("config").join(FILE);
        for round in 0..100 {
            core.clickup_at("http://127.0.0.1:9", TOKEN, 0);
            core.clickup_save(&core.clickup.state().stored.clone()).unwrap();
            let start = Arc::new(std::sync::Barrier::new(2));
            let heard = {
                let (core, start) = (Arc::clone(&core), Arc::clone(&start));
                thread::spawn(move || {
                    start.wait();
                    core.clickup_heard(TOKEN, &Err(Problem::Token));
                })
            };
            start.wait();
            core.clickup_disconnect().unwrap();
            heard.join().unwrap();
            assert!(!core.clickup_view().connected);
            assert!(!file.exists(), "round {round}: the token taken away was written back");
        }
    }

    /// A move waiting to be written belongs to the task the card was bound to when it moved: bound
    /// to another task meanwhile, the card writes nothing to the new one.
    #[test]
    fn a_waiting_write_never_reaches_a_task_bound_after_it() {
        let tmp = tempfile::tempdir().unwrap();
        let core = core_in(tmp.path());
        let path = tmp.path().join("paddock").to_string_lossy().to_string();
        let (api, requests) = listener(vec![(200, "", r#"{"id":"86c2fr7wd","status":{"status":"complete"}}"#)]);
        core.clickup_at(&api, TOKEN, 0);
        bind(&core, &path, true);
        let card = bound_card(&core, &path, "86c2fq1d7");

        core.board_move(&card.id, "done", 0).unwrap();
        core.clickup_unlink(&card.id);
        core.clickup.state().known.insert("86c2fr7wd".into(), Known { status: "to do".into(), list: "901".into(), list_name: "Telemetry API".into() });
        core.clickup_link(&card.id, "86c2fr7wd").unwrap();
        core.clickup_flush();
        assert!(requests.recv_timeout(QUIET).is_err(), "a move made under the first task was written to the second");
        let held = core.board_state().into_iter().find(|held| held.id == card.id).unwrap().clickup.unwrap();
        assert_eq!((held.id.as_str(), held.status.as_str()), ("86c2fr7wd", "to do"));
    }

    /// A backup brings a card back while the thread that writes holds one of its moves already
    /// (taken off the queue, or its request on its way): neither that move nor what came of it
    /// reaches the card that came back, which writes nothing by itself.
    #[test]
    fn a_card_a_backup_brings_back_takes_nothing_of_its_old_moves() {
        let tmp = tempfile::tempdir().unwrap();
        let core = core_in(tmp.path());
        let path = tmp.path().join("paddock").to_string_lossy().to_string();
        let (api, requests, go) = held_listener(r#"{"id":"86c2fq1d7","status":{"status":"complete"}}"#);
        core.clickup_at(&api, TOKEN, 0);
        bind(&core, &path, true);
        let card = bound_card(&core, &path, "86c2fq1d7");
        let board_only = BackupParts { settings: false, projects: false, board: true, activity: false, laps: false };
        let file = tmp.path().join("pitwall-backup.json");
        core.backup_write(&file, board_only).unwrap();
        let bond = || core.board_state().into_iter().find(|held| held.id == card.id).map(|held| (held.column, held.clickup.unwrap()));

        // Taken off the queue, its card brought back before the board is read for it.
        core.board_move(&card.id, "done", 0).unwrap();
        let write = core.clickup.queue().writes.pop_front().unwrap();
        core.backup_import(&file, board_only).unwrap();
        core.clickup_write(&write);
        assert!(requests.recv_timeout(QUIET).is_err(), "a move of the card a backup replaced was written");

        // Its request on its way, its card brought back before the answer is noted.
        core.board_move(&card.id, "done", 0).unwrap();
        let write = core.clickup.queue().writes.pop_front().unwrap();
        let writer = {
            let core = Arc::clone(&core);
            thread::spawn(move || core.clickup_write(&write))
        };
        assert!(requests.recv_timeout(WAIT).unwrap().contains(r#"{"status":"complete"}"#));
        core.backup_import(&file, board_only).unwrap();
        go.send(()).unwrap();
        writer.join().unwrap();
        let (column, held) = bond().unwrap();
        assert_eq!((column, held.status.as_str(), held.written_at, held.failed), (Column::Queued, "to do", None, None), "what came of an old move went onto the card a backup brought back");
    }

    /// The board tells of a move late (its lock let go, `clickup_moved` not called yet), and the
    /// card meanwhile came back from a backup and moved again: the late word of the old move,
    /// stamped before, takes nothing from the queue, and the new move's status is written.
    #[test]
    fn a_late_word_of_an_old_move_never_drops_a_newer_one() {
        let tmp = tempfile::tempdir().unwrap();
        let core = core_in(tmp.path());
        let path = tmp.path().join("paddock").to_string_lossy().to_string();
        let (api, requests) = listener(vec![(200, "", r#"{"id":"86c2fq1d7","status":{"status":"complete"}}"#)]);
        core.clickup_at(&api, TOKEN, 0);
        bind(&core, &path, true);
        let card = bound_card(&core, &path, "86c2fq1d7");
        let board_only = BackupParts { settings: false, projects: false, board: true, activity: false, laps: false };
        let file = tmp.path().join("pitwall-backup.json");
        core.backup_write(&file, board_only).unwrap();

        // The old move's word, as `board_told` took it off the board before it was late.
        let late = Write::moved(&card.id, "86c2fq1d7", core.board().clickup_stamp(&card.id));
        core.backup_import(&file, board_only).unwrap();
        core.board_move(&card.id, "done", 0).unwrap();
        core.clickup_moved(vec![late]);
        core.clickup_flush();

        assert!(requests.recv_timeout(WAIT).expect("the newer move was dropped").contains(r#"{"status":"complete"}"#));
        let held = core.board_state().into_iter().find(|held| held.id == card.id).unwrap().clickup.unwrap();
        assert_eq!((held.status.as_str(), held.failed), ("complete", None));
    }

    #[test]
    fn a_reset_is_read_in_seconds_or_ms_and_bounded() {
        let now = 1_800_000_000_000;
        assert_eq!(reset_at(Some("1800000030"), now), now + 30_000);
        assert_eq!(reset_at(Some("1800000030000"), now), now + 30_000);
        assert_eq!(reset_at(None, now), now + LIMIT_WAIT_MS);
        assert_eq!(reset_at(Some("1700000000"), now), now + LIMIT_WAIT_MS);
        assert_eq!(reset_at(Some("1900000000"), now), now + LIMIT_WAIT_MAX_MS);
    }

    /// A project following its folder's current sprint takes the latest list that has begun, and
    /// keeps it as its list. One unbound while the folder was asked stays unbound: a late answer
    /// never binds it again, so no card of it writes to ClickUp.
    #[test]
    fn a_late_sprint_never_binds_a_project_unbound_meanwhile() {
        let tmp = tempfile::tempdir().unwrap();
        let core = core_in(tmp.path());
        let path = tmp.path().join("paddock").to_string_lossy().to_string();
        let lists = r#"{"lists":[{"id":"901","name":"Sprint 47","start_date":"1000"},{"id":"902","name":"Sprint 48","start_date":"2000"},{"id":"903","name":"Sprint 49","start_date":"99999999999999"}],"tasks":[],"last_page":true}"#;
        let (api, requests, go) = held_listener(lists);
        core.clickup_at(&api, TOKEN, 0);
        let follow = |core: &Arc<Core>| {
            let bound = ProjectClickUp { list: "901".into(), name: "Sprint 47".into(), space: "Platform".into(), team: "9001".into(), team_name: "Gridwall".into(), sprint: Some("777".into()), ..ProjectClickUp::default() };
            core.set_project_settings(&path, ProjectSettings { clickup: Some(bound), ..Default::default() });
        };

        // Unbound while the folder's lists are on their way.
        follow(&core);
        let asking = {
            let core = core.clone();
            let path = path.clone();
            thread::spawn(move || core.clickup_tasks(&path))
        };
        let request = requests.recv_timeout(WAIT).expect("the folder is asked");
        assert!(request.starts_with("GET /folder/777/list?archived=false "), "{request}");
        core.set_project_settings(&path, ProjectSettings::default());
        go.send(()).unwrap();
        assert_eq!(asking.join().unwrap().unwrap_err().kind, "noList");
        assert!(core.lock().settings.project(&path).clickup.is_none(), "a late sprint bound the project again");

        // Left bound: the sprint that has begun last is its list now, and its tasks are asked for
        // with those added from another list.
        follow(&core);
        for _ in 0..4 {
            go.send(()).unwrap();
        }
        core.clickup_tasks(&path).unwrap();
        let bound = core.lock().settings.project(&path).clickup.unwrap();
        assert_eq!((bound.list.as_str(), bound.name.as_str(), bound.sprint.as_deref()), ("902", "Sprint 48", Some("777")));
        let asked: Vec<String> = requests.try_iter().collect();
        assert!(asked.iter().any(|request| request.starts_with("GET /list/902/task?") && request.contains("include_timl=true")), "{asked:?}");
    }
}
