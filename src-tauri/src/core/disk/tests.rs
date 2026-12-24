//! The gate, each of its rules with a folder it must leave alone: a deletion can't be undone.

use std::process::{Command, Stdio};

use super::*;
use crate::process::ProcessInfo;

struct Shop {
    _tmp: tempfile::TempDir,
    projects: PathBuf,
    project: PathBuf,
    core: Arc<Core>,
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git").arg("-C").arg(dir).args(args).env("GIT_CONFIG_NOSYSTEM", "1").output().unwrap();
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
}

fn write(path: PathBuf, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// A listed project under Git with one folder of each kind, all ignored, and a Rust crate in it.
fn shop() -> Shop {
    let tmp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(tmp.path()).unwrap();
    let projects = root.join("projects");
    let project = projects.join("paddock");
    write(project.join("package.json"), r#"{"name":"paddock","scripts":{"build":"vite build"}}"#);
    write(project.join("package-lock.json"), r#"{"packages":{}}"#);
    write(project.join("node_modules/lib/index.js"), "x");
    write(project.join("dist/app.js"), "x");
    write(project.join(".vite/deps.json"), "{}");
    write(project.join("src-tauri/Cargo.toml"), "[package]");
    write(project.join("src-tauri/target/CACHEDIR.TAG"), "Signature: 8a477f597d28d172789f06886806bc55");
    write(project.join("src-tauri/target/debug/app"), "binary");
    write(project.join("src/main.ts"), "the user's own");
    write(project.join(".gitignore"), "node_modules\ndist\n.vite\ntarget\nvendor\n");
    git(&project, &["init", "-q"]);
    git(&project, &["add", "."]);

    let core = Core::new(
        CoreConfig {
            registry_dir: root.join("registry"),
            claude_dir: root.join("claude"),
            codex_home: root.join("codex"),
            antigravity_home: root.join("antigravity"),
            settings_file: root.join("settings.json"),
            claude_settings: root.join("claude-settings.json"),
            legacy_registries: Vec::new(),
            title: "Pitwall".into(),
        },
        Arc::new(|_| {}),
    );
    core.add_project(&project.to_string_lossy()).unwrap();
    Shop { _tmp: tmp, projects, project, core }
}

impl Shop {
    fn measure(&self) -> DiskState {
        self.core.disk_measure_now(&self.core.listed_paths());
        self.core.disk_view()
    }

    fn lock(&self, folder: &str) -> Option<Lock> {
        let (state, path) = (self.measure(), self.project.join(folder));
        state.folders.into_iter().find(|found| Path::new(&found.path) == path).unwrap_or_else(|| panic!("{folder} is listed")).lock
    }

    fn listed(&self, folder: &str) -> bool {
        self.measure().folders.iter().any(|found| found.folder == folder)
    }

    /// Asks for `folder` to be deleted, as the dialog does.
    fn clean(&self, folder: &str) -> Option<DiskEnd> {
        let path = self.project.join(folder).to_string_lossy().into_owned();
        let id = self.core.disk_view().folders.into_iter().find(|found| found.path == path)?.id;
        self.core.disk_clean(&[id]).ok()?;
        self.core.disk_view().done?.ends.pop()
    }

    /// `clean`, of one that must stay: nothing of it is gone and it has its own name.
    fn stays(&self, folder: &str, file: &str) -> Lock {
        let end = self.clean(folder).expect("it was on the list");
        assert_eq!(end.end, "kept", "{folder}");
        assert!(self.project.join(folder).join(file).exists(), "{folder}/{file} is still there");
        end.folder.lock.unwrap()
    }
}

#[test]
fn only_what_was_picked_goes_and_nothing_a_link_in_it_leads_to() {
    let shop = shop();
    write(shop.projects.join("kept/own.txt"), "mine");
    write(shop.projects.join("kept/ignore"), "mine");
    std::os::unix::fs::symlink(shop.projects.join("kept"), shop.project.join("node_modules/linked")).unwrap();
    std::os::unix::fs::symlink(shop.projects.join("kept/ignore"), shop.project.join("node_modules/.gitignore")).unwrap();
    assert_eq!(shop.lock("node_modules"), None);

    let end = shop.clean("node_modules").unwrap();
    assert_eq!(end.end, "cleaned");
    assert!(!shop.project.join("node_modules").exists());
    assert_eq!(fs::read_to_string(shop.projects.join("kept/own.txt")).unwrap(), "mine");
    assert_eq!(fs::read_to_string(shop.projects.join("kept/ignore")).unwrap(), "mine");
    for left in ["dist/app.js", ".vite/deps.json", "src-tauri/target/debug/app", "src/main.ts", "package-lock.json"] {
        assert!(shop.project.join(left).exists(), "{left}");
    }
    let names: Vec<String> = fs::read_dir(&shop.project).unwrap().map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect();
    assert!(names.iter().all(|name| disk::away_of(name).is_none()), "nothing is left behind: {names:?}");

    assert_eq!(shop.clean("src-tauri/target").unwrap().end, "cleaned");
    assert!(!shop.project.join("src-tauri/target").exists() && shop.project.join("src-tauri/Cargo.toml").exists());
}

#[test]
fn a_folder_off_the_list_is_deleted_by_no_word() {
    let shop = shop();
    write(shop.projects.join("other/package.json"), "{}");
    write(shop.projects.join("other/node_modules/a.js"), "x");
    // By the name of one on the list, without what makes it again beside it.
    write(shop.project.join("go/vendor/mine.go"), "x");
    write(shop.project.join("data/target/mine.csv"), "x");
    // A cache's name anywhere but in the project's own folder.
    write(shop.project.join("docs/coverage/mine.md"), "x");
    shop.measure();
    let outside = shop.projects.join("other/node_modules").to_string_lossy().into_owned();
    for id in [outside, shop.project.join("src").to_string_lossy().into_owned(), shop.project.to_string_lossy().into_owned(), format!("{}/node_modules/../src", shop.project.display())] {
        let id = id_word(Path::new(&id)).unwrap();
        assert!(shop.core.disk_clean(std::slice::from_ref(&id)).is_err(), "{id}");
    }
    for folder in ["src", "go/vendor", "data/target", "docs/coverage"] {
        assert!(!shop.listed(folder) && shop.clean(folder).is_none(), "{folder}");
    }
    assert!(shop.projects.join("other/node_modules/a.js").exists() && shop.project.join("src/main.ts").exists());
}

#[test]
fn a_link_or_a_folder_a_link_leads_to_stays() {
    let shop = shop();
    write(shop.projects.join("shared/index.js"), "x");
    fs::remove_dir_all(shop.project.join("node_modules")).unwrap();
    std::os::unix::fs::symlink(shop.projects.join("shared"), shop.project.join("node_modules")).unwrap();
    assert_eq!(shop.lock("node_modules"), Some(Lock::Link));
    assert_eq!(shop.stays("node_modules", "index.js"), Lock::Link);
    assert!(shop.projects.join("shared/index.js").exists());

    // A folder beside the project that isn't listed borrows its build folder.
    fs::create_dir_all(shop.projects.join("borrower/src-tauri")).unwrap();
    std::os::unix::fs::symlink(shop.project.join("src-tauri/target"), shop.projects.join("borrower/src-tauri/target")).unwrap();
    let borrowed = Lock::LinkedFrom { name: "borrower".into() };
    assert_eq!(shop.lock("src-tauri/target"), Some(borrowed.clone()));
    assert_eq!(shop.stays("src-tauri/target", "debug/app"), borrowed);
}

/// A link the project itself has into its packages goes stale with them; one in an agent's worktree
/// is how another session uses them, wherever the worktrees really are.
#[test]
fn a_worktrees_link_keeps_the_packages_and_nothing_out_of_the_project_is_offered() {
    let shop = shop();
    let link = |to: PathBuf, at: PathBuf| {
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        std::os::unix::fs::symlink(to, at).unwrap();
    };
    link(shop.project.join("node_modules/lib"), shop.project.join("public/lib"));
    assert_eq!(shop.lock("node_modules"), None);

    let users = Lock::LinkedFrom { name: "paddock".into() };
    link(shop.project.join("node_modules"), shop.project.join(".claude/worktrees/one/node_modules"));
    assert_eq!(shop.lock("node_modules"), Some(users.clone()));
    assert_eq!(shop.stays("node_modules", "lib/index.js"), users);

    let away = shop.projects.join("agents");
    fs::rename(shop.project.join(".claude"), &away).unwrap();
    link(away.clone(), shop.project.join(".claude"));
    write(away.join("worktrees/two/Cargo.toml"), "[package]");
    write(away.join("worktrees/two/target/CACHEDIR.TAG"), "Signature");
    assert_eq!(shop.stays_after_measure("node_modules", "lib/index.js"), users);
    assert!(shop.measure().folders.iter().all(|folder| !folder.path.contains("two")));
}

/// A bind mount is on its folder's own volume: only the table of mounts tells it.
#[test]
fn a_mount_in_a_folder_is_read_off_the_table() {
    let table = b"22 1 8:1 / / rw - ext4 /dev/sda1 rw\n40 22 8:1 /home/me/src /home/me/my\\040app/node_modules/lib rw - ext4 /dev/sda1 rw\n";
    assert!(disk::mounts_in(table, Path::new("/home/me/my app/node_modules")));
    assert!(disk::mounts_in(table, Path::new("/home/me/my app/node_modules/lib")));
    assert!(!disk::mounts_in(table, Path::new("/home/me/my app/node_modules/li")));
    assert!(disk::mounts_in(b"", Path::new("/home/me")) && disk::mounts_in(b"torn line\n", Path::new("/home/me")));
}

#[test]
fn what_git_tracks_or_does_not_ignore_stays() {
    let shop = shop();
    // Ignored, and one file of it tracked all the same.
    write(shop.project.join("dist/logo.svg"), "drawn by hand");
    git(&shop.project, &["add", "-f", "dist/logo.svg"]);
    assert_eq!(shop.lock("dist"), Some(Lock::Tracked));
    assert_eq!(shop.stays("dist", "logo.svg"), Lock::Tracked);

    // Not ignored: what is in it may be new and the user's own.
    write(shop.project.join(".gitignore"), "dist\n");
    assert_eq!(shop.lock("node_modules"), Some(Lock::NotIgnored));
    assert_eq!(shop.stays("node_modules", "lib/index.js"), Lock::NotIgnored);
    assert!(!shop.listed(".vite"), "a cache Git doesn't ignore isn't offered");

    // Git can't be asked: its word is unknown, never a yes.
    write(shop.project.join(".gitignore"), "node_modules\n");
    fs::write(shop.project.join(".git/index"), "torn").unwrap();
    assert_eq!(shop.lock("node_modules"), Some(Lock::GitUnknown));
    assert_eq!(shop.stays("node_modules", "lib/index.js"), Lock::GitUnknown);

    // No Git at all: only what its lock file or Cargo's mark tells is offered.
    fs::remove_dir_all(shop.project.join(".git")).unwrap();
    assert_eq!(shop.lock("node_modules"), None);
    assert_eq!(shop.lock("src-tauri/target"), None);
    assert!(!shop.listed("dist") && !shop.listed(".vite"));
}

/// The index says `Vendor/`, the disk `vendor/`: on a disk that doesn't tell them apart Git, asked
/// for `vendor`, says it tracks nothing.
#[test]
fn a_tracked_folder_written_in_another_case_stays() {
    let shop = shop();
    write(shop.project.join("composer.json"), "{}");
    write(shop.project.join("composer.lock"), "{}");
    write(shop.project.join("Vendor/patched.php"), "changed by hand");
    git(&shop.project, &["add", "-f", "Vendor/patched.php"]);
    fs::rename(shop.project.join("Vendor"), shop.project.join("away")).unwrap();
    fs::rename(shop.project.join("away"), shop.project.join("vendor")).unwrap();
    // A disk that does tell them apart has no such folder tracked.
    if shop.project.join("Vendor").exists() {
        assert_eq!(shop.lock("vendor"), Some(Lock::Tracked));
        assert_eq!(shop.stays("vendor", "patched.php"), Lock::Tracked);
    }
}

#[test]
fn packages_no_lock_file_names_and_a_repository_inside_stay() {
    let shop = shop();
    fs::remove_file(shop.project.join("package-lock.json")).unwrap();
    assert_eq!(shop.lock("node_modules"), Some(Lock::NoLockFile));
    assert_eq!(shop.stays("node_modules", "lib/index.js"), Lock::NoLockFile);

    // A workspace's package comes back with the workspace only when its lock file names it.
    write(shop.project.join("packages/ui/package.json"), "{}");
    write(shop.project.join("packages/ui/node_modules/a.js"), "x");
    write(shop.project.join("package-lock.json"), r#"{"packages":{"packages/other":{}}}"#);
    assert_eq!(shop.lock("packages/ui/node_modules"), Some(Lock::NoLockFile));
    write(shop.project.join("package-lock.json"), r#"{"packages":{"packages/ui":{}}}"#);
    assert_eq!(shop.lock("packages/ui/node_modules"), None);

    // A package cloned into it may hold commits that are nowhere else.
    write(shop.project.join("node_modules/lib/.git/HEAD"), "ref: refs/heads/main");
    assert_eq!(shop.lock("node_modules"), Some(Lock::Repository));
    assert_eq!(shop.stays("node_modules", "lib/index.js"), Lock::Repository);

    // `target` without Cargo's mark may be anything.
    fs::remove_file(shop.project.join("src-tauri/target/CACHEDIR.TAG")).unwrap();
    assert_eq!(shop.stays("src-tauri/target", "debug/app"), Lock::NotCargo);
}

#[test]
fn a_listed_project_inside_a_folder_keeps_it() {
    let shop = shop();
    let inner = shop.project.join("node_modules/lib");
    write(inner.join("package.json"), "{}");
    shop.core.add_project(&inner.to_string_lossy()).unwrap();
    assert_eq!(shop.stays_after_measure("node_modules", "lib/index.js"), Lock::Holds { name: "lib".into() });
}

impl Shop {
    fn stays_after_measure(&self, folder: &str, file: &str) -> Lock {
        self.measure();
        self.stays(folder, file)
    }
}

/// Said yes to while nothing was wrong with it; what changed until its turn came is seen.
#[test]
fn a_change_after_the_list_was_drawn_is_seen_before_the_deletion() {
    let shop = shop();
    assert_eq!(shop.lock("dist"), None);
    git(&shop.project, &["add", "-f", "dist/app.js"]);
    assert_eq!(shop.stays("dist", "app.js"), Lock::Tracked);

    assert_eq!(shop.lock("node_modules"), None);
    let moved = shop.projects.join("moved");
    fs::rename(shop.project.join("node_modules"), &moved).unwrap();
    std::os::unix::fs::symlink(&moved, shop.project.join("node_modules")).unwrap();
    assert_ne!(shop.clean("node_modules").unwrap().end, "cleaned");
    assert!(moved.join("lib/index.js").exists());

    let path = shop.project.to_string_lossy().into_owned();
    assert_eq!(shop.lock("src-tauri/target"), None);
    shop.core.lock().busy.insert(path.clone());
    assert_eq!(shop.stays("src-tauri/target", "debug/app"), Lock::Server { name: None });

    // Listed a second time through a link, its server running under that path alone.
    let twin = shop.projects.join("twin");
    std::os::unix::fs::symlink(&shop.project, &twin).unwrap();
    let twin = twin.to_string_lossy().into_owned();
    shop.core.add_project(&twin).unwrap();
    shop.core.lock().busy = HashSet::from([twin]);
    let end = shop.clean("src-tauri/target").unwrap();
    assert!(matches!(end.folder.lock, Some(Lock::Server { .. })), "{end:?}");
    assert!(shop.project.join("src-tauri/target/debug/app").exists());
}

/// Another folder put where the measured one was, before the confirm: it isn't what the user picked,
/// whether or not the list was measured again meanwhile.
#[test]
fn a_folder_put_in_its_place_before_the_confirm_stays() {
    for again in [false, true] {
        let shop = shop();
        let shown = shop.measure().folders.into_iter().find(|found| found.folder == "dist").unwrap();
        fs::rename(shop.project.join("dist"), shop.projects.join("moved")).unwrap();
        write(shop.project.join("dist/mine.txt"), "new");
        if again {
            shop.measure();
        }
        shop.core.disk_clean(&[shown.id]).unwrap();
        let end = shop.core.disk_view().done.unwrap().ends.pop().unwrap();
        assert_eq!((end.end, end.folder.lock), ("kept", Some(Lock::Gone)));
        assert_eq!(fs::read_to_string(shop.project.join("dist/mine.txt")).unwrap(), "new");
    }
}

/// A repository without a work tree has no `.git`; the folder may be one itself, too.
#[test]
fn a_bare_repository_stays() {
    let shop = shop();
    let bare = shop.project.join("node_modules/lib/store.git");
    git(&shop.project, &["init", "-q", "--bare", &bare.to_string_lossy()]);
    assert_eq!(shop.lock("node_modules"), Some(Lock::Repository));
    git(&shop.project, &["init", "-q", "--bare", &shop.project.join("dist").to_string_lossy()]);
    assert_eq!(shop.stays_after_measure("dist", "HEAD"), Lock::Repository);
}

/// `npm link`: another project's `node_modules` leads into this one's packages, or to the project,
/// whose packages are then taken from here.
#[test]
fn packages_another_project_links_to_stay() {
    let shop = shop();
    let other = shop.projects.join("other");
    write(other.join("package.json"), "{}");
    shop.core.add_project(&other.to_string_lossy()).unwrap();
    let linked = Some(Lock::LinkedFrom { name: "other".into() });
    for (to, at) in [("node_modules/lib", "node_modules/lib"), ("node_modules/lib", "node_modules/@pit/lib"), ("", "node_modules/@pit/paddock"), ("packages/ui", "node_modules/ui")] {
        fs::create_dir_all(shop.project.join("packages/ui")).unwrap();
        let at = other.join(at);
        fs::create_dir_all(at.parent().unwrap()).unwrap();
        assert_eq!(shop.lock("node_modules"), None);
        std::os::unix::fs::symlink(shop.project.join(to), &at).unwrap();
        assert_eq!(shop.lock("node_modules"), linked, "{to}");
        assert_eq!(shop.lock("src-tauri/target"), None);
        fs::remove_file(at).unwrap();
    }
}

/// A build folder another project's configuration names is that one's too: shown, never offered.
#[test]
fn a_build_folder_other_projects_share_is_only_shown() {
    let shop = shop();
    let target = shop.project.join("src-tauri/target");
    // The project's own word for its own folder shares nothing.
    write(shop.project.join("src-tauri/.cargo/config.toml"), "[build]\ntarget-dir = \"target\"");
    let id = shop.measure().folders.into_iter().find(|found| found.folder == "src-tauri/target").unwrap().id;

    let other = shop.projects.join("other");
    write(other.join(".cargo/config.toml"), &format!("build = {{ target-dir = '{}' }}", target.display()));
    shop.core.add_project(&other.to_string_lossy()).unwrap();
    shop.core.disk_clean(&[id]).unwrap();
    assert!(target.join("debug/app").exists(), "seen before the deletion too");
    assert!(!shop.listed("src-tauri/target"));
    shop.core.disk_measure_shown(&shop.core.disk_listed());
    assert!(shop.core.disk_view().shown.iter().any(|shown| shown.kind == "shared" && shown.path == target.to_string_lossy()));

    // One for every project under a folder.
    fs::remove_file(other.join(".cargo/config.toml")).unwrap();
    assert!(shop.listed("src-tauri/target"));
    write(shop.projects.join(".cargo/config.toml"), "build.target-dir = \"paddock/src-tauri/target\"");
    assert!(!shop.listed("src-tauri/target"));
}

/// Between the last look and the deletion another folder may take its place: it is the folder that
/// was looked at that goes, or none.
#[test]
fn a_folder_put_in_its_place_at_the_last_moment_stays() {
    let shop = shop();
    let looked_at = disk::id_of(&shop.project.join("node_modules")).unwrap();
    fs::rename(shop.project.join("node_modules"), shop.projects.join("moved")).unwrap();
    write(shop.project.join("node_modules/mine.txt"), "new");
    assert_eq!(disk::remove(&shop.project, "node_modules", looked_at), Removed::Changed);
    assert_eq!(fs::read_to_string(shop.project.join("node_modules/mine.txt")).unwrap(), "new");

    fs::remove_dir_all(shop.project.join("node_modules")).unwrap();
    std::os::unix::fs::symlink(shop.projects.join("moved"), shop.project.join("node_modules")).unwrap();
    assert_eq!(disk::remove(&shop.project, "node_modules", looked_at), Removed::Changed);
    assert!(shop.projects.join("moved/lib/index.js").exists());
}

/// A clean-up cut short gives the folder its name back at the next look, and never takes the place
/// of what was put there since.
#[test]
fn what_an_interrupted_clean_up_left_is_itself_again() {
    let shop = shop();
    let away = shop.project.join(format!(".pitwall-clean-node_modules-{}-0a1b2c3d", std::process::id()));
    fs::rename(shop.project.join("node_modules"), &away).unwrap();
    assert_eq!(shop.lock("node_modules"), None);
    assert!(shop.project.join("node_modules/lib/index.js").exists() && !away.exists());

    fs::rename(shop.project.join("node_modules"), &away).unwrap();
    write(shop.project.join("node_modules/fresh.js"), "x");
    let left = shop.measure().folders.into_iter().find(|folder| folder.leftover).unwrap();
    assert_eq!(left.path, away.to_string_lossy());
    shop.core.disk_clean(&[left.id]).unwrap();
    assert!(!away.exists() && shop.project.join("node_modules/fresh.js").exists());

    // A cache's, by a name Git doesn't ignore, is shown too.
    let cache = shop.project.join(format!(".pitwall-clean-.vite-{}-0a1b2c3d", std::process::id()));
    write(cache.join("deps.json"), "{}");
    assert!(shop.measure().folders.iter().any(|folder| folder.leftover && folder.path == cache.to_string_lossy()));
}

fn seen(name: &str, cwd: Option<&Path>, exe: Option<&Path>, line: &str) -> Procs {
    let info = ProcessInfo { parent: 1, line: line.into(), name: name.into(), program: name.into() };
    Procs::of(vec![OpenProcess { info, cwd: cwd.map(Path::to_path_buf), exe: exe.map(Path::to_path_buf) }])
}

#[test]
fn a_process_at_work_there_or_one_that_cannot_be_told_keeps_it() {
    let shop = shop();
    let (project, folder) = (shop.project.as_path(), shop.project.join("node_modules"));
    let using = |procs: Procs| procs.using(&folder, project);
    let node = || Some(Lock::Process { name: "node".into() });
    assert_eq!(using(seen("node", Some(&project.join("src")), None, "node dev.js")), node());
    assert_eq!(using(seen("node", Some(&shop.projects), None, &format!("node {}/lib/index.js", folder.display()))), node());
    assert_eq!(using(seen("esbuild", Some(Path::new("/")), Some(&folder.join("lib/index.js")), "esbuild")), Some(Lock::Process { name: "esbuild".into() }));
    // A shell may stand in the project, not in the folder; a tool nobody knows may not.
    assert_eq!(using(seen("zsh", Some(project), None, "-zsh")), None);
    assert_eq!(using(seen("zsh", Some(&folder.join("lib")), None, "-zsh")), Some(Lock::Process { name: "zsh".into() }));
    assert_eq!(using(seen("watcher", Some(project), None, "watcher")), Some(Lock::Process { name: "watcher".into() }));
    assert_eq!(using(seen("node", Some(&shop.projects.join("other")), None, "node dev.js")), None);
    // Where it works can't be read.
    assert_eq!(using(seen("cargo", None, None, "cargo build")), Some(Lock::ProcessUnknown { name: Some("cargo".into()) }));

    // No table at all; and a real process, seen by the look right before the deletion.
    let listed = shop.core.disk_listed();
    let found = find(&listed[0].real, &[]).0.into_iter().find(|found| found.name == "node_modules").unwrap();
    assert_eq!(shop.core.disk_busy(&found, &listed[0], &listed, None), Some(Lock::ProcessUnknown { name: None }));
    assert_eq!(shop.lock("node_modules"), None);
    let mut sleeper = Command::new("sleep").arg("30").current_dir(project).stdin(Stdio::null()).spawn().unwrap();
    let kept = shop.stays("node_modules", "lib/index.js");
    let _ = sleeper.kill();
    let _ = sleeper.wait();
    assert_eq!(kept, Lock::Process { name: "sleep".into() });

    // A cargo at work holds its build folder's lock, wherever it was started.
    write(shop.project.join("src-tauri/target/debug/.cargo-lock"), "");
    let held = fs::File::open(shop.project.join("src-tauri/target/debug/.cargo-lock")).unwrap();
    held.lock().unwrap();
    assert_eq!(shop.stays_after_measure("src-tauri/target", "debug/app"), Lock::Process { name: "cargo".into() });
}

/// While a folder goes, neither the server, a command, an install nor a chat's `!` line of its
/// project starts.
#[test]
fn nothing_of_the_project_starts_while_a_folder_of_it_goes() {
    let shop = shop();
    let path = shop.project.to_string_lossy().into_owned();
    shop.core.lock().cleaning = Some(Claim { paths: vec![path.clone()], scope: shop.project.clone(), refused: Vec::new() });
    assert!(shop.core.begin_start(&Unit::Server(path.clone())).is_none());
    assert!(shop.core.begin_start(&Unit::Command(path.clone(), "deps:npm".into())).is_none());
    assert!(shop.core.deps_install(&path, "npm").is_err());
    shop.core.start(&path, false, Origin::User);
    assert!(shop.core.lock().issues.contains_key(&path), "the row says why");
    let twin = shop.projects.join("twin");
    std::os::unix::fs::symlink(&shop.project, &twin).unwrap();
    assert!(shop.core.disk_refuses(&twin.to_string_lossy()), "by another path too");
    assert!(shop.core.disk_holds(&shop.project.join("src-tauri").to_string_lossy()));
    drop(Release(&shop.core));
    assert!(!shop.core.lock().issues.contains_key(&path));
    assert!(shop.core.begin_start(&Unit::Server(path)).is_some());
}
