//! The Garage's Disk tab: what the listed projects' folders that can be made again take on the
//! disk, and those the user picked deleted for good.
//!
//! Only a folder by a name on the list below, with what makes it again beside it, inside a listed
//! project, is ever deleted (`find`). The gate runs as the list is drawn and again, whole, right
//! before each folder goes (`Core::disk_clean_one`): the folder itself no link and led to by none,
//! nothing in it Git tracks or doesn't ignore, no repository in it, nothing of its project running
//! and no process at work in it. What can't be told is a no. While a folder goes, nothing of its
//! project starts from Pitwall (`Core::disk_holds`). The deletion itself is `crate::disk::remove`.
//!
//! Sizes are measured off the caller's thread, one project after the other, and held in memory
//! only; the main window gets `disk` as they come. Agents' session logs, a project's logs, a
//! Python environment and a shared Rust build folder are measured and shown, never deleted.

use std::path::Component;


use super::dependencies::Queue;
use super::*;
use crate::disk::{self, Id, Removed, Volume, Walked};
use crate::files::{read_regular_string, MANIFEST_BYTES};
use crate::git::{standing, Standing};
use crate::process::OpenProcess;

/// Caches a tool makes again by itself; only in a project's own folder, and only ignored by Git.
const CACHES: &[&str] = &[".vite", ".next", ".nuxt", ".turbo", ".cache", ".phpunit.cache", "coverage"];
/// What the project's `build` script makes; only ignored by Git.
const OUTPUTS: &[&str] = &["dist", ".output"];
/// How deep in a project its folders are looked for, and how many folders at most.
const DEPTH: usize = 5;
const FOLDERS: usize = 20_000;
/// Hidden folders whose own folders are looked through: agents' worktrees.
const WORKTREES: &[&str] = &[".claude/worktrees", ".codex/worktrees", ".worktrees"];
/// Lock files read for a workspace's package are at most this large.
const LOCK_BYTES: u64 = 32 * 1024 * 1024;
/// Of the agents' session logs, those written within this long are counted apart.
const RECENT_MS: u64 = 28 * 86_400_000;
/// The free space is waited on to settle after a deletion: APFS gives blocks back a moment later.
const SETTLE_WAIT: Duration = Duration::from_millis(400);
const SETTLE_ROUNDS: usize = 20;
/// The queue's word for what is only shown.
const SHOWN: &str = "";

/// Programs that may work in a project whose folders are deleted: shells, terminals, editors, the
/// agents, Pitwall itself, daemons that stay where they were first started. Any other one there may be using them.
const HARMLESS: &[&str] = &[
    "zsh", "bash", "fish", "sh", "dash", "ksh", "nu", "login", "sudo", "cmd", "powershell", "pwsh", "conhost", "OpenConsole", "tmux", "screen", "zellij",
    "vim", "nvim", "nano", "emacs", "hx", "less", "more", "man", "tail", "claude", "codex", "agy", "pitwall", "pitwall-hold", "caffeinate", "ssh-agent",
    "gpg-agent", "ssh", "git", "gh", "lazygit", "watchman", "adb", "Finder", "explorer",
];
/// Programs that use such folders: one whose folder can't be read may be at work in any of them.
const BUILDERS: &[&str] = &[
    "cargo", "rustc", "rustdoc", "clippy-driver", "rust-analyzer", "sccache", "node", "npm", "npx", "pnpm", "yarn", "bun", "deno", "vite", "esbuild",
    "next-server", "turbo", "tsx", "php", "composer",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FolderKind {
    Target,
    NodeModules,
    Vendor,
    Cache,
    Output,
}

/// How a folder comes back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Way {
    /// The next build makes it anew.
    Build,
    /// Its packages' `command`; `garage`: the Garage runs that one for the project.
    Install { command: String, ecosystem: &'static str, garage: bool },
    /// Whatever uses it makes it anew.
    Itself,
    /// The project's build script.
    Script,
}

/// Why a folder isn't deleted. `name`: another project's, or a program's.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "why", rename_all = "camelCase")]
pub enum Lock {
    /// It is a link: what it leads to is someone else's.
    Link,
    /// No lock file says which packages come back.
    NoLockFile,
    /// Cargo's own mark isn't in it.
    NotCargo,
    Tracked,
    NotIgnored,
    /// Git couldn't be asked.
    GitUnknown,
    /// A link in `name` leads to it.
    LinkedFrom { name: String },
    /// The listed project `name` is in it.
    Holds { name: String },
    /// A Git repository is in it.
    Repository,
    /// Another volume is mounted in it.
    Mounted,
    /// Not all of it can be read.
    Unreadable,
    /// The dev server runs, or is on its way up: another project's when it has a name.
    Server { name: Option<String> },
    /// So does a command, an install or a migration.
    Command { name: Option<String> },
    /// So does the server a VS Code window started.
    Editor { name: Option<String> },
    Process { name: String },
    /// What `name` (none: any process) works on can't be told.
    ProcessUnknown { name: Option<String> },
    /// It isn't there any more, or isn't what it was.
    Gone,
}

/// One folder that can be made again.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskFolder {
    /// What tells this very folder (`disk::mark_of`), a space, and its whole path: another one put in
    /// its place has another.
    pub id: String,
    pub path: String,
    /// The listed project's path and name.
    pub project: String,
    pub name: String,
    /// Where it is in the project, `/` between its parts.
    pub folder: String,
    pub kind: FolderKind,
    pub way: Way,
    /// What it takes; `None` until measured.
    pub size: Option<u64>,
    /// The newest change in it (ms).
    pub changed: u64,
    /// What an interrupted clean-up left, its own name taken again since.
    pub leftover: bool,
    pub lock: Option<Lock>,
}

/// Something that is only shown.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskShown {
    /// `claude` | `codex` (session logs) | `logs` | `venv` | `shared` (Rust's shared build folder)
    pub kind: &'static str,
    pub name: Option<String>,
    pub path: String,
    pub size: Option<u64>,
    /// Of that, what was written in the last 28 days.
    pub recent: u64,
}

