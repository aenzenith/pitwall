//! The Fuel page's data: Claude's plan limits (`usage.rs`) and today's tokens with their API price
//! (`spend.rs`). Both are read off the main thread, sent to the main window, the popover and the
//! mini tower as `fuel` when they change, and a limit passing 90 % brings one notification per
//! window. The session's share left also goes beside the icon in the menu bar (`bar`), the week's
//! when the reading has no session. Each look
//! at the logs also goes to the core for the Today page (`DayFuel`), with the share of the
//! week's limit the day took: told from the week as read at the day's first reading and after a
//! refill, which the core writes into the day's file (`WeekMark`).
//!
//! Claude's limits are asked for only after a Claude of the account worked, or when the reading is
//! half an hour old (`UsageWatch::refresh_due`), and a chat's Claude tells them between requests with
//! its own answers (`Fuel::heard`), so the sidebar's share follows the work without more requests.
//!
//! Each Claude account (`accounts/`) has its limits read: the page, the menu bar, the alert and a
//! board card waiting for the refill follow the account in use; the week's share of the day is
//! the main account's (only its readings are written into the day's file), whole on a day another
//! account was at work too, but split between no projects then.
//!
//! Codex's part (while Codex is on): each Codex account's limits are the newest ones its own
//! rollouts carry (`codex_usage.rs`: no request, no token, no network), and today's tokens are
//! counted from the rollouts of every account (`codex_spend.rs`), handed to the core for the day's
//! file beside Claude's (counts only), with the share of its main account's week the day took, as
//! those same rollouts tell it. Its alert is its own; the menu bar, the sidebar and the
//! popover's fuel stay Claude's.
//!
//! Antigravity's part (while it is on): its limits are what `agy usage --json` says
//! (`antigravity_usage.rs`), asked of its CLI at Claude's pace: after an Antigravity session was at
//! work, or when the reading is half an hour old, as the window comes forward and as the page asks.
//! No tokens of it are counted. Its alert is its own; the menu bar and the popover show its fuel
//! while its boxes in Settings › Agents say so.
//!
//! The laps (`core/laps/`) hear of each agent's readings, every account's by its id, and of the
//! account in use: the week's share used and the refills still ahead (`Core::laps_fuel`), for a
//! job's fuel guard and for "Dolunca", each on the account the job runs with. Nothing more is
//! read or asked for them.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use crate::accounts::{self, AccountView};
use crate::agent::Agent;
use crate::antigravity_usage::{AgyUsage, Ask};
use crate::clock::{day_name, local_day};
use crate::codex_spend::CodexSpend;
use crate::codex_usage::{self, Reading, Readings, WeekRead};
use crate::core::laps::FuelReading;
use crate::core::{agent_key, week_share, AccountFuel, Core, DayFuel, WeekMark};
use crate::i18n::t;
use crate::registry::now_ms;
use crate::settings::Settings;
use crate::spend::{SessionSpend, Spend, SpendToday};
use crate::usage::{Heard, Source, Status, UsageState, UsageWatch, Window};
use crate::{AppState, MAIN, POPOVER};

/// How often today's logs are read again and the limits looked at; the limits are asked for only
/// when a Claude of the account worked since they were read (or the reading is half an hour old),
/// and no more often than Settings says (`Settings::fuel_every_ms`, `UsageWatch::refresh_due`).
const EVERY: Duration = Duration::from_secs(30);
/// The share of a limit that brings the notification.
const ALERT_AT: f64 = 90.0;
/// The limits that notify: the session, and the week across all models.
const ALERTED: [&str; 2] = ["five_hour", "seven_day"];
/// Claude's alert's identifier; another agent's is its own, with the agent's word after it
/// (`alert_id`).
const NOTIFICATION_ID: &str = "pitwall:fuel";
/// At or under this share left, a limit shows red: the page's `LOW_LEFT` (src/lib/fuel.ts).
const LOW_LEFT: f64 = 10.0;
/// A limit whose refill moves by more than this is a new window: a new week, a new session.
/// Less is the same one: the API's refill moment moves by a fraction of a second from one
/// reading to the next.
const HOUR_MS: i64 = 60 * 60 * 1000;

/// The identifier of `agent`'s alert, so that neither agent's banner replaces another's: a click on
/// it opens the Fuel page on that agent.
fn alert_id(agent: Agent) -> String {
    match agent.profile().told_by {
        Some(word) => format!("{NOTIFICATION_ID}:{word}"),
        None => NOTIFICATION_ID.to_string(),
    }
}

/// The agent whose alert has the identifier `id`.
pub fn alert_of(id: &str) -> Option<Agent> {
    Agent::ALL.into_iter().find(|agent| alert_id(*agent) == id)
}

/// What is known of an agent's fuel as it was last read (`AgentCore::fuel`): each account's limits,
/// by its id, as listed (none before the first look), and today's tokens.
#[derive(Default)]
pub struct Held {
    pub limits: Vec<(String, UsageState)>,
    pub today: Option<SpendToday>,
}

impl Held {
    /// The limits of `agent`'s account `id` (never another account's).
    fn of(&self, agent: Agent, id: &str) -> Option<UsageState> {
        self.limits.iter().find(|(known, _)| known == id).map(|(_, state)| state.clone()).or_else(|| agent.module().unread())
    }
}

