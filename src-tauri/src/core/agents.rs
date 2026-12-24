//! Which coding agents are on (`agent.rs`): as Settings › Agents says, else Claude, and another
//! agent once its home folder is found. Looking for that folder is the only thing done for an
//! agent that is off; nothing of it is read, watched or counted (`agent_on`).
//!
//! And what the core asks of each of them (`AgentCore`): every agent answers in a file of its own
//! beside this one (`agents/claude.rs`, `agents/codex.rs`), reached through `Agent::module`.

use super::radio::register::Listed;
use super::board::Carry;
use super::chat::{ChatAgent, NoChat};
use super::history::PastSession;
use super::rest::Weighed;
use super::reveal::Liveness;
use super::send::SendSkip;
use super::sessions::{Looked, Running};
use super::terminal::HeldWait;
use super::*;
use crate::agent::{AgentInfo, Caps};
use crate::claude::LimitCut;
use crate::codex::HookWord;
use crate::fuel::{Fuel, Held};
use crate::process::ProcessInfo;
use crate::usage::{Status, UsageState, Window};

mod claude;
mod codex;
mod antigravity;

/// What the core asks of an agent: where its sessions stand, where they are written down, how one is
/// opened again. What an agent leaves out can't be told of it, so one Pitwall only starts answers
/// nothing here. Two agents may look alike in one of these and not be: each keeps its own rule, never
/// another's with an exception. What one agent alone does (Codex's sessions found by their rollouts,
/// tied back to their tabs, telling of themselves) is not asked here: it stays in that agent's own
/// files.
pub trait AgentCore: Sync {
    /// Its main account's folder; none when Pitwall keeps no place for it.
    fn folder(&self, _cfg: &CoreConfig) -> Option<PathBuf> {
        None
    }

    /// Whether it is on this Mac, by one look at that folder, nothing inside it.
    fn found(&self, cfg: &CoreConfig) -> bool {
        self.folder(cfg).is_some_and(|folder| folder.is_dir())
    }

    /// Its sessions whose process runs, by session id, as last read (`Core::running_of`). None
    /// while it is off, or when nothing could be read.
    fn running(&self, _core: &Core) -> Option<HashMap<String, Running>> {
        None
    }

    /// `running`, its own files read again where it has some (`Core::running_now`).
    fn running_now(&self, core: &Core) -> Option<HashMap<String, Running>> {
        self.running(core)
    }

    /// `running` as it is at this moment, whatever was last read (`Core::running_afresh`).
    fn running_afresh(&self, core: &Core) -> Option<HashMap<String, Running>> {
        self.running_now(core)
    }

    /// Whether `session` runs.
    fn liveness(&self, _core: &Core, _session: &str) -> Liveness {
        Liveness::Unknown
    }

    /// The file `session` is written down in; none when there is none.
    fn log(&self, _core: &Core, _session: &str) -> Option<PathBuf> {
        None
    }

    /// What the agent last said in the session written down in `log`.
    fn said(&self, _log: &Path) -> Option<String> {
        None
    }

    /// What the user last asked in the session written down in `log`.
    fn asked(&self, _log: &Path) -> Option<String> {
        None
    }

    /// Whether the session written down in `log` stands where its usage limit cut a turn.
    fn limit_cut(&self, _log: &Path) -> Option<LimitCut> {
        None
    }

    /// Those of its sessions (`running`) that are at work.
    fn at_work(&self, _core: &Core, _running: &HashMap<String, Running>) -> HashSet<String> {
        HashSet::new()
    }

    /// Whether `session`, which a record put by, is opened again after a start (`launch_of`).
    fn comes_back(&self, _core: &Core, _session: &str) -> bool {
        false
    }

    /// Whether a tab's session of it may rest, by its own word of where the session stands; what
    /// holds for every agent was looked at before (`rest::may_rest`).
    fn may_rest(&self, _weighed: &Weighed) -> bool {
        false
    }

