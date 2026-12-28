//! GitHub's REST API, read with the token of the user's own `gh` session (`gh auth token`), asked
//! for each read and never kept: Pitwall stores no GitHub token. Of a repository: the branch's
//! newest workflow runs (one commit's, each workflow's newest) and their jobs, its open pull
//! request and that pull request's reviews; across the account, the pull requests whose review
//! was asked of the user (`user-review-requested:@me`). Answers are asked again with their `ETag`,
//! and a 304 costs nothing of GitHub's limit.

use std::collections::HashMap;
use std::time::Duration;

use serde_json::Value;

use super::{enc, get, pr_or_kept, text_of, time_of, Ask, Auth, Found, Pr, Problem, Repo, Run, RunState, Step, StepState};

pub const API: &str = "https://api.github.com";
const GH_LIMIT: Duration = Duration::from_secs(10);
const ETAGS_MAX: usize = 400;

/// What GitHub answered last, by address, for the next conditional request; and the jobs of runs
/// that ended, by the run and its attempt: a run re-run keeps its id and runs its jobs again.
/// In memory only.
#[derive(Default)]
pub struct Cache {
    etags: HashMap<String, (String, Value)>,
    jobs: HashMap<(u64, u64), Vec<Step>>,
}

pub struct Client<'a> {
    pub api: &'a str,
    pub token: &'a str,
    pub cache: &'a mut Cache,
}

/// What Settings shows of `gh`: whether it is there, its version, the account it is signed in
/// with and whether its token may read private repositories (`repo`).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gh {
    pub found: bool,
    pub version: Option<String>,
    pub login: Option<String>,
    pub repo: bool,
}

fn gh_program() -> Option<std::path::PathBuf> {
    crate::process::terminal_program("gh")
}

/// The token of the user's `gh` session for github.com, asked of `gh` now and never kept.
pub fn gh_token() -> Result<String, Problem> {
    let gh = gh_program().ok_or(Problem::NoGh)?;
    let mut command = crate::process::terminal_command(&gh, &[("GH_PROMPT_DISABLED", "1")]);
    command.args(["auth", "token", "--hostname", "github.com"]).stdin(std::process::Stdio::null());
    let output = crate::process::output_within(&mut command, GH_LIMIT).map_err(|_| Problem::NoGh)?;
    let token = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if !output.status.success() || token.is_empty() || token.len() > 400 || !token.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(Problem::Token);
    }
    Ok(token)
}