/// What the page shows: the limits of the account in use, and every account's.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FuelView {
    pub limits: UsageState,
    pub today: Option<SpendToday>,
    /// The main account first, then the others as they were added.
    pub accounts: Vec<AccountView>,
    /// Codex's, while it is on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub codex: Option<AgentFuelView>,
    /// Antigravity's, while it is on.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub antigravity: Option<AgentFuelView>,
}

/// An agent's part of the page: its account in use's limits, today's tokens, its accounts.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AgentFuelView {
    pub limits: UsageState,
    pub today: Option<SpendToday>,
    pub accounts: Vec<AccountView>,
}

/// The session's fuel as the menu bar shows it, or the week's when the reading has no session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BarFuel {
    /// Percent left, 0–100.
    pub left: u8,
    /// It is the week's: the reading has no 5-hour session.
    pub week: bool,
    /// Little enough left to show red.
    pub low: bool,
    /// The limits couldn't be read this time: an older reading, shown dimmed.
    pub stale: bool,
}

pub struct Fuel {
    app: AppHandle,
    /// Each account's limits, by its id (`accounts::MAIN` for the main one), as listed.
    usage: Mutex<Vec<(String, UsageWatch)>>,
    spend: Mutex<Spend>,
    /// Today's numbers as of the last read, so asking for them never waits on a read.
    today: Mutex<Option<SpendToday>>,
    /// The same per session, for the Sessions page.
    sessions: Mutex<HashMap<String, SessionSpend>>,
    /// The reset of each limit the door has had, and whether the user was told of it, of each agent:
    /// one notification per window, by the account's id and the window's.
    alerted: HashMap<Agent, Mutex<Alerted>>,
    /// The week's limit through the day.
    week: Mutex<WeekDay>,
    /// Codex's part, read while it is on.
    codex: Mutex<CodexFuel>,
    /// One look at Codex's logs at a time (`read_codex`): `codex` is held only to take its readers
    /// out and put them back, never over a file read or a subprocess, so the page never waits.
    codex_reading: Mutex<()>,
    /// Antigravity's limits, asked of `agy` while it is on.
    antigravity: AgyUsage,
}

/// What is known of Codex's limits and tokens as of the last look.
#[derive(Default)]
struct CodexFuel {
    readings: Readings,
    /// Each account's limits, by its id, as listed: none before the first look.
    limits: Vec<(String, UsageState)>,
    spend: CodexSpend,
    today: Option<SpendToday>,
    sessions: HashMap<String, SessionSpend>,
    /// The main account's week as the rollouts not written today last had it, by the day it was
    /// looked for on (`YYYY-MM-DD`): once a day.
    week_before: Option<(String, Option<WeekRead>)>,
}

/// By the account's id and the window's: the window's refill as the alert met it, and whether
/// the user was told.
type Alerted = HashMap<(String, String), (Option<i64>, bool)>;

