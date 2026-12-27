//! Branch and working-tree state per project, from `git status --porcelain=v2 --branch`, how
//! every read of a project's repository runs (`read_command`), and the fetch that brings its
//! upstream's commits in (`fetch`).

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Duration;

use serde::Serialize;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct GitInfo {
    /// Branch name, or the short commit when detached.
    pub branch: String,
    /// Changed, staged, untracked and conflicted entries.
    pub changes: u32,
    pub ahead: u32,
    pub behind: u32,
    /// The branch has an upstream: it is fetched (`fetch`). The core's alone.
    #[serde(skip)]
    pub upstream: bool,
}

pub fn parse_status(output: &str) -> Option<GitInfo> {
    let mut info = GitInfo::default();
    let mut oid = String::new();
    let mut seen_head = false;

    for line in output.lines() {
        if let Some(head) = line.strip_prefix("# branch.head ") {
            info.branch = head.to_string();
            seen_head = true;
        } else if let Some(id) = line.strip_prefix("# branch.oid ") {
            oid = id.chars().take(7).collect();
        } else if line.starts_with("# branch.upstream ") {
            info.upstream = true;
        } else if let Some(ab) = line.strip_prefix("# branch.ab ") {
            for part in ab.split_whitespace() {
                if let Some(n) = part.strip_prefix('+') {
                    info.ahead = n.parse().unwrap_or(0);
                } else if let Some(n) = part.strip_prefix('-') {
                    info.behind = n.parse().unwrap_or(0);
                }
            }
        } else if !line.starts_with('#') && !line.is_empty() {
            info.changes += 1;
        }
    }

    if info.branch == "(detached)" {
        info.branch = oid;
    }

    seen_head.then_some(info)
}

/// How long a read of a repository may take before it is given up (`process::output_within`):
/// status walks the whole work tree, log the history; the rest look a value up.
pub const STATUS_LIMIT: Duration = Duration::from_secs(15);
pub const LOG_LIMIT: Duration = Duration::from_secs(10);
pub const LOOKUP_LIMIT: Duration = Duration::from_secs(5);
/// A fetch talks to the remote: a slow link or a host that stopped answering is given up then.
pub const FETCH_LIMIT: Duration = Duration::from_secs(60);

/// git in the repository at `path`, for a read Pitwall makes on its own: it runs no program the
/// repository names (`core.fsmonitor`'s hook, which status would start; `gpg.program`, which
/// `log.showSignature` has log start for every signed commit), takes no lock the user's own git
/// commands would race for, and reads no input.
pub fn read_command(path: &str) -> Command {
    let mut command = crate::process::command("git");
    command
        .args(["-C", path, "-c", "core.fsmonitor=false", "-c", "log.showSignature=false"])
        .env("GIT_OPTIONAL_LOCKS", "0")
        .stdin(Stdio::null());
    command
}

/// What Git knows of a folder that is about to be deleted (`core/disk.rs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    /// It ignores the folder whole and tracks nothing in it.
    Ignored,
    /// It tracks something in it.
    Tracked,
    /// It neither tracks nor ignores it: what is in it may be the user's own, not committed yet.
    Unignored,
    /// No repository holds the folder.
    NoGit,
    /// One does, and couldn't be asked.
    Unknown,
}

