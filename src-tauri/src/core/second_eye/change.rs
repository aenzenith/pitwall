//! What a card changed, for its reader: the record of the project's Git state taken as the card was
//! given (`Base`), and the change since then (`build`), told by Git alone. A file that was changed
//! already at the give and wasn't touched since is none of the card's and stays out; one touched
//! since goes in, marked, as both hands are in it. A file that names a secret (`secret`) or that the
//! project's ignore files match is named and never given. Everything is bounded in size and time:
//! what doesn't fit is named, for the agent to read itself, and the window says so.

use std::collections::{BTreeMap, BTreeSet};
use std::process::Command;
use std::time::UNIX_EPOCH;

use serde::Deserialize;
use sha2::{Digest, Sha256};

use super::*;
use crate::git::{read_command, LOOKUP_LIMIT, STATUS_LIMIT};
use crate::process::{output_within, output_within_given};

/// The patches given at most, all and one file's.
const PATCHES_MOST: usize = 256 * 1024;
const PATCH_MOST: usize = 96 * 1024;
/// A file larger than this, or changed in more lines, isn't asked for its patch.
const FILE_MOST: u64 = 1024 * 1024;
const LINES_MOST: u32 = 6_000;
/// How long the patches are gathered at most.
const PATCHES_FOR: Duration = Duration::from_secs(20);
/// Files with changes of their own at the give, at most; past it there is no record.
const DIRTY_MOST: usize = 20_000;
/// What is hashed for one record at most, and one file's size.
const HASH_ALL: u64 = 64 * 1024 * 1024;
const HASH_ONE: u64 = 8 * 1024 * 1024;
/// How long a record may take: a give waits for a part of it only (`BASE_WAIT`).
const BASE_FOR: Duration = Duration::from_secs(3);
/// Files whose content says nothing to a reader: named only.
const LOCKS: [&str; 10] =
    ["package-lock.json", "yarn.lock", "pnpm-lock.yaml", "bun.lock", "bun.lockb", "Cargo.lock", "composer.lock", "Gemfile.lock", "poetry.lock", "uv.lock"];

/// What a file that had changes of its own held at the give.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Mark {
    /// Deleted.
    Gone,
    /// SHA-256 of what it held.
    Hash(String),
    /// Its size and when it was written (ms): too large to hash, or a secret's.
    Stat(u64, u64),
    /// Not a file (a repository inside this one), or not read in time.
    Unknown,
}

/// The project's Git state as a card was given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Base {
    pub at: u64,
    /// The commit checked out; none before the first one.
    pub head: Option<String>,
    /// The files with changes of their own, by their paths in the project.
    pub dirty: BTreeMap<String, Mark>,
}

/// Which change is read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Scope {
    /// What changed since the card was given, its commits too.
    #[default]
    Card,
    /// Everything not committed.
    Uncommitted,
}

/// A file of the change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Changed {
    pub path: String,
    /// The name it had.
    pub from: Option<String>,
    /// Git's letter: `A`, `M`, `D`, `R`, `C`, `T`, `U`.
    pub status: char,
    /// Lines added and deleted; none for a binary one.
    pub lines: Option<(u32, u32)>,
    /// It had changes of its own at the give.
    pub mixed: bool,
    /// A secret's or an ignored one: named, never given.
    pub withheld: bool,
    /// None: named only.
    pub patch: Option<String>,
}

#[derive(Debug, Clone, Default)]
pub(super) struct Change {
    pub files: Vec<Changed>,
    /// Changed at the give, and no longer: undone, deleted or committed as they were before.
    pub undone: Vec<String>,
    /// Changed files whose names aren't UTF-8: nothing can name them, so none is given.
    pub unnamed: u32,
    /// The commits since the give aren't all this project's user's own work on this branch: the
    /// branch was switched or rewritten, or someone else's commits came in.
    pub foreign: bool,
    /// Tells two changes apart.
    pub print: String,
}

impl Change {
    /// Files named whose patch the agent has to read itself.
    pub(super) fn cut(&self) -> u32 {
        self.files.iter().filter(|file| file.patch.is_none() && !file.withheld && !lock(&file.path) && file.lines.is_some()).count() as u32
    }
}