/// What became of a folder the user picked.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskEnd {
    #[serde(flatten)]
    pub folder: DiskFolder,
    /// `cleaned` | `partly` | `failed` | `kept` (the gate said no: `folder.lock`)
    pub end: &'static str,
}

/// The last clean-up.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskDone {
    pub ends: Vec<DiskEnd>,
    /// The free space before it, and what it gained once it was over.
    pub before: u64,
    pub freed: u64,
    pub at: u64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiskState {
    pub measuring: bool,
    /// The folders still to go in the clean-up under way; `None` without one.
    pub cleaning: Option<Vec<String>>,
    pub measured_at: Option<u64>,
    pub volume: Option<Volume>,
    pub folders: Vec<DiskFolder>,
    pub shown: Vec<DiskShown>,
    pub done: Option<DiskDone>,
}

/// A folder as it was found, with what the gate told of it.
#[derive(Clone)]
struct Row {
    found: Found,
    view: DiskFolder,
    /// The gate's word on the folder itself; what runs is looked at apart (`disk_look`).
    fixed: Option<Lock>,
    live: Option<Lock>,
}

#[derive(Default)]
struct Held {
    rows: Vec<Row>,
    shown: Vec<DiskShown>,
    measuring: bool,
    measured_at: Option<u64>,
    volume: Option<Volume>,
    cleaning: Option<Vec<String>>,
    done: Option<DiskDone>,
}

#[derive(Default)]
pub(super) struct Disk {
    held: Mutex<Held>,
    queue: Queue,
    /// Held while a project's folders are looked for (what an interrupted clean-up left gets its
    /// name back then) and while one goes.
    work: Mutex<()>,
    sending: Mutex<()>,
}

/// The project a folder is being deleted from, while it is: nothing of it starts meanwhile.
pub(super) struct Claim {
    /// The listed projects held, as listed, and the folder that holds them.
    paths: Vec<String>,
    scope: PathBuf,
    /// Those whose server was asked for meanwhile: told why, until it is over.
    refused: Vec<String>,
}

/// A listed project: its path and name, and its folder as the system writes it.
#[derive(Clone)]
struct Listed {
    path: String,
    name: String,
    real: PathBuf,
    work: Option<PathBuf>,
    /// The other paths the same folder is listed by (through a link).
    also: Vec<String>,
}

impl Listed {
    fn paths(&self) -> impl Iterator<Item = &str> {
        std::iter::once(&self.path).chain(&self.also).map(String::as_str)
    }
}

/* ---------- what can be deleted ---------- */

#[derive(Debug, Clone, PartialEq, Eq)]
struct Found {
    parent: PathBuf,
    /// The entry's name; for what an interrupted clean-up left, the one it was given.
    name: String,
    kind: FolderKind,
    leftover: bool,
}

impl Found {
    fn path(&self) -> PathBuf {
        self.parent.join(&self.name)
    }
}

fn is_file(path: PathBuf) -> bool {
    fs::metadata(path).is_ok_and(|meta| meta.is_file())
}

/// What the folder `name` in `parent` is, by its name and what is beside it; `at_root`: `parent` is
/// the project's own folder. `None` for anything not on the list.
fn kind_of(parent: &Path, name: &str, at_root: bool) -> Option<FolderKind> {
    match name {
        "target" => is_file(parent.join("Cargo.toml")).then_some(FolderKind::Target),
        "node_modules" => is_file(parent.join("package.json")).then_some(FolderKind::NodeModules),
        "vendor" => is_file(parent.join("composer.json")).then_some(FolderKind::Vendor),
        _ if CACHES.contains(&name) => at_root.then_some(FolderKind::Cache),
        _ if OUTPUTS.contains(&name) => {
            let package = read_regular_string(&parent.join("package.json"), MANIFEST_BYTES)?;
            crate::resolve::has_script(&package, "build").then_some(FolderKind::Output)
        }
        _ => None,
    }
}

/// The folders of agents' worktrees of the project at `root`, where they really are: one of them may
/// be reached through a link, out of the project too.
fn worktrees(root: &Path) -> Vec<PathBuf> {
    WORKTREES.iter().filter_map(|at| fs::canonicalize(root.join(at)).ok()).filter(|at| at.is_dir()).collect()
}

/// The folders on the list in the project at `root`, those of other listed projects in it left to
/// them; every link seen on the way, those right in `node_modules` too; and the folders with a
/// configuration of cargo's. In worktrees out of the project only the last two are looked for.
fn find(root: &Path, others: &[PathBuf]) -> (Vec<Found>, Vec<PathBuf>, Vec<PathBuf>) {
    let (mut found, mut links, mut cargo) = (Vec::new(), Vec::new(), Vec::new());
    let mut left = VecDeque::from([(root.to_path_buf(), 0)]);
    left.extend(worktrees(root).into_iter().map(|at| (at, DEPTH - 3)));
    let mut seen = 0;

    while let Some((dir, depth)) = left.pop_front() {
        seen += 1;
        if seen > FOLDERS {
            break;
        }
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if kind.is_symlink() {
                links.push(path.clone());
            } else if !kind.is_dir() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_string) else {
                continue;
            };
            if name == ".cargo" {
                cargo.push(dir.clone());
            } else if name == "node_modules" && kind.is_dir() {
                links.extend(package_links(&path));
            }
            let own = disk::away_of(&name).map(|(own, _)| own.to_string());
            if let Some(is) = kind_of(&dir, own.as_deref().unwrap_or(&name), dir == root) {
                let folder = Found { parent: dir.clone(), name, kind: is, leftover: own.is_some() };
                if dir.starts_with(root) && !others.iter().any(|other| dir.starts_with(other)) && !found.contains(&folder) {
                    found.push(folder);
                }
                continue;
            }
            // A folder of that name that isn't made again (`vendor` of a Go module) is looked
            // through like any other, but never packages.
            if kind.is_dir() && depth < DEPTH && !name.starts_with('.') && name != "node_modules" && !others.contains(&path) {
                left.push_back((path, depth + 1));
            }
        }
    }
    (found, links, cargo)
}