/// The week's limit through a day: where each stretch of it started, and the latest reading.
#[derive(Default)]
struct WeekDay {
    /// `YYYY-MM-DD`, local.
    date: String,
    marks: Vec<WeekMark>,
    /// The week's limit used, as last read, and when it refills.
    last: Option<f64>,
    resets: Option<i64>,
    /// Another account than the main one was in use or at work this day, as Pitwall saw it: the
    /// day's tokens are no longer the main account's alone, so the share of its week they took,
    /// which its limit tells all the same, isn't split by project.
    mixed: bool,
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Fuel {
    /// `claude_projects` is Claude Code's log folder. Nothing is read until `start`.
    pub fn new(app: &AppHandle, claude_projects: PathBuf) -> Self {
        Self {
            app: app.clone(),
            usage: Mutex::new(vec![(accounts::MAIN.to_string(), watch(app, accounts::MAIN, None, Source::account(None)))]),
            spend: Mutex::new(Spend::new(claude_projects)),
            today: Mutex::new(None),
            sessions: Mutex::new(HashMap::new()),
            alerted: Agent::ALL.map(|agent| (agent, Mutex::default())).into(),
            week: Mutex::new(WeekDay::default()),
            codex: Mutex::new(CodexFuel::default()),
            codex_reading: Mutex::new(()),
            antigravity: AgyUsage::default(),
        }
    }

    /// Today's tokens and cost per session, as of the last read: Claude's, and Codex's by its
    /// sessions' own ids.
    pub fn sessions(&self) -> HashMap<String, SessionSpend> {
        let mut sessions = lock(&self.sessions).clone();
        sessions.extend(lock(&self.codex).sessions.iter().map(|(id, spend)| (id.clone(), spend.clone())));
        sessions
    }

    /// The watch of each account `settings` lists: one is made for an account added (and read at
    /// once) and dropped for one removed.
    pub fn follow_accounts(&self, settings: &Settings) {
        let wanted: Vec<(String, Option<String>)> = std::iter::once((accounts::MAIN.to_string(), None)).chain(settings.accounts.others.iter().map(|account| (account.id.clone(), Some(account.dir.clone())))).collect();
        let made = {
            let mut usage = lock(&self.usage);
            let mut kept: Vec<(String, UsageWatch)> = Vec::new();
            let mut made = Vec::new();
            for (id, dir) in wanted {
                let source = Source::account(dir.as_deref());
                match usage.iter().position(|(known, watch)| *known == id && *watch.source() == source) {
                    Some(at) => kept.push(usage.remove(at)),
                    None => {
                        let new = watch(&self.app, &id, dir, source);
                        made.push(new.clone());
                        kept.push((id, new));
                    }
                }
            }
            *usage = kept;
            made
        };
        for watch in made {
            watch.refresh(false, settings.fuel_every_ms());
        }
    }

    /// The limits of the account `id` as last read; being read for one not watched yet (never
    /// another account's).
    fn state_of(&self, id: &str) -> UsageState {
        let watch = lock(&self.usage).iter().find(|(known, _)| known == id).map(|(_, watch)| watch.clone());
        watch.map(|watch| watch.state()).unwrap_or_else(UsageState::loading)
    }

    /// The limits of the account in use, as last read.
    fn limits(&self) -> UsageState {
        self.state_of(&accounts::in_use_id(&self.settings().accounts))
    }

    fn settings(&self) -> Settings {
        self.app.try_state::<AppState>().map(|state| state.core.settings()).unwrap_or_default()
    }

    /// What was last read of Claude's fuel, and of Codex's (`AgentCore::fuel`).
    pub fn claude(&self) -> Held {
        let watches: Vec<(String, UsageWatch)> = lock(&self.usage).iter().cloned().collect();
        Held { limits: watches.into_iter().map(|(id, watch)| (id, watch.state())).collect(), today: lock(&self.today).clone() }
    }

    pub fn codex(&self) -> Held {
        let codex = lock(&self.codex);
        Held { limits: codex.limits.clone(), today: codex.today.clone() }
    }

    /// Antigravity's limits as last read, its one account's (none before the first ask); no tokens.
    pub fn antigravity(&self) -> Held {
        Held { limits: self.antigravity.state().map(|state| vec![(accounts::MAIN.to_string(), state)]).unwrap_or_default(), today: None }
    }

    pub fn view(&self) -> FuelView {
        let Some(state) = self.app.try_state::<AppState>() else {
            return FuelView { limits: UsageState::loading(), today: None, accounts: Vec::new(), codex: None, antigravity: None };
        };
        let claude = self.part(&state.core, Agent::Claude);
        let codex = state.core.agent_on(Agent::Codex).then(|| self.part(&state.core, Agent::Codex));
        let antigravity = state.core.agent_on(Agent::Antigravity).then(|| self.part(&state.core, Agent::Antigravity));
        FuelView { limits: claude.limits, today: claude.today, accounts: claude.accounts, codex, antigravity }
    }

    /// `agent`'s part of the page: the main account first, then the others as they were added.
    fn part(&self, core: &Core, agent: Agent) -> AgentFuelView {
        let module = agent.module();
        let set = core.accounts_of(agent);
        let running = core.sessions_by_account(agent);
        let home = dirs::home_dir().unwrap_or_default();
        let in_use = accounts::in_use_id(&set);
        let held = module.fuel(self);
        let state_of = |id: &str| held.of(agent, id).unwrap_or_else(UsageState::loading);
        let count = |id: &str| running.get(id).copied().unwrap_or(0);

        let main = AccountView {
            id: accounts::MAIN.into(),
            name: set.main_name.clone(),
            main: true,
            dir: accounts::shown(&home, &core.agent_folder(agent).to_string_lossy()),
            shared: false,
            sync: false,
            in_use: in_use == accounts::MAIN,
            missing: false,
            limits: state_of(accounts::MAIN),
            running: count(accounts::MAIN),
            apart: false,
            hook: None,
        };
        let others = set.others.iter().map(|account| {
            let dir = std::path::Path::new(&account.dir);
            AccountView {
                id: account.id.clone(),
                name: Some(account.name.clone()),
                main: false,
                dir: accounts::shown(&home, &account.dir),
                shared: account.shared,
                sync: account.sync,
                in_use: in_use == account.id,
                missing: !dir.is_dir(),
                limits: state_of(&account.id),
                running: count(&account.id),
                apart: module.keeps_apart(&home, dir),
                hook: module.hook_in(core, dir),
            }
        });
        let accounts = std::iter::once(main).chain(others).collect();
        AgentFuelView { limits: state_of(&in_use), today: held.today.clone(), accounts }
    }

    /// `agent`'s account in use and its limits as last read; none when nothing is known of them.
    fn limits_in_use(&self, core: &Core, agent: Agent) -> Option<UsageState> {
        let in_use = accounts::in_use_id(&core.accounts_of(agent));
        agent.module().fuel(self).of(agent, &in_use)
    }

    /// `agent`'s fuel for the menu bar: the session's of its account in use, the week's when the
    /// reading has no session (as the page's big dial, `lead` in src/lib/fuel.ts); none while the
    /// agent is off or Settings hides it, before the first reading, and on a plan with neither.
    pub fn bar(&self, agent: Agent, settings: &Settings) -> Option<BarFuel> {
        let core = &self.app.try_state::<AppState>()?.core;
        if !agent.module().fuel_in_bar(settings) || !core.agent_on(agent) {
            return None;
        }
        bar_of(&self.limits_in_use(core, agent)?)
    }

    /// Whether Claude is on: while it is off, nothing of it is asked for or read (its limits, its
    /// Keychain item, its logs' tokens); what was read stays unshown.
    fn claude_on(&self) -> bool {
        self.app.try_state::<AppState>().is_some_and(|state| state.core.agent_on(Agent::Claude))
    }

    /// Each account's limits as last read, for the team radio's `fuel_status`: the main one's
    /// first, then those whose folder is there, by the radio's names for them. What is held here
    /// already, nothing asked for. None while the agent is off; a Codex account's reading none
    /// before its first look.
    fn last_read(&self, agent: Agent) -> Option<Vec<AccountFuel>> {
        let core = &self.app.try_state::<AppState>()?.core;
        if !core.agent_on(agent) {
            return None;
        }
        let set = core.accounts_of(agent);
        let in_use = accounts::in_use_id(&set);
        let held = agent.module().fuel(self);
        let state_of = |id: &str| held.of(agent, id);
        let main = AccountFuel { name: accounts::MAIN.into(), in_use: in_use == accounts::MAIN, state: state_of(accounts::MAIN) };
        let others = set.others.iter().filter(|account| std::path::Path::new(&account.dir).is_dir()).map(|account| AccountFuel {
            name: account.name.clone(),
            in_use: in_use == account.id,
            state: state_of(&account.id),
        });
        Some(std::iter::once(main).chain(others).collect())
    }

    /// Keeps both fresh for as long as the app runs.
    pub fn start(app: &AppHandle) {
        // The team radio's `fuel_status` is answered from what is held here (`last_read`).
        if let Some(state) = app.try_state::<AppState>() {
            let reader = app.clone();
            state.core.radio_fuel_from(Arc::new(move |agent| reader.try_state::<AppState>().and_then(|state| state.fuel.last_read(agent))));
        }
        let app = app.clone();
        thread::spawn(move || loop {
            if let Some(state) = app.try_state::<AppState>() {
                let settings = state.core.settings();
                if state.fuel.claude_on() {
                    state.fuel.follow_accounts(&settings);
                    state.fuel.refresh_due(settings.fuel_every_ms(), &state.core.claudes_worked(), None);
                    state.fuel.read_spend(&app);
                }
                state.fuel.read_codex(&app, false);
                let worked = state.core.antigravity_worked();
                state.fuel.read_antigravity(&app, Ask::Due { floor_ms: settings.fuel_every_ms(), worked });
                // A session that refilled meanwhile shows full in the menu bar too.
                crate::tray::refresh(&app, &state.core.snapshot());
            }
            thread::sleep(EVERY);
        });
    }

    /// From the page: on opening it and from its refresh button (`force`). `every_ms` is
    /// Settings' rest between two requests nobody asked for.
    pub fn refresh(&self, app: &AppHandle, force: bool, every_ms: i64) {
        let claude = self.claude_on();
        if claude {
            self.refresh_all(force, every_ms);
        }
        self.read_antigravity(app, Ask::Page { force, every_ms });
        let app = app.clone();
        thread::spawn(move || {
            if let Some(state) = app.try_state::<AppState>() {
                if claude {
                    state.fuel.read_spend(&app);
                }
                state.fuel.read_codex(&app, force);
            }
        });
    }

    /// Codex's accounts changed (one added, removed, renamed, switched to): read again, off the
    /// caller's thread, and every window hears of it.
    pub fn codex_changed(&self, app: &AppHandle) {
        let app = app.clone();
        thread::spawn(move || {
            if let Some(state) = app.try_state::<AppState>() {
                state.fuel.read_codex(&app, true);
                state.fuel.send(&app);
                // A board card given to Codex that waits for the refill follows the account in use.
                if let Some(at) = state.fuel.refill_of(Agent::Codex) {
                    state.core.board_refill(Agent::Codex, at);
                }
                // So do the laps.
                state.fuel.to_laps(&state.core, Agent::Codex);
            }
        });
    }

    /// Codex's limits and today's tokens, from the rollouts of each account's home: each one's
    /// newest limits, and every account's tokens of today. Nothing is read while Codex is off;
    /// turned off, what was held goes (its day's tokens written down first). `again`: whether an
    /// account is signed in is asked again now.
    fn read_codex(&self, app: &AppHandle, again: bool) {
        let Some(state) = app.try_state::<AppState>() else {
            return;
        };
        let core = &state.core;
        let _reading = lock(&self.codex_reading);
        let homes = core.codex_account_homes();
        if homes.is_empty() {
            let had = {
                let mut codex = lock(&self.codex);
                let had = !codex.limits.is_empty() || codex.today.is_some();
                *codex = CodexFuel::default();
                had
            };
            if had {
                core.day_off(Agent::Codex);
                self.send(app);
                crate::tray::refresh(app, &core.snapshot());
            }
            return;
        }

        let now = now_ms();
        let (midnight, _, _) = local_day(now);
        let listed: Vec<(String, PathBuf, Vec<PathBuf>)> = homes
            .into_iter()
            .map(|(id, home)| {
                let files = crate::codex::rollouts_used_since(&home, now.saturating_sub(codex_usage::SINCE_MS));
                (id, home, files)
            })
            .collect();
        // Another account at work today: the main one's share of its week isn't split by project,
        // for the rest of the day (`Core::day_fuel_of` keeps it).
        let undivided = listed.iter().any(|(id, _, files)| id != accounts::MAIN && files.iter().any(|file| modified_since(file, midnight)));
        let today_files: Vec<PathBuf> = listed.iter().flat_map(|(_, _, files)| files.iter().filter(|file| modified_since(file, midnight)).cloned()).collect();
        let in_use = accounts::in_use_id(&core.accounts_of(Agent::Codex));

        // Read with the readers taken out: the files and `security` never under the view's lock.
        let (mut readings, mut spend, week_before) = {
            let mut codex = lock(&self.codex);
            (std::mem::take(&mut codex.readings), std::mem::take(&mut codex.spend), codex.week_before.take())
        };
        let mut limits = Vec::new();
        for (id, home, files) in &listed {
            let reading: Option<Reading> = readings.read(home, files);
            let signed_in = reading.is_some() || readings.signed_in(home, again);
            limits.push((id.clone(), Reading::state(reading.as_ref(), signed_in)));
        }
        let homes: Vec<PathBuf> = listed.iter().map(|(_, home, _)| home.clone()).collect();
        readings.keep(&homes);
        spend.refresh(now, &today_files);
        let today = spend.today();
        let sessions = spend.by_session();
        let main = listed.iter().find(|(id, _, _)| id == accounts::MAIN);
        let week_before = week_before.filter(|(date, _)| *date == today.date).unwrap_or_else(|| {
            (today.date.clone(), main.and_then(|(_, home, files)| codex_usage::week_before(home, files, midnight)))
        });
        let week = main.and_then(|(_, home, _)| spend.week(home, week_before.1));

        let (changed, refill, today, sessions) = {
            let mut codex = lock(&self.codex);
            (codex.readings, codex.spend, codex.week_before) = (readings, spend, Some(week_before));

            let lead_of = |limits: &[(String, UsageState)]| limits.iter().find(|(id, _)| *id == in_use).and_then(|(_, state)| Agent::Codex.module().refill(state));
            let before = lead_of(&codex.limits);
            let changed = codex.limits != limits || codex.today.as_ref() != Some(&today);
            let refill = lead_of(&limits).filter(|at| Some(*at) != before);
            codex.limits = limits;
            codex.today = Some(today.clone());
            codex.sessions = sessions.clone();
            (changed, refill, today, sessions)
        };

        core.day_fuel_of(Agent::Codex, DayFuel { date: today.date.clone(), tokens: today.tokens.total, week: week.map(|(share, _)| share), estimated: false, used: week.map(|(_, used)| used), undivided, sessions });
        if changed {
            self.send(app);
            crate::tray::refresh(app, &core.snapshot());
            // A board card given to Codex that waits for its refill follows what was just read.
            if let Some(at) = refill {
                core.board_refill(Agent::Codex, at);
            }
            // And the laps: their fuel guard and "Dolunca".
            self.to_laps(core, Agent::Codex);
            self.alert(core, Agent::Codex, &in_use);
        }
    }

    /// Each account's limits (only `only`'s, when named) read again where there is something new
    /// to read: a Claude of it at work since the last reading (`worked`, by the account's id), or
    /// that reading is old (`UsageWatch::refresh_due`).
    fn refresh_due(&self, floor_ms: i64, worked: &HashMap<String, i64>, only: Option<&str>) {
        let watches: Vec<(String, UsageWatch)> = lock(&self.usage).iter().filter(|(id, _)| only.is_none_or(|only| only == id)).cloned().collect();
        for (id, watch) in watches {
            watch.refresh_due(floor_ms, worked.get(&id).copied());
        }
    }

    /// Pitwall's window or the popover came forward: the account in use's limits are read again
    /// when a Claude of it worked since they were read, a minute after the last request at the
    /// soonest, as the Fuel page's opening reads them; off the caller's thread.
    pub fn looked(&self, app: &AppHandle) {
        let claude = self.claude_on();
        let app = app.clone();
        thread::spawn(move || {
            if let Some(state) = app.try_state::<AppState>() {
                let settings = state.core.settings();
                let floor = settings.fuel_every_ms().min(crate::usage::FORCED_FLOOR_MS);
                if claude {
                    state.fuel.refresh_due(floor, &state.core.claudes_worked(), Some(&accounts::in_use_id(&settings.accounts)));
                }
                // Antigravity's the same way, as `agy` tells them.
                state.fuel.read_antigravity(&app, Ask::Due { floor_ms: floor, worked: state.core.antigravity_worked() });
            }
        });
    }

    /// Antigravity's limits asked of `agy` as `how` allows (`AgyUsage::begin`), on a thread of
    /// their own; every window hears of the answer. Nothing is asked while it is off; turned off,
    /// what was held goes.
    fn read_antigravity(&self, app: &AppHandle, how: Ask) {
        let Some(state) = app.try_state::<AppState>() else {
            return;
        };
        if !state.core.agent_on(Agent::Antigravity) {
            if self.antigravity.clear() {
                self.send(app);
                crate::tray::refresh(app, &state.core.snapshot());
            }
            return;
        }
        let now = now_ms() as i64;
        let before = self.antigravity.state().and_then(|state| Agent::Antigravity.module().refill(&state));
        let Some(epoch) = self.antigravity.begin(now, how) else {
            return;
        };
        self.send(app);
        let handle = app.clone();
        let spawned = thread::Builder::new().name("agy-usage".into()).spawn(move || {
            let Some(state) = handle.try_state::<AppState>() else {
                return;
            };
            let said = state.core.antigravity_usage();
            if state.fuel.antigravity.finish(epoch, now_ms() as i64, said) {
                state.fuel.antigravity_read(&handle, before);
            }
        });
        if spawned.is_err() {
            self.antigravity.finish(epoch, now, Err(crate::antigravity_usage::Problem::Failed("agy")));
            self.send(app);
        }
    }

    /// Antigravity's limits were just read (`before`: the refill its last reading had): every
    /// window, the menu bar, a board card waiting for its refill, the laps and its alert follow.
    fn antigravity_read(&self, app: &AppHandle, before: Option<u64>) {
        self.send(app);
        let Some(state) = app.try_state::<AppState>() else {
            return;
        };
        let core = &state.core;
        crate::tray::refresh(app, &core.snapshot());
        let limits = self.antigravity.state().filter(|limits| limits.status == Status::Ready);
        if let Some(at) = limits.and_then(|limits| Agent::Antigravity.module().refill(&limits)).filter(|at| Some(*at) != before) {
            core.board_refill(Agent::Antigravity, at);
        }
        self.to_laps(core, Agent::Antigravity);
        self.alert(core, Agent::Antigravity, accounts::MAIN);
    }

    /// What a chat's Claude said of the account `id`'s limits with one of its own answers
    /// (`core/chat.rs`): it goes into that account's reading, no request made.
    pub fn heard(&self, id: &str, heard: &Heard) {
        let watch = lock(&self.usage).iter().find(|(known, _)| known == id).map(|(_, watch)| watch.clone());
        if let Some(watch) = watch.filter(|_| self.claude_on()) {
            watch.hear(heard);
        }
    }

    /// Every account's limits, each as its own watch allows (`UsageWatch::refresh`).
    fn refresh_all(&self, force: bool, every_ms: i64) {
        let watches: Vec<UsageWatch> = lock(&self.usage).iter().map(|(_, watch)| watch.clone()).collect();
        for watch in watches {
            watch.refresh(force, every_ms);
        }
    }

    /// The accounts changed (one added, removed, renamed, switched to): the watches follow and
    /// every window hears of it; what follows the account in use (the menu bar) follows too.
    pub fn accounts_changed(&self, app: &AppHandle) {
        if let Some(state) = app.try_state::<AppState>().filter(|_| self.claude_on()) {
            self.follow_accounts(&state.core.settings());
            crate::tray::refresh(app, &state.core.snapshot());
            if let Some(at) = self.refill_read() {
                state.core.board_refill(Agent::Claude, at);
            }
            self.to_laps(&state.core, Agent::Claude);
        }
        self.send(app);
    }

    /// Reads today's new log lines; tells the page when the totals moved, and hands the day's
    /// tokens to the core for the Today page.
    fn read_spend(&self, app: &AppHandle) {
        let state = app.try_state::<AppState>();
        let (today, sessions, since) = {
            let mut spend = lock(&self.spend);
            spend.refresh();
            let today = spend.today();
            let first = state.as_ref().and_then(|state| self.week_of(&state.core, &today.date).marks.first().map(|mark| mark.t));
            let since = first.map(|at| spend.since(at));
            (today, spend.by_session(), since)
        };
        if let Some(state) = &state {
            state.core.day_fuel(self.day_fuel(&state.core, &today, &sessions, since));
        }
        *lock(&self.sessions) = sessions;

        let changed = {
            let mut cached = lock(&self.today);
            let changed = cached.as_ref() != Some(&today);
            *cached = Some(today);
            changed
        };

        if changed {
            self.send(app);
        }
    }

    /// The account `id`'s limits changed: every window hears of it. The main account's week goes
    /// into the day's file; the account in use's moves the menu bar, the board's refill and the
    /// alert.
    fn limits_changed(&self, app: &AppHandle, id: &str) {
        self.send(app);
        let Some(state) = app.try_state::<AppState>() else {
            return;
        };
        if id == accounts::MAIN {
            self.note_week(&state.core);
        }
        // The laps hear of every account's: their fuel guard and "Dolunca" follow a job's own.
        self.to_laps(&state.core, Agent::Claude);
        if accounts::in_use_id(&state.core.accounts_of(Agent::Claude)) != id {
            return;
        }
        crate::tray::refresh(app, &state.core.snapshot());
        // A board card that waits for the session's refill follows what was just read.
        if let Some(at) = self.refill_read() {
            state.core.board_refill(Agent::Claude, at);
        }
        self.alert(&state.core, Agent::Claude, id);
    }

    /// When the 5-hour session refills, as a reading that has just come says; none while the
    /// last request failed (what is kept then is an older reading), the session hasn't started,
    /// or the moment it names is already past (as `refill_of`: that is no refill to wait for).
    fn refill_read(&self) -> Option<u64> {
        let limits = self.limits();
        if limits.status != Status::Ready {
            return None;
        }
        Agent::Claude.module().refill(&limits)
    }

    /// When `agent`'s account in use refills (`AgentCore::refill`), as far as the last good reading
    /// knows a moment still ahead: what a board card can be told to wait for
    /// (`commands::board_schedule`). None while nothing is read of it.
    pub fn refill_of(&self, agent: Agent) -> Option<u64> {
        let core = &self.app.try_state::<AppState>()?.core;
        agent.module().refill(&self.limits_in_use(core, agent)?)
    }

    /// When a session cut at `cut` on `agent`'s `account` can go on: the last refill still ahead of
    /// the windows that ran out; now, once a reading newer than the cut has none run out; else the
    /// refill a card waits for.
    pub fn refill_after(&self, agent: Agent, account: &str, cut: u64) -> Option<u64> {
        refill_after_cut(&agent.module().fuel(self).of(agent, account)?, cut, now_ms()).or_else(|| self.refill_of(agent))
    }

    /// The week's limit through `date`: from the day's file the first time the day is met.
    fn week_of(&self, core: &Core, date: &str) -> std::sync::MutexGuard<'_, WeekDay> {
        let mut week = lock(&self.week);
        if week.date != date {
            let (marks, last) = core.week_marks(date);
            let resets = marks.last().and_then(|mark| mark.resets);
            *week = WeekDay { date: date.to_string(), marks, last, resets, mixed: core.week_undivided(Agent::Claude, date) };
        }
        week
    }

