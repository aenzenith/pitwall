//! The checkpoint (Settings › Integrations › Bitbucket and GitHub; the Overview's gates, the lane
//! panel's and a project's Kod section, the Kontrol noktası page): of each listed project whose
//! branch's remote is on Bitbucket or GitHub (`hosts::repo_of`), its open pull request, its newest
//! CI run and the reviews asked of the user, read off the loop's thread and held in memory alone
//! (`Inner::code`). Nothing is ever written to either host.
//!
//! When: as soon as the projects' Git state is read at a start (half a minute after it at the
//! latest) and every five minutes after; a project whose run goes, or that was just pushed (its
//! branch's `ahead` fell to 0), every 30 s, its run alone. Each project goes to the windows as soon
//! as it is read, and until a start's first round is over the snapshot says it is reading. A 429
//! (or GitHub's spent limit) holds that host's requests back until it says.
//!
//! Bitbucket is read with the user's API token and Atlassian e-mail, kept in `bitbucket.json`
//! beside the settings, readable by the user alone, in no backup and no snapshot, never sent back
//! to the windows (Settings shows its head masked). GitHub is read with the token of the user's
//! own `gh` session, asked of `gh` for each round and never kept. Each host's switches (on, the
//! projects turned off, the gates on the Overview, the reviews, the four notifications) are this
//! Mac's own (`settings.integrations`), in no backup.
//!
//! A red run the user hid (the Kontrol noktası page's right-click) stays hidden, its project's
//! later red runs with it, until the user shows it again: it leaves the sidebar's count, the road
//! and the lane panel, waits at the page's foot, and its project's red runs are told of nothing.
//! The projects hidden are kept by path in the host's settings (`HostSettings::hidden`), nothing
//! of a run with them.
//!
//! What changed between two reads is told through `Core::signal`: a run that ended red or never
//! started, one back to green, a review asked, the user's pull request approved or merged; each
//! by its switch, the first read of a project told of nothing. The phone hears the project's name
//! and the event alone. A red step's log is read when the user opens a run's details or gives it to
//! an agent, handed to the window or written into the card, and kept nowhere else.

use std::sync::atomic::Ordering;

use serde::Deserialize;

use super::board::Column;
use super::signals::{Signal, SignalKind};
use super::*;
use crate::hosts::{self, bitbucket, github, Ask, Host, Pr, Problem, Repo, Run, RunState};
use crate::settings::HostSettings;

const FILE: &str = "bitbucket.json";
/// The loop's second of the first read, every full read after it, and a running project's.
const READ_FIRST: u64 = 30;
const READ_EVERY: u64 = 300;
const HOT_EVERY: u64 = 30;
/// How long a full round waits for the projects' Git state at a start, before it reads without.
const GIT_WAIT: Duration = Duration::from_secs(10);
/// A push keeps its project read every 30 s for this long (ms): its run may take a while to show.
const PUSH_HOT_MS: u64 = 3 * 60_000;
/// The e-mail and the token at most.
const TOKEN_MAX: usize = 400;

/// What `bitbucket.json` holds: the token, the e-mail it goes with and who it is.
#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Stored {
    email: String,
    token: String,
    uuid: String,
    name: String,
    /// Bitbucket turned the token down at the last request.
    refused: bool,
}

impl Stored {
    fn connected(&self) -> bool {
        !self.token.is_empty() && !self.email.is_empty()
    }
}

/// What the core keeps of both hosts: apart from `inner`, never held with it (a leaf).
pub(super) struct Hosts {
    state: Mutex<State>,
    /// The caches a round reads with, held by the round alone.
    caches: Mutex<Caches>,
    busy: AtomicBool,
    /// A full round was asked for while one went: another follows it.
    again: AtomicBool,
    /// The projects' Git state was read once (`hosts_git_read`), and a full round began since.
    git_seen: AtomicBool,
    started: AtomicBool,
    /// The card last written for each project's red run, with the host's ids of that run and its
    /// red step: a give tried again takes it. Held while one is written, so that two asked for at
    /// once write one; in memory only.
    cards: Mutex<HashMap<String, RunCard>>,
}

struct RunCard {
    run: String,
    step: String,
    card: String,
}

#[derive(Default)]
struct Caches {
    bitbucket: HashMap<String, bitbucket::Cache>,
    github: github::Cache,
}

struct State {
    stored: Stored,
    bb_api: String,
    gh_api: String,
    /// After a 429: no request to that host before this (ms).
    until: HashMap<Host, u64>,
    /// `gh`'s state as Settings last asked it, and when.
    gh: Option<(Instant, github::Gh)>,
    /// Of each project: its branch and `ahead` as last looked at, and when it was last pushed.
    seen: HashMap<String, (String, u32)>,
    pushed: HashMap<String, u64>,
    /// Each project's last run that ended: for "back to green".
    ended: HashMap<String, RunState>,
}

impl Hosts {
    pub(super) fn load(settings_file: &Path) -> Self {
        let stored: Stored = fs::read_to_string(settings_file.with_file_name(FILE)).ok().and_then(|raw| serde_json::from_str(&raw).ok()).unwrap_or_default();
        Self {
            state: Mutex::new(State {
                stored,
                bb_api: bitbucket::API.into(),
                gh_api: github::API.into(),
                until: HashMap::new(),
                gh: None,
                seen: HashMap::new(),
                pushed: HashMap::new(),
                ended: HashMap::new(),
            }),
            caches: Mutex::new(Caches::default()),
            busy: AtomicBool::new(false),
            again: AtomicBool::new(false),
            git_seen: AtomicBool::new(false),
            started: AtomicBool::new(false),
            cards: Mutex::new(HashMap::new()),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub(super) fn summary(&self) -> bool {
        self.state().stored.connected()
    }

    fn caches(&self) -> MutexGuard<'_, Caches> {
        self.caches.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// What the windows get of a project: never a token, an address or anything of the log.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CodeView {
    pub path: String,
    pub host: Host,
    pub branch: String,
    pub pr: Option<Pr>,
    pub run: Option<Run>,
    pub asks: Vec<Ask>,
    /// The last read failed, why (`Problem::id`); what was read before stays.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub problem: Option<&'static str>,
    /// Its red run is hidden by the user (`HostSettings::hidden`); set for the windows alone.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
}

/// A project as the core holds it: its view and the repository it was read from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CodeRead {
    pub view: CodeView,
    pub repo: Repo,
    /// The branch's runs and pull request, and the reviews asked, were each read well once: what
    /// the first good read finds after a failed one is no news.
    pub runs_read: bool,
    pub asks_read: bool,
}

/// The snapshot's part: whether each host is there to read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostsSummary {
    pub bitbucket: bool,
    pub github: bool,
    /// A host is there and its first full round isn't over: the page says it is reading.
    pub reading: bool,
}