/// How Git stands to the folder `name` in `parent`, asked of every repository above it (a worktree
/// or a submodule, whose `.git` is a file, is one). What it tracks is told by what its paths lead to
/// on this disk, never by how they are written: on a disk that doesn't tell letter cases apart an
/// index that says `Vendor/` holds the files of `vendor/`.
pub fn standing(parent: &Path, name: &str) -> Standing {
    let folder = parent.join(name);
    let Some(id) = crate::disk::id_of(&folder) else {
        return Standing::Unknown;
    };
    let ask = |top: &Path, args: &[&std::ffi::OsStr]| {
        let mut command = read_command(top.to_str()?);
        for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_PREFIX"] {
            command.env_remove(name);
        }
        crate::process::output_within(command.args(args), STATUS_LIMIT).ok()
    };

    let mut ignored = None;
    for top in parent.ancestors() {
        match std::fs::symlink_metadata(top.join(".git")) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => continue,
            Err(_) => return Standing::Unknown,
            Ok(_) => {}
        }
        let Some(listed) = ask(top, &["ls-files".as_ref(), "--cached".as_ref(), "-z".as_ref()]).filter(|output| output.status.success()) else {
            return Standing::Unknown;
        };
        let mut looked = std::collections::HashSet::new();
        for path in listed.stdout.split(|byte| *byte == 0) {
            let path = String::from_utf8_lossy(path);
            let mut end = 0;
            for part in path.split('/') {
                end += part.len();
                if part.eq_ignore_ascii_case(name) && looked.insert(path[..end].to_string()) && crate::disk::id_of(&top.join(&path[..end])) == Some(id) {
                    return Standing::Tracked;
                }
                end += 1;
            }
        }
        // Whether it is ignored is the innermost repository's word.
        if ignored.is_none() {
            let Ok(within) = folder.strip_prefix(top) else {
                return Standing::Unknown;
            };
            let said = ask(top, &["check-ignore".as_ref(), "-q".as_ref(), "--".as_ref(), within.as_os_str()]).and_then(|output| output.status.code());
            ignored = Some(match said {
                Some(0) => true,
                Some(1) => false,
                _ => return Standing::Unknown,
            });
        }
    }
    match ignored {
        Some(true) => Standing::Ignored,
        Some(false) => Standing::Unignored,
        None => Standing::NoGit,
    }
}

/// Whether Git leaves the file at `relative` in `folder` out (one it tracks it never does); false
/// where there is no repository, none when Git can't say.
pub fn ignores(folder: &str, relative: &Path) -> Option<bool> {
    if !Path::new(folder).ancestors().any(|above| above.join(".git").exists()) {
        return Some(false);
    }
    let mut command = read_command(folder);
    for name in ["GIT_DIR", "GIT_WORK_TREE", "GIT_INDEX_FILE", "GIT_COMMON_DIR", "GIT_PREFIX"] {
        command.env_remove(name);
    }
    match crate::process::output_within(command.args(["check-ignore", "-q", "--"]).arg(relative), STATUS_LIMIT).ok()?.status.code() {
        Some(0) => Some(true),
        Some(1) => Some(false),
        _ => None,
    }
}

/// `git fetch` in the repository at `path`, from its branch's remote, for the commits coming in.
/// It moves the remote-tracking branches alone: no local branch, the index or the work tree.
/// Nothing asks for anything: git's own prompt is off, a credential manager shows no window, and
/// ssh asks a program that always says no for a passphrase or a host's key, never the terminal;
/// a remote that wants an answer fails. It runs no program the repository names (as
/// `read_command`), fetches no submodule and starts no maintenance in the repository. True when
/// it ended well.
pub fn fetch(path: &str) -> bool {
    if !Path::new(path).join(".git").exists() {
        return false;
    }

    let mut command = crate::process::command("git");
    command
        .args(["-C", path, "-c", "core.fsmonitor=false", "-c", "maintenance.auto=false", "-c", "gc.auto=0"])
        .args(["fetch", "--quiet", "--recurse-submodules=no"])
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .stdin(Stdio::null());
    #[cfg(unix)]
    command.env("SSH_ASKPASS", "/usr/bin/false").env("SSH_ASKPASS_REQUIRE", "force");

    crate::process::output_within(&mut command, FETCH_LIMIT).is_ok_and(|output| output.status.success())
}

/// One commit of a day, as Delta's `git_log` tells of it: when it was committed (seconds), who
/// wrote it and the first line of its message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayCommit {
    pub time: i64,
    pub author: String,
    pub subject: String,
}

/// The commits of the branch checked out and of its upstream committed from `since` until before
/// `until` (seconds), newest first, `most` at most. `None` when the folder isn't a Git work tree
/// or git didn't answer in time; none before the first commit.
pub fn day_log(path: &str, since: i64, until: i64, most: usize) -> Option<Vec<DayCommit>> {
    day_log_by(path, since, until, most, filters_since())
}