    /// A good reading of the week's limit. The day's first, and the first after the week
    /// refilled, start a stretch of the day, written into its file.
    fn note_week(&self, core: &Core) {
        let limits = self.state_of(accounts::MAIN);
        if limits.status != Status::Ready {
            return;
        }
        let Some(window) = limits.usage.and_then(|usage| usage.windows.into_iter().find(|window| window.id == "seven_day")) else {
            return;
        };

        let now = now_ms();
        let mut week = self.week_of(core, &day_name(now));
        // A week that ran out unused may come back unstarted, with no refill time.
        let refilled = match (week.resets, window.resets_at) {
            (Some(at), Some(next)) => next > at + HOUR_MS,
            (Some(at), None) => now as i64 >= at,
            (None, _) => false,
        };
        let mark = if week.marks.is_empty() {
            Some(WeekMark { t: now, used: window.used, before: None, resets: window.resets_at })
        } else if refilled {
            let before = week.last.or(week.marks.last().map(|mark| mark.used));
            Some(WeekMark { t: now, used: window.used, before, resets: window.resets_at })
        } else {
            None
        };

        if let Some(mark) = mark {
            core.record_week(&mark);
            week.marks.push(mark);
        }
        week.last = Some(window.used);
        week.resets = window.resets_at;
    }