/// Settings › Integrations › Bitbucket and GitHub as shown.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostsView {
    pub bitbucket: BitbucketView,
    pub github: github::Gh,
    /// The listed projects whose remote is on either host.
    pub projects: Vec<HostProject>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BitbucketView {
    pub connected: bool,
    pub email: Option<String>,
    /// Its head alone: `ATATT3xFfGF0••••`.
    pub token: Option<String>,
    pub name: Option<String>,
    pub refused: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HostProject {
    pub path: String,
    pub name: String,
    pub host: Host,
    /// `owner/name`.
    pub repo: String,
}

/// A red step's end, for the details: its log's last lines, and its failed tests when a report
/// names them.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunLog {
    pub lines: Vec<String>,
    pub tests: Vec<String>,
}

/// The red step the window shows as it asks for its log.
#[derive(Debug, Clone, Deserialize)]
pub struct SeenStep {
    pub number: u64,
    pub commit: String,
    pub started: u64,
    pub step: String,
    #[serde(default)]
    pub part: Option<String>,
}

/// Said for a run or a step that is no longer the one asked about: the window looks for these words.
const ANOTHER_RUN: &str = "another run";

fn masked(token: &str) -> String {
    format!("{}••••", token.chars().take(14).collect::<String>())
}

/// The remote's address and the upstream branch of the project's branch: its upstream's remote
/// and name, else `origin` and the branch itself.
fn remote_of(path: &str, branch: &str) -> Option<(String, String)> {
    let read = |args: &[&str]| -> Option<String> {
        let mut command = crate::git::read_command(path);
        command.args(args);
        let output = crate::process::output_within(&mut command, crate::git::LOOKUP_LIMIT).ok()?;
        output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
    };
    let upstream = read(&["for-each-ref", "--format=%(upstream:remotename)%00%(upstream:remoteref)", &format!("refs/heads/{branch}")]).unwrap_or_default();
    let (remote, merge) = upstream.split_once('\0').unwrap_or(("", ""));
    let remote = if remote.is_empty() { "origin" } else { remote };
    let remote_branch = merge.strip_prefix("refs/heads/").filter(|name| !name.is_empty()).unwrap_or(branch).to_string();
    if remote.starts_with('-') {
        return None;
    }
    let url = read(&["remote", "get-url", "--", remote])?;
    Some((url, remote_branch))
}

/// One project to read in a round.
struct Target {
    path: String,
    name: String,
    repo: Repo,
    branch: String,
    /// The run alone (a hot round's), the pull request and the asks kept as read before.
    run_only: bool,
}

impl Core {
    fn hosts_file(&self) -> PathBuf {
        self.cfg.settings_file.with_file_name(FILE)
    }

    fn host_settings(&self, host: Host) -> HostSettings {
        let inner = self.lock();
        match host {
            Host::Bitbucket => inner.settings.integrations.bitbucket.clone(),
            Host::Github => inner.settings.integrations.github.clone(),
        }
    }

    /// Whether the host is there to be read: on and, for Bitbucket, a token kept.
    fn host_ready(&self, host: Host) -> bool {
        hosts_summary(&self.lock()).has(host)
    }

    /// Bitbucket's token was kept or taken: the snapshot's part follows.
    fn bitbucket_told(&self) {
        let connected = self.hosts.summary();
        self.lock().bitbucket_token = connected;
        self.notify();
    }

    pub(super) fn hosts_tick(self: &Arc<Self>, tick: u64) {
        if tick.is_multiple_of(5) {
            self.hosts_look_for_pushes();
        }
        let first = tick == READ_FIRST && !self.hosts.started.load(Ordering::SeqCst);
        if first || (tick > READ_FIRST && tick.is_multiple_of(READ_EVERY)) {
            self.hosts_read(false);
        } else if tick > READ_FIRST && tick.is_multiple_of(HOT_EVERY) {
            self.hosts_read(true);
        }
    }

    /// A project whose branch was ahead of its upstream and no longer is was pushed: its run is read
    /// every 30 s for a while, and the first time in a few seconds.
    fn hosts_look_for_pushes(self: &Arc<Self>) {
        let git: Vec<(String, String, u32)> = {
            let inner = self.lock();
            if inner.code.is_empty() {
                return;
            }
            inner.git.iter().filter(|(path, _)| inner.code.contains_key(*path)).map(|(path, info)| (path.clone(), info.branch.clone(), info.ahead)).collect()
        };
        let now = now_ms();
        let mut pushed = false;
        {
            let mut state = self.hosts.state();
            for (path, branch, ahead) in git {
                if let Some((was_branch, was_ahead)) = state.seen.get(&path) {
                    if *was_branch == branch && *was_ahead > 0 && ahead == 0 {
                        state.pushed.insert(path.clone(), now);
                        pushed = true;
                    }
                }
                state.seen.insert(path, (branch, ahead));
            }
            state.pushed.retain(|_, at| now.saturating_sub(*at) < PUSH_HOT_MS);
        }
        if pushed {
            let core = Arc::clone(self);
            thread::spawn(move || {
                thread::sleep(Duration::from_secs(8));
                core.hosts_read(true);
            });
        }
    }

    /// The projects' Git state was read (`refresh_git`): a start's first round, which needs their
    /// branches, begins now rather than at `READ_FIRST`.
    pub(super) fn hosts_git_read(self: &Arc<Self>) {
        self.hosts.git_seen.store(true, Ordering::SeqCst);
        if !self.hosts.started.load(Ordering::SeqCst) {
            self.hosts_read(false);
        }
    }