/// The packages in `modules` (a `node_modules`) that are links: its own and its scopes', as `npm
/// link` and a workspace make them.
fn package_links(modules: &Path) -> Vec<PathBuf> {
    let (mut links, mut scopes) = (Vec::new(), Vec::new());
    let mut look = |dir: &Path, scopes: &mut Vec<PathBuf>| {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            match entry.file_type() {
                Ok(kind) if kind.is_symlink() => links.push(entry.path()),
                Ok(kind) if kind.is_dir() && entry.file_name().to_string_lossy().starts_with('@') => scopes.push(entry.path()),
                _ => {}
            }
        }
    };
    look(modules, &mut scopes);
    for scope in scopes {
        look(&scope, &mut Vec::new());
    }
    links
}

/// `link` is a package of a `node_modules`.
fn is_package(link: &Path) -> bool {
    link.ancestors().skip(1).take(2).any(|above| above.file_name().is_some_and(|name| name == "node_modules"))
}

/// Who may use a folder from elsewhere.
struct Users {
    /// Where each link leads that a folder could be used through, the link, and the project it is in.
    links: Vec<(PathBuf, PathBuf, String)>,
    /// Each build folder cargo is told to use, and the folder whose configuration says so; `None`
    /// for the user's own word, which every project hears.
    targets: Vec<(Option<PathBuf>, PathBuf)>,
}

/// The project's own folders, for a use of them from `at`: not its worktrees, nor a project listed
/// in it, which are someone else's.
fn is_own(at: &Path, project: &Listed, listed: &[Listed]) -> bool {
    let apart = listed.iter().map(|other| other.real.clone()).filter(|real| *real != project.real && real.starts_with(&project.real)).chain(worktrees(&project.real));
    at.starts_with(&project.real) && !apart.into_iter().any(|other| at.starts_with(other))
}

/// The build folder `target`, told of by the configuration in `base`, isn't `project`'s alone.
fn is_shared(base: Option<&Path>, target: &Path, project: &Listed, listed: &[Listed]) -> bool {
    base.is_none_or(|base| !is_own(base, project, listed) && !(base.starts_with(&project.real) && target.starts_with(base)))
}

/// The folder whose lock file says what comes back into `node_modules` in `parent`: itself, or a
/// workspace's own above it (up to `scope`) whose lock file names it.
fn packages_locked(parent: &Path, scope: &Path) -> Option<PathBuf> {
    let locks = |dir: &Path| crate::deps::NODE_LOCKS.iter().map(|name| dir.join(name)).filter(|lock| fs::metadata(lock).is_ok_and(|meta| meta.is_file() && meta.len() > 0)).collect::<Vec<_>>();
    if !locks(parent).is_empty() {
        return Some(parent.to_path_buf());
    }
    for above in parent.ancestors().skip(1).take_while(|above| above.starts_with(scope)) {
        let within = slashed(parent.strip_prefix(above).ok()?)?;
        let named = [format!("\"{within}\""), format!("\n  {within}:"), format!("\n  '{within}':"), format!("workspace:{within}\"")];
        let locks = locks(above);
        if !locks.is_empty() {
            let names = |lock: &PathBuf| read_regular_string(lock, LOCK_BYTES).is_some_and(|text| named.iter().any(|name| text.contains(name)));
            return locks.iter().any(names).then(|| above.to_path_buf());
        }
    }
    None
}

/// `path` with `/` between its parts.
fn slashed(path: &Path) -> Option<String> {
    let parts: Option<Vec<&str>> = path.components().map(|part| if let Component::Normal(part) = part { part.to_str() } else { None }).collect();
    Some(parts?.join("/"))
}

/// How a folder comes back; an error when nothing says what would.
fn way_of(found: &Found, project: &Listed, scope: &Path) -> Result<Way, Lock> {
    let install = |id: &'static str, dir: &Path| {
        let command = crate::deps::ecosystem(id).and_then(|ecosystem| crate::deps::install_command(ecosystem, dir).ok()).ok_or(Lock::NoLockFile)?.0;
        let garage = project.work.as_deref().is_some_and(|work| disk::id_of(work) == disk::id_of(dir));
        Ok(Way::Install { command: command.to_string(), ecosystem: id, garage })
    };
    match found.kind {
        FolderKind::Target => Ok(Way::Build),
        FolderKind::NodeModules => install("npm", &packages_locked(&found.parent, scope).ok_or(Lock::NoLockFile)?),
        FolderKind::Vendor if is_file(found.parent.join("composer.lock")) => install("composer", &found.parent),
        FolderKind::Vendor => Err(Lock::NoLockFile),
        FolderKind::Cache => Ok(Way::Itself),
        FolderKind::Output => Ok(Way::Script),
    }
}

/// The folder whose users may be this one's too: the outermost of the listed projects it is in and
/// of the repository it is in.
fn scope_of(parent: &Path, listed: &[Listed]) -> PathBuf {
    let top = parent.ancestors().find(|at| fs::symlink_metadata(at.join(".git")).is_ok());
    let holders = listed.iter().map(|project| project.real.as_path()).filter(|real| parent.starts_with(real));
    holders.chain(top).min_by_key(|at| at.components().count()).unwrap_or(parent).to_path_buf()
}