/// `day_log` with git's own filter for the older bound (`filters`), or, for a git without one,
/// over the last `OLD_GIT_WALK` commits before `until`.
fn day_log_by(path: &str, since: i64, until: i64, most: usize, filters: bool) -> Option<Vec<DayCommit>> {
    if !Path::new(path).join(".git").exists() {
        return None;
    }
    let ask = |args: &[&str]| -> Option<String> {
        let mut command = read_command(path);
        command.args(args);
        let output = crate::process::output_within(&mut command, LOOKUP_LIMIT).ok()?;
        output.status.success().then(|| String::from_utf8_lossy(&output.stdout).trim().to_string())
    };
    if ask(&["rev-parse", "--verify", "--quiet", "HEAD"]).is_none() {
        return Some(Vec::new());
    }
    let upstream = ask(&["rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{upstream}"]).filter(|name| !name.is_empty());

    let mut command = read_command(path);
    // `--since-as-filter` and `--min-age` bound the committer's time, in seconds, as the filter
    // below does. `--max-age` would stop the walk at the first older commit, and a history whose
    // times aren't in order (a rebase, a merge, a clock set wrong) would lose the day's commits
    // behind it; a git before 2.37 has only that, so it is given no older bound and hands on more
    // than was asked for.
    let (older, count) = (format!("--min-age={}", until - 1), if filters { most } else { most.max(OLD_GIT_WALK) }.to_string());
    command.args(["log", "--no-color", "--format=%ct%x1f%an%x1f%s%x1e", &older, "-n", &count]);
    if filters {
        command.arg(format!("--since-as-filter=@{since}"));
    }
    command.arg("HEAD");
    if upstream.is_some() {
        command.arg("@{upstream}");
    }
    command.arg("--");
    let output = crate::process::output_within(&mut command, LOG_LIMIT).ok()?;
    if !output.status.success() {
        return None;
    }
    let mut commits = parse_day_log(&String::from_utf8_lossy(&output.stdout));
    commits.retain(|commit| (since..until).contains(&commit.time));
    commits.truncate(most);
    Some(commits)
}

/// How many commits before the day's end a git without `--since-as-filter` hands on, for the day's
/// to be picked out of here.
const OLD_GIT_WALK: usize = 5_000;

/// Whether this Mac's git takes `--since-as-filter` (2.37 on), asked of `git --version` once.
fn filters_since() -> bool {
    static FILTERS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *FILTERS.get_or_init(|| {
        let mut command = crate::process::command("git");
        command.arg("--version").stdin(Stdio::null());
        let output = crate::process::output_within(&mut command, LOOKUP_LIMIT).ok().filter(|output| output.status.success());
        output.and_then(|output| version_of(&String::from_utf8_lossy(&output.stdout))).is_some_and(|version| version >= (2, 37))
    })
}

/// `git version 2.47.1 (Apple Git-154)` as its major and minor numbers.
fn version_of(text: &str) -> Option<(u32, u32)> {
    let mut numbers = text.split_whitespace().nth(2)?.split('.');
    Some((numbers.next()?.parse().ok()?, numbers.next()?.parse().ok()?))
}

/// `git log --format=%ct%x1f%an%x1f%s%x1e`.
fn parse_day_log(output: &str) -> Vec<DayCommit> {
    output
        .split('\x1e')
        .filter_map(|record| {
            let mut fields = record.trim_start_matches('\n').split('\x1f');
            let time = fields.next()?.trim().parse().ok()?;
            let author = fields.next()?.to_string();
            let subject = fields.next()?.chars().take(300).collect();
            Some(DayCommit { time, author, subject })
        })
        .collect()
}

/// A status read that didn't end within `STATUS_LIMIT`; git was stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimedOut;

/// `None` when the folder isn't a Git work tree, git isn't available or the read didn't end in
/// time.
pub fn status(path: &str) -> Option<GitInfo> {
    read_status(path).ok().flatten()
}