    /// The day's tokens and the share of the week's limit the day took, as the main account's
    /// readings have it from the day's marks on (`week_share`). `since`: the tokens and cost from
    /// the first mark on.
    fn day_fuel(&self, core: &Core, today: &SpendToday, sessions: &HashMap<String, SessionSpend>, since: Option<(u64, f64)>) -> DayFuel {
        let others = core.accounts_of(Agent::Claude).in_use.is_some() || core.sessions_by_account(Agent::Claude).iter().any(|(id, count)| id != accounts::MAIN && *count > 0);
        let mut week = self.week_of(core, &today.date);
        week.mixed |= others;
        let (share, estimated) = match (week.last, since) {
            (Some(last), Some((tokens_after, cost_after))) => {
                // By cost, or by tokens when no model used has a price.
                let (all, after) = if today.cost_usd > 0.0 { (today.cost_usd, cost_after) } else { (today.tokens.total as f64, tokens_after as f64) };
                week_share(&week.marks, last, all, after, week.mixed)
            }
            _ => (None, false),
        };
        DayFuel { date: today.date.clone(), tokens: today.tokens.total, week: share, estimated, used: week.last, undivided: week.mixed, sessions: sessions.clone() }
    }

    /// To the Fuel page, the popover's dials and the mini tower's share.
    fn send(&self, app: &AppHandle) {
        let view = self.view();
        let _ = app.emit_to(POPOVER, "fuel", view.clone());
        let _ = app.emit_to(crate::tower::LABEL, "fuel", view.clone());
        let _ = app.emit_to(MAIN, "fuel", view);
    }