/// Who uses the listed projects' folders from elsewhere: through the links in the listed projects and
/// in the folders beside them and of the projects folder, and as cargo's build folder.
fn users(listed: &[Listed], projects_dir: Option<&Path>) -> Users {
    let mut dirs: Vec<(PathBuf, String)> = listed.iter().map(|project| (project.real.clone(), project.name.clone())).collect();
    let around: HashSet<PathBuf> = listed.iter().filter_map(|project| project.real.parent().map(Path::to_path_buf)).chain(projects_dir.map(Path::to_path_buf)).collect();
    let mut links = Vec::new();
    // Cargo reads its configuration in every folder above a crate.
    let mut bases: HashSet<PathBuf> = listed.iter().flat_map(|project| project.real.ancestors().skip(1)).map(Path::to_path_buf).collect();
    for dir in around {
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            let (path, name) = (entry.path(), entry.file_name().to_string_lossy().into_owned());
            if entry.file_type().is_ok_and(|kind| kind.is_dir()) && !name.starts_with('.') && !dirs.iter().any(|(own, _)| *own == path) {
                dirs.push((path, name));
            }
        }
    }
    let reals: Vec<PathBuf> = listed.iter().map(|project| project.real.clone()).collect();
    for (at, (dir, name)) in dirs.iter().enumerate() {
        // Beside the listed projects only what a link of theirs could be: its own folder and those
        // right in it.
        let seen = if at < listed.len() {
            let (_, seen, cargo) = find(dir, &reals);
            bases.extend(cargo);
            seen
        } else {
            near_links(dir)
        };
        links.extend(seen.into_iter().filter_map(|link| Some((fs::canonicalize(&link).ok()?, link, name.clone()))));
    }
    let told = bases.iter().flat_map(|base| configured_targets(&base.join(".cargo"), base).into_iter().map(|target| (Some(base.clone()), target)));
    let targets = told.chain(shared_targets().into_iter().map(|target| (None, target)));
    Users { links, targets: targets.filter_map(|(base, target)| Some((base, fs::canonicalize(target).ok()?))).collect() }
}

fn near_links(dir: &Path) -> Vec<PathBuf> {
    let mut links = Vec::new();
    let mut look = |dir: &Path, deeper: Option<&mut Vec<PathBuf>>| {
        let mut deeper = deeper;
        for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
            match entry.file_type() {
                Ok(kind) if kind.is_symlink() => links.push(entry.path()),
                Ok(kind) if kind.is_dir() && entry.file_name() != "node_modules" && entry.file_name() != ".git" => {
                    if let Some(deeper) = deeper.as_deref_mut() {
                        deeper.push(entry.path());
                    }
                }
                _ => {}
            }
        }
    };
    let mut inner = Vec::new();
    look(dir, Some(&mut inner));
    for dir in inner {
        look(&dir, None);
    }
    links
}

/// The gate on the folder itself, all but what is in it (`walked`) and what runs (`Core::disk_busy`).
/// `Ok(None)`: not a folder of the list after all, so it isn't even shown.
fn told(found: &Found, project: &Listed, listed: &[Listed], users: &Users) -> Result<Option<Way>, (Way, Lock)> {
    let path = found.path();
    let scope = scope_of(&found.parent, listed);
    let way = way_of(found, project, &scope);
    let shown = way.clone().unwrap_or(match found.kind {
        FolderKind::Vendor => Way::Install { command: "composer install".into(), ecosystem: "composer", garage: false },
        _ => Way::Install { command: "npm install".into(), ecosystem: "npm", garage: false },
    });
    let no = |lock: Lock| Err((shown.clone(), lock));

    // Git's word first: a cache or an output it doesn't ignore isn't on the list at all.
    let made = matches!(found.kind, FolderKind::Cache | FolderKind::Output);
    if !disk::real_dir(&path) {
        return if made { Ok(None) } else { no(if fs::symlink_metadata(&path).is_ok() { Lock::Link } else { Lock::Gone }) };
    }
    // A build folder other projects build into too is only shown.
    if found.kind == FolderKind::Target && users.targets.iter().any(|(base, target)| (target.starts_with(&path) || path.starts_with(target)) && is_shared(base.as_deref(), target, project, listed)) {
        return Ok(None);
    }
    match standing(&found.parent, &found.name) {
        Standing::Ignored => {}
        Standing::NoGit if !made => {}
        // What an interrupted clean-up left goes by a name no ignore rule knows.
        Standing::NoGit | Standing::Unignored if found.leftover => {}
        Standing::NoGit | Standing::Unignored if made => return Ok(None),
        Standing::Unignored | Standing::NoGit => return no(Lock::NotIgnored),
        Standing::Tracked => return no(Lock::Tracked),
        Standing::Unknown => return no(Lock::GitUnknown),
    }
    if let Err(lock) = way {
        return no(lock);
    }
    if found.kind == FolderKind::Target && !is_file(path.join("CACHEDIR.TAG")) && !is_file(path.join(".rustc_info.json")) {
        return no(Lock::NotCargo);
    }
    if let Some(inside) = listed.iter().find(|other| other.real.starts_with(&path)) {
        return no(Lock::Holds { name: inside.name.clone() });
    }
    // The project's own links are used with it. A package linked from elsewhere takes its own packages
    // from the folders it is in, and may be what its build made.
    let used = |to: &Path, link: &Path| {
        let package = is_package(link)
            && match found.kind {
                FolderKind::NodeModules => to.starts_with(&found.parent) || path.starts_with(to),
                FolderKind::Output => path.starts_with(to),
                _ => false,
            };
        to.starts_with(&path) || package
    };
    if let Some((_, _, name)) = users.links.iter().find(|(to, link, _)| !link.starts_with(&path) && used(to, link) && !is_own(link, project, listed)) {
        return no(Lock::LinkedFrom { name: name.clone() });
    }
    Ok(Some(shown))
}

/// The gate on what a walk found in it.
fn walked(found: &Walked) -> Option<Lock> {
    if found.repo {
        Some(Lock::Repository)
    } else if found.mount {
        Some(Lock::Mounted)
    } else if found.unread {
        Some(Lock::Unreadable)
    } else {
        None
    }
}

/* ---------- what runs ---------- */

/// The processes of one moment, each with the folders its own folder and its program are in, told
/// by what they are and not by how they are written.
struct Procs {
    list: Vec<(OpenProcess, Vec<Id>, Vec<Id>)>,
}

impl Procs {
    fn read() -> Option<Self> {
        Some(Self::of(process::open_table()?))
    }

