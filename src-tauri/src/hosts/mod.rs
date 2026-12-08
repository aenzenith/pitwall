//! Bitbucket and GitHub, read for the listed projects whose remote is on one of them (the
//! checkpoint: `core/hosts.rs`): of the branch checked out, its open pull request, its latest CI run
//! (Bitbucket's pipeline, GitHub's workflow runs) with each job as a step, and the pull requests
//! whose review was asked of the user. Nothing is written to either. What is read is held in the
//! core's memory alone; a red step's log is read when the user opens a run's details.
//!
//! The remote is turned into a host, an owner and a repository (`repo_of`) only for
//! `bitbucket.org` and `github.com`, each name held to letters, digits, `.`, `_` and `-`, and a
//! branch goes into an address percent-encoded (`enc`): nothing read from a repository becomes a
//! path of an address by itself.

pub mod bitbucket;
pub mod github;

use std::io::Read;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use ureq::http::HeaderValue;

const USER_AGENT: &str = "Pitwall";
const TIMEOUT: Duration = Duration::from_secs(20);
/// A log is streamed for its tail in no more time than this.
const LOG_TIMEOUT: Duration = Duration::from_secs(45);
/// What an answer may be at most; a log is read through to its end up to this.
const REPLY_BYTES: u64 = 16 * 1024 * 1024;
const LOG_BYTES: u64 = 128 * 1024 * 1024;
/// The end of a log asked for (a `Range` of its last bytes), and the lines kept of it.
const TAIL_BYTES: usize = 96 * 1024;
pub const TAIL_LINES: usize = 60;

/// A code host Pitwall reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Host {
    Bitbucket,
    Github,
}

impl Host {
    pub const ALL: [Host; 2] = [Host::Bitbucket, Host::Github];

    pub fn id(self) -> &'static str {
        match self {
            Host::Bitbucket => "bitbucket",
            Host::Github => "github",
        }
    }

    pub fn parse(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|host| host.id() == id)
    }

    /// Its web address, where a repository's pages are.
    pub fn web(self) -> &'static str {
        match self {
            Host::Bitbucket => "https://bitbucket.org",
            Host::Github => "https://github.com",
        }
    }
}

/// A repository on a code host: `owner` is Bitbucket's workspace or GitHub's owner.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Repo {
    pub host: Host,
    pub owner: String,
    pub name: String,
}

impl Repo {
    /// Its page: `https://github.com/me/app`.
    pub fn page(&self) -> String {
        format!("{}/{}/{}", self.host.web(), self.owner, self.name)
    }
}

/// A name of an owner or a repository as both hosts allow them, and nothing that would step out
/// of its place in an address.
fn plain(name: &str) -> bool {
    !name.is_empty() && name.len() <= 100 && name != "." && name != ".." && name.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
}

/// The repository a remote's address names, on Bitbucket or GitHub; none for any other host, or
/// for an address whose path isn't `owner/name`.
pub fn repo_of(remote: &str) -> Option<Repo> {
    let web = crate::links::web_url(remote)?;
    let rest = web.strip_prefix("https://")?;
    let (host, path) = rest.split_once('/')?;
    let host = match host.to_ascii_lowercase().as_str() {
        "bitbucket.org" | "www.bitbucket.org" => Host::Bitbucket,
        "github.com" | "www.github.com" => Host::Github,
        _ => return None,
    };
    let mut parts = path.split('/');
    let (owner, name) = (parts.next()?, parts.next()?);
    if parts.next().is_some() || !plain(owner) || !plain(name) {
        return None;
    }
    Some(Repo { host, owner: owner.to_string(), name: name.to_string() })
}

/// `text` percent-encoded for a part of an address: every byte but the unreserved ones.
pub fn enc(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Why a read failed: a fixed reason, never the host's own text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Problem {
    /// The host turned the token down (401), or GitHub's `gh` isn't signed in.
    Token,
    /// The token may not read this (403 without a rate limit): a scope it wasn't given.
    Scope,
    NotFound,
    /// Rate limited until this moment (ms).
    Limited(u64),
    Server,
    Network,
    Timeout,
    /// An answer that doesn't read as one.
    Answer,
    /// Off, or not connected: nothing was asked.
    Off,
    /// GitHub's CLI isn't installed.
    NoGh,
}