    /// Whether `process` is the agent's own, not another one in its tab.
    fn is_own(&self, _process: &ProcessInfo) -> bool {
        false
    }

    /// The `status` a session that rests stands with (`Core::stand_in`), where its own running ones
    /// have one.
    fn idle_status(&self) -> Option<&'static str> {
        None
    }

    /// Asked to end, it leaves its terminal's modes on, which are then put off for it.
    fn leaves_modes_on(&self) -> bool {
        true
    }

    /// `run`, started again after its rest, can be given what was typed meanwhile.
    fn is_up(&self, _run: &Running) -> bool {
        true
    }

    /// What a chat of it asks (`core/chat/agents.rs`).
    fn chat(&self) -> &'static dyn ChatAgent {
        &NoChat
    }

    /// Its accounts' limits and today's tokens, as last read (`fuel.rs`).
    fn fuel(&self, _fuel: &Fuel) -> Held {
        Held::default()
    }

    /// What is said of an account's limits before they were first read; none: nothing is.
    fn unread(&self) -> Option<UsageState> {
        None
    }

    /// The refill a card or a job can wait for, as `state` has it; none when it isn't ahead.
    fn refill(&self, _state: &UsageState) -> Option<u64> {
        None
    }

    /// Whether `state` can be trusted on `window` at `now` (ms) for the alert (`Fuel::alert`).
    fn alerts(&self, _state: &UsageState, _window: &Window, _now: i64) -> bool {
        false
    }

    /// The listed project a session's tokens go to when the day's file doesn't know the session:
    /// told from `folder`, where the agent's logs say it was (`SessionSpend::folder`).
    fn project_of(&self, _folder: &str, _listed: &[String]) -> Option<String> {
        None
    }

    /// Its mark in the menu bar beside its fuel: a shape alone, filled with the bar's ink.
    #[cfg(target_os = "macos")]
    fn mark(&self) -> Option<&'static [u8]> {
        None
    }

    /// Whether `dir` is another account's folder than the main one's (`main`), and there: what
    /// Pitwall puts into every account goes there too.
    fn is_other(&self, _main: &Path, dir: &Path) -> bool {
        dir.is_dir()
    }

    /// Whether another account's folder `dir` keeps its sessions apart from the main account's, for
    /// the Fuel page; `home` is the user's.
    fn keeps_apart(&self, _home: &Path, _dir: &Path) -> bool {
        false
    }

    /// Pitwall's hook in another account's folder `dir`, for the Fuel page, where each account has
    /// one of its own to trust.
    fn hook_in(&self, _core: &Core, _dir: &Path) -> Option<HookState> {
        None
    }

    /// Nothing but its hook tells where a session of it stands: without it, a card given to it can't
    /// be followed.
    fn told_by_hook_alone(&self) -> bool {
        false
    }

    /// Its hook goes in and out through its own command line, which may take a while, rather than
    /// by a file of its settings.
    fn hook_by_cli(&self) -> bool {
        false
    }

    /// Takes Pitwall's hook out of the account whose folder is `dir`, the main one's (`main`) with
    /// what only it has (its script): an uninstall (`uninstall.rs`).
    fn take_hook(&self, _dir: &Path, _registry: &Path, _main: bool) {}

    /// Pitwall put among its MCP servers through its own CLI, for the account whose folder is `dir`
    /// (none: the main one).
    fn radio_put(&self, _dir: Option<&Path>) -> Result<(), String> {
        Ok(())
    }

    /// Pitwall taken out of them; not being there is as good.
    fn radio_take(&self, _dir: Option<&Path>) -> Result<(), String> {
        Ok(())
    }

    /// What its main account has under Pitwall's name, as its CLI says.
    fn radio_listed(&self) -> Listed {
        Listed::Unknown
    }

    /// The folders of its accounts changed (one added, removed).
    fn accounts_moved(&self, _core: &Core) {}

    /// Why a session can't work with its account `id`, named `shown`, whose folder is `dir` (none:
    /// the main one), when its sign-in is known to be missing or over: said to an agent over the
    /// radio (`tab_account`), the account by its name alone.
    fn signed_out(&self, _core: &Core, _id: &str, _dir: Option<&str>, _shown: &str) -> Option<String> {
        None
    }

    /// How `session` of the project at `path` is opened again from a phone (`resume_for_phone`):
    /// whether it runs, the account it goes on with (none: the one in use) and whether read-only;
    /// else why not, in the protocol's word.
    fn opens_for_phone(&self, _core: &Core, _path: &str, _session: &str) -> Result<(Liveness, Option<String>, bool), &'static str> {
        Err("gone")
    }

    /// The account a lap's `session` is opened again with for its result's terminal
    /// (`lap_terminal`), which runs in no tab of Pitwall's: `liveness` is what was told of it,
    /// `account` the run's own.
    fn opens_for_lap(&self, _core: &Core, _session: &str, _liveness: &Liveness, _account: Option<&str>) -> Result<String, String> {
        Err(t!("core.laps.error.noSession"))
    }

    /// Whether `session` is one of its own, by what it keeps of them. One no agent knows is the
    /// first's, as before there were agents (`Core::reveal_now`).
    fn owns(&self, _core: &Core, _session: &str) -> bool {
        false
    }

    /// `session` brought up where it runs, else opened again; `path` is its project's
    /// (`Core::reveal_now`).
    fn reveal(&self, core: &Arc<Core>, path: &str, _session: &str) {
        core.open_outside(path);
    }

    /// Whether a second process on a session of it does no harm: it says so and writes nothing.
    fn opens_twice(&self) -> bool {
        false
    }

    /// How a card that holds `session` goes on (`Core::carry_of`): `ran`, its session was seen
    /// running; `given`, when it was given; `heard`, the scan has the session as ended.
    fn carry(&self, _core: &Core, _session: &str, _ran: bool, _given: Option<u64>, heard: bool) -> Carry {
        super::board::carry(true, false, &Liveness::Unknown, false, heard)
    }

    /// The account `session` can only be opened again with, where one alone keeps it; none: the one
    /// in use, as any start.
    fn kept_by(&self, _core: &Core, _session: &str) -> Option<String> {
        None
    }

    /// Of its sessions, those that have ended once they are missing from its running ones; none:
    /// every one has.
    fn tied(&self, _core: &Core) -> Option<HashSet<String>> {
        Some(HashSet::new())
    }

    /// Whether the process of `run` holds one conversation alone, so that another session in it is
    /// the same one under a new id; `in_tab`: it runs in a tab of Pitwall's.
    fn one_conversation(&self, _run: &Running, _in_tab: bool) -> bool {
        false
    }

    /// The session of a lap's run, given to the agent at `given` in the tab `tab` (its shell
    /// `shell`) from `folder`, once it can be told: where Pitwall didn't name it and no process tells
    /// it either. `shells` are the tabs' shells.
    fn session_in(&self, _core: &Core, _tab: u64, _shell: u32, _given: u64, _folder: &str, _shells: &[(u32, u64, String)]) -> Option<String> {
        None
    }

    /// Whether a text may be written to `session` now, which runs as `run`, `state` being what the
    /// scan has of it (`Core::judge`): never while a dialog is on screen, nor when that can't be
    /// told, or the text answers the dialog.
    fn takes(&self, _core: &Core, _session: &str, _run: &Running, _state: Option<&SessionState>) -> Result<(), SendSkip> {
        Err(SendSkip::Unknown)
    }

    /// Why nothing is written to a tab of it whose agent runs with no session to be told.
    fn untold(&self) -> SendSkip {
        SendSkip::Starting
    }

    /// The names its own list gives these sessions (each with its tab and the folder it runs in);
    /// one without a name is left out.
    fn titles(&self, _core: &Core, _sessions: &[(u64, &str, &str)]) -> Vec<(u64, String)> {
        Vec::new()
    }

    /// The permission request each of these sessions (each with its tab) has open, for the tabs'
    /// holders, where the next Pitwall would hear no event of it; none: nothing has to be kept.
    fn requests(&self, _core: &Core, _sessions: &[(u64, String)]) -> Option<HashMap<u64, HeldWait>> {
        None
    }

    /// Its `session` runs on under `shell` in a tab its holder kept; `wait` is the request it had
    /// open.
    fn taken_back(&self, _core: &Core, _session: &str, _shell: u32, _path: &str, _wait: Option<HeldWait>) {}

    /// What it last said in `session`, read when asked.
    fn last_message(&self, core: &Core, session: &str) -> Option<String> {
        self.said(&self.log(core, session)?)
    }

    /// What the user last asked in `session`, read when asked.
    fn last_request(&self, core: &Core, session: &str) -> Option<String> {
        self.asked(&self.log(core, session)?)
    }

    /// What its files tell of these sessions (each with its folder) for the Sessions page;
    /// `readable`: its running ones could be read.
    fn look_at(&self, _core: &Core, _sessions: &[(&str, &str)], _readable: bool) -> HashMap<String, Looked> {
        HashMap::new()
    }

    /// The past sessions of the project at `path` that open again (the terminals' history); none
    /// while it is off.
    fn past(&self, _core: &Core, _path: &str) -> Vec<PastSession> {
        Vec::new()
    }

    /// Whether `session`, in the tab `tab`, was started so that it writes nothing, and has to be
    /// told so again (`AgentModule::again`).
    fn writes_nothing(&self, _core: &Core, _tab: u64, _session: &str) -> bool {
        false
    }

    /// The log of Delta's `session`, run in `folder`, under the account whose folder is `account`
    /// (none: the main one), while it is there. Names are compared; nothing is read.
    fn delta_log(&self, _core: &Core, _account: Option<&Path>, _folder: &str, _session: &str) -> Option<PathBuf> {
        None
    }

    /// Of Delta's `sessions` in that same place, those whose log is there: the session's name and
    /// when its last message was. None of them is older than `since` (ms).
    fn delta_past(&self, _core: &Core, _account: Option<&Path>, _folder: &str, _sessions: &[&str], _since: u64) -> HashMap<String, (Option<String>, Option<u64>)> {
        HashMap::new()
    }

    /// Its own word, now, for where a running session of it stands (`run`).
    fn status_now(&self, _core: &Core, _session: &str, _run: &Running) -> Option<String> {
        None
    }

    /// Where its hook's latest word leaves `session`, where that tells more than the scan.
    fn hook_word(&self, _core: &Core, _session: &str) -> Option<HookWord> {
        None
    }

    /// Where a session of it stands when that can't be told for sure (`agent_stand`): `read` is what
    /// the scan has of it, `word` its hook's. Such a one counts as at work. None: it can be told.
    fn unsure(&self, _read: Option<&SessionState>, _word: Option<HookWord>) -> Option<String> {
        None
    }

    /// What the radio says of a tab of it just opened with the account whose folder is `dir` (none:
    /// the main one), when Pitwall may not follow it.
    fn followed_how(&self, _core: &Core, _dir: Option<&Path>) -> &'static str {
        ""
    }

    /// Why a tab of it may stay "starting" for the radio.
    fn starts_unseen(&self) -> Option<&'static str> {
        None
    }

    /// Why there is no reading of an account's limits, `status` being how that stands, for the
    /// radio: in a few words beside the account's name, and whole, of the account in use.
    fn no_reading(&self, _status: Status) -> (&'static str, &'static str) {
        ("no reading", "Pitwall doesn't read this agent's limits.")
    }

    /// Whose reading of its limits the radio passes on.
    fn read_how(&self) -> &'static str {
        "as Pitwall last read them"
    }
}