    fn of(table: Vec<OpenProcess>) -> Self {
        let mut known: HashMap<PathBuf, Option<Id>> = HashMap::new();
        let mut holders = |path: Option<&Path>| -> Vec<Id> {
            let above = path.into_iter().flat_map(Path::ancestors);
            above.filter_map(|at| *known.entry(at.to_path_buf()).or_insert_with(|| disk::id_of(at))).collect()
        };
        let list = table.into_iter().map(|process| {
            let (cwd, exe) = (holders(process.cwd.as_deref()), holders(process.exe.as_deref()));
            (process, cwd, exe)
        });
        Self { list: list.collect() }
    }

    /// What of them uses the folder at `path`, or may: a program of it, one working in it, one
    /// that names it, any that isn't known to be harmless in `scope`; or one of the builders whose
    /// folder can't be read.
    fn using(&self, path: &Path, scope: &Path) -> Option<Lock> {
        let (Some(folder), Some(scope)) = (disk::id_of(path), disk::id_of(scope)) else {
            return Some(Lock::ProcessUnknown { name: None });
        };
        let written = path.to_string_lossy();
        let written = written.strip_prefix(r"\\?\").unwrap_or(&written);
        for (process, cwd, exe) in &self.list {
            let name = || process.info.name.clone();
            let harmless = process::runs_one_of(&process.info, HARMLESS);
            if exe.contains(&folder) || cwd.contains(&folder) || (!harmless && (cwd.contains(&scope) || process.info.line.contains(written))) {
                return Some(Lock::Process { name: name() });
            }
            if cwd.is_empty() && process::runs_one_of(&process.info, BUILDERS) {
                return Some(Lock::ProcessUnknown { name: Some(name()) });
            }
        }
        None
    }
}

/// Cargo holds one of `target`'s locks: a build writes into it, wherever it was started.
fn cargo_builds(target: &Path) -> bool {
    let dirs = |at: &Path| fs::read_dir(at).into_iter().flatten().flatten().filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir())).map(|entry| entry.path()).collect::<Vec<_>>();
    let first = dirs(target);
    let second: Vec<PathBuf> = first.iter().filter(|at| !is_file(at.join(".cargo-lock"))).flat_map(|at| dirs(at)).collect();
    first.iter().chain(&second).map(|at| at.join(".cargo-lock")).filter(|lock| fs::symlink_metadata(lock).is_ok_and(|meta| meta.is_file())).any(|lock| {
        // One that can't be opened can't be told: held.
        fs::File::open(&lock).map_or(true, |file| file.try_lock().is_err())
    })
}

/// What of Pitwall's own, or of a VS Code window's, runs or is on its way up in the listed projects
/// in `scope`; the name is said for a project other than `project`.
fn running(inner: &Inner, project: &Listed, scope: &Path, listed: &[Listed]) -> Option<Lock> {
    listed.iter().filter(|other| other.real.starts_with(scope)).flat_map(|other| other.paths().map(move |path| (other, path))).find_map(|(other, path)| {
        let name = || (other.path != project.path).then(|| other.name.clone());
        let starting = inner.pending.get(path).is_some_and(|pending| matches!(pending.action, Action::Start | Action::Restart));
        if inner.runs.contains_key(path) || inner.busy.contains(path) || starting || inner.supervisor.holds(path) {
            return Some(Lock::Server { name: name() });
        }
        let command = format!("{path}\u{1f}");
        if inner.jobs.keys().chain(&inner.stopping).any(|key| key.starts_with(&command)) || inner.supervisor.holds_under(&command) {
            return Some(Lock::Command { name: name() });
        }
        let elsewhere = inner.peers.iter().any(|peer| peer.projects.iter().any(|p| p.running && same_path(&p.folder_path, path)));
        elsewhere.then(|| Lock::Editor { name: name() })
    })
}

impl Inner {
    /// The project at `path` is held while one of its folders is deleted.
    pub(super) fn cleaned_now(&self, path: &str) -> bool {
        self.cleaning.as_ref().is_some_and(|claim| claim.paths.iter().any(|held| same_path(held, path)))
    }
}

/// Lets the project go however the deletion ended.
struct Release<'a>(&'a Core);

impl Drop for Release<'_> {
    fn drop(&mut self) {
        {
            let mut inner = self.0.lock();
            for path in inner.cleaning.take().map(|claim| claim.refused).unwrap_or_default() {
                inner.issues.remove(&path);
                inner.issue_texts.remove(&path);
            }
        }
        self.0.notify();
    }
}

impl Core {
    fn disk_held(&self) -> MutexGuard<'_, Held> {
        self.disk.held.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn disk_listed(&self) -> Vec<Listed> {
        let projects: Vec<(String, String)> = self.snapshot().projects.into_iter().map(|project| (project.path, project.name)).collect();
        let mut listed: Vec<Listed> = Vec::new();
        for (path, name) in projects {
            let Ok(real) = fs::canonicalize(&path) else {
                continue;
            };
            if let Some(same) = listed.iter_mut().find(|other| other.real == real) {
                same.also.push(path);
            } else if real.is_dir() && real.parent().is_some() {
                let work = self.work_dir(&path);
                listed.push(Listed { path, name, real, work, also: Vec::new() });
            }
        }
        listed
    }

    fn disk_projects_dir(&self) -> Option<PathBuf> {
        let dir = self.lock().settings.projects_dir.clone()?;
        fs::canonicalize(dir).ok()
    }

    /// The volume the page tells of: the projects folder's, else the first project's.
    fn disk_volume(&self, listed: &[Listed]) -> Option<Volume> {
        disk::volume(&self.disk_projects_dir().or_else(|| listed.first().map(|project| project.real.clone()))?)
    }

    fn disk_view(&self) -> DiskState {
        let held = self.disk_held();
        let folders = held.rows.iter().map(|row| DiskFolder { lock: row.fixed.clone().or_else(|| row.live.clone()), ..row.view.clone() });
        DiskState {
            measuring: held.measuring,
            cleaning: held.cleaning.clone(),
            measured_at: held.measured_at,
            volume: held.volume,
            folders: folders.collect(),
            shown: held.shown.clone(),
            done: held.done.clone(),
        }
    }