/// `Ok(None)` when the folder isn't a Git work tree or git isn't available.
pub fn read_status(path: &str) -> Result<Option<GitInfo>, TimedOut> {
    if !Path::new(path).join(".git").exists() {
        return Ok(None);
    }

    let mut command = read_command(path);
    command.args(["status", "--porcelain=v2", "--branch", "--untracked-files=normal"]);
    let output = match crate::process::output_within(&mut command, STATUS_LIMIT) {
        Ok(output) => output,
        Err(error) if error.kind() == std::io::ErrorKind::TimedOut => return Err(TimedOut),
        Err(_) => return Ok(None),
    };

    Ok(output.status.success().then(|| parse_status(&String::from_utf8_lossy(&output.stdout))).flatten())
}

/// How long what waits in a repository has waited: since when its oldest change stands, and since
/// when its oldest commit not pushed does (ms).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Ages {
    pub commit: Option<u64>,
    pub push: Option<u64>,
}

/// The most changed files looked at for their age.
const AGED_FILES: usize = 2_000;

/// The ages of what `info` counts in the repository at `path`: the commits' own times, and the
/// changed files' as the disk has them (names and times alone; nothing of a file is read).
pub fn ages(path: &str, info: &GitInfo) -> Ages {
    let ms = |time: std::time::SystemTime| time.duration_since(std::time::UNIX_EPOCH).ok().map(|since| since.as_millis() as u64);
    let run = |args: &[&str]| {
        let mut command = read_command(path);
        command.args(args);
        crate::process::output_within(&mut command, STATUS_LIMIT).ok().filter(|output| output.status.success()).map(|output| output.stdout)
    };

    let push = (info.ahead > 0).then(|| run(&["log", "@{u}..HEAD", "--format=%ct"])).flatten().and_then(|out| String::from_utf8_lossy(&out).lines().filter_map(|line| line.trim().parse::<u64>().ok()).min()).map(|seconds| seconds * 1000);

    let commit = (info.changes > 0).then(|| run(&["status", "--porcelain=v1", "-z", "--untracked-files=normal"])).flatten().and_then(|out| {
        // `git status` names them from the repository's top, which may be above the project.
        let top = run(&["rev-parse", "--show-toplevel"]).map(|out| String::from_utf8_lossy(&out).trim_end_matches(['\r', '\n']).to_string())?;
        let mut fields = out.split(|byte| *byte == 0);
        let mut oldest: Option<u64> = None;
        for _ in 0..AGED_FILES {
            let Some(field) = fields.next().filter(|field| field.len() > 3) else {
                break;
            };
            // A rename's old name is a field of its own, after it.
            if matches!(field[0], b'R' | b'C') || matches!(field[1], b'R' | b'C') {
                fields.next();
            }
            let name = String::from_utf8_lossy(&field[3..]);
            let Ok(meta) = std::fs::symlink_metadata(Path::new(&top).join(&*name)) else {
                continue;
            };
            let changed = meta.modified().ok().and_then(ms);
            // A new file may carry an old time of its own (one unpacked, one copied): it waits
            // here only since it came.
            let since = if field[0] == b'?' { changed.max(meta.created().ok().and_then(ms)) } else { changed };
            oldest = match (oldest, since) {
                (Some(oldest), Some(since)) => Some(oldest.min(since)),
                (oldest, since) => oldest.or(since),
            };
        }
        oldest
    });
    Ages { commit, push }
}

#[cfg(all(test, unix))]
mod tests {
    use std::fs;
    use std::process::Command;

    use super::*;