/// Pitwall's hook in an agent, as it was last looked at (`Inner::hooks`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct HookSeen {
    pub state: HookState,
    pub outdated: bool,
}

impl HookSeen {
    /// Claude Code runs the hook as soon as it is in its settings.
    pub fn of_claude(installed: bool, outdated: bool) -> Self {
        Self { state: if installed { HookState::Working } else { HookState::Missing }, outdated }
    }

    pub fn installed(self) -> bool {
        self.state != HookState::Missing
    }
}

impl Inner {
    pub(super) fn hook(&self, agent: Agent) -> HookSeen {
        self.hooks.get(&agent).copied().unwrap_or_default()
    }
}

/// The agents that are on this Mac now (`AgentCore::found`).
pub(super) fn look(cfg: &CoreConfig) -> HashSet<Agent> {
    Agent::ALL.into_iter().filter(|agent| agent.module().found(cfg)).collect()
}

/// Whether `agent` is followed, as the settings and the last look say.
pub(super) fn agent_on(inner: &Inner, agent: Agent) -> bool {
    inner.settings.agents.is_on(agent, inner.found.contains(&agent))
}

/// The agent for what only some can do (`can`, of their capabilities) when none was picked: `wanted`
/// while it is on and can, else the first that is and can.
pub(super) fn first_on(inner: &Inner, wanted: Option<Agent>, can: fn(&Caps) -> bool) -> Option<Agent> {
    wanted.into_iter().chain(Agent::ALL).find(|agent| agent_on(inner, *agent) && can(&agent.caps()))
}