    fn disk_send(&self) {
        let _sending = self.disk.sending.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        self.emit(CoreEvent::Disk(self.disk_view()));
    }

    /// The Disk tab as it stands, with what runs looked at now. Blocks for that look.
    pub fn disk_state(&self) -> DiskState {
        self.disk_look();
        self.disk_view()
    }

    /// Measures again: one project's folders (`path`), or all there is, off the caller's thread;
    /// each folder's size is sent as it is told.
    pub fn disk_measure(self: &Arc<Self>, path: Option<&str>) {
        let paths = match path {
            Some(path) => vec![path.to_string()],
            None => {
                {
                    let mut held = self.disk_held();
                    if held.cleaning.is_none() {
                        held.done = None;
                    }
                }
                self.listed_paths().into_iter().chain([SHOWN.to_string()]).collect()
            }
        };
        if !self.disk.queue.push(paths) {
            return;
        }
        let core = Arc::clone(self);
        thread::spawn(move || {
            while let Some(paths) = core.disk.queue.next() {
                core.disk_measure_now(&paths);
            }
        });
    }

    /// A project's packages were installed: its folders are measured again, once the tab was opened.
    pub(super) fn disk_follow(self: &Arc<Self>, path: &str) {
        if self.disk_held().measured_at.is_some() {
            self.disk_measure(Some(path));
        }
    }

    fn disk_measure_now(&self, paths: &[String]) {
        let listed = self.disk_listed();
        {
            let mut held = self.disk_held();
            held.measuring = true;
            held.rows.retain(|row| listed.iter().any(|project| project.path == row.view.project));
            held.volume = self.disk_volume(&listed);
        }
        self.disk_send();

        // Every folder first, by name, then their sizes as they come.
        let asked: Vec<&Listed> = listed.iter().filter(|project| paths.contains(&project.path)).collect();
        if !asked.is_empty() {
            let users = users(&listed, self.disk_projects_dir().as_deref());
            for project in &asked {
                let rows = self.disk_rows(project, &listed, &users);
                let mut held = self.disk_held();
                let old: HashMap<String, (Option<u64>, u64)> = held.rows.iter().map(|row| (row.view.id.clone(), (row.view.size, row.view.changed))).collect();
                held.rows.retain(|row| row.view.project != project.path);
                held.rows.extend(rows.into_iter().map(|mut row| {
                    if let (None, Some((size, changed))) = (row.view.size, old.get(&row.view.id)) {
                        (row.view.size, row.view.changed) = (*size, *changed);
                    }
                    row
                }));
            }
            self.disk_look();
            self.disk_send();
        }
        let sized: Vec<(String, PathBuf)> = {
            let held = self.disk_held();
            let of = held.rows.iter().filter(|row| row.fixed != Some(Lock::Link) && asked.iter().any(|project| project.path == row.view.project));
            of.map(|row| (row.view.id.clone(), row.found.path())).collect()
        };
        for (id, path) in sized {
            if self.lock().disposed {
                return;
            }
            let found = disk::walk(&path, u64::MAX);
            {
                let mut held = self.disk_held();
                if let Some(row) = held.rows.iter_mut().find(|row| row.view.id == id) {
                    (row.view.size, row.view.changed) = (Some(found.bytes), found.newest);
                    row.fixed = row.fixed.take().or_else(|| walked(&found));
                }
            }
            self.disk_send();
        }

        if paths.iter().any(|path| path == SHOWN) {
            self.disk_measure_shown(&listed);
        }
        {
            let mut held = self.disk_held();
            held.measuring = false;
            held.measured_at = Some(now_ms());
            held.volume = self.disk_volume(&listed);
        }
        self.disk_send();
    }

    /// The project's folders on the list, each as the gate has it but for its size and what runs.
    fn disk_rows(&self, project: &Listed, listed: &[Listed], users: &Users) -> Vec<Row> {
        let _work = self.disk.work.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let others: Vec<PathBuf> = listed.iter().map(|other| other.real.clone()).filter(|real| *real != project.real).collect();
        let mut found = find(&project.real, &others).0;
        // What an interrupted clean-up left is itself again wherever its name is still free.
        if found.iter().filter(|found| found.leftover).filter(|found| disk::recover(&found.parent, &found.name)).count() > 0 {
            found = find(&project.real, &others).0;
        }
        found.into_iter().filter_map(|found| row_of(found, project, listed, users)).collect()
    }

    /// What is only shown, measured one after the other.
    fn disk_measure_shown(&self, listed: &[Listed]) {
        let mut shown: Vec<DiskShown> = Vec::new();
        let mut dirs: Vec<(PathBuf, u64)> = Vec::new();
        let mut add = |kind: &'static str, name: Option<String>, dir: PathBuf| {
            if disk::real_dir(&dir) && !dirs.iter().any(|(own, _)| *own == dir) {
                shown.push(DiskShown { kind, name, path: dir.to_string_lossy().into_owned(), size: None, recent: 0 });
                dirs.push((dir, if matches!(kind, "claude" | "codex") { now_ms().saturating_sub(RECENT_MS) } else { u64::MAX }));
            }
        };
        // An agent that is off is looked at for nothing.
        if self.agent_on(Agent::Claude) {
            add("claude", None, self.cfg.claude_dir.clone());
        }
        if self.agent_on(Agent::Codex) {
            for home in self.codex_homes() {
                add("codex", None, home.join("sessions"));
                add("codex", None, home.join("archived_sessions"));
            }
        }
        for project in listed {
            let name = Some(project.name.clone());
            add("logs", name.clone(), project.real.join("storage").join("logs"));
            for venv in [".venv", "venv"] {
                if is_file(project.real.join(venv).join("pyvenv.cfg")) {
                    add("venv", name.clone(), project.real.join(venv));
                }
            }
        }
        for (base, target) in users(listed, self.disk_projects_dir().as_deref()).targets {
            let holder = listed.iter().filter(|project| target.starts_with(&project.real)).max_by_key(|project| project.real.components().count());
            if holder.is_none_or(|project| is_shared(base.as_deref(), &target, project, listed)) {
                add("shared", holder.map(|project| project.name.clone()), target);
            }
        }
        self.disk_held().shown = shown.clone();
        self.disk_send();

