//! Bitbucket Cloud's API 2.0, read with the user's API token and Atlassian e-mail (Basic auth;
//! the token's scopes `read:user` for `GET /user`, `read:repository`, `read:pullrequest`,
//! `read:pipeline`). Of a repository:
//! the branch's open pull request (title, branches, its reviewers' approvals), its newest pipeline
//! and that pipeline's steps, the open pull requests whose review was asked of the user, and,
//! when asked for, a step's log tail and the names of its failed tests.

use std::collections::HashMap;

use serde_json::Value;

use super::{enc, get, pr_or_kept, text_of, time_of, Ask, Auth, Found, Pr, Problem, Repo, Run, RunState, Step, StepState};

pub const API: &str = "https://api.bitbucket.org/2.0";

/// The steps of a pipeline that ended, by its uuid, its run and when that run ended
/// (`ended_key`): they no longer change until it is run again, which keeps its uuid.
#[derive(Default)]
pub struct Cache {
    steps: HashMap<String, Vec<Step>>,
}

impl Cache {
    fn keep(&mut self, key: String, steps: &[Step]) {
        if self.steps.len() > 40 {
            self.steps.clear();
        }
        self.steps.insert(key, steps.to_vec());
    }
}

/// A pipeline's run that ended: a rerun of its steps keeps its uuid but ends anew.
fn ended_key(pipeline: &Value) -> String {
    let run = pipeline.get("run_number").and_then(Value::as_u64).unwrap_or(1);
    format!("{}#{run}@{}", text_of(pipeline.get("uuid")), text_of(pipeline.get("completed_on")))
}

pub struct Client<'a> {
    pub api: &'a str,
    pub email: &'a str,
    pub token: &'a str,
}

/// Who the token is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Me {
    pub uuid: String,
    pub name: String,
}

/// A branch name that can go between a BBQL query's quotes as it is.
fn quotable(text: &str) -> bool {
    !text.is_empty() && !text.contains(['"', '\\']) && !text.chars().any(char::is_control)
}