    /// Once when the session or the week of `agent`'s account `id` passes 90 %, as far as its reading
    /// can be trusted on it (`AgentCore::alerts`): handed to the core (`core/signals.rs`), which shows
    /// the notification unless Settings turned it off, or it is quiet.
    fn alert(&self, core: &Core, agent: Agent, id: &str) {
        let Some(limits) = agent.module().fuel(self).of(agent, id) else {
            return;
        };
        // With more than one account, the notification says whose limit it is.
        let set = core.accounts_of(agent);
        let account = (!set.others.is_empty()).then(|| accounts::name_of(&set, Some(id)));
        let Some(usage) = &limits.usage else {
            return;
        };

        let now = now_ms() as i64;
        for window in usage.windows.iter().filter(|window| ALERTED.contains(&window.id.as_str())) {
            if window.used < ALERT_AT || !agent.module().alerts(&limits, window, now) {
                continue;
            }
            // Held until the door has answered: one notification per window, whoever asks.
            let mut alerted = lock(&self.alerted[&agent]);
            let key = (id.to_string(), window.id.clone());
            let before = told_before(&alerted, &key, window);
            if before == Some(true) {
                continue;
            }

            let used = window.used.round().min(100.0) as u32;
            let title = t!(&agent_key(agent, if window.id == "five_hour" { "fuel.alert.session" } else { "fuel.alert.week" }), used = used);
            // A week refills days from now: its hour alone would be read as today's.
            let day = window.resets_at.filter(|_| window.id != "five_hour").and_then(|at| crate::clock::weekday_after(at, now)).map(|day| t!(&format!("fuel.alert.day.{day}")));
            let body = match (window.resets_at, &account) {
                (Some(at), account) => {
                    let time = crate::clock::clock(at);
                    match (day, account) {
                        (Some(day), Some(account)) => t!("fuel.alert.refillsDayOf", account = account, day = day, time = time),
                        (Some(day), None) => t!("fuel.alert.refillsDay", day = day, time = time),
                        (None, Some(account)) => t!("fuel.alert.refillsOf", account = account, time = time),
                        (None, None) => t!("fuel.alert.refills", time = time),
                    }
                }
                (None, Some(account)) => account.clone(),
                (None, None) => String::new(),
            };
            // With the alert off the door has it all the same, once, for the phone: its
            // notification is owed until the alert is switched on.
            let told = core.fuel_high(agent, &alert_id(agent), title, body, before.is_some());
            alerted.insert(key, (window.resets_at, told));
        }
    }