/// What a reader may not open, as patterns of an ignore file: the names that say a secret, and the
/// files of `change` withheld for another reason (as many as a command line holds; the list of files
/// tells it not to open the rest).
pub(super) fn closed(change: &Change) -> Vec<String> {
    let mut all: Vec<String> = [".env", "*.env"].map(|name| format!("**/{name}")).into();
    all.extend(ENV_STARTS.iter().map(|start| format!("**/{start}*")));
    all.extend(ENV_STAGES.iter().map(|stage| format!("**/env.{stage}")));
    // `credentials` alone may be a folder of code, which a pattern would close whole.
    all.extend(NAMES.iter().filter(|name| **name != "credentials").map(|name| format!("**/{name}")));
    all.extend(ENDS.iter().map(|end| format!("**/*{end}")));
    all.extend(KEY_STARTS.iter().map(|start| format!("**/{start}*")));
    all.extend(KEY_JSONS.iter().map(|word| format!("**/*{word}*.json")));
    let mut left = CLOSED_MOST;
    for file in change.files.iter().filter(|file| file.withheld) {
        // A character that means something in a rule stands as any one character.
        let pattern: String = file.path.chars().map(|ch| if ch.is_alphanumeric() || matches!(ch, '/' | '.' | '_' | '-') { ch } else { '?' }).collect();
        let Some(rest) = left.checked_sub(pattern.len()) else {
            break;
        };
        left = rest;
        all.push(pattern);
    }
    all
}

/* ---------- Git, asked ---------- */

fn asked(path: &str, args: &[&str]) -> Command {
    let mut command = read_command(path);
    command.args(args).env("GIT_LITERAL_PATHSPECS", "1");
    command
}

/// What git says to `args`; none when it failed or took longer than `limit`.
fn told(path: &str, args: &[&str], limit: Duration) -> Option<Vec<u8>> {
    let output = output_within(&mut asked(path, args), limit).ok()?;
    output.status.success().then_some(output.stdout)
}

/// The parts of a `-z` answer, as git wrote them: a name may be no UTF-8.
fn raw(bytes: &[u8]) -> impl Iterator<Item = &[u8]> {
    bytes.split(|byte| *byte == 0)
}

fn text(part: &[u8]) -> Option<&str> {
    std::str::from_utf8(part).ok()
}

/// The parts of a `-z` answer that holds one name in each, one that isn't UTF-8 left out.
fn parts(bytes: &[u8]) -> impl Iterator<Item = &str> {
    raw(bytes).filter_map(text)
}