impl Client<'_> {
    fn auth(&self) -> Auth<'_> {
        Auth::Basic(self.email, self.token)
    }

    fn json(&self, path: &str) -> Result<Value, Problem> {
        get(&format!("{}{path}", self.api), self.auth(), None)?.value.ok_or(Problem::Answer)
    }

    fn base(repo: &Repo) -> String {
        format!("/repositories/{}/{}", repo.owner, repo.name)
    }

    /// `GET /user`: the account the token is.
    pub fn me(&self) -> Result<Me, Problem> {
        let value = self.json("/user")?;
        let uuid = text_of(value.get("uuid"));
        if uuid.is_empty() {
            return Err(Problem::Answer);
        }
        let name = [text_of(value.get("display_name")), text_of(value.get("nickname")), text_of(value.get("username"))].into_iter().find(|name| !name.is_empty()).unwrap_or_default();
        Ok(Me { uuid, name })
    }

    /// The branch's pull request, its newest pipeline and, with `me`, the reviews asked of the user.
    ///
    /// `run_only`: its run alone, the pull request asked for nothing.
    pub fn read(&self, repo: &Repo, branch: &str, me: Option<&str>, run_only: bool, cache: &mut Cache) -> Result<Found, Problem> {
        let run = self.run(repo, branch, cache)?;
        let (pr, pr_read) = match run_only {
            true => (None, false),
            false if quotable(branch) => pr_or_kept(self.pr(repo, branch))?,
            false => (None, true),
        };
        let asks = match me {
            Some(me) if quotable(me) => self.asks(repo, me)?,
            _ => Vec::new(),
        };
        Ok(Found { pr, pr_read, run, asks })
    }

    fn pr(&self, repo: &Repo, branch: &str) -> Result<Option<Pr>, Problem> {
        let query = format!("source.branch.name=\"{branch}\" AND state=\"OPEN\"");
        let list = self.json(&format!("{}/pullrequests?q={}&pagelen=5&fields=%2Bvalues.participants", Self::base(repo), enc(&query)))?;
        let Some(found) = values(&list).into_iter().find(|pr| text_of(pr.pointer("/source/branch/name")) == branch) else {
            return Ok(None);
        };
        let id = found.get("id").and_then(Value::as_u64).ok_or(Problem::Answer)?;
        // A list that left the participants out: the pull request itself has them.
        let whole = if found.get("participants").is_some() {
            found.clone()
        } else {
            match self.json(&format!("{}/pullrequests/{id}", Self::base(repo))) {
                Err(problem) if problem.passing() => return Err(problem),
                whole => whole.unwrap_or_else(|_| found.clone()),
            }
        };
        let (approvals, changes) = verdicts(&whole);
        Ok(Some(Pr {
            id,
            title: text_of(whole.get("title")),
            from: branch.to_string(),
            to: text_of(whole.pointer("/destination/branch/name")),
            approvals,
            changes,
            draft: whole.get("draft").and_then(Value::as_bool).unwrap_or(false),
        }))
    }

    /// The open pull requests the user is a reviewer of and hasn't approved or asked changes of.
    fn asks(&self, repo: &Repo, me: &str) -> Result<Vec<Ask>, Problem> {
        let query = format!("state=\"OPEN\" AND reviewers.uuid=\"{me}\"");
        let list = self.json(&format!("{}/pullrequests?q={}&pagelen=20&fields=%2Bvalues.participants", Self::base(repo), enc(&query)))?;
        Ok(values(&list)
            .into_iter()
            .filter(|pr| text_of(pr.pointer("/author/uuid")) != me)
            .filter(|pr| {
                let mine = pr.get("participants").and_then(Value::as_array).into_iter().flatten().find(|who| text_of(who.pointer("/user/uuid")) == me);
                !mine.is_some_and(|who| who.get("approved").and_then(Value::as_bool).unwrap_or(false) || text_of(who.get("state")) == "changes_requested")
            })
            .filter_map(|pr| {
                Some(Ask {
                    id: pr.get("id")?.as_u64()?,
                    title: text_of(pr.get("title")),
                    author: text_of(pr.pointer("/author/display_name")),
                    at: time_of(pr.get("updated_on")).or_else(|| time_of(pr.get("created_on"))).unwrap_or(0),
                })
            })
            .collect())
    }

    /// The branch's newest pipeline: of the repository's newest, those of the branch (a push's or
    /// a pull request's); none there, asked of the branch alone.
    fn run(&self, repo: &Repo, branch: &str, cache: &mut Cache) -> Result<Option<Run>, Problem> {
        let base = format!("{}/pipelines/", Self::base(repo));
        let on_branch = |list: &Value| -> Vec<Value> { values(list).into_iter().filter(|p| text_of(p.pointer("/target/ref_name")) == branch || text_of(p.pointer("/target/source")) == branch).cloned().collect() };
        let mut mine = on_branch(&self.json(&format!("{base}?sort=-created_on&pagelen=30"))?);
        if mine.is_empty() {
            mine = on_branch(&self.json(&format!("{base}?target.ref_name={}&sort=-created_on&pagelen=10", enc(branch)))?);
        }
        mine.sort_by_key(|p| std::cmp::Reverse(time_of(p.get("created_on")).unwrap_or(0)));
        let Some(latest) = mine.first() else {
            return Ok(None);
        };
        let uuid = text_of(latest.get("uuid"));
        if uuid.is_empty() {
            return Err(Problem::Answer);
        }
        let done = text_of(latest.pointer("/state/name")) == "COMPLETED";
        let key = ended_key(latest);
        let mut steps = match cache.steps.get(&key) {
            Some(steps) if done => steps.clone(),
            _ => self.steps(&base, &uuid)?,
        };
        if done {
            cache.keep(key, &steps);
        }

        let green = mine.iter().skip(1).find(|p| text_of(p.pointer("/state/result/name")) == "SUCCESSFUL");
        let previous = green.and_then(length);
        // A running pipeline's steps fill by the last green one's.
        if !done {
            if let Some(green) = green {
                let id = text_of(green.get("uuid"));
                let key = ended_key(green);
                let old = match cache.steps.get(&key) {
                    Some(old) => Some(old.clone()),
                    None => self.steps(&base, &id).ok().inspect(|old| cache.keep(key, old)),
                };
                for step in &mut steps {
                    step.expected = old.iter().flatten().find(|old| old.name == step.name).and_then(|old| old.took);
                }
            }
        }

        let ran = steps.iter().any(|step| step.started.is_some());
        let state = match (text_of(latest.pointer("/state/name")).as_str(), text_of(latest.pointer("/state/result/name")).as_str()) {
            ("COMPLETED", "SUCCESSFUL") => RunState::Ok,
            ("COMPLETED", "FAILED" | "ERROR") if !ran => RunState::Nostart,
            ("COMPLETED", "FAILED" | "ERROR") => RunState::Failed,
            ("COMPLETED", _) => RunState::Stopped,
            _ if paused(latest) => RunState::Waiting,
            _ => RunState::Running,
        };
        let number = latest.get("build_number").and_then(Value::as_u64).unwrap_or(0);
        let started = time_of(latest.get("created_on")).unwrap_or(0);
        Ok(Some(Run {
            label: format!("Pipeline #{number}"),
            number,
            state,
            started,
            ended: if done { time_of(latest.get("completed_on")).or_else(|| length(latest).map(|took| started + took)) } else { None },
            previous,
            steps,
            commit: text_of(latest.pointer("/target/commit/hash")).chars().take(7).collect(),
            id: uuid,
        }))
    }

    fn steps(&self, base: &str, uuid: &str) -> Result<Vec<Step>, Problem> {
        let list = self.json(&format!("{base}{}/steps/?pagelen=100", enc(uuid)))?;
        Ok(values(&list)
            .into_iter()
            .enumerate()
            .map(|(n, step)| {
                let state = match (text_of(step.pointer("/state/name")).as_str(), text_of(step.pointer("/state/result/name")).as_str()) {
                    (_, "SUCCESSFUL") => StepState::Ok,
                    (_, "FAILED" | "ERROR") => StepState::Failed,
                    (_, "STOPPED" | "NOT_RUN" | "SKIPPED") | ("NOT_RUN", _) => StepState::Skipped,
                    ("IN_PROGRESS" | "RUNNING", _) => StepState::Running,
                    _ => StepState::Pending,
                };
                let started = time_of(step.get("started_on"));
                let ended = time_of(step.get("completed_on"));
                let took = step.get("duration_in_seconds").and_then(Value::as_u64).map(|seconds| seconds * 1000).filter(|_| ended.is_some()).or_else(|| Some(ended?.saturating_sub(started?)));
                let name = text_of(step.get("name"));
                Step {
                    name: if name.is_empty() { format!("#{}", n + 1) } else { name },
                    state,
                    started,
                    took,
                    expected: None,
                    part: None,
                    id: text_of(step.get("uuid")),
                    run: 0,
                }
            })
            .collect())
    }

    /// The last lines of a step's log.
    pub fn log(&self, repo: &Repo, pipeline: &str, step: &str) -> Result<Vec<String>, Problem> {
        super::log_tail(&format!("{}{}/pipelines/{}/steps/{}/log", self.api, Self::base(repo), enc(pipeline), enc(step)), self.auth())
    }

    /// The names of a step's failed tests, when its pipeline wrote a test report (JUnit); none
    /// when it didn't, or the report can't be read.
    pub fn failed_tests(&self, repo: &Repo, pipeline: &str, step: &str) -> Vec<String> {
        let path = format!("{}/pipelines/{}/steps/{}/test_reports/test_cases?pagelen=100", Self::base(repo), enc(pipeline), enc(step));
        let Ok(list) = self.json(&path) else {
            return Vec::new();
        };
        values(&list)
            .into_iter()
            .filter(|case| matches!(text_of(case.get("status")).to_ascii_uppercase().as_str(), "FAILED" | "ERROR"))
            .filter_map(|case| [text_of(case.get("fully_qualified_name")), text_of(case.get("name"))].into_iter().find(|name| !name.is_empty()))
            .take(20)
            .collect()
    }

    /// Pages of the host for what was read.
    pub fn pr_page(repo: &Repo, id: u64) -> String {
        format!("{}/pull-requests/{id}", repo.page())
    }

    pub fn run_page(repo: &Repo, number: u64, step: Option<&str>) -> String {
        match step {
            Some(step) => format!("{}/pipelines/results/{number}/steps/{}", repo.page(), enc(step)),
            None => format!("{}/pipelines/results/{number}", repo.page()),
        }
    }
}

fn values(list: &Value) -> Vec<&Value> {
    list.get("values").and_then(Value::as_array).map(|values| values.iter().collect()).unwrap_or_default()
}

/// A pipeline under way stands at a step someone has to start by hand (its state's stage).
fn paused(pipeline: &Value) -> bool {
    text_of(pipeline.pointer("/state/stage/name")) == "PAUSED"
}

/// How long a pipeline ran (ms).
fn length(pipeline: &Value) -> Option<u64> {
    pipeline.get("duration_in_seconds").and_then(Value::as_u64).map(|seconds| seconds * 1000).or_else(|| Some(time_of(pipeline.get("completed_on"))?.saturating_sub(time_of(pipeline.get("created_on"))?)))
}

/// A pull request's reviewers who approved it, and who asked for changes.
fn verdicts(pr: &Value) -> (u32, u32) {
    let people = pr.get("participants").and_then(Value::as_array).into_iter().flatten();
    people.fold((0, 0), |(yes, change), who| {
        if who.get("approved").and_then(Value::as_bool).unwrap_or(false) {
            (yes + 1, change)
        } else if text_of(who.get("state")) == "changes_requested" {
            (yes, change + 1)
        } else {
            (yes, change)
        }
    })
}