    /// Every account's reading of `agent` as last read, by its id, and the account in use, for the
    /// laps (`Core::laps_fuel`): their fuel guard and "Dolunca" follow a job's own account. Nothing
    /// before the first look.
    fn to_laps(&self, core: &Core, agent: Agent) {
        let readings: Vec<(String, Option<FuelReading>)> = agent.module().fuel(self).limits.iter().map(|(id, state)| (id.clone(), laps_reading(agent, state))).collect();
        if !readings.is_empty() {
            core.laps_fuel(agent, &accounts::in_use_id(&core.accounts_of(agent)), readings);
        }
    }
}

/// A reading's fuel as the menu bar shows it (`Fuel::bar`): its session's share left, else its
/// week's. A reading the door couldn't renew is stale; Codex's, its own last words, never is.
fn bar_of(limits: &UsageState) -> Option<BarFuel> {
    let windows = &limits.usage.as_ref()?.windows;
    let lead = windows.iter().find(|window| window.id == "five_hour").or_else(|| windows.iter().find(|window| window.id == "seven_day"))?;
    // A window whose reset has passed has refilled, as the page shows it (`current`).
    let refilled = lead.resets_at.is_some_and(|at| at <= now_ms() as i64);
    let left = if refilled { 100.0 } else { (100.0 - lead.used).clamp(0.0, 100.0) };
    let stale = !matches!(limits.status, Status::Ready | Status::Loading);
    Some(BarFuel { left: left.round() as u8, week: lead.id == "seven_day", low: left <= LOW_LEFT, stale })
}