    /// Pitwall fetches every listed project on its own: the upstream's new commits come in as the
    /// branch's `behind`, and nothing of the user's moves, neither the local branch nor what is
    /// staged or changed in the work tree.
    #[test]
    fn a_fetch_moves_only_the_remote_branches() {
        let tmp = tempfile::tempdir().unwrap();
        let git = |dir: &Path, args: &[&str]| {
            let out = Command::new("git")
                .arg("-C")
                .arg(dir)
                .args(args)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("HOME", tmp.path())
                .env("GIT_AUTHOR_NAME", "Dev")
                .env("GIT_AUTHOR_EMAIL", "dev@example.com")
                .env("GIT_COMMITTER_NAME", "Dev")
                .env("GIT_COMMITTER_EMAIL", "dev@example.com")
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?}");
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        let remote = tmp.path().join("remote.git");
        let (mine, theirs) = (tmp.path().join("mine"), tmp.path().join("theirs"));
        git(tmp.path(), &["init", "-q", "--bare", "-b", "main", remote.to_str().unwrap()]);
        git(tmp.path(), &["clone", "-q", remote.to_str().unwrap(), mine.to_str().unwrap()]);
        fs::write(mine.join("app.txt"), "one\n").unwrap();
        git(&mine, &["add", "app.txt"]);
        git(&mine, &["commit", "-q", "-m", "One"]);
        git(&mine, &["push", "-q", "-u", "origin", "main"]);
        git(tmp.path(), &["clone", "-q", remote.to_str().unwrap(), theirs.to_str().unwrap()]);
        fs::write(theirs.join("app.txt"), "two\n").unwrap();
        git(&theirs, &["commit", "-q", "-am", "Two"]);
        git(&theirs, &["push", "-q"]);

        // Something staged, and something more changed on top of it.
        fs::write(mine.join("app.txt"), "staged\n").unwrap();
        git(&mine, &["add", "app.txt"]);
        fs::write(mine.join("app.txt"), "changed\n").unwrap();
        let path = mine.to_str().unwrap();
        let head = git(&mine, &["rev-parse", "HEAD"]);
        let staged = git(&mine, &["diff", "--cached"]);
        let before = status(path).unwrap();
        assert!(before.upstream);
        assert_eq!(before.behind, 0);

        assert!(fetch(path));
        assert_eq!(status(path).unwrap().behind, 1, "the new commit came in");
        assert_eq!(git(&mine, &["rev-parse", "HEAD"]), head, "the branch stayed");
        assert_eq!(git(&mine, &["diff", "--cached"]), staged, "what was staged stayed");
        assert_eq!(fs::read_to_string(mine.join("app.txt")).unwrap(), "changed\n", "the work tree stayed");

        // A branch with no upstream is no one's to fetch.
        git(&mine, &["switch", "-q", "-c", "alone"]);
        assert!(!status(path).unwrap().upstream);
    }

    /// Delta's `git_log` tells of every commit of the day, those behind an older one too: in a
    /// history whose times aren't in order (a rebase, a clock set wrong), `--max-age` stopped the
    /// walk at the first older commit and the day's commits before it were lost.
    #[test]
    fn a_days_commits_behind_an_older_one_are_found() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        fs::create_dir_all(&repo).unwrap();
        let day: i64 = 1_765_000_000;
        let git = |args: &[&str], at: i64| {
            let stamp = format!("{at} +0000");
            let out = Command::new("git")
                .arg("-C")
                .arg(&repo)
                .args(args)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .env("HOME", tmp.path())
                .env("GIT_AUTHOR_NAME", "Dev")
                .env("GIT_AUTHOR_EMAIL", "dev@example.com")
                .env("GIT_COMMITTER_NAME", "Dev")
                .env("GIT_COMMITTER_EMAIL", "dev@example.com")
                .env("GIT_AUTHOR_DATE", &stamp)
                .env("GIT_COMMITTER_DATE", &stamp)
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?}");
        };
        git(&["init", "-q", "-b", "main"], day);
        git(&["commit", "-q", "--allow-empty", "-m", "Morning"], day + 3_600);
        git(&["commit", "-q", "--allow-empty", "-m", "Rebased from last week"], day - 5 * 86_400);
        git(&["commit", "-q", "--allow-empty", "-m", "Evening"], day + 7_200);

        // By git's own filter where it has one, and as a git before 2.37 is asked.
        for filters in [filters_since(), false] {
            let commits = day_log_by(repo.to_str().unwrap(), day, day + 86_400, 10, filters).unwrap();
            let subjects: Vec<&str> = commits.iter().map(|commit| commit.subject.as_str()).collect();
            assert_eq!(subjects, ["Evening", "Morning"], "the day's commit behind the older one is found (filters: {filters})");
            assert_eq!(day_log_by(repo.to_str().unwrap(), day, day + 86_400, 1, filters).unwrap().len(), 1, "no more than asked for");
        }
    }
}