impl Problem {
    pub fn id(self) -> &'static str {
        match self {
            Problem::Token => "token",
            Problem::Scope => "scope",
            Problem::NotFound => "notFound",
            Problem::Limited(_) => "limited",
            Problem::Server => "server",
            Problem::Network => "network",
            Problem::Timeout => "timeout",
            Problem::Answer => "answer",
            Problem::Off => "off",
            Problem::NoGh => "noGh",
        }
    }
}

/// How a request shows who asks: Bitbucket's API token with its Atlassian e-mail, GitHub's
/// token as `gh` gives it. Marked sensitive, never logged.
#[derive(Clone, Copy)]
pub enum Auth<'a> {
    Basic(&'a str, &'a str),
    Bearer(&'a str),
}

impl Auth<'_> {
    fn header(self) -> Result<HeaderValue, Problem> {
        use base64::Engine;
        let text = match self {
            Auth::Basic(user, token) => format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{user}:{token}"))),
            Auth::Bearer(token) => format!("Bearer {token}"),
        };
        let mut value = HeaderValue::from_str(&text).map_err(|_| Problem::Token)?;
        value.set_sensitive(true);
        Ok(value)
    }
}

fn agent(timeout: Duration) -> ureq::Agent {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};
    // The system's TLS and trust store, as for Claude's limits (`usage.rs`).
    let tls = TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build();
    ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .user_agent(USER_AGENT)
        .build()
        .into()
}

/// One answer: its JSON, or none for a 304 (what was read with `etag` still holds), and its
/// `ETag`.
pub struct Reply {
    pub value: Option<Value>,
    pub etag: Option<String>,
}

/// A GET of `url`, waited for and never made again; with `etag`, a conditional one (GitHub's
/// 304 costs nothing of its limit). A redirect isn't followed.
pub fn get(url: &str, auth: Auth<'_>, etag: Option<&str>) -> Result<Reply, Problem> {
    let mut request = agent(TIMEOUT).get(url).header("authorization", auth.header()?).header("accept", accept(url));
    if let Some(etag) = etag {
        request = request.header("if-none-match", etag);
    }
    let mut answer = match request.call() {
        Ok(answer) => answer,
        Err(ureq::Error::Timeout(_)) => return Err(Problem::Timeout),
        Err(_) => return Err(Problem::Network),
    };
    let etag = answer.headers().get("etag").and_then(|value| value.to_str().ok()).map(str::to_owned);
    match answer.status().as_u16() {
        200..=299 => {
            let body = answer.body_mut().with_config().limit(REPLY_BYTES).read_to_string().map_err(|_| Problem::Network)?;
            let value = serde_json::from_str(&body).map_err(|_| Problem::Answer)?;
            Ok(Reply { value: Some(value), etag })
        }
        304 => Ok(Reply { value: None, etag }),
        status => Err(refusal(status, answer.headers())),
    }
}

/// GitHub's API takes its own media type; Bitbucket plain JSON.
fn accept(url: &str) -> &'static str {
    if url.contains("api.github.com") || url.contains("/github/") {
        "application/vnd.github+json"
    } else {
        "application/json"
    }
}

/// What a status other than a success says, with the rate limit's headers of both hosts.
fn refusal(status: u16, headers: &ureq::http::HeaderMap) -> Problem {
    let header = |name: &str| headers.get(name).and_then(|value| value.to_str().ok()).and_then(|value| value.trim().parse::<u64>().ok());
    let now = crate::registry::now_ms();
    let limited = |wait: Option<u64>| Problem::Limited(now + wait.unwrap_or(60_000).clamp(10_000, 60 * 60_000));
    match status {
        401 => Problem::Token,
        // GitHub says a limit ran out with a 403 or a 429 and its headers.
        403 | 429 if header("x-ratelimit-remaining") == Some(0) => limited(header("x-ratelimit-reset").map(|at| (at * 1000).saturating_sub(now))),
        403 if header("retry-after").is_some() => limited(header("retry-after").map(|seconds| seconds * 1000)),
        429 => limited(header("retry-after").map(|seconds| seconds * 1000)),
        403 => Problem::Scope,
        404 | 410 => Problem::NotFound,
        500..=599 => Problem::Server,
        _ => Problem::Answer,
    }
}