/// `gh --version` and `gh auth status`, read for Settings: never the token.
pub fn gh_status() -> Gh {
    let Some(gh) = gh_program() else {
        return Gh::default();
    };
    let run = |args: &[&str]| -> String {
        let mut command = crate::process::terminal_command(&gh, &[("GH_PROMPT_DISABLED", "1")]);
        command.args(args).stdin(std::process::Stdio::null());
        crate::process::output_within(&mut command, GH_LIMIT).map(|output| format!("{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))).unwrap_or_default()
    };
    let version = run(&["--version"]).lines().next().and_then(|line| line.strip_prefix("gh version ")).and_then(|rest| rest.split_whitespace().next()).map(str::to_owned);
    let status = run(&["auth", "status", "--hostname", "github.com"]);
    let login = status.lines().find_map(|line| {
        let rest = line.split_once(" account ")?.1;
        let name = rest.split_whitespace().next()?;
        name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-').then(|| name.to_string())
    });
    let repo = status.lines().filter(|line| line.contains("Token scopes")).any(|line| line.contains("'repo'"));
    Gh { found: true, version, login, repo }
}

/// The fields read of GitHub's answers, at any depth. Of 50 runs or pull requests the rest (whole
/// repositories, authors, a page of addresses each) is megabytes, held for as long as the answer is.
const FIELDS: [&str; 29] = [
    "base", "completed_at", "conclusion", "created_at", "draft", "event", "head", "head_branch", "head_sha", "id", "items", "jobs", "login", "name", "number", "ref", "repository_url",
    "run_attempt", "run_number", "run_started_at", "started_at", "state", "status", "steps", "title", "updated_at", "user", "workflow_id", "workflow_runs",
];

/// An answer cut to `FIELDS`.
fn slim(value: Value) -> Value {
    match value {
        Value::Array(list) => Value::Array(list.into_iter().map(slim).collect()),
        Value::Object(map) => Value::Object(map.into_iter().filter(|(key, _)| FIELDS.contains(&key.as_str())).map(|(key, value)| (key, slim(value))).collect()),
        plain => plain,
    }
}

impl Client<'_> {
    /// A GET of `path`, asked again with what was last answered there: a 304 is that answer.
    fn json(&mut self, path: &str) -> Result<Value, Problem> {
        let url = format!("{}{path}", self.api);
        let known = self.cache.etags.get(&url).map(|(etag, _)| etag.clone());
        let reply = get(&url, Auth::Bearer(self.token), known.as_deref())?;
        match reply.value {
            Some(value) => {
                let value = slim(value);
                if let Some(etag) = reply.etag {
                    if self.cache.etags.len() > ETAGS_MAX {
                        self.cache.etags.clear();
                    }
                    self.cache.etags.insert(url, (etag, value.clone()));
                }
                Ok(value)
            }
            None => self.cache.etags.get(&url).map(|(_, value)| value.clone()).ok_or(Problem::Answer),
        }
    }

    fn base(repo: &Repo) -> String {
        format!("/repos/{}/{}", repo.owner, repo.name)
    }

    /// The branch's runs and its pull request; the asks come from `asks`, across the account.
    ///
    /// `run_only`: its run alone, the pull request asked for nothing.
    pub fn read(&mut self, repo: &Repo, branch: &str, run_only: bool) -> Result<Found, Problem> {
        let run = self.run(repo, branch)?;
        let (pr, pr_read) = if run_only { (None, false) } else { pr_or_kept(self.pr(repo, branch))? };
        Ok(Found { pr, pr_read, run, asks: Vec::new() })
    }

    fn pr(&mut self, repo: &Repo, branch: &str) -> Result<Option<Pr>, Problem> {
        let list = self.json(&format!("{}/pulls?head={}&state=open&per_page=5", Self::base(repo), enc(&format!("{}:{branch}", repo.owner))))?;
        let Some(found) = list.as_array().into_iter().flatten().find(|pr| text_of(pr.pointer("/head/ref")) == branch).cloned() else {
            return Ok(None);
        };
        let id = found.get("number").and_then(Value::as_u64).ok_or(Problem::Answer)?;
        // A token that may not read them leaves the pull request without verdicts.
        let reviews = match self.json(&format!("{}/pulls/{id}/reviews?per_page=100", Self::base(repo))) {
            Err(problem) if problem.passing() => return Err(problem),
            reviews => reviews.unwrap_or(Value::Null),
        };
        // Each reviewer's latest verdict.
        let mut last: HashMap<String, String> = HashMap::new();
        for review in reviews.as_array().into_iter().flatten() {
            let state = text_of(review.get("state"));
            if matches!(state.as_str(), "APPROVED" | "CHANGES_REQUESTED" | "DISMISSED") {
                last.insert(text_of(review.pointer("/user/login")), state);
            }
        }
        Ok(Some(Pr {
            id,
            title: text_of(found.get("title")),
            from: branch.to_string(),
            to: text_of(found.pointer("/base/ref")),
            approvals: last.values().filter(|state| *state == "APPROVED").count() as u32,
            changes: last.values().filter(|state| *state == "CHANGES_REQUESTED").count() as u32,
            draft: found.get("draft").and_then(Value::as_bool).unwrap_or(false),
        }))
    }

    /// The branch's newest commit's runs, each workflow's newest, as one run whose steps are all
    /// their jobs. Only the runs a commit set off: GitHub's own (Dependabot's updates, its
    /// `dynamic` runs) and those on a timer come week after week on the same head commit, and
    /// counted with its CI they stretched the run over weeks and hid the CI behind them.
    fn run(&mut self, repo: &Repo, branch: &str) -> Result<Option<Run>, Problem> {
        let list = self.json(&format!("{}/actions/runs?branch={}&per_page=100&exclude_pull_requests=true", Self::base(repo), enc(branch)))?;
        let runs: Vec<&Value> = list
            .get("workflow_runs")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter(|run| text_of(run.get("head_branch")) == branch && !matches!(text_of(run.get("conclusion")).as_str(), "skipped" | "neutral") && !matches!(text_of(run.get("event")).as_str(), "dynamic" | "schedule"))
            .collect();
        let Some(head) = runs.first().map(|run| text_of(run.get("head_sha"))) else {
            return Ok(None);
        };
        // Each workflow's newest run of that commit.
        let mut group: Vec<&Value> = Vec::new();
        for run in runs.iter().filter(|run| text_of(run.get("head_sha")) == head) {
            let workflow = run.get("workflow_id").and_then(Value::as_u64);
            if !group.iter().any(|kept| kept.get("workflow_id").and_then(Value::as_u64) == workflow) {
                group.push(run);
            }
        }
        let states: Vec<RunState> = group.iter().map(|run| run_state(run)).collect();
        let state = [RunState::Failed, RunState::Nostart, RunState::Running, RunState::Waiting, RunState::Stopped].into_iter().find(|state| states.contains(state)).unwrap_or(RunState::Ok);
        let done = states.iter().all(|state| state.over());

        // The last green run of each workflow: the branch's earlier commits'.
        let greens: Vec<&Value> = group
            .iter()
            .filter_map(|run| {
                let workflow = run.get("workflow_id").and_then(Value::as_u64);
                runs.iter().find(|old| text_of(old.get("head_sha")) != head && old.get("workflow_id").and_then(Value::as_u64) == workflow && text_of(old.get("conclusion")) == "success").copied()
            })
            .collect();
        let previous = greens.iter().filter_map(|run| run_length(run)).max();

        let mut steps: Vec<Step> = Vec::new();
        for run in &group {
            let id = run.get("id").and_then(Value::as_u64).ok_or(Problem::Answer)?;
            steps.extend(self.jobs(repo, id, attempt(run), run_state(run).over())?);
        }
        if !done {
            let mut old: Vec<Step> = Vec::new();
            for run in &greens {
                if let Some(id) = run.get("id").and_then(Value::as_u64) {
                    old.extend(self.jobs(repo, id, attempt(run), true).unwrap_or_default());
                }
            }
            for step in &mut steps {
                step.expected = old.iter().find(|old| old.name == step.name).and_then(|old| old.took);
            }
        }

        let lead = group.iter().zip(&states).find(|(_, run_state)| **run_state == state).map(|(run, _)| *run).unwrap_or(group[0]);
        let started = group.iter().filter_map(|run| time_of(run.get("run_started_at")).or_else(|| time_of(run.get("created_at")))).min().unwrap_or(0);
        let ended = done.then(|| group.iter().filter_map(|run| time_of(run.get("updated_at"))).max()).flatten();
        let name = text_of(lead.get("name"));
        Ok(Some(Run {
            label: if name.is_empty() { "CI".into() } else { name },
            number: lead.get("run_number").and_then(Value::as_u64).unwrap_or(0),
            state,
            started,
            ended,
            previous,
            steps,
            commit: head.chars().take(7).collect(),
            id: lead.get("id").and_then(Value::as_u64).unwrap_or(0).to_string(),
        }))
    }

    /// A run's jobs as steps, of its attempt; `done`: that attempt ended, so they are kept and not
    /// asked again. A running attempt is always asked.
    fn jobs(&mut self, repo: &Repo, run: u64, attempt: u64, done: bool) -> Result<Vec<Step>, Problem> {
        if let Some(steps) = self.cache.jobs.get(&(run, attempt)).filter(|_| done) {
            return Ok(steps.clone());
        }
        let list = self.json(&format!("{}/actions/runs/{run}/jobs?per_page=100", Self::base(repo)))?;
        let steps: Vec<Step> = list
            .get("jobs")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            // A job its workflow skipped (a matrix's or a condition's) ran nothing: no sector.
            .filter(|job| text_of(job.get("conclusion")) != "skipped")
            .map(|job| {
                let state = match (text_of(job.get("status")).as_str(), text_of(job.get("conclusion")).as_str()) {
                    ("completed", "success") => StepState::Ok,
                    ("completed", "failure" | "timed_out" | "startup_failure") => StepState::Failed,
                    ("completed", _) => StepState::Skipped,
                    ("in_progress", _) => StepState::Running,
                    _ => StepState::Pending,
                };
                let started = time_of(job.get("started_at"));
                let ended = time_of(job.get("completed_at"));
                let part = job.get("steps").and_then(Value::as_array).into_iter().flatten().find(|step| text_of(step.get("conclusion")) == "failure").map(|step| text_of(step.get("name")));
                Step {
                    name: text_of(job.get("name")),
                    state,
                    started,
                    took: started.zip(ended).map(|(started, ended)| ended.saturating_sub(started)),
                    expected: None,
                    part: part.filter(|part| !part.is_empty()),
                    id: job.get("id").and_then(Value::as_u64).unwrap_or(0).to_string(),
                    run,
                }
            })
            .collect();
        if done {
            if self.cache.jobs.len() > 60 {
                self.cache.jobs.clear();
            }
            self.cache.jobs.insert((run, attempt), steps.clone());
        }
        Ok(steps)
    }

    /// The open pull requests whose review was asked of the user by name (not of a team they are
    /// in), by repository: `owner/name` as GitHub writes it, lowercased.
    pub fn asks(&mut self) -> Result<HashMap<String, Vec<Ask>>, Problem> {
        let query = "is:pr is:open archived:false user-review-requested:@me";
        let list = self.json(&format!("/search/issues?q={}&per_page=50", enc(query)))?;
        let mut found: HashMap<String, Vec<Ask>> = HashMap::new();
        for item in list.get("items").and_then(Value::as_array).into_iter().flatten() {
            let repo = text_of(item.get("repository_url")).rsplitn(3, '/').take(2).collect::<Vec<_>>().into_iter().rev().collect::<Vec<_>>().join("/").to_ascii_lowercase();
            let Some(id) = item.get("number").and_then(Value::as_u64) else {
                continue;
            };
            found.entry(repo).or_default().push(Ask {
                id,
                title: text_of(item.get("title")),
                author: text_of(item.pointer("/user/login")),
                at: time_of(item.get("updated_at")).or_else(|| time_of(item.get("created_at"))).unwrap_or(0),
            });
        }
        Ok(found)
    }

    /// The last lines of a job's log.
    pub fn log(&self, repo: &Repo, job: &str) -> Result<Vec<String>, Problem> {
        if job.is_empty() || !job.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(Problem::NotFound);
        }
        super::log_tail(&format!("{}{}/actions/jobs/{job}/logs", self.api, Self::base(repo)), Auth::Bearer(self.token))
    }

    pub fn pr_page(repo: &Repo, id: u64) -> String {
        format!("{}/pull/{id}", repo.page())
    }

    pub fn run_page(repo: &Repo, run: &str, job: Option<(u64, &str)>) -> String {
        match job {
            Some((run, job)) if !job.is_empty() => format!("{}/actions/runs/{run}/job/{job}", repo.page()),
            _ => format!("{}/actions/runs/{run}", repo.page()),
        }
    }
}

fn run_state(run: &Value) -> RunState {
    match (text_of(run.get("status")).as_str(), text_of(run.get("conclusion")).as_str()) {
        ("completed", "success") => RunState::Ok,
        ("completed", "failure" | "timed_out") => RunState::Failed,
        ("completed", "startup_failure") => RunState::Nostart,
        ("completed", _) => RunState::Stopped,
        // Its next job waits for an environment's approval.
        ("waiting", _) => RunState::Waiting,
        _ => RunState::Running,
    }
}

/// Which attempt of a run this is: 1, and one more each time it was re-run.
fn attempt(run: &Value) -> u64 {
    run.get("run_attempt").and_then(Value::as_u64).unwrap_or(1)
}

fn run_length(run: &Value) -> Option<u64> {
    let started = time_of(run.get("run_started_at")).or_else(|| time_of(run.get("created_at")))?;
    Some(time_of(run.get("updated_at"))?.saturating_sub(started))
}