/// Every agent as the snapshot carries it.
pub(super) fn agent_infos(inner: &Inner) -> Vec<AgentInfo> {
    Agent::ALL
        .into_iter()
        .map(|agent| {
            let hook = inner.hook(agent);
            let found = inner.found.contains(&agent);
            AgentInfo {
                id: agent,
                name: agent.name(),
                on: agent_on(inner, agent),
                found,
                undecided: !agent.profile().presumed && found && inner.settings.agents.of(agent).on.is_none() && !inner.settings.agents.of(agent).told,
                caps: agent.caps(),
                hook: hook.state,
                hook_outdated: hook.outdated,
                models: agent.profile().models,
                modes: agent.profile().modes,
                moves: agent.profile().moves,
                presumed: agent.profile().presumed,
            }
        })
        .collect()
}

impl Core {
    /// Whether `agent` is followed now (`agent_on`).
    pub fn agent_on(&self, agent: Agent) -> bool {
        agent_on(&self.lock(), agent)
    }

    /// `agent`'s models as its own CLI lists them for the account in use (`Caps::asks_models`).
    pub fn agent_models(&self, agent: Agent) -> Result<Vec<(String, String)>, ModelsProblem> {
        match agent {
            Agent::Antigravity => self.antigravity_models(),
            Agent::Codex => {
                let account = crate::accounts::start_of(&self.lock().settings, agent, None).ok().flatten();
                self.codex_models(account.as_ref().map(|(_, dir)| dir.as_path()))
            }
            Agent::Claude => Err(ModelsProblem::None),
        }
    }