/// The last lines of a log at `url`: its last bytes asked for (`Range`), else read through to its
/// end. A redirect is followed once, to a place that gets no token (where the host keeps its logs).
/// Colours and GitHub's timestamps are taken off; at most `TAIL_LINES` lines.
pub fn log_tail(url: &str, auth: Auth<'_>) -> Result<Vec<String>, Problem> {
    let agent = agent(LOG_TIMEOUT);
    let range = format!("bytes=-{TAIL_BYTES}");
    let call = |request: ureq::RequestBuilder<ureq::typestate::WithoutBody>| match request.call() {
        Ok(answer) => Ok(answer),
        Err(ureq::Error::Timeout(_)) => Err(Problem::Timeout),
        Err(_) => Err(Problem::Network),
    };
    let mut answer = call(agent.get(url).header("authorization", auth.header()?).header("range", &range))?;
    let status = answer.status().as_u16();
    if matches!(status, 301 | 302 | 303 | 307 | 308) {
        let to = answer.headers().get("location").and_then(|value| value.to_str().ok()).map(str::to_owned).ok_or(Problem::Answer)?;
        if !to.starts_with("https://") {
            return Err(Problem::Answer);
        }
        answer = call(agent.get(&to).header("range", &range))?;
    }
    let status = answer.status().as_u16();
    if !(200..=299).contains(&status) {
        return Err(refusal(status, answer.headers()));
    }
    // A 206 is the tail already; a 200 is the whole log, read through keeping its end.
    let mut reader = answer.body_mut().with_config().limit(LOG_BYTES).reader();
    let mut kept: Vec<u8> = Vec::new();
    let mut chunk = vec![0u8; 64 * 1024];
    loop {
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                kept.extend_from_slice(&chunk[..n]);
                if kept.len() > TAIL_BYTES * 2 {
                    kept.drain(..kept.len() - TAIL_BYTES);
                }
            }
            Err(_) if !kept.is_empty() => break,
            Err(_) => return Err(Problem::Network),
        }
    }
    Ok(tail_lines(&String::from_utf8_lossy(&kept), TAIL_LINES))
}

/// The last `most` lines of `text` worth reading: colours and a leading ISO timestamp taken off,
/// trailing blank ones dropped first.
pub fn tail_lines(text: &str, most: usize) -> Vec<String> {
    let mut lines: Vec<String> = text.lines().map(clean_line).collect();
    while lines.last().is_some_and(|line| line.trim().is_empty()) {
        lines.pop();
    }
    if lines.len() > most {
        lines.drain(..lines.len() - most);
    }
    lines
}

fn clean_line(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            // CSI: ESC [ … final byte.
            if chars.peek() == Some(&'[') {
                chars.next();
                for next in chars.by_ref() {
                    if ('@'..='~').contains(&next) {
                        break;
                    }
                }
            }
            continue;
        }
        if c == '\r' || (c.is_control() && c != '\t') {
            continue;
        }
        out.push(c);
    }
    // GitHub's `2026-12-06T17:22:01.1234567Z ` in front of each line, looked for in bytes: a line
    // of a log may hold any letter right after a date of its own.
    let bytes = out.as_bytes();
    if bytes.len() > 29 && bytes[4] == b'-' && bytes[10] == b'T' {
        if let Some(at) = bytes[..29].windows(2).position(|pair| pair == b"Z ") {
            return out[at + 2..].chars().take(400).collect();
        }
    }
    out.chars().take(400).collect()
}

/// An ISO 8601 time as ms since the epoch.
pub fn time_of(value: Option<&Value>) -> Option<u64> {
    let text = value?.as_str()?;
    chrono::DateTime::parse_from_rfc3339(text).ok().and_then(|at| u64::try_from(at.timestamp_millis()).ok())
}