    /// A round of reads, off the caller's thread, one round at a time; a full one asked for while
    /// another goes follows it. `hot`: only the projects whose run goes or that were just pushed,
    /// their run alone.
    pub(super) fn hosts_read(self: &Arc<Self>, hot: bool) {
        let ready = [Host::Bitbucket, Host::Github].map(|host| self.host_ready(host));
        if !ready.contains(&true) {
            let had = !self.lock().code.is_empty();
            if had {
                self.lock().code.clear();
                self.notify();
            }
            return;
        }
        if self.hosts.busy.swap(true, Ordering::SeqCst) {
            if !hot {
                self.hosts.again.store(true, Ordering::SeqCst);
            }
            return;
        }
        let core = Arc::clone(self);
        thread::spawn(move || {
            core.hosts_round(hot);
            core.hosts.busy.store(false, Ordering::SeqCst);
            if core.hosts.again.swap(false, Ordering::SeqCst) {
                core.hosts_read(false);
            }
        });
    }

    /// The projects to read now.
    fn hosts_targets(&self, hot: bool) -> Vec<Target> {
        let pushed: HashSet<String> = self.hosts.state().pushed.keys().cloned().collect();
        let listed = self.listed_paths();
        let (branches, settings, running) = {
            let inner = self.lock();
            let branches: HashMap<String, String> = listed.iter().filter_map(|path| Some((path.clone(), inner.git.get(path)?.branch.clone()))).collect();
            let running: HashSet<String> = inner.code.iter().filter(|(_, read)| read.view.run.as_ref().is_some_and(|run| run.state == RunState::Running)).map(|(path, _)| path.clone()).collect();
            (branches, inner.settings.integrations.clone(), running)
        };
        let mut targets = Vec::new();
        for path in listed {
            let Some(branch) = branches.get(&path).filter(|branch| !branch.is_empty()) else {
                continue;
            };
            if hot && !running.contains(&path) && !pushed.contains(&path) {
                continue;
            }
            let Some((url, remote_branch)) = remote_of(&path, branch) else {
                continue;
            };
            let Some(repo) = hosts::repo_of(&url) else {
                continue;
            };
            let own = match repo.host {
                Host::Bitbucket => &settings.bitbucket,
                Host::Github => &settings.github,
            };
            if !own.on || own.off.iter().any(|off| same_path(off, &path)) || !self.host_ready(repo.host) {
                continue;
            }
            targets.push(Target { name: self.project_name(&path), path, repo, branch: remote_branch, run_only: hot });
        }
        targets
    }

    fn hosts_round(self: &Arc<Self>, hot: bool) {
        if !hot {
            // A start's first round waits for the projects' Git state: without their branches
            // nothing would be read.
            let until = Instant::now() + GIT_WAIT;
            while !self.hosts.git_seen.load(Ordering::SeqCst) && Instant::now() < until {
                thread::sleep(Duration::from_millis(200));
            }
            self.hosts.started.store(true, Ordering::SeqCst);
        }
        let targets = self.hosts_targets(hot);
        let read: HashSet<String> = targets.iter().map(|target| target.path.clone()).collect();
        let (stored, bb_api, gh_api) = {
            let state = self.hosts.state();
            (state.stored.clone(), state.bb_api.clone(), state.gh_api.clone())
        };
        // Until when the host is held back (a 429), as it stands now: one that came earlier in this
        // round holds the projects after it too.
        let waits = |host: Host| self.hosts.state().until.get(&host).copied().filter(|at| *at > now_ms());
        let reviews = |host: Host| self.host_settings(host).reviews;

        // GitHub: one token from `gh` for the round, and the asks across the account once.
        let github = targets.iter().any(|target| target.repo.host == Host::Github);
        let mut gh_token: Result<String, Problem> = Err(Problem::Off);
        let mut gh_asks: Option<HashMap<String, Vec<Ask>>> = None;
        if let (true, Some(at)) = (github, waits(Host::Github)) {
            gh_token = Err(Problem::Limited(at));
        } else if github {
            gh_token = github::gh_token();
            if let Ok(token) = &gh_token {
                if !hot && reviews(Host::Github) {
                    let found = github::Client { api: &gh_api, token, cache: &mut self.hosts.caches().github }.asks();
                    match found {
                        Ok(found) => gh_asks = Some(found),
                        Err(problem) => self.hosts_heard(Host::Github, problem),
                    }
                }
            }
        }
        let asked_github = gh_asks.is_some();

        // Each project goes to the windows as soon as it is read.
        for target in targets {
            // Turned off since the round began: nothing more is asked for it.
            if !hosts_wanted(&self.lock(), target.repo.host, &target.path) {
                continue;
            }
            let result = if let Some(at) = waits(target.repo.host) {
                Err(Problem::Limited(at))
            } else {
                let mut guard = self.hosts.caches();
                let caches = &mut *guard;
                match target.repo.host {
                    Host::Bitbucket => {
                        let client = bitbucket::Client { api: &bb_api, email: &stored.email, token: &stored.token };
                        let me = (!target.run_only && reviews(Host::Bitbucket) && !stored.uuid.is_empty()).then_some(stored.uuid.as_str());
                        let cache = caches.bitbucket.entry(format!("{}/{}", target.repo.owner, target.repo.name)).or_default();
                        client.read(&target.repo, &target.branch, me, target.run_only, cache)
                    }
                    Host::Github => match &gh_token {
                        Ok(token) => {
                            let mut client = github::Client { api: &gh_api, token, cache: &mut caches.github };
                            client.read(&target.repo, &target.branch, target.run_only).map(|mut found| {
                                let key = format!("{}/{}", target.repo.owner, target.repo.name).to_ascii_lowercase();
                                found.asks = gh_asks.as_ref().and_then(|asks| asks.get(&key).cloned()).unwrap_or_default();
                                found
                            })
                        }
                        Err(problem) => Err(*problem),
                    },
                }
            };
            if let Err(problem) = &result {
                self.hosts_heard(target.repo.host, *problem);
            } else if target.repo.host == Host::Bitbucket {
                self.hosts_heard_well();
            }
            self.hosts_take(target, result, asked_github);
        }

        // After a full round: the projects no longer read go, and a start's first read is over.
        if !hot {
            {
                let mut inner = self.lock();
                let gone: Vec<String> = inner.code.iter().filter(|(path, code)| !read.contains(*path) || !hosts_wanted(&inner, code.repo.host, path)).map(|(path, _)| path.clone()).collect();
                for path in gone {
                    inner.code.remove(&path);
                }
                inner.hosts_read = true;
            }
            self.notify();
        }
    }