    /// The folder of `agent`'s main account.
    pub fn agent_folder(&self, agent: Agent) -> PathBuf {
        agent.module().folder(&self.cfg).unwrap_or_default()
    }

    /// What is said of `agent` being off where a tab of it was to open.
    pub(super) fn off_in_tab(agent: Agent) -> String {
        t!(&format!("terminal.{}Off", agent.id()))
    }

    /// What is said of `agent` being off where a card or a job was to go to it.
    pub(super) fn off_for_work(agent: Agent) -> String {
        t!(&format!("board.agentOff.{}", agent.id()))
    }

    /// The sessions of `agent` whose process runs, as last read (`AgentCore::running`).
    pub(super) fn running_of(&self, agent: Agent) -> Option<HashMap<String, Running>> {
        agent.module().running(self)
    }

    /// `running_of`, the agent's own files read again (`AgentCore::running_now`).
    pub(super) fn running_now(&self, agent: Agent) -> Option<HashMap<String, Running>> {
        agent.module().running_now(self)
    }

    /// `running_of` at this moment (`AgentCore::running_afresh`).
    pub(super) fn running_afresh(&self, agent: Agent) -> Option<HashMap<String, Running>> {
        agent.module().running_afresh(self)
    }

    /// The running sessions of each agent `asked` holds, as `read` reads them; one nothing could be
    /// read of isn't there.
    pub(super) fn running_by(&self, asked: impl Fn(Agent) -> bool, read: impl Fn(&Self, Agent) -> Option<HashMap<String, Running>>) -> HashMap<Agent, HashMap<String, Running>> {
        Agent::ALL.into_iter().filter(|agent| asked(*agent)).filter_map(|agent| Some((agent, read(self, agent)?))).collect()
    }