pub fn text_of(value: Option<&Value>) -> String {
    value.and_then(Value::as_str).map(|text| text.chars().filter(|c| !c.is_control()).take(300).collect()).unwrap_or_default()
}

/* ---------- what is read ---------- */

/// A branch's open pull request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pr {
    pub id: u64,
    pub title: String,
    pub from: String,
    pub to: String,
    /// Reviewers who approved it, and who asked for changes.
    pub approvals: u32,
    pub changes: u32,
    pub draft: bool,
}

/// Where a run stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum RunState {
    Running,
    Ok,
    Failed,
    /// Ended without starting a job: a workflow file that doesn't parse, GitHub's `startup_failure`.
    Nostart,
    /// Stopped by someone, or cancelled.
    Stopped,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum StepState {
    Pending,
    Running,
    Ok,
    Failed,
    Skipped,
}

/// One job of a run: Bitbucket's step, GitHub's job (a matrix's each one of its own).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Step {
    pub name: String,
    pub state: StepState,
    pub started: Option<u64>,
    /// How long it ran (ms), once it ended.
    pub took: Option<u64>,
    /// How long it took in the last green run (ms): a running step fills by it.
    pub expected: Option<u64>,
    /// GitHub: the job's step that failed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part: Option<String>,
    /// The host's own id of it (Bitbucket's step uuid, GitHub's job id), for its log.
    #[serde(skip)]
    pub id: String,
    /// GitHub: the run it is a job of.
    #[serde(skip)]
    pub run: u64,
}

/// A branch's latest run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Run {
    /// "Pipeline #412", or the workflow's name.
    pub label: String,
    pub number: u64,
    pub state: RunState,
    pub started: u64,
    pub ended: Option<u64>,
    /// How long the last green run of the branch took (ms): the delta, and a running one's end.
    pub previous: Option<u64>,
    pub steps: Vec<Step>,
    /// The commit it ran for, short.
    pub commit: String,
    /// Bitbucket's pipeline uuid; GitHub's run id (the first run's when several are one).
    #[serde(skip)]
    pub id: String,
}

impl Run {
    pub fn took(&self) -> Option<u64> {
        self.ended.map(|ended| ended.saturating_sub(self.started))
    }

    /// The step that failed first.
    pub fn failed_step(&self) -> Option<&Step> {
        self.steps.iter().find(|step| step.state == StepState::Failed)
    }
}

/// A pull request whose review was asked of the user, not yet given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ask {
    pub id: u64,
    pub title: String,
    pub author: String,
    pub at: u64,
}

/// What one read of a repository found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    pub pr: Option<Pr>,
    pub run: Option<Run>,
    pub asks: Vec<Ask>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A remote becomes a repository only on the two hosts and only with plain names: nothing of
    /// it can step out of its place in an address the core builds from it.
    #[test]
    fn a_remote_names_a_repository_only_with_plain_names() {
        let gh = repo_of("git@github.com:aenzenith/pitwall.git").unwrap();
        assert_eq!((gh.host, gh.owner.as_str(), gh.name.as_str()), (Host::Github, "aenzenith", "pitwall"));
        let bb = repo_of("https://someone@bitbucket.org/gridwall/telemetry-api.git").unwrap();
        assert_eq!((bb.host, bb.owner.as_str(), bb.name.as_str()), (Host::Bitbucket, "gridwall", "telemetry-api"));
        for remote in [
            "git@gitlab.com:me/app.git",
            "https://github.com/me",
            "https://github.com/me/app/extra",
            "https://github.com/../app",
            "https://github.com/me/a%2Fb",
            "https://github.com/me/a?b",
            "https://evil.com/github.com/me/app",
            "git@github.com.evil.com:me/app.git",
        ] {
            assert_eq!(repo_of(remote), None, "{remote}");
        }
    }

    #[test]
    fn a_branch_is_encoded_whole() {
        assert_eq!(enc("feature/retry backoff&x=\"1\""), "feature%2Fretry%20backoff%26x%3D%221%22");
        assert_eq!(enc("release-please--branches--main"), "release-please--branches--main");
    }
}