    /// What a failed request says of the host: a 429 holds it back, a 401 marks Bitbucket's token
    /// turned down.
    fn hosts_heard(&self, host: Host, problem: Problem) {
        match problem {
            Problem::Limited(at) => {
                let mut state = self.hosts.state();
                let until = state.until.entry(host).or_default();
                *until = (*until).max(at);
            }
            Problem::Token if host == Host::Bitbucket => self.bitbucket_refused(true),
            _ => {}
        }
    }

    fn hosts_heard_well(&self) {
        self.bitbucket_refused(false);
    }

    fn bitbucket_refused(&self, refused: bool) {
        let changed = {
            let mut state = self.hosts.state();
            if state.stored.refused == refused || !state.stored.connected() {
                false
            } else {
                state.stored.refused = refused;
                let stored = state.stored.clone();
                drop(state);
                self.bitbucket_save(&stored).is_ok()
            }
        };
        if changed {
            self.notify();
        }
    }

    /// A project's read in: its view replaced (a failure keeps what was read, with its reason) and
    /// what changed told.
    fn hosts_take(self: &Arc<Self>, target: Target, result: Result<hosts::Found, Problem>, asked_github: bool) {
        let last_end = self.hosts.state().ended.get(&target.path).copied();
        let mut told: Vec<(Signal, String)> = Vec::new();
        let mut merged: Option<u64> = None;
        let mut red: Option<hosts::Run> = None;
        let ended = {
            let mut inner = self.lock();
            // Turned off while it was read: its answer is dropped, kept and told nowhere.
            if !hosts_wanted(&inner, target.repo.host, &target.path) {
                return;
            }
            let before = inner.code.get(&target.path).cloned();
            let same_branch = before.as_ref().is_some_and(|before| before.view.branch == target.branch && before.repo == target.repo);
            let kept = |read: fn(&CodeRead) -> bool| before.as_ref().filter(|_| same_branch).is_some_and(read);
            let runs_read = result.is_ok() || kept(|before| before.runs_read);
            let asks_read = (result.is_ok() && !target.run_only && (target.repo.host != Host::Github || asked_github)) || kept(|before| before.asks_read);
            let view = match result {
                Ok(found) => {
                    let kept = before.as_ref().filter(|_| same_branch);
                    // A hot round reads the run alone, and so does one whose pull request couldn't be
                    // read; a GitHub round whose search failed keeps the asks.
                    let pr = if found.pr_read { found.pr } else { kept.and_then(|kept| kept.view.pr.clone()) };
                    let asks = if target.run_only || (target.repo.host == Host::Github && !asked_github) { kept.map(|kept| kept.view.asks.clone()).unwrap_or_default() } else { found.asks };
                    CodeView { path: target.path.clone(), host: target.repo.host, branch: target.branch.clone(), pr, run: found.run, asks, problem: None, hidden: false }
                }
                Err(problem) => match before.as_ref().filter(|_| same_branch) {
                    Some(before) => CodeView { problem: Some(problem.id()), ..before.view.clone() },
                    None => CodeView { path: target.path.clone(), host: target.repo.host, branch: target.branch.clone(), pr: None, run: None, asks: Vec::new(), problem: Some(problem.id()), hidden: false },
                },
            };
            if let Some(before) = before.as_ref().filter(|_| same_branch) {
                told.extend(self.hosts_changes(&inner, &target, before, &view, last_end));
                // For the laps that wait for it, whatever Settings tells of it.
                let was = before.view.run.as_ref();
                red = view.run.as_ref().filter(|run| before.runs_read && run.state == RunState::Failed && !was.is_some_and(|old| old.id == run.id && old.state == run.state)).cloned();
                // The user's pull request is gone from the branch: merged, or declined.
                if let (Some(pr), None, false) = (&before.view.pr, &view.pr, target.run_only) {
                    if view.problem.is_none() {
                        merged = Some(pr.id);
                    }
                }
            }
            let ended = view.run.as_ref().filter(|run| run.state.over()).map(|run| run.state);
            inner.code.insert(target.path.clone(), CodeRead { view, repo: target.repo.clone(), runs_read, asks_read });
            ended
        };
        if let Some(state) = ended {
            self.hosts.state().ended.insert(target.path.clone(), state);
        }
        self.notify();
        if let Some(run) = red {
            let step = run.failed_step().map(|step| step.name.clone());
            self.lap_ci_failed(&target.path, run.id.to_string(), step, Some(run.commit));
        }
        for (signal, body) in told {
            self.signal_with(signal, body);
        }
        if let Some(id) = merged {
            if self.hosts_merged(&target.repo, id) && self.host_settings(target.repo.host).notify.done {
                let signal = Signal { kind: SignalKind::PrDone, path: target.path, name: target.name, detail: Some(format!("#{id}")), agent: Agent::default() };
                self.signal_with(signal, t!("core.hosts.signal.merged", id = id));
            }
        }
    }

    /// What changed in a project between two reads, as signals with their banners.
    fn hosts_changes(&self, inner: &Inner, target: &Target, read: &CodeRead, now: &CodeView, last_end: Option<RunState>) -> Vec<(Signal, String)> {
        let before = &read.view;
        let own = match target.repo.host {
            Host::Bitbucket => &inner.settings.integrations.bitbucket,
            Host::Github => &inner.settings.integrations.github,
        };
        let mut told = Vec::new();
        let hidden = own.hidden.iter().any(|hidden| same_path(hidden, &target.path));
        let signal = |kind: SignalKind, detail: String, body: String| (Signal { kind, path: target.path.clone(), name: target.name.clone(), detail: Some(detail), agent: Agent::default() }, body);
        if let Some(run) = now.run.as_ref().filter(|_| read.runs_read) {
            let was = before.run.as_ref().filter(|old| old.id == run.id).map(|old| old.state);
            let changed = was != Some(run.state);
            match run.state {
                RunState::Failed if changed && own.notify.failed && !hidden => {
                    let step = run.failed_step().map(|step| step.name.clone()).unwrap_or_default();
                    told.push(signal(SignalKind::RunFailed, run.label.clone(), t!("core.hosts.signal.failed", run = run.label, step = step)));
                }
                RunState::Nostart if changed && own.notify.failed && !hidden => {
                    told.push(signal(SignalKind::RunFailed, run.label.clone(), t!("core.hosts.signal.nostart", run = run.label)));
                }
                RunState::Ok if changed && own.notify.green && matches!(last_end, Some(RunState::Failed | RunState::Nostart)) => {
                    told.push(signal(SignalKind::RunGreen, run.label.clone(), t!("core.hosts.signal.green", run = run.label)));
                }
                _ => {}
            }
        }
        if read.asks_read && own.reviews && own.notify.review {
            for ask in now.asks.iter().filter(|ask| !before.asks.iter().any(|old| old.id == ask.id)) {
                told.push(signal(SignalKind::ReviewAsked, format!("#{}", ask.id), t!("core.hosts.signal.review", who = ask.author, id = ask.id, title = ask.title)));
            }
        }
        if let (Some(pr), Some(old)) = (&now.pr, &before.pr) {
            if pr.id == old.id && pr.approvals > old.approvals && own.notify.done {
                told.push(signal(SignalKind::PrDone, format!("#{}", pr.id), t!("core.hosts.signal.approved", id = pr.id)));
            }
        }
        told
    }