/// When `state`'s lead window refills, while that is ahead: the first of `windows` (its ids) it has.
pub fn refill_in(state: &UsageState, windows: &[&str]) -> Option<u64> {
    let held = &state.usage.as_ref()?.windows;
    let lead = windows.iter().find_map(|id| held.iter().find(|window| window.id == *id))?;
    u64::try_from(lead.resets_at?).ok().filter(|at| *at > now_ms())
}

/// `Fuel::refill_after` of one reading.
pub(crate) fn refill_after_cut(state: &UsageState, cut: u64, now: u64) -> Option<u64> {
    let windows = &state.usage.as_ref()?.windows;
    let ahead = |window: &Window| window.resets_at.and_then(|at| u64::try_from(at).ok()).filter(|at| *at > now);
    let out = windows.iter().filter(|window| matches!(window.id.as_str(), "five_hour" | "seven_day") && window.used >= 99.5);
    let last = out.clone().filter_map(ahead).max();
    let read = state.fetched_at.and_then(|at| u64::try_from(at).ok()).unwrap_or(0);
    let over = if out.clone().count() > 0 { out.clone().all(|window| window.resets_at.is_some()) } else { read > cut };
    last.or_else(|| over.then_some(now))
}

/// What the laps take of a reading (`Core::laps_fuel`): the week's share used as the page shows
/// it and its refill (a week whose refill has passed is full again; none on a plan without one), and the
/// refills still ahead, the 5-hour session's first, then the week's. Antigravity's one refill is
/// its session's, else its week's (`Agent::refill`), so a job set to its refill runs once for it.
/// None before a reading.
fn laps_reading(agent: Agent, state: &UsageState) -> Option<FuelReading> {
    let usage = state.usage.as_ref()?;
    let now = now_ms();
    let window = |id: &str| usage.windows.iter().find(|window| window.id == id);
    let ahead = |window: &Window| window.resets_at.and_then(|at| u64::try_from(at).ok()).filter(|at| *at > now);
    let week = window("seven_day").map(|week| match week.resets_at.and_then(|at| u64::try_from(at).ok()) {
        Some(at) if at <= now => (0.0, None),
        at => (week.used.clamp(0.0, 100.0), at),
    });
    let refills = match agent {
        Agent::Antigravity => agent.module().refill(state).into_iter().collect(),
        _ => ["five_hour", "seven_day"].into_iter().filter_map(|id| window(id).and_then(ahead)).collect(),
    };
    Some((week, refills))
}

/// Whether `path` was written at or after `since` (ms).
fn modified_since(path: &std::path::Path, since: u64) -> bool {
    let modified = path.symlink_metadata().and_then(|meta| meta.modified()).ok();
    modified.and_then(|at| at.duration_since(std::time::UNIX_EPOCH).ok()).is_some_and(|at| at.as_millis() as u64 >= since)
}

/// Whether the user was told of `window` passing 90 %: none for a window not met yet. One window
/// is one refill moment, give or take what the API's moment moves between readings (`HOUR_MS`).
fn told_before(alerted: &Alerted, key: &(String, String), window: &Window) -> Option<bool> {
    let same = |reset: Option<i64>| match (reset, window.resets_at) {
        (Some(at), Some(next)) => (next - at).abs() <= HOUR_MS,
        (at, next) => at == next,
    };
    alerted.get(key).filter(|(reset, _)| same(*reset)).map(|(_, told)| *told)
}

/// A watch of the account `id`'s limits (its folder `dir`; none: the main one), which tells `Fuel`
/// when they change and has Claude Code renew the account's token when it lapsed
/// (`Core::renew_claude_token`).
fn watch(app: &AppHandle, id: &str, dir: Option<String>, source: Source) -> UsageWatch {
    let (asker, account) = (app.clone(), id.to_string());
    let renew = move || asker.try_state::<AppState>().is_some_and(|state| state.core.renew_claude_token(&account, dir.as_deref()));
    let (handle, id) = (app.clone(), id.to_string());
    UsageWatch::new(source, renew, move || {
        if let Some(state) = handle.try_state::<AppState>() {
            state.fuel.limits_changed(&handle, &id);
        }
    })
}