        for (at, (dir, since)) in dirs.iter().enumerate() {
            if self.lock().disposed {
                return;
            }
            let found = disk::walk(dir, *since);
            shown[at].size = Some(found.bytes);
            shown[at].recent = found.recent;
            self.disk_held().shown = shown.clone();
            self.disk_send();
        }
    }

    /// What runs now, looked at for every folder on the list.
    fn disk_look(&self) {
        let rows: Vec<Row> = self.disk_held().rows.clone();
        if rows.is_empty() {
            return;
        }
        let listed = self.disk_listed();
        let procs = Procs::read();
        let locks: HashMap<String, Option<Lock>> = rows
            .iter()
            .map(|row| {
                let project = listed.iter().find(|project| project.path == row.view.project);
                let lock = match project {
                    Some(_) if row.fixed.is_some() => None,
                    Some(project) => self.disk_busy(&row.found, project, &listed, procs.as_ref()),
                    None => Some(Lock::Gone),
                };
                (row.view.id.clone(), lock)
            })
            .collect();
        for row in &mut self.disk_held().rows {
            if let Some(lock) = locks.get(&row.view.id) {
                row.live.clone_from(lock);
            }
        }
    }

    /// The gate on what runs: Pitwall's own, a VS Code window's, a cargo at work, any process.
    fn disk_busy(&self, found: &Found, project: &Listed, listed: &[Listed], procs: Option<&Procs>) -> Option<Lock> {
        let scope = scope_of(&found.parent, listed);
        if let Some(lock) = running(&self.lock(), project, &scope, listed) {
            return Some(lock);
        }
        if found.kind == FolderKind::Target && cargo_builds(&found.path()) {
            return Some(Lock::Process { name: "cargo".into() });
        }
        match procs {
            Some(procs) => procs.using(&found.path(), &scope),
            None => Some(Lock::ProcessUnknown { name: None }),
        }
    }

    /// A folder of the project at `path` goes now: nothing of it starts.
    pub(super) fn disk_holds(&self, path: &str) -> bool {
        let inner = self.lock();
        if inner.cleaned_now(path) {
            return true;
        }
        let Some(scope) = inner.cleaning.as_ref().map(|claim| claim.scope.clone()) else {
            return false;
        };
        drop(inner);
        fs::canonicalize(path).is_ok_and(|real| real.starts_with(scope))
    }

    /// `disk_holds`, asked for a start of its server: the project then says why nothing came of it,
    /// until the deletion is over.
    pub(super) fn disk_refuses(&self, path: &str) -> bool {
        if !self.disk_holds(path) {
            return false;
        }
        {
            let mut inner = self.lock();
            if inner.cleaning.is_none() {
                return false;
            }
            let text = || t!("core.disk.cleaning");
            inner.pending.remove(path);
            inner.issues.insert(path.to_string(), Issue { kind: "error".into(), text: text() });
            inner.issue_texts.insert(path.to_string(), Arc::new(text));
            if let Some(claim) = &mut inner.cleaning {
                claim.refused.push(path.to_string());
            }
        }
        self.notify();
        true
    }

    /// Deletes the folders `ids` (as the list names them) for good, one after the other, each only
    /// once the gate said yes to it again; blocks until it is over. Only ever called from the user's
    /// confirm in the tab's dialog.
    pub fn disk_clean(self: &Arc<Self>, ids: &[String]) -> Result<(), String> {
        let picked: Vec<Row> = {
            let mut held = self.disk_held();
            if held.cleaning.is_some() {
                return Err(t!("core.disk.busy"));
            }
            // By the path, with the mark the user was shown: a measuring since may have found another
            // folder there, which `disk_clean_one` then leaves alone.
            let pick = |row: &Row| {
                let id = ids.iter().find(|id| id.split_once(' ').is_some_and(|(_, path)| path == row.view.path))?;
                Some(Row { view: DiskFolder { id: id.clone(), ..row.view.clone() }, ..row.clone() })
            };
            let picked: Vec<Row> = held.rows.iter().filter_map(pick).collect();
            if picked.is_empty() {
                return Err(t!("core.disk.gone"));
            }
            held.done = None;
            held.cleaning = Some(picked.iter().map(|row| row.view.id.clone()).collect());
            picked
        };
        // One place on each volume a folder goes from.
        let mut places: HashMap<Option<u64>, PathBuf> = HashMap::new();
        for row in &picked {
            places.entry(disk::id_of(&row.found.parent).map(|id| id.0)).or_insert_with(|| row.found.parent.clone());
        }
        let free = || places.values().filter_map(|place| disk::volume(place)).map(|volume| volume.free).sum::<u64>();
        let before = free();
        self.disk_send();

        let mut ends = Vec::new();
        for mut row in picked {
            let end = if self.lock().disposed { Err(Lock::Gone) } else { self.disk_clean_one(&row) };
            let end = match end {
                Ok((removed, size)) => {
                    row.view.size = Some(size);
                    match removed {
                        Removed::Whole => "cleaned",
                        Removed::Partly => "partly",
                        Removed::Failed => "failed",
                        Removed::Changed => {
                            row.view.lock = Some(Lock::Gone);
                            "kept"
                        }
                    }
                }
                Err(lock) => {
                    row.view.lock = Some(lock);
                    "kept"
                }
            };
            {
                let mut held = self.disk_held();
                if let Some(cleaning) = &mut held.cleaning {
                    cleaning.retain(|id| *id != row.view.id);
                }
                if end == "cleaned" {
                    held.rows.retain(|other| other.view.id != row.view.id);
                }
            }
            ends.push(DiskEnd { folder: row.view, end });
            self.disk_send();
        }

        // What really came free, once the disk's word stands still.
        let mut after = free();
        if ends.iter().any(|end| matches!(end.end, "cleaned" | "partly")) {
            for _ in 0..SETTLE_ROUNDS {
                thread::sleep(SETTLE_WAIT);
                let now = free();
                let still = now.abs_diff(after) < 1024 * 1024;
                after = now;
                if still {
                    break;
                }
            }
        }
        let mut projects: Vec<String> = ends.iter().map(|end| end.folder.project.clone()).collect();
        projects.dedup();
        let volume = self.disk_volume(&self.disk_listed());
        {
            let mut held = self.disk_held();
            held.cleaning = None;
            held.volume = volume;
            held.done = Some(DiskDone { ends, before, freed: after.saturating_sub(before), at: now_ms() });
        }
        self.disk_look();
        self.disk_send();
        for path in projects {
            self.deps_look_again(&path);
            self.disk_measure(Some(&path));
        }
        Ok(())
    }

    /// One folder: its project held, looked for anew where it was, the whole gate again, and only
    /// then deleted. What came of it and the size it had, or why it stays.
    fn disk_clean_one(&self, row: &Row) -> Result<(Removed, u64), Lock> {
        let _work = self.disk.work.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let listed = self.disk_listed();
        let project = listed.iter().find(|project| project.path == row.view.project).ok_or(Lock::Gone)?;
        let scope = scope_of(&row.found.parent, &listed);
        // Held first, so that nothing of it starts from here on; what runs already is seen below.
        self.lock().cleaning = Some(Claim {
            paths: listed.iter().filter(|other| other.real.starts_with(&scope)).flat_map(Listed::paths).map(str::to_string).collect(),
            scope,
            refused: Vec::new(),
        });
        let _release = Release(self);

        let others: Vec<PathBuf> = listed.iter().map(|other| other.real.clone()).filter(|real| *real != project.real).collect();
        let found = find(&project.real, &others).0.into_iter().find(|found| *found == row.found).ok_or(Lock::Gone)?;
        let path = found.path();
        // The very folder that is looked at from here on is the one that goes, or none.
        let id = disk::id_of(&path).ok_or(Lock::Gone)?;
        // And it is the one the user was shown, not one put in its place since.
        if row.view.id != id_word(&path).ok_or(Lock::Gone)? {
            return Err(Lock::Gone);
        }
        let users = users(&listed, self.disk_projects_dir().as_deref());
        told(&found, project, &listed, &users).map_err(|(_, lock)| lock)?.ok_or(if found.kind == FolderKind::Target { Lock::Gone } else { Lock::NotIgnored })?;
        let inside = disk::walk(&path, u64::MAX);
        if let Some(lock) = walked(&inside) {
            return Err(lock);
        }
        // What runs is looked at last, right before it goes.
        if let Some(lock) = self.disk_busy(&found, project, &listed, Procs::read().as_ref()) {
            return Err(lock);
        }
        Ok((disk::remove(&found.parent, &found.name, id), inside.bytes))
    }
}