    /// Whether a session of `agent` runs (`AgentCore::liveness`).
    pub(super) fn liveness_of(&self, agent: Agent, session: &str) -> Liveness {
        agent.module().liveness(self, session)
    }

    /// The file a session of `agent` is written down in (`AgentCore::log`).
    pub(super) fn log_of(&self, agent: Agent, session: &str) -> Option<PathBuf> {
        agent.module().log(self, session)
    }

    /// Looks for the agents' home folders again (Settings › Agents opened, the user's asking);
    /// true when what is found changed, the agents then followed as they now are.
    pub fn look_for_agents(self: &Arc<Self>) -> bool {
        let found = look(&self.cfg);
        let changed = {
            let mut inner = self.lock();
            let changed = inner.found != found;
            inner.found = found;
            changed
        };
        if changed {
            self.agents_changed();
        }
        changed
    }

    /// An agent was turned on or off, or found: its watch starts or stops (`follow_agents`), the
    /// radio's endpoint follows (`radio_follow`), Claude's accounts get the instructions they share
    /// (`account_instructions`) and the window hears of it.
    pub fn agents_changed(self: &Arc<Self>) {
        self.account_instructions();
        self.follow_agents();
        self.radio_follow();
        // Nothing on the board waits for an agent that is off.
        self.board_agents_off();
        self.notify();
    }

    /// Turns `agent` on or off at the user's word (Settings › Agents, the found notice, the first
    /// run): it stays so, whatever a look finds later, and the user counts as told. Claude too:
    /// off, nothing of it is read, as of any agent. What Pitwall put into it (its hook, the
    /// radio's entry) stays where it is.
    pub fn agent_set_on(self: &Arc<Self>, agent: Agent, on: bool) -> Result<(), String> {
        {
            let mut inner = self.lock();
            let part = inner.settings.agents.of_mut(agent);
            part.on = Some(on);
            part.told = true;
        }
        self.save_settings();
        // Delta, run by it, goes to the other agent while that one is on (`assistant.rs`).
        if !on {
            self.assistant_agent_off(agent);
        }
        self.agents_changed();
        Ok(())
    }

    /// The user was told that `agent` was found and turned on (the notice closed, the first run's
    /// step seen): it isn't told again. Nothing else changes.
    pub fn agent_told(&self, agent: Agent) {
        {
            let mut inner = self.lock();
            let part = inner.settings.agents.of_mut(agent);
            if part.told {
                return;
            }
            part.told = true;
        }
        self.save_settings();
        self.notify();
    }