    /// Whether pull request `id` was merged: asked of its host once, as it left the branch.
    fn hosts_merged(&self, repo: &Repo, id: u64) -> bool {
        let (stored, bb_api, gh_api) = {
            let state = self.hosts.state();
            (state.stored.clone(), state.bb_api.clone(), state.gh_api.clone())
        };
        let path = match repo.host {
            Host::Bitbucket => format!("{bb_api}/repositories/{}/{}/pullrequests/{id}", repo.owner, repo.name),
            Host::Github => format!("{gh_api}/repos/{}/{}/pulls/{id}", repo.owner, repo.name),
        };
        let answer = match repo.host {
            Host::Bitbucket => hosts::get(&path, hosts::Auth::Basic(&stored.email, &stored.token), None),
            Host::Github => match github::gh_token() {
                Ok(token) => hosts::get(&path, hosts::Auth::Bearer(&token), None),
                Err(problem) => Err(problem),
            },
        };
        let Ok(value) = answer.map(|reply| reply.value.unwrap_or_default()) else {
            return false;
        };
        match repo.host {
            Host::Bitbucket => value.get("state").and_then(serde_json::Value::as_str) == Some("MERGED"),
            Host::Github => value.get("merged").and_then(serde_json::Value::as_bool).unwrap_or(false),
        }
    }

    /* ---------- what the windows ask ---------- */

    /// Settings › Integrations › Bitbucket and GitHub as shown; `gh` asked again after ten minutes.
    pub fn hosts_view(&self) -> HostsView {
        let gh = {
            let state = self.hosts.state();
            state.gh.as_ref().filter(|(at, _)| at.elapsed() < Duration::from_secs(600)).map(|(_, gh)| gh.clone())
        };
        let gh = gh.unwrap_or_else(|| {
            let gh = github::gh_status();
            self.hosts.state().gh = Some((Instant::now(), gh.clone()));
            gh
        });
        let bitbucket = self.bitbucket_view();
        let projects = self
            .listed_paths()
            .into_iter()
            .filter_map(|path| {
                let branch = self.lock().git.get(&path).map(|info| info.branch.clone())?;
                let (url, _) = remote_of(&path, &branch)?;
                let repo = hosts::repo_of(&url)?;
                Some(HostProject { name: self.project_name(&path), path, host: repo.host, repo: format!("{}/{}", repo.owner, repo.name) })
            })
            .collect();
        HostsView { bitbucket, github: gh, projects }
    }

    /// Bitbucket's part of Settings: never the token but its head.
    fn bitbucket_view(&self) -> BitbucketView {
        let state = self.hosts.state();
        let stored = &state.stored;
        BitbucketView {
            connected: stored.connected(),
            email: stored.connected().then(|| stored.email.clone()),
            token: stored.connected().then(|| masked(&stored.token)),
            name: Some(stored.name.clone()).filter(|name| !name.is_empty() && stored.connected()),
            refused: stored.refused,
        }
    }

    /// "Bağlan" for Bitbucket: the token is asked of Bitbucket (`GET /user`) and, taken, kept with
    /// who it is. Turned down, nothing is kept.
    pub fn bitbucket_connect(self: &Arc<Self>, email: &str, token: &str) -> Result<HostsView, String> {
        let (email, token) = (email.trim(), token.trim());
        let plain = |text: &str| !text.is_empty() && text.len() <= TOKEN_MAX && text.bytes().all(|byte| byte.is_ascii_graphic());
        if !plain(email) || !email.contains('@') || !plain(token) {
            return Err(Problem::Token.id().into());
        }
        let api = self.hosts.state().bb_api.clone();
        let me = bitbucket::Client { api: &api, email, token }.me().map_err(|problem| problem.id().to_string())?;
        let stored = Stored { email: email.into(), token: token.into(), uuid: me.uuid, name: me.name, refused: false };
        self.bitbucket_save(&stored).map_err(|error| error.to_string())?;
        self.hosts.state().stored = stored;
        {
            let mut inner = self.lock();
            inner.settings.integrations.bitbucket.on = true;
            // Its projects are read now: the page says so until the round is over.
            inner.hosts_read = false;
        }
        self.save_settings();
        self.bitbucket_told();
        self.hosts_read(false);
        Ok(self.hosts_view())
    }