/// `DiskFolder::id` of the folder now at `path`.
fn id_word(path: &Path) -> Option<String> {
    Some(format!("{} {}", disk::mark_of(path)?, path.to_str()?))
}

fn row_of(found: Found, project: &Listed, listed: &[Listed], users: &Users) -> Option<Row> {
    let path = found.path();
    // Taken before anything else is told of it.
    let id = id_word(&path)?;
    let (way, fixed) = match told(&found, project, listed, users) {
        Ok(Some(way)) => (way, None),
        Ok(None) => return None,
        Err((way, lock)) => (way, Some(lock)),
    };
    let own = disk::away_of(&found.name).map_or(found.name.as_str(), |(own, _)| own);
    let view = DiskFolder {
        id,
        path: path.to_str()?.to_string(),
        project: project.path.clone(),
        name: project.name.clone(),
        folder: slashed(found.parent.join(own).strip_prefix(&project.real).ok()?)?,
        kind: found.kind,
        way,
        size: (fixed == Some(Lock::Link)).then_some(0),
        changed: 0,
        leftover: found.leftover,
        lock: None,
    };
    Some(Row { found, view, fixed, live: None })
}

/// The build folders every Rust project shares, when the user set one: `CARGO_TARGET_DIR` of their
/// terminal, and cargo's own configuration.
fn shared_targets() -> Vec<PathBuf> {
    if cfg!(test) {
        return Vec::new();
    }
    let said = ["CARGO_TARGET_DIR", "CARGO_BUILD_TARGET_DIR"].into_iter().filter_map(process::terminal_var).map(PathBuf::from).filter(|dir| dir.is_absolute());
    let home = process::terminal_var("CARGO_HOME").map(PathBuf::from).or_else(|| Some(dirs::home_dir()?.join(".cargo")));
    said.chain(home.into_iter().flat_map(|home| configured_targets(&home, home.parent().unwrap_or(&home)))).collect()
}

/// The `target-dir` the configuration in `dir` (a `.cargo`) names, told from `base`.
fn configured_targets(dir: &Path, base: &Path) -> Vec<PathBuf> {
    let texts = ["config.toml", "config"].into_iter().filter_map(|name| read_regular_string(&dir.join(name), MANIFEST_BYTES));
    texts.flat_map(|text| text.lines().filter_map(target_dir).map(|target| base.join(target)).collect::<Vec<_>>()).collect()
}

/// The value of `target-dir` in a line of cargo's configuration, however its table is written.
fn target_dir(line: &str) -> Option<String> {
    if line.trim_start().starts_with('#') {
        return None;
    }
    let value = line.split_once("target-dir")?.1.trim_start_matches(['"', '\'']).trim_start().strip_prefix('=')?.trim_start();
    let quote = value.chars().next().filter(|quote| matches!(quote, '"' | '\''))?;
    let value = value[1..].split(quote).next()?;
    // Between double quotes a backslash is written twice.
    Some(if quote == '"' { value.replace("\\\\", "\\") } else { value.to_string() })
}

#[cfg(all(test, unix))]
mod tests;