    /// Where `agent`'s fuel shows, at the user's word (Settings › Agents): in the menu bar
    /// (`bar`), in the popover's foot (`popover`) and on the Overview (`overview`), each left as it
    /// is when none. Claude's are Settings' own (`fuel_in_bar`, `fuel_in_popover`,
    /// `fuel_in_overview`).
    pub fn agent_set_fuel(&self, agent: Agent, bar: Option<bool>, popover: Option<bool>, overview: Option<bool>) -> Result<(), String> {
        if !agent.module().show_fuel(&mut self.lock().settings, bar, popover, overview) {
            return Err(format!("{}'s fuel is in Settings' form", agent.name()));
        }
        self.save_settings();
        self.notify();
        Ok(())
    }

    /// Each agent's line under its name in Settings › Agents: its home folder as the user reads it
    /// and, for one that is on and found, its CLI's version as `--version` says it (asked through
    /// the user's shell, good for `VERSION_FOR`). It takes a moment, so off the main thread.
    pub fn agent_details(&self) -> Vec<AgentDetail> {
        let home = dirs::home_dir().unwrap_or_default();
        Agent::ALL
            .into_iter()
            .map(|agent| {
                let folder = self.agent_folder(agent);
                let asked = {
                    let inner = self.lock();
                    agent_on(&inner, agent) && inner.found.contains(&agent)
                };
                let version = if asked { self.agent_version(agent) } else { None };
                AgentDetail { id: agent, version, home: crate::accounts::shown(&home, &folder.to_string_lossy()) }
            })
            .collect()
    }

    /// `agent`'s CLI version, as last asked or asked now.
    pub(super) fn agent_version(&self, agent: Agent) -> Option<String> {
        if let Some((_, version)) = self.lock().agent_versions.get(&agent).filter(|(at, _)| at.elapsed() < VERSION_FOR) {
            return version.clone();
        }
        let version = super::radio::cli_version(agent);
        self.lock().agent_versions.insert(agent, (Instant::now(), version.clone()));
        version
    }
}

/// How long an agent's version, as its CLI said it, is shown before it is asked again.
const VERSION_FOR: Duration = Duration::from_secs(10 * 60);

/// One agent's line in Settings › Agents (`Core::agent_details`).
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct AgentDetail {
    pub id: Agent,
    /// What its CLI's `--version` said, the version alone; none when it is off, not found or
    /// didn't say.
    pub version: Option<String>,
    /// Its home folder, `~` for the home folder.
    pub home: String,
}

#[cfg(test)]
mod tests {
    use super::*;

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

    /// Codex turned off by the user stays off: its home found again (at a start, when the window
    /// comes back) turns nothing on and tells nothing, and what the settings file keeps says so
    /// for the next start too. Found and never decided, it is on, and the user is told once.
    #[test]
    fn an_agent_turned_off_is_never_turned_on_by_a_look() {
        let tmp = tempfile::tempdir().unwrap();
        let core = core_in(tmp.path());
        let info = |core: &Core| agent_infos(&core.lock()).into_iter().find(|info| info.id == Agent::Codex).unwrap();
        assert!(!core.agent_on(Agent::Codex), "not on this Mac: off");

        fs::create_dir_all(tmp.path().join("codex")).unwrap();
        assert!(core.look_for_agents());
        assert!(core.agent_on(Agent::Codex) && info(&core).undecided, "found: on, and the user is to be told");
        core.agent_told(Agent::Codex);
        assert!(core.agent_on(Agent::Codex) && !info(&core).undecided, "told once: still on, told no more");

        core.agent_set_on(Agent::Codex, false).unwrap();
        fs::remove_dir(tmp.path().join("codex")).unwrap();
        core.look_for_agents();
        fs::create_dir_all(tmp.path().join("codex")).unwrap();
        core.look_for_agents();
        assert!(!core.agent_on(Agent::Codex) && !info(&core).undecided, "found again, it stays off");
        let again = core_in(tmp.path());
        assert!(!again.agent_on(Agent::Codex), "and so after a start");
    }