/// The commit checked out: `Ok(None)` before the first one, `Err` when git doesn't say.
fn head(path: &str, limit: Duration) -> Result<Option<String>, ()> {
    let output = output_within(&mut asked(path, &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"]), limit).map_err(|_| ())?;
    let id = String::from_utf8_lossy(&output.stdout).trim().to_string();
    Ok((output.status.success() && !id.is_empty()).then_some(id))
}

/* ---------- the record at the give ---------- */

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// What the file at `relative` holds now, its content hashed while `budget` lasts.
fn mark(root: &Path, relative: &str, budget: &mut u64) -> Mark {
    let file = root.join(relative);
    let Ok(metadata) = fs::symlink_metadata(&file) else {
        return Mark::Gone;
    };
    if metadata.file_type().is_symlink() {
        return fs::read_link(&file).map_or(Mark::Unknown, |to| Mark::Hash(hex(&Sha256::digest(to.to_string_lossy().as_bytes()))));
    }
    if !metadata.is_file() {
        return Mark::Unknown;
    }
    let size = metadata.len();
    if size <= HASH_ONE.min(*budget) && !secret(relative) {
        if let Some(bytes) = crate::files::read_regular(&file, HASH_ONE) {
            *budget -= size;
            return Mark::Hash(hex(&Sha256::digest(&bytes)));
        }
    }
    let written = metadata.modified().ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok()).map_or(0, |at| at.as_millis() as u64);
    Mark::Stat(size, written)
}

/// Whether the file at `relative` holds what it held at the give; not known: no.
fn unchanged(root: &Path, relative: &str, then: &Mark) -> bool {
    let mut budget = match then {
        Mark::Unknown => return false,
        // Told as it was told then.
        Mark::Stat(..) => 0,
        Mark::Gone | Mark::Hash(_) => HASH_ONE,
    };
    mark(root, relative, &mut budget) == *then
}

/// The project's Git state now. None for a folder that is no repository, or one git or the disk
/// doesn't answer for in time: a record that isn't sure is none.
pub(super) fn take_base(path: &str, now: u64) -> Option<Base> {
    let root = Path::new(path);
    if !root.join(".git").exists() {
        return None;
    }
    let deadline = Instant::now() + BASE_FOR;
    let left = || deadline.saturating_duration_since(Instant::now());
    let head = head(path, left()).ok()?;
    let status = told(path, &["status", "--porcelain=v1", "-z", "--untracked-files=all", "--no-renames", "--ignore-submodules=dirty"], left())?;
    // Two letters and a space before each name.
    let names: Vec<&str> = parts(&status).filter_map(|part| part.get(3..)).filter(|name| !name.is_empty()).collect();
    if names.len() > DIRTY_MOST {
        return None;
    }
    let mut budget = HASH_ALL;
    let mut dirty = BTreeMap::new();
    for name in names {
        if left().is_zero() {
            return None;
        }
        dirty.insert(name.to_string(), mark(root, name, &mut budget));
    }
    Some(Base { at: now, head, dirty })
}

/* ---------- the change ---------- */

/// How an environment file's name begins, beside `.env` itself.
const ENV_STARTS: [&str; 6] = [".env.", ".env-", ".env_", ".envrc", ".dev.vars", ".prod.vars"];
/// What makes an `env.<word>` one: `env.ts` is code.
const ENV_STAGES: [&str; 10] = ["production", "prod", "local", "development", "dev", "staging", "stage", "test", "testing", "live"];
const NAMES: [&str; 13] = [
    ".npmrc", ".netrc", "_netrc", ".pypirc", ".pgpass", ".htpasswd", ".git-credentials", "credentials", "credentials.json", "auth.json", "secrets.json",
    "secrets.yml", "secrets.yaml",
];
const ENDS: [&str; 10] = [".pem", ".key", ".p12", ".pfx", ".p8", ".keystore", ".jks", ".kdbx", ".ppk", ".tfvars"];
const KEY_STARTS: [&str; 4] = ["id_rsa", "id_dsa", "id_ecdsa", "id_ed25519"];
/// What the name of a cloud account's key holds.
const KEY_JSONS: [&str; 6] = ["service-account", "service_account", "serviceaccount", "credential", "firebase-adminsdk", "client_secret"];
/// The withheld files' own patterns, in bytes at most (`closed`).
const CLOSED_MOST: usize = 4_000;

/// Whether a file's name says that it holds a secret: an environment file, a key, a store of
/// sign-ins, but an example of one.
pub(in crate::core) fn secret(relative: &str) -> bool {
    let name = relative.rsplit('/').next().unwrap_or(relative).to_lowercase();
    const EXAMPLES: [&str; 4] = ["example", "sample", "dist", "template"];
    if name.ends_with(".env") || ENV_STARTS.iter().any(|start| name.starts_with(start)) || name.strip_prefix("env.").is_some_and(|stage| ENV_STAGES.contains(&stage)) {
        return !EXAMPLES.iter().any(|word| name.ends_with(word));
    }
    if name.ends_with(".json") && KEY_JSONS.iter().any(|word| name.contains(word)) {
        return !EXAMPLES.iter().any(|word| name.contains(word));
    }
    let public = name.ends_with(".pub");
    NAMES.contains(&name.as_str()) || ENDS.iter().any(|end| name.ends_with(end)) || (!public && KEY_STARTS.iter().any(|start| name.starts_with(start)))
}

/// A cloud account's key under a name that doesn't say so (Google names it for the project): told by
/// its words.
pub(in crate::core) fn account_key(relative: &str, words: &str) -> bool {
    relative.to_lowercase().ends_with(".json") && words.contains("\"private_key\"")
}

fn lock(relative: &str) -> bool {
    LOCKS.contains(&relative.rsplit('/').next().unwrap_or_default())
}

/// The files `git diff --name-status -z` names: the letter, the name it had and its name; and how
/// many it names in no UTF-8.
pub(super) fn statuses(bytes: &[u8]) -> (Vec<(char, Option<String>, String)>, u32) {
    let mut parts = raw(bytes);
    let (mut all, mut unnamed) = (Vec::new(), 0);
    while let Some(letter) = parts.next().and_then(|part| part.first()) {
        let letter = char::from(*letter);
        let from = if matches!(letter, 'R' | 'C') { parts.next().map(text) } else { None };
        let Some(path) = parts.next().map(text) else {
            break;
        };
        match (from, path) {
            (None, Some(path)) => all.push((letter, None, path.to_string())),
            (Some(Some(from)), Some(path)) => all.push((letter, Some(from.to_string()), path.to_string())),
            _ => unnamed += 1,
        }
    }
    (all, unnamed)
}

/// The lines `git diff --numstat -z` counts, by the file's name now; none for a binary one.
fn counts(bytes: &[u8]) -> HashMap<String, Option<(u32, u32)>> {
    let mut parts = raw(bytes);
    let mut all = HashMap::new();
    while let Some(part) = parts.next() {
        let mut fields = part.splitn(3, |byte| *byte == b'\t');
        let (Some(added), Some(deleted), Some(name)) = (fields.next(), fields.next(), fields.next()) else {
            continue;
        };
        let number = |field: &[u8]| text(field)?.parse().ok();
        let lines = number(added).zip(number(deleted));
        // A renamed file's two names come as parts of their own.
        let name = if name.is_empty() { parts.next().and_then(|_| parts.next()) } else { Some(name) };
        if let Some(name) = name.and_then(text) {
            all.insert(name.to_string(), lines);
        }
    }
    all
}

/// Those of `paths` the project's ignore files match, though git tracks them. None when git doesn't
/// say.
fn ignored(path: &str, paths: &BTreeSet<&str>) -> Option<HashSet<String>> {
    let input = paths.iter().flat_map(|name| name.bytes().chain([0])).collect();
    let mut command = read_command(path);
    // It takes names, not patterns, and refuses to be told so.
    command.args(["check-ignore", "--no-index", "-z", "--stdin"]).env_remove("GIT_LITERAL_PATHSPECS");
    let output = output_within_given(&mut command, Some(input), LOOKUP_LIMIT).ok()?;
    // 1: it matches none.
    matches!(output.status.code(), Some(0 | 1)).then(|| parts(&output.stdout).filter(|name| !name.is_empty()).map(str::to_string).collect())
}

/// A file git doesn't track yet, as a patch that adds it, with its lines; none for a binary one.
fn added(root: &Path, relative: &str) -> Option<(String, u32)> {
    let file = root.join(relative);
    // A link is never followed.
    if !fs::symlink_metadata(&file).ok()?.is_file() {
        return None;
    }
    let bytes = crate::files::read_regular(&file, FILE_MOST)?;
    if bytes.contains(&0) {
        return None;
    }
    // In another encoding (Latin-1…) it is text all the same.
    let text = String::from_utf8_lossy(&bytes);
    let lines = text.lines().count() as u32;
    let mut patch = format!("diff --git a/{relative} b/{relative}\nnew file\n--- /dev/null\n+++ b/{relative}\n@@ -0,0 +1,{lines} @@\n");
    for line in text.lines() {
        patch.push('+');
        patch.push_str(line);
        patch.push('\n');
    }
    Some((patch, lines))
}

/// Whether the commits since `base` may hold others' work: the branch was switched or rewritten, or
/// a commit came in that was made before the give or by another committer.
fn foreign(path: &str, base: &Base, now: &str) -> bool {
    let Some(then) = base.head.as_deref().filter(|then| *then != now) else {
        return false;
    };
    let ancestor = output_within(&mut asked(path, &["merge-base", "--is-ancestor", then, now]), LOOKUP_LIMIT).is_ok_and(|output| output.status.success());
    if !ancestor {
        return true;
    }
    let me = told(path, &["config", "user.email"], LOOKUP_LIMIT).map(|out| String::from_utf8_lossy(&out).trim().to_lowercase()).filter(|me| !me.is_empty());
    let range = format!("{then}..{now}");
    let Some(log) = told(path, &["log", "--max-count=500", "--format=%ct %ce", &range], LOOKUP_LIMIT) else {
        return true;
    };
    String::from_utf8_lossy(&log).lines().any(|line| {
        let (at, by) = line.split_once(' ').unwrap_or((line, ""));
        let early = at.parse::<u64>().is_ok_and(|at| at.saturating_add(1) * 1000 < base.at);
        early || me.as_deref().is_some_and(|me| me != by.trim().to_lowercase())
    })
}

/// The change of `scope` in the project at `path`, with its patches; `base`: the card's record,
/// which `Scope::Card` can't do without.
pub(super) fn build(path: &str, scope: Scope, base: Option<&Base>) -> Result<Change, Why> {
    let root = Path::new(path);
    if !root.join(".git").exists() {
        return Err(Why::NoGit);
    }
    let base = match scope {
        Scope::Card => Some(base.ok_or(Why::NoBase)?),
        Scope::Uncommitted => None,
    };
    let now = head(path, LOOKUP_LIMIT).map_err(|()| Why::Git)?;
    let against = match base.map_or(now.clone(), |base| base.head.clone()) {
        Some(commit) => {
            // Gone since: a history rewritten and swept.
            told(path, &["cat-file", "-e", &format!("{commit}^{{commit}}")], LOOKUP_LIMIT).ok_or(Why::NoBase)?;
            commit
        }
        // Before the first commit: everything against the empty tree.
        None => String::from_utf8_lossy(&told(path, &["hash-object", "-t", "tree", "--stdin"], LOOKUP_LIMIT).ok_or(Why::Git)?).trim().to_string(),
    };

    let diff = |kind: &'static str| told(path, &["diff", kind, "-z", "-M", "--no-ext-diff", "--no-textconv", "--ignore-submodules=dirty", &against, "--"], STATUS_LIMIT);
    let (listed, unnamed) = statuses(&diff("--name-status").ok_or(Why::Git)?);
    let counted = counts(&diff("--numstat").ok_or(Why::Git)?);
    let new = told(path, &["ls-files", "--others", "--exclude-standard", "-z"], STATUS_LIMIT).ok_or(Why::Git)?;
    let unnamed = unnamed + raw(&new).filter(|name| text(name).is_none()).count() as u32;
    let new: Vec<String> = parts(&new).filter(|name| !name.is_empty() && !name.ends_with('/')).map(str::to_string).collect();
    let untracked: HashSet<&str> = new.iter().map(String::as_str).collect();

    let mut files = Vec::new();
    let mut named = HashSet::new();
    for (status, from, name) in listed.into_iter().chain(new.iter().map(|name| ('A', None, name.clone()))) {
        // Out of Git's index and still on the disk: listed as deleted and as new.
        if status == 'D' && untracked.contains(name.as_str()) {
            continue;
        }
        named.extend([Some(name.clone()), from.clone()].into_iter().flatten());
        let mut mixed = false;
        if let Some(base) = base {
            let before: Vec<Option<bool>> =
                [Some(&name), from.as_ref()].into_iter().flatten().map(|name| base.dirty.get(name).map(|then| unchanged(root, name, then))).collect();
            if before.iter().all(|same| *same == Some(true)) {
                continue;
            }
            mixed = before.iter().any(Option::is_some);
        }
        let lines = counted.get(&name).copied().flatten();
        files.push(Changed { path: name, from, status, lines, mixed, withheld: false, patch: None });
    }
    let undone: Vec<String> = base
        .map(|base| base.dirty.iter().filter(|(name, then)| !name.ends_with('/') && !named.contains(*name) && !unchanged(root, name, then)).map(|(name, _)| name.clone()).collect())
        .unwrap_or_default();
    if files.is_empty() && undone.is_empty() {
        // Something changed all the same, though nothing of it can be named.
        return Err(if unnamed > 0 { Why::Git } else { Why::Nothing });
    }

    let names: BTreeSet<&str> = files.iter().flat_map(|file| [Some(file.path.as_str()), file.from.as_deref()]).flatten().collect();
    let ignored = ignored(path, &names).ok_or(Why::Git)?;
    for file in &mut files {
        file.withheld = [Some(&file.path), file.from.as_ref()].into_iter().flatten().any(|name| secret(name) || ignored.contains(name));
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));

    let deadline = Instant::now() + PATCHES_FOR;
    let mut left = PATCHES_MOST;
    let mut print = Sha256::new();
    for file in &mut files {
        let is_new = untracked.contains(file.path.as_str());
        let size = fs::symlink_metadata(root.join(&file.path)).map_or(0, |metadata| metadata.len());
        let small = size <= FILE_MOST && file.lines.is_none_or(|(plus, minus)| plus.saturating_add(minus) <= LINES_MOST);
        let mut patch = None;
        if !file.withheld && file.path.to_lowercase().ends_with(".json") && small {
            file.withheld = crate::files::read_regular(&root.join(&file.path), FILE_MOST).is_some_and(|bytes| account_key(&file.path, &String::from_utf8_lossy(&bytes)));
        }
        if !file.withheld && !lock(&file.path) && small && Instant::now() < deadline {
            if is_new {
                if let Some((text, lines)) = added(root, &file.path) {
                    file.lines = Some((lines, 0));
                    patch = Some(text);
                }
            } else if file.lines.is_some() {
                // A deleted file's text is left out: its name says it.
                let mut args = vec!["diff", "--no-color", "--no-ext-diff", "--no-textconv", "--submodule=short", "--src-prefix=a/", "--dst-prefix=b/", "-U3", "-M", "-D", &against, "--"];
                args.extend(file.from.as_deref());
                args.push(&file.path);
                patch = told(path, &args, LOOKUP_LIMIT).map(|out| String::from_utf8_lossy(&out).into_owned()).filter(|text| !text.is_empty());
            }
        } else if is_new && !file.withheld && file.lines.is_none() {
            // Named only, but no binary one: its lines aren't counted.
            file.lines = Some((0, 0));
        }
        // Its key was taken out: the patch still shows it.
        if patch.as_ref().is_some_and(|text| account_key(&file.path, text)) {
            file.withheld = true;
            patch = None;
        }
        print.update(format!("{}\0{:?}\0{}\0{:?}\0", file.path, file.from, file.status, file.lines));
        match &patch {
            Some(text) => print.update(text),
            None => print.update(format!("{:?}", mark(root, &file.path, &mut HASH_ONE.clone()))),
        }
        file.patch = patch.filter(|text| text.len() <= PATCH_MOST.min(left));
        left -= file.patch.as_ref().map_or(0, String::len);
    }
    for name in &undone {
        print.update(format!("{name}\0"));
    }
    let foreign = match (base, &now) {
        (Some(base), Some(now)) => foreign(path, base, now),
        // The branch lost every commit it had.
        (Some(base), None) => base.head.is_some(),
        (None, _) => false,
    };
    Ok(Change { files, undone, unnamed, foreign, print: hex(&print.finalize()) })
}

/// What a file is called in the list the agent gets.
pub(super) fn line_of(file: &Changed) -> String {
    let what = match file.status {
        'A' => "added",
        'D' => "deleted",
        'R' => "renamed",
        'C' => "copied",
        'U' => "in conflict",
        _ => "changed",
    };
    let from = file.from.as_ref().map(|from| format!(" from {}", plain(from))).unwrap_or_default();
    let mixed = if file.mixed { "; it also holds uncommitted changes from before this task" } else { "" };
    let given = if file.withheld {
        "; withheld from you, don't open it"
    } else if file.lines.is_none() {
        "; binary"
    } else if file.patch.is_none() && lock(&file.path) {
        "; a lock file, left out of the patches"
    } else if file.patch.is_none() {
        "; NOT in the patches below, read it yourself"
    } else {
        ""
    };
    format!("- {} ({what}{from}{mixed}{given})", plain(&file.path))
}

/// A file's name on one line, whatever it holds.
pub(super) fn plain(name: &str) -> String {
    name.chars().map(|ch| if ch.is_control() { ' ' } else { ch }).collect()
}