    pub fn bitbucket_disconnect(self: &Arc<Self>) -> Result<HostsView, String> {
        let stored = Stored::default();
        self.bitbucket_save(&stored).map_err(|error| error.to_string())?;
        {
            let mut state = self.hosts.state();
            state.stored = stored;
            state.until.remove(&Host::Bitbucket);
        }
        self.lock().code.retain(|_, read| read.repo.host != Host::Bitbucket);
        self.hosts.caches.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).bitbucket.clear();
        self.bitbucket_told();
        Ok(self.hosts_view())
    }

    /// Writes what is kept, readable by the user alone; no token: no file.
    fn bitbucket_save(&self, stored: &Stored) -> std::io::Result<()> {
        let file = self.hosts_file();
        if !stored.connected() {
            return match fs::remove_file(&file) {
                Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            };
        }
        let json = serde_json::to_string_pretty(stored).map_err(std::io::Error::other)?;
        write_private(&file, &json)
    }

    /// One of a host's switches: `on`, `overview`, `reviews`, or a notification's
    /// (`notify.failed`, `notify.green`, `notify.review`, `notify.done`).
    pub fn hosts_option(self: &Arc<Self>, host: &str, option: &str, on: bool) -> Result<(), String> {
        let host = Host::parse(host).ok_or_else(|| format!("unknown host: {host}"))?;
        {
            let mut inner = self.lock();
            let own = match host {
                Host::Bitbucket => &mut inner.settings.integrations.bitbucket,
                Host::Github => &mut inner.settings.integrations.github,
            };
            match option {
                "on" => own.on = on,
                "overview" => own.overview = on,
                "reviews" => own.reviews = on,
                "notify.failed" => own.notify.failed = on,
                "notify.green" => own.notify.green = on,
                "notify.review" => own.notify.review = on,
                "notify.done" => own.notify.done = on,
                _ => return Err(format!("unknown option: {option}")),
            }
            if option == "on" && !on {
                inner.code.retain(|_, read| read.repo.host != host);
            }
            if option == "on" && on {
                inner.hosts_read = false;
            }
        }
        if option == "on" && host == Host::Github {
            self.hosts.state().gh = None;
        }
        self.save_settings();
        self.notify();
        if matches!(option, "on" | "reviews") && on {
            self.hosts_read(false);
        }
        Ok(())
    }

    /// A project's own switch: off, it is read no more.
    pub fn hosts_project(self: &Arc<Self>, host: &str, path: &str, on: bool) -> Result<(), String> {
        let host = Host::parse(host).ok_or_else(|| format!("unknown host: {host}"))?;
        {
            let mut inner = self.lock();
            let own = match host {
                Host::Bitbucket => &mut inner.settings.integrations.bitbucket,
                Host::Github => &mut inner.settings.integrations.github,
            };
            own.off.retain(|off| !same_path(off, path));
            if !on {
                own.off.push(path.to_string());
                inner.code.remove(path);
            }
        }
        self.save_settings();
        self.notify();
        if on {
            self.hosts_read(false);
        }
        Ok(())
    }

    /// A red run hidden or shown again (the Kontrol noktası page's right-click): hidden, its
    /// project's red runs stay out of sight until the user shows them again.
    pub fn hosts_hide(self: &Arc<Self>, path: &str, hidden: bool) -> Result<(), String> {
        {
            let mut inner = self.lock();
            let host = inner.code.get(path).map(|read| read.repo.host).ok_or_else(|| "no run".to_string())?;
            let own = host_settings_mut(&mut inner, host);
            own.hidden.retain(|kept| !same_path(kept, path));
            if hidden {
                own.hidden.push(path.to_string());
            }
        }
        self.save_settings();
        self.notify();
        Ok(())
    }

    /// Everything read again now (the page's refresh).
    pub fn hosts_refresh(self: &Arc<Self>) {
        self.hosts_read(false);
    }

    /// The project's repository and run as last read.
    fn code_of(&self, path: &str) -> Result<CodeRead, String> {
        self.lock().code.get(path).cloned().ok_or_else(|| "no run".to_string())
    }

    /// The red step's log tail and failed tests, read now for the details; kept nowhere. Only while
    /// that step is the one the window shows (`seen`): a newer run's log never stands under an older one.
    pub fn hosts_log(&self, path: &str, seen: &SeenStep) -> Result<RunLog, String> {
        let read = self.code_of(path)?;
        let same = read.view.run.as_ref().is_some_and(|run| {
            (run.number, run.started, run.commit.as_str()) == (seen.number, seen.started, seen.commit.as_str()) && run.failed_step().is_some_and(|step| step.name == seen.step && step.part == seen.part)
        });
        if !same {
            return Err(ANOTHER_RUN.into());
        }
        self.hosts_log_of(&read)
    }

    /// `hosts_log` of the run as `read` has it.
    fn hosts_log_of(&self, read: &CodeRead) -> Result<RunLog, String> {
        let run = read.view.run.as_ref().ok_or_else(|| "no run".to_string())?;
        let step = run.failed_step().ok_or_else(|| "no red step".to_string())?;
        let (stored, bb_api, gh_api) = {
            let state = self.hosts.state();
            (state.stored.clone(), state.bb_api.clone(), state.gh_api.clone())
        };
        let problem = |problem: Problem| problem.id().to_string();
        match read.repo.host {
            Host::Bitbucket => {
                let client = bitbucket::Client { api: &bb_api, email: &stored.email, token: &stored.token };
                let tests = client.failed_tests(&read.repo, &run.id, &step.id);
                let lines = client.log(&read.repo, &run.id, &step.id).map_err(problem)?;
                Ok(RunLog { lines, tests })
            }
            Host::Github => {
                let token = github::gh_token().map_err(problem)?;
                let mut cache = github::Cache::default();
                let client = github::Client { api: &gh_api, token: &token, cache: &mut cache };
                let lines = client.log(&read.repo, &step.id).map_err(problem)?;
                Ok(RunLog { lines, tests: Vec::new() })
            }
        }
    }

    /// A page of the host, opened in the browser: `pr` (the branch's), `run` (its red step's when
    /// there is one), `ask` (pull request `id`, a review asked).
    pub fn hosts_open(self: &Arc<Self>, path: &str, what: &str, id: Option<u64>) -> Result<(), String> {
        let read = self.code_of(path)?;
        let repo = &read.repo;
        let url = match (what, repo.host) {
            ("pr", Host::Bitbucket) => bitbucket::Client::pr_page(repo, read.view.pr.as_ref().ok_or("no pull request")?.id),
            ("pr", Host::Github) => github::Client::pr_page(repo, read.view.pr.as_ref().ok_or("no pull request")?.id),
            ("ask", host) => {
                let id = id.filter(|id| read.view.asks.iter().any(|ask| ask.id == *id)).ok_or("no such review")?;
                match host {
                    Host::Bitbucket => bitbucket::Client::pr_page(repo, id),
                    Host::Github => github::Client::pr_page(repo, id),
                }
            }
            ("run", host) => {
                let run = read.view.run.as_ref().ok_or("no run")?;
                let step = run.failed_step();
                match host {
                    Host::Bitbucket => bitbucket::Client::run_page(repo, run.number, step.map(|step| step.id.as_str())),
                    Host::Github => github::Client::run_page(repo, &run.id, step.map(|step| (step.run, step.id.as_str()))),
                }
            }
            _ => return Err(format!("unknown page: {what}")),
        };
        self.open_url(&url)
    }

    /// The address of the page of a project's open pull request, for the clipboard.
    pub fn hosts_pr_page(&self, path: &str) -> Result<String, String> {
        let read = self.code_of(path)?;
        let pr = read.view.pr.as_ref().ok_or("no pull request")?.id;
        Ok(match read.repo.host {
            Host::Bitbucket => bitbucket::Client::pr_page(&read.repo, pr),
            Host::Github => github::Client::pr_page(&read.repo, pr),
        })
    }

    /// "Claude'a ver": a card at the top of the project's "Up next" with the run's red step, its
    /// failed tests or its log's last lines, the pull request and the run's page. Given by the
    /// window as a card is. The one written for that very step before is taken again while it is
    /// still up next and waits for no moment.
    pub fn hosts_card(self: &Arc<Self>, path: &str) -> Result<Card, String> {
        self.hosts_card_of(path, None)
    }

    /// `hosts_card`, only while the project's red run and step are those of `seen` (the host's own
    /// ids of both): a run made again since is another one.
    pub(super) fn hosts_card_of(self: &Arc<Self>, path: &str, seen: Option<(&str, &str)>) -> Result<Card, String> {
        let read = self.code_of(path)?;
        let run = read.view.run.clone().ok_or_else(|| "no run".to_string())?;
        let step = run.failed_step().cloned().ok_or_else(|| "no red step".to_string())?;
        if seen.is_some_and(|seen| seen != (run.id.as_str(), step.id.as_str())) {
            return Err(ANOTHER_RUN.into());
        }
        let mut cards = self.hosts.cards.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(card) = self.run_card(&cards, path, &run.id, &step.id).filter(|card| card.column == Column::Queued && card.schedule.is_none()) {
            return Ok(card);
        }
        let log = self.hosts_log_of(&read).unwrap_or(RunLog { lines: Vec::new(), tests: Vec::new() });
        let repo = &read.repo;
        let page = match repo.host {
            Host::Bitbucket => bitbucket::Client::run_page(repo, run.number, Some(&step.id)),
            Host::Github => github::Client::run_page(repo, &run.id, Some((step.run, &step.id))),
        };
        let title = t!("core.hosts.card.title", run = run.label, step = step.name);
        let mut note = String::new();
        note.push_str(&t!("core.hosts.card.branch", branch = read.view.branch, commit = run.commit));
        note.push('\n');
        if let Some(pr) = &read.view.pr {
            note.push_str(&t!("core.hosts.card.pr", id = pr.id, title = pr.title, from = pr.from, to = pr.to));
            note.push('\n');
        }
        let step_line = match &step.part {
            Some(part) => format!("{} › {part}", step.name),
            None => step.name.clone(),
        };
        note.push_str(&t!("core.hosts.card.step", step = step_line));
        note.push('\n');
        if !log.tests.is_empty() {
            note.push('\n');
            note.push_str(&t!("core.hosts.card.tests"));
            note.push('\n');
            for test in &log.tests {
                note.push_str(&format!("- {test}\n"));
            }
        } else if !log.lines.is_empty() {
            note.push('\n');
            note.push_str(&t!("core.hosts.card.log"));
            note.push_str("\n```\n");
            let from = log.lines.len().saturating_sub(40);
            for line in &log.lines[from..] {
                note.push_str(line);
                note.push('\n');
            }
            note.push_str("```\n");
        }
        note.push('\n');
        note.push_str(&t!("core.hosts.card.page", url = page));
        note.push('\n');
        note.push_str(&t!("core.hosts.card.ask"));
        let card = self.board_add(path, &title, &note, &[])?;
        cards.insert(path.to_string(), RunCard { run: run.id, step: step.id, card: card.id.clone() });
        self.board_move(&card.id, "queued", 0)?;
        Ok(self.board_state().into_iter().find(|kept| kept.id == card.id).unwrap_or(card))
    }
}