    /// Claude turned off is read for nothing, as any agent: its logs aren't scanned, its last
    /// words aren't read, its running sessions aren't looked for, its radio isn't turned on and no
    /// account's folder is touched, from the start that finds it off too. On again, it is followed
    /// as before, its accounts with the instructions they share.
    #[test]
    fn claude_turned_off_is_read_for_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path().join("app");
        fs::create_dir_all(&project).unwrap();
        let path = project.to_string_lossy().to_string();
        let logs = tmp.path().join("claude").join("projects").join(crate::claude::encode_project_path(&path));
        fs::create_dir_all(&logs).unwrap();
        let id = "6f1c2a4e-1b2c-4d3e-8f90-1234567890ab";
        let line = serde_json::json!({"type": "assistant", "cwd": path, "message": {"stop_reason": "end_turn", "content": [{"type": "text", "text": "Done here."}]}});
        fs::write(logs.join(format!("{id}.jsonl")), format!("{line}\n")).unwrap();

        let claude_scanned = |core: &Arc<Core>| {
            core.poll_files();
            core.follow_agents();
            core.refresh_claude();
            core.lock().scanned.iter().any(|session| session.agent == Agent::Claude && session.id == id)
        };
        let core = core_in(tmp.path());
        core.add_project(&path).unwrap();
        core.agent_set_on(Agent::Claude, false).unwrap();
        assert!(!claude_scanned(&core), "off: its logs aren't scanned");
        assert_eq!(core.last_message(id), None);
        assert_eq!(core.running_cached(), None);
        assert!(core.radio_set(true).is_err(), "its radio isn't turned on");

        fs::create_dir_all(tmp.path().join("claude").join("rules")).unwrap();
        let account = tmp.path().join("account");
        fs::create_dir_all(&account).unwrap();
        let other = crate::settings::ClaudeAccount { id: "a".into(), name: "Work".into(), dir: account.to_string_lossy().into_owned(), shared: true, sync: true };
        core.change_accounts(Agent::Claude, |accounts| {
            accounts.others.push(other);
            Ok(())
        })
        .unwrap();

        let again = core_in(tmp.path());
        assert!(!again.agent_on(Agent::Claude) && again.sessions_cache().claude_off, "and so after a start");
        assert!(!claude_scanned(&again));
        again.agents_changed();
        assert!(!account.join("rules").exists(), "off: nothing goes into its account");

        again.agent_set_on(Agent::Claude, true).unwrap();
        assert!(claude_scanned(&again), "on: followed again");
        assert!(account.join("rules").is_dir(), "its account has the main one's rules");
        assert_eq!(again.last_message(id).as_deref(), Some("Done here."));
    }

    /// A card that waits is given, unattended, at the moment its agent's limits name: Claude's
    /// 5-hour session alone, never its week; Codex's 5-hour window, its week only on a plan without
    /// one. A refill already past is none. At a wrong moment a session starts with nobody looking and
    /// spends what is left of the limit, or the card is never given.
    #[test]
    fn each_agent_waits_for_its_own_refill() {
        use crate::usage::{Status, Usage};
        let now = now_ms() as i64;
        let state = |windows: &[(&str, i64)]| UsageState {
            status: Status::Ready,
            usage: Some(Usage { windows: windows.iter().map(|(id, at)| Window { id: (*id).into(), name: None, used: 40.0, resets_at: Some(now + at) }).collect(), extra: None }),
            ..UsageState::loading()
        };
        let (soon, later) = (60_000, 600_000);
        let cases = [
            (state(&[("five_hour", soon), ("seven_day", later)]), Some(soon), Some(soon)),
            (state(&[("seven_day", later)]), None, Some(later)),
            (state(&[("five_hour", -soon), ("seven_day", later)]), None, None),
        ];
        for (state, claude, codex) in cases {
            let at = |agent: Agent| agent.module().refill(&state).map(|at| at as i64 - now);
            assert_eq!((at(Agent::Claude), at(Agent::Codex)), (claude, codex));
        }
    }
}