impl Core {
    /// The card written for this run and step of the project's, while the board holds it.
    fn run_card(&self, cards: &HashMap<String, RunCard>, path: &str, run: &str, step: &str) -> Option<Card> {
        let kept = cards.get(path).filter(|kept| kept.run == run && kept.step == step)?;
        self.board_state().into_iter().find(|card| card.id == kept.card && card.path == path)
    }

    /// The card of the project's red run as it stands, while its agent has it.
    pub(super) fn hosts_card_at_work(&self, path: &str) -> Option<Card> {
        let read = self.code_of(path).ok()?;
        let run = read.view.run.as_ref()?;
        let step = run.failed_step()?;
        let cards = self.hosts.cards.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        self.run_card(&cards, path, &run.id, &step.id).filter(|card| card.column == Column::Claude)
    }
}

/// A host's settings, to change.
fn host_settings_mut(inner: &mut Inner, host: Host) -> &mut HostSettings {
    match host {
        Host::Bitbucket => &mut inner.settings.integrations.bitbucket,
        Host::Github => &mut inner.settings.integrations.github,
    }
}

/// Whether each host is there to be read, for the snapshot: on and, for Bitbucket, a token kept.
pub(super) fn hosts_summary(inner: &Inner) -> HostsSummary {
    let own = &inner.settings.integrations;
    let (bitbucket, github) = (own.bitbucket.on && inner.bitbucket_token, own.github.on);
    HostsSummary { bitbucket, github, reading: (bitbucket || github) && !inner.hosts_read }
}

impl HostsSummary {
    fn has(self, host: Host) -> bool {
        match host {
            Host::Bitbucket => self.bitbucket,
            Host::Github => self.github,
        }
    }
}

/// Whether the project at `path` is still to be read: its host there to be read and the project
/// not turned off for it.
fn hosts_wanted(inner: &Inner, host: Host, path: &str) -> bool {
    let own = match host {
        Host::Bitbucket => &inner.settings.integrations.bitbucket,
        Host::Github => &inner.settings.integrations.github,
    };
    hosts_summary(inner).has(host) && !own.off.iter().any(|off| same_path(off, path))
}

/// The projects' views the windows get, by the listed order.
pub(super) fn code_views(inner: &Inner) -> Vec<CodeView> {
    let mut views: Vec<CodeView> = inner
        .code
        .values()
        .map(|read| {
            let own = match read.repo.host {
                Host::Bitbucket => &inner.settings.integrations.bitbucket,
                Host::Github => &inner.settings.integrations.github,
            };
            let mut view = read.view.clone();
            if !own.reviews {
                view.asks.clear();
            }
            view.hidden = view.run.as_ref().is_some_and(|run| matches!(run.state, RunState::Failed | RunState::Nostart)) && own.hidden.iter().any(|hidden| same_path(hidden, &view.path));
            view
        })
        .collect();
    views.sort_by(|a, b| a.path.cmp(&b.path));
    views
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// Bitbucket's token stays in its own file, readable by the user alone, and goes neither into
    /// the snapshot nor back to the windows but as its head.
    #[test]
    fn the_token_stays_in_its_own_file() {
        let tmp = tempfile::tempdir().unwrap();
        let settings_file = tmp.path().join("config").join("settings.json");
        let core = Core::new(
            CoreConfig {
                registry_dir: tmp.path().join("registry"),
                claude_dir: tmp.path().join("claude"),
                codex_home: tmp.path().join("codex"),
                antigravity_home: tmp.path().join("antigravity"),
                settings_file: settings_file.clone(),
                claude_settings: tmp.path().join("claude").join("settings.json"),
                legacy_registries: Vec::new(),
                title: "Pitwall".into(),
            },
            Arc::new(|_| {}),
        );
        fs::create_dir_all(settings_file.parent().unwrap()).unwrap();
        let token = "ATATT3xFfGF0secretsecretsecret";
        let stored = Stored { email: "me@example.com".into(), token: token.into(), uuid: "{u}".into(), name: "Me".into(), refused: false };
        core.bitbucket_save(&stored).unwrap();
        core.hosts.state().stored = stored;

        let file = settings_file.with_file_name(FILE);
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        let snapshot = serde_json::to_string(&core.snapshot()).unwrap();
        assert!(!snapshot.contains(token), "the snapshot holds no token");
        assert!(!fs::read_to_string(&settings_file).unwrap_or_default().contains(token), "the settings hold no token");
        let shown = serde_json::to_string(&core.bitbucket_view()).unwrap();
        assert!(!shown.contains(token), "the view holds its head alone");
        assert!(shown.contains("ATATT3xFfGF0se"));

        core.bitbucket_save(&Stored::default()).unwrap();
        assert!(!file.exists(), "disconnected, the file goes");
    }

    /// While a pull request's verdicts can't be read, the branch's run still shows and tells, the
    /// pull request stays as it was, and its approvals are told once, not again when they are back.
    #[test]
    fn a_pull_request_that_could_not_be_read_hides_no_run_and_is_told_once() {
        let tmp = tempfile::tempdir().unwrap();
        let told = Arc::new(Mutex::new(Vec::<String>::new()));
        let heard = Arc::clone(&told);
        let core = Core::new(
            CoreConfig {
                registry_dir: tmp.path().join("registry"),
                claude_dir: tmp.path().join("claude"),
                codex_home: tmp.path().join("codex"),
                antigravity_home: tmp.path().join("antigravity"),
                settings_file: tmp.path().join("config").join("settings.json"),
                claude_settings: tmp.path().join("claude").join("settings.json"),
                legacy_registries: Vec::new(),
                title: "Pitwall".into(),
            },
            Arc::new(move |event| {
                if let CoreEvent::Notify { body, .. } = event {
                    heard.lock().unwrap().push(body);
                }
            }),
        );
        // Nothing is asked of a real host.
        core.hosts.state().bb_api = "http://127.0.0.1:9".into();
        core.lock().bitbucket_token = true;
        core.lock().settings.integrations.bitbucket.notify = crate::settings::HostNotify { failed: true, green: false, review: true, done: true };
        let repo = Repo { host: Host::Bitbucket, owner: "me".into(), name: "app".into() };
        let take = |path: &str, approvals: Option<u32>, run: (&str, RunState)| {
            let pr = approvals.map(|approvals| Pr { id: 7, title: "Fix".into(), from: "main".into(), to: "dev".into(), approvals, changes: 0, draft: false });
            let run = hosts::Run { label: "CI".into(), number: 1, state: run.1, started: 0, ended: Some(1), previous: None, steps: Vec::new(), commit: "abc".into(), id: run.0.into() };
            let found = hosts::Found { pr_read: pr.is_some(), pr, run: Some(run), asks: Vec::new() };
            core.hosts_take(Target { path: path.into(), name: "app".into(), repo: repo.clone(), branch: "main".into(), run_only: false }, Ok(found), false);
            let view = core.lock().code[path].view.clone();
            (view.pr.map(|pr| pr.approvals), view.run.map(|run| run.state), std::mem::take(&mut *told.lock().unwrap()).len())
        };

        assert_eq!(take("/p/app", Some(0), ("1", RunState::Ok)), (Some(0), Some(RunState::Ok), 0));
        assert_eq!(take("/p/app", Some(1), ("1", RunState::Ok)), (Some(1), Some(RunState::Ok), 1), "approved");
        assert_eq!(take("/p/app", None, ("2", RunState::Failed)), (Some(1), Some(RunState::Failed), 1), "the red run is told");
        assert_eq!(take("/p/app", Some(1), ("2", RunState::Failed)), (Some(1), Some(RunState::Failed), 0), "nothing is told twice");
        // A first read: the run shows with no pull request, whose approvals are no news later.
        assert_eq!(take("/p/new", None, ("1", RunState::Failed)), (None, Some(RunState::Failed), 0));
        assert_eq!(take("/p/new", Some(2), ("1", RunState::Failed)), (Some(2), Some(RunState::Failed), 0));
        // Held for someone's go-ahead it is told of nowhere, and red before that, its end in green
        // still is news.
        core.lock().settings.integrations.bitbucket.notify.green = true;
        assert_eq!(take("/p/new", Some(2), ("2", RunState::Waiting)), (Some(2), Some(RunState::Waiting), 0));
        assert_eq!(take("/p/new", Some(2), ("2", RunState::Ok)), (Some(2), Some(RunState::Ok), 1));

        // Turned off while it was being read: its answer neither comes back nor is told of.
        let target = Target { path: "/p/app".into(), name: "app".into(), repo: repo.clone(), branch: "main".into(), run_only: false };
        core.lock().code.remove("/p/app");
        core.lock().settings.integrations.bitbucket.off.push("/p/app".into());
        core.hosts_take(target, Ok(hosts::Found::default()), false);
        assert!(!core.lock().code.contains_key("/p/app"));
    }
}
