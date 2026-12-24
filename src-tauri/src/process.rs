//! Processes at the operating-system level: a shell with the terminal's environment whose whole
//! tree can be stopped (its own process group on macOS and Linux, a job object on Windows), its
//! output read as lines,
//! signals to a whole tree, and whether a process or a tree still exists. Also what else differs
//! per platform: the process table, when a process started and the system booted, programs found
//! on `PATH`, and child processes that never open a console window on Windows.
//! Supervision on top of this (one start at a time, crash restarts) lives in `supervise.rs`.

use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::process::{Child, Command, Stdio};
#[cfg(unix)]
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub use crate::caller::*;

/// An output line longer than this is cut there; the rest comes as the next line.
pub const LINE_MAX: usize = 16 * 1024;

/// A command for `program`. Every process the app starts goes through here (or `spawn_shell`):
/// on Windows it never opens a console window.
#[cfg(not(windows))]
pub fn command(program: impl AsRef<OsStr>) -> Command {
    Command::new(program)
}

#[cfg(windows)]
pub fn command(program: impl AsRef<OsStr>) -> Command {
    use std::os::windows::process::CommandExt;

    let mut command = Command::new(program);
    command.creation_flags(win::CREATE_NO_WINDOW);
    command
}

/// Takes the agents' session variables (`caller.rs`) out of the app's own environment, so nothing it starts (a terminal, a dev server,
/// an editor) passes for a part of that session. A `claude` that inherits
/// `CLAUDE_CODE_CHILD_SESSION` takes itself for a nested session: it keeps no log and no file
/// among the running sessions, so a card given to it has nothing to follow. Called once, before
/// the app starts a thread.
pub fn leave_claude_session() {
    // A Codex session's too (`CODEX_SESSION_VARS`): a dev run from a shell Codex opened.
    for name in CLAUDE_SESSION_VARS.iter().chain(&CODEX_SESSION_VARS).chain(&ANTIGRAVITY_SESSION_VARS) {
        std::env::remove_var(name);
    }
    // And npm's (`npm_script_var`): a dev run is a script of npm's.
    let npm: Vec<std::ffi::OsString> = std::env::vars_os().map(|(name, _)| name).filter(|name| name.to_str().is_some_and(npm_script_var)).collect();
    for name in npm {
        std::env::remove_var(name);
    }
}

/// Takes the agents' session variables out of what `command` is given, over the environment it
/// would have: a lap's agent started in the background (`core/laps/run.rs`) is never a part of
/// another session, whatever the terminal's environment holds.
pub fn without_session_vars(command: &mut Command) -> &mut Command {
    for name in CLAUDE_SESSION_VARS.iter().chain(&CODEX_SESSION_VARS).chain(&ANTIGRAVITY_SESSION_VARS) {
        command.env_remove(name);
    }
    command
}

/// What npm hands a script it runs (`npm_config_prefix`, `npm_package_name`,
/// `npm_lifecycle_event`…, and `INIT_CWD`), which a dev run (`npm run tauri dev`) carries: the
/// user's shell, read for the terminal's environment, would take them for its own, and nvm puts
/// no Node on `PATH` under `npm_config_prefix`, so what npm installed through it (Codex's CLI)
/// wasn't found; a project's own scripts would get Pitwall's package as theirs.
fn npm_script_var(name: &str) -> bool {
    name.starts_with("npm_") || name == "INIT_CWD"
}

/// An `agy` process, by its name or its program's: only tested, its command line never kept.
pub fn is_antigravity(process: &ProcessInfo) -> bool {
    runs_program(process, crate::agent::antigravity::PROFILE.program)
}

/// A Codex process, by its name or its program's (`codex`, `codex.exe`, in any case): only
/// tested, its command line never kept.
pub fn is_codex(process: &ProcessInfo) -> bool {
    runs_program(process, crate::agent::codex::PROFILE.program)
}

/// `process` is `program`'s, by its name or its program's, `.exe` or not, in any case.
fn runs_program(process: &ProcessInfo, program: &str) -> bool {
    let named = |name: &str| {
        let name = name.rsplit(['/', '\\']).next().unwrap_or(name);
        let name = name.len().checked_sub(4).and_then(|at| name.split_at_checked(at)).filter(|(_, end)| end.eq_ignore_ascii_case(".exe")).map_or(name, |(name, _)| name);
        name.eq_ignore_ascii_case(program)
    };
    named(&process.name) || named(&process.program)
}

/// The user's login shell: `$SHELL`, else the system's own (zsh on macOS, sh elsewhere).
#[cfg(unix)]
fn login_shell() -> String {
    let fallback = if cfg!(target_os = "macos") { "/bin/zsh" } else { "/bin/sh" };
    std::env::var("SHELL").ok().filter(|s| !s.is_empty()).unwrap_or_else(|| fallback.into())
}

/// Whether the agents' own CLIs are left alone: in tests, where they would be the user's own, but
/// for the process a record is taken in (`core/agent_record`), which finds stand-ins alone.
pub fn clis_left_alone() -> bool {
    cfg!(test) && std::env::var_os("PITWALL_RECORD_DIR").is_none()
}

/// What a shell exports: names and values as the system gives them.
#[cfg(unix)]
type Environment = Vec<(OsString, OsString)>;

/// The terminal's environment as last read; empty when the shell gave none.
#[cfg(unix)]
static TERMINAL_ENV: Mutex<Option<Arc<Environment>>> = Mutex::new(None);

/// The line each end of the shell's answer is marked with.
#[cfg(unix)]
const ENV_MARK: &str = "pitwall-env";

/// How long the shell's start-up files may take.
#[cfg(unix)]
const ENV_TIMEOUT: Duration = Duration::from_secs(10);

/// The shell's own variables: every shell sets them for itself.
#[cfg(unix)]
const SHELL_OWN: &[&[u8]] = &[b"PWD", b"OLDPWD", b"SHLVL", b"_"];

/// What the user's terminal exports: their shell's environment once it has read its interactive
/// start-up files too (`.zshrc`, `.bashrc`), where Herd, nvm and most installers put their PATH
/// lines. A login shell alone (`-l -c`) skips those, and an app opened from the Dock or Finder
/// starts with launchd's PATH only. Read once, and again with `anew`; a shell that gives nothing
/// then leaves what it gave before.
#[cfg(unix)]
fn terminal_env(anew: bool) -> Arc<Environment> {
    let mut kept = TERMINAL_ENV.lock().unwrap_or_else(|poisoned| poisoned.into_inner());

    if anew || kept.is_none() {
        // Tests never start the user's shell.
        let read = if cfg!(test) { None } else { read_terminal_env() };
        if read.is_some() || kept.is_none() {
            *kept = Some(Arc::new(read.unwrap_or_default()));
        }
    }
    kept.clone().unwrap_or_default()
}

/// Reads the terminal's environment again: the shell's start-up files may have changed since.
#[cfg(unix)]
pub fn reread_terminal_env() {
    terminal_env(true);
}

/// On Windows a command runs with the app's own environment, its `PATH` read at each use
/// (`windows_path`): nothing is kept to read again.
#[cfg(windows)]
pub fn reread_terminal_env() {}

/// The folders of the terminal's `PATH` as the shell gave it, in its order (`terminal_env`; on
/// Windows `windows_path`); none when the shell gave nothing (it didn't answer in time), which
/// says nothing about what is on it.
pub fn shell_path() -> Option<Vec<std::path::PathBuf>> {
    #[cfg(unix)]
    let shells = terminal_env(false).iter().find(|(name, _)| name == "PATH").map(|(_, value)| value.clone());
    #[cfg(windows)]
    let shells = Some(windows_path());

    shells.map(|path| std::env::split_paths(&path).collect())
}

/// The `PATH` a new terminal tab gets on Windows: the system's and the user's `Path` as the
/// registry holds them now (portable-pty reads them for every tab it opens), then whatever
/// folders of the app's own `PATH` they lack. The app's own is what it was started with, and an
/// update's restart hands it on, so alone it never sees a program installed after that (Claude
/// Code's installer puts its folder on the user's `Path`): a tab would find it and a chat would
/// not. Read at each use, as a tab reads it.
#[cfg(windows)]
fn windows_path() -> OsString {
    let own = std::env::var_os("PATH").unwrap_or_default();
    let fresh = portable_pty::CommandBuilder::new("cmd.exe").get_env("PATH").map(OsStr::to_os_string).unwrap_or_default();
    let key = |dir: &Path| dir.to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase();
    let mut seen = std::collections::HashSet::new();
    let dirs: Vec<std::path::PathBuf> =
        std::env::split_paths(&fresh).chain(std::env::split_paths(&own)).filter(|dir| !dir.as_os_str().is_empty() && seen.insert(key(dir))).collect();
    std::env::join_paths(dirs).unwrap_or(own)
}

/// Gives this process the environment of the user it runs as, in place of the one it was started with:
/// Windows Installer may start the `.msi`'s cleanup (`core/uninstall.rs`) as the user but with its
/// service's variables, where `CODEX_HOME` is missing and `USERPROFILE` is the system's. Where
/// Windows doesn't say, everything stays as it was. Called before the process starts a thread.
#[cfg(windows)]
pub fn take_users_environment() {
    let users = win::users_environment();
    if users.is_empty() {
        return;
    }
    // One only the service has (a `CODEX_HOME` of its own) would send the cleanup elsewhere.
    for (name, _) in std::env::vars_os().filter(|(name, _)| !name.to_string_lossy().starts_with('=')) {
        std::env::remove_var(name);
    }
    for (name, value) in users {
        std::env::set_var(name, value);
    }
}

/// The folders of the terminal's `PATH`, in its order (`shell_path`); the app's own `PATH`
/// where the shell gave none. Where the `pitwall` command goes (`core/cli`).
pub fn terminal_path() -> Vec<std::path::PathBuf> {
    shell_path().unwrap_or_else(|| std::env::var_os("PATH").map(|path| std::env::split_paths(&path).collect()).unwrap_or_default())
}

/// Where the program `name` is on the terminal's `PATH` (`terminal_path`): on Windows as
/// `name.exe`, else as an npm install's `name.cmd`, whose arguments the standard library escapes
/// for `cmd.exe` or refuses. Relative entries are skipped.
pub fn terminal_program(name: &str) -> Option<std::path::PathBuf> {
    let files = if cfg!(windows) { vec![format!("{name}.exe"), format!("{name}.cmd")] } else { vec![name.to_string()] };
    let dirs: Vec<_> = terminal_path().into_iter().filter(|dir| dir.is_absolute()).collect();
    files.iter().find_map(|file| dirs.iter().map(|dir| dir.join(file)).find(|file| file.is_file()))
}

/// `program` run directly, no shell between: its arguments reach it as they are, whatever they
/// hold. With the terminal's environment (`terminal_env`; on Windows the app's own, its `PATH` a
/// terminal tab's, `windows_path`) and `extra` over it.
pub fn terminal_command(program: &Path, extra: &[(&str, &str)]) -> Command {
    let mut command = command(program);
    #[cfg(unix)]
    command.envs(terminal_env(false).iter().map(|(name, value)| (name, value)));
    #[cfg(windows)]
    command.env("PATH", windows_path());
    command.envs(extra.iter().copied()).env("FORCE_COLOR", "0").env("NO_COLOR", "1");
    command
}

/// Asks an interactive login shell, in the home folder, for its environment (`env -0` between
/// two marks). The shell gets a session of its own: an interactive shell takes its terminal's
/// foreground (a dev run's), and without a terminal there is none to take. `None` when it
/// didn't answer in time, or its `env` has no `-0`.
#[cfg(unix)]
fn read_terminal_env() -> Option<Environment> {
    use std::os::unix::process::CommandExt;

    let script = format!("echo {ENV_MARK}; /usr/bin/env -0; echo {ENV_MARK}");
    let mut shell = command(login_shell());
    shell.args(["-l", "-i", "-c", &script]).current_dir(dirs::home_dir()?).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    // SAFETY: setsid is async-signal-safe, and nothing else runs between fork and exec.
    unsafe {
        shell.pre_exec(|| if libc::setsid() == -1 { Err(std::io::Error::last_os_error()) } else { Ok(()) });
    }
    let mut child = shell.spawn().ok()?;
    let pid = child.id();
    let mut stdout = child.stdout.take()?;

    // Read up to the closing mark only, and never joined: something the start-up files left
    // running may hold the pipe open for good.
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut output = Vec::new();
        let mut chunk = [0u8; 8192];
        while let Ok(read @ 1..) = stdout.read(&mut chunk) {
            output.extend_from_slice(&chunk[..read]);
            if let Some(env) = parse_env(&output) {
                let _ = sender.send(env);
                break;
            }
        }
    });

    let deadline = Instant::now() + ENV_TIMEOUT;
    let env = receiver.recv_timeout(ENV_TIMEOUT).ok();
    // Having answered, the shell ends by itself. One that is stuck, and whatever its start-up
    // files left running in its group, is stopped.
    while env.is_some() && Instant::now() < deadline && matches!(child.try_wait(), Ok(None)) {
        thread::sleep(Duration::from_millis(20));
    }
    if group_alive(pid) {
        stop_groups(&[pid], Duration::from_millis(600), Duration::from_secs(3));
    }
    let _ = child.wait();
    env
}

/// The variables between the two marks of the shell's answer; what it printed before the first
/// is start-up noise. `None` until the closing mark is there: it follows a NUL, which no value
/// holds.
#[cfg(unix)]
fn parse_env(output: &[u8]) -> Option<Environment> {
    use std::os::unix::ffi::OsStringExt;

    let find = |from: usize, mark: &[u8]| output[from..].windows(mark.len()).position(|window| window == mark).map(|at| from + at);
    let open = format!("{ENV_MARK}\n");
    let close = format!("\0{ENV_MARK}\n");
    let start = find(0, open.as_bytes())? + open.len();
    let end = find(start, close.as_bytes())?;

    let variables = output[start..end].split(|byte| *byte == 0).filter_map(|entry| {
        let at = entry.iter().position(|byte| *byte == b'=')?;
        let (name, value) = (&entry[..at], &entry[at + 1..]);
        (!name.is_empty() && !SHELL_OWN.contains(&name)).then(|| (OsString::from_vec(name.to_vec()), OsString::from_vec(value.to_vec())))
    });
    Some(variables.collect())
}

/// Runs `command_line` in `cwd` through the user's shell with the terminal's environment
/// (`terminal_env`), so PATH (nvm, Herd, Homebrew) matches the terminal. The shell is no login
/// shell then: its login files would only reorder a PATH that is already whole (macOS's
/// `path_helper`). Where the terminal's environment couldn't be read it is one, which gives the
/// login files' part of it. The flags go as separate arguments, which fish takes too. The shell
/// leads a process group of its own, so stopping it takes the `vite` under `npm` down too.
#[cfg(unix)]
pub fn spawn_shell(command_line: &str, cwd: &str) -> std::io::Result<Child> {
    spawn_shell_with(command_line, cwd, &[])
}

/// `spawn_shell` with `extra` set over the environment it would have (a Claude account's
/// `CLAUDE_CONFIG_DIR`).
#[cfg(unix)]
pub fn spawn_shell_with(command_line: &str, cwd: &str, extra: &[(&str, &str)]) -> std::io::Result<Child> {
    use std::os::unix::process::CommandExt;

    let env = terminal_env(false);
    let mut shell = command(login_shell());
    if env.is_empty() {
        shell.arg("-l");
    }
    shell
        .args(["-c", command_line])
        .envs(env.iter().map(|(name, value)| (name, value)))
        .envs(extra.iter().copied())
        .current_dir(cwd)
        .env("FORCE_COLOR", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .spawn()
}

/// Runs `command_line` in `cwd` as `cmd.exe /D /S /C "<command_line>"` (`npm` is `npm.cmd`),
/// without a console window, in a job object of its own: stopping ends the job and so the whole
/// tree, and the job ends with the app however the app ends. The shell starts suspended and runs
/// only once it is in the job, so nothing it starts slips out. Without a job (one couldn't be
/// made) the tree is stopped with `taskkill /T`.
#[cfg(windows)]
pub fn spawn_shell(command_line: &str, cwd: &str) -> std::io::Result<Child> {
    spawn_shell_with(command_line, cwd, &[])
}

/// `spawn_shell` with `extra` set over the app's environment, its `PATH` a terminal tab's
/// (`windows_path`).
#[cfg(windows)]
pub fn spawn_shell_with(command_line: &str, cwd: &str, extra: &[(&str, &str)]) -> std::io::Result<Child> {
    use std::os::windows::process::CommandExt;

    let mut child = command(win::comspec())
        .args(["/D", "/S", "/C"])
        .raw_arg(cmd_argument(command_line))
        .env("PATH", windows_path())
        .envs(extra.iter().copied())
        .current_dir(cwd)
        .env("FORCE_COLOR", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(win::CREATE_NO_WINDOW | win::CREATE_SUSPENDED)
        .spawn()?;

    if let Err(error) = win::start_in_job(&child) {
        let _ = child.kill();
        let _ = child.wait();
        return Err(error);
    }
    Ok(child)
}

/// The command line as `cmd.exe /S /C` takes it: in quotes, which it strips again, so quotes
/// inside the command (`node -e "…"`) reach it untouched.
#[cfg(any(windows, test))]
fn cmd_argument(command_line: &str) -> String {
    format!("\"{command_line}\"")
}

/// Puts a process that is already running (a lap's script) in a job of its own on Windows, so
/// ending it ends whatever it starts later too. Elsewhere it already leads its own process group.
#[cfg(windows)]
pub fn contain(pid: u32) {
    win::contain(pid);
}

/// A pid that can name a process group we started: never 0 (our own group) or 1 (launchd's),
/// and never one that turns negative as a `pid_t` (which would signal a single process).
#[cfg(unix)]
fn is_group_id(pid: u32) -> bool {
    pid > 1 && pid <= i32::MAX as u32
}

/// Signals the whole process tree started for a server.
#[cfg(unix)]
pub fn kill_tree(pid: u32, force: bool) -> bool {
    if !is_group_id(pid) {
        return false;
    }
    let signal = if force { libc::SIGKILL } else { libc::SIGTERM };
    // SAFETY: killpg only sends a signal; the group id is the leader pid we spawned.
    unsafe { libc::killpg(pid as libc::pid_t, signal) == 0 }
}

/// Asks one process to end (`SIGTERM`), or ends it (`SIGKILL`), and nothing else of its group:
/// an agent in a tab, whose shell stays (`core/rest.rs`).
#[cfg(unix)]
pub fn end_process(pid: u32, force: bool) -> bool {
    let Ok(pid) = libc::pid_t::try_from(pid) else {
        return false;
    };
    if pid <= 1 {
        return false;
    }
    let signal = if force { libc::SIGKILL } else { libc::SIGTERM };
    // SAFETY: kill only sends a signal to the one process.
    unsafe { libc::kill(pid, signal) == 0 }
}

/// Ends one process and what it started, at once (console programs on Windows take no polite
/// stop): an agent in a tab, whose shell stays (`core/rest.rs`).
#[cfg(windows)]
pub fn end_process(pid: u32, _force: bool) -> bool {
    command("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// Ends the whole tree started for a server: its job, at once (console programs on Windows
/// don't take a polite stop). A tree without a job of ours goes through `taskkill /T /F`, and
/// only while its root still is a `cmd.exe`: Windows hands out pids again quickly.
#[cfg(windows)]
pub fn kill_tree(pid: u32, _force: bool) -> bool {
    if let Some(ended) = win::terminate(pid) {
        return ended;
    }
    is_cmd(pid)
        && command("taskkill")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success())
}

/// Some process of the group can still be signalled. A group left with only its unreaped
/// leader doesn't count: macOS answers `EPERM` for it, and there is nothing left to stop.
#[cfg(unix)]
pub fn group_alive(pgid: u32) -> bool {
    // SAFETY: signal 0 only checks that the group exists.
    is_group_id(pgid) && unsafe { libc::killpg(pgid as libc::pid_t, 0) == 0 }
}

/// Some process of the tree's job still runs; a tree without a job of ours counts as alive while
/// its root does.
#[cfg(windows)]
pub fn group_alive(pid: u32) -> bool {
    win::job_alive(pid).unwrap_or_else(|| process_alive(pid))
}

/// The foreground process group of the terminal `pid` runs in, as the process table has it:
/// a held terminal's shell, whose terminal the holder has, not Pitwall (`core/hold.rs`).
#[cfg(target_os = "macos")]
pub fn terminal_group(pid: u32) -> Option<u32> {
    if pid == 0 || pid > i32::MAX as u32 {
        return None;
    }
    // SAFETY: a plain C struct; all zeroes is a valid value.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: proc_pidinfo writes at most `size` bytes into `info`.
    let written = unsafe {
        libc::proc_pidinfo(pid as libc::c_int, libc::PROC_PIDTBSDINFO, 0, (&mut info as *mut libc::proc_bsdinfo).cast(), size)
    };
    (written == size && info.e_tpgid > 0).then_some(info.e_tpgid)
}

#[cfg(target_os = "linux")]
pub fn terminal_group(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // The command may hold spaces and parentheses: fields count from the last ')'.
    let rest = stat.rsplit_once(')')?.1;
    let tpgid: i64 = rest.split_whitespace().nth(5)?.parse().ok()?;
    u32::try_from(tpgid).ok().filter(|&group| group > 0)
}

#[cfg(all(unix, not(any(target_os = "macos", target_os = "linux"))))]
pub fn terminal_group(_pid: u32) -> Option<u32> {
    None
}

/// The process exists (another user's, or one not reaped yet, counts too).
#[cfg(unix)]
pub fn process_alive(pid: u32) -> bool {
    if pid == 0 || pid > i32::MAX as u32 {
        return false;
    }
    // SAFETY: signal 0 only checks that the process exists.
    let result = unsafe { libc::kill(pid as libc::pid_t, 0) };
    result == 0 || std::io::Error::last_os_error().raw_os_error() == Some(libc::EPERM)
}

/// The process runs (another user's, which can't be opened, counts too).
#[cfg(windows)]
pub fn process_alive(pid: u32) -> bool {
    win::process_alive(pid)
}

/// `pid` is a child of ours not waited for yet (running, or ended and not reaped), so its
/// number is still its own: the system hands no number out again before the wait. Asking reaps
/// nothing. On Windows never: a process we hold a handle to keeps its number, and its start
/// says whose it is (`started_at`).
#[cfg(unix)]
pub fn unreaped_child(pid: u32) -> bool {
    if pid == 0 || pid > i32::MAX as u32 {
        return false;
    }
    // SAFETY: a plain C struct; all zeroes is a valid value.
    let mut info: libc::siginfo_t = unsafe { std::mem::zeroed() };
    // SAFETY: waitid writes at most one siginfo_t into `info`; WNOWAIT leaves the child unreaped.
    unsafe { libc::waitid(libc::P_PID, pid as libc::id_t, &mut info, libc::WEXITED | libc::WNOHANG | libc::WNOWAIT) == 0 }
}

#[cfg(windows)]
pub fn unreaped_child(_pid: u32) -> bool {
    false
}

/// On Windows, the process that has `pid` now runs outside the tree we hold for that pid: the
/// number went to another program while what is left of the tree runs on, still ours. Never
/// elsewhere, where no number is handed out again while its group lives.
#[cfg(windows)]
pub fn outside_tree(pid: u32) -> bool {
    win::outside_tree(pid)
}

#[cfg(not(windows))]
pub fn outside_tree(_pid: u32) -> bool {
    false
}

/// Whether a group a dead participant left behind may be reaped. On Windows only while its pid
/// still belongs to `cmd.exe`, the shell servers run in, as pids are handed out again quickly
/// there (see PROTOCOL.md); elsewhere a group's id isn't reused while a member lives.
pub fn may_reap(pid: u32) -> bool {
    #[cfg(windows)]
    return is_cmd(pid);

    #[cfg(not(windows))]
    {
        let _ = pid;
        true
    }
}

/// The process runs `cmd.exe`.
#[cfg(windows)]
fn is_cmd(pid: u32) -> bool {
    win::image(pid).is_some_and(|image| is_cmd_image(&image))
}

/// An executable's path names `cmd.exe`, in any letter case.
#[cfg(any(windows, test))]
fn is_cmd_image(image: &str) -> bool {
    image.rsplit(['\\', '/']).next().is_some_and(|name| name.eq_ignore_ascii_case("cmd.exe"))
}

/// When the process started, in ms since the epoch; `None` when it is gone or that can't be
/// told.
#[cfg(target_os = "macos")]
pub fn started_at(pid: u32) -> Option<u64> {
    if pid == 0 || pid > i32::MAX as u32 {
        return None;
    }
    // SAFETY: a plain C struct; all zeroes is a valid value.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: proc_pidinfo writes at most `size` bytes into `info`.
    let written = unsafe {
        libc::proc_pidinfo(pid as libc::c_int, libc::PROC_PIDTBSDINFO, 0, (&mut info as *mut libc::proc_bsdinfo).cast(), size)
    };
    (written == size).then(|| info.pbi_start_tvsec * 1000 + info.pbi_start_tvusec / 1000)
}

/// From `/proc/<pid>/stat` (clock ticks after boot) and the boot time; to the second, as the
/// boot time is.
#[cfg(target_os = "linux")]
pub fn started_at(pid: u32) -> Option<u64> {
    let ticks = stat_start_ticks(&std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)?;
    // SAFETY: sysconf only reads a configuration value.
    let per_second = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
    let per_second = u64::try_from(per_second).ok().filter(|n| *n > 0)?;
    Some(booted_at()? + ticks * 1000 / per_second)
}

#[cfg(windows)]
pub fn started_at(pid: u32) -> Option<u64> {
    win::started_at(pid)
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
pub fn started_at(_pid: u32) -> Option<u64> {
    None
}

/// Process `pid` still runs and is the very one that began at `at` (`started_at`): one that can't
/// be opened isn't.
#[cfg(windows)]
pub fn runs_since(pid: u32, at: u64) -> bool {
    win::runs_since(pid, at)
}

/// When the system last booted, in ms since the epoch.
#[cfg(target_os = "macos")]
pub fn booted_at() -> Option<u64> {
    // SAFETY: a plain C struct; all zeroes is a valid value.
    let mut boot: libc::timeval = unsafe { std::mem::zeroed() };
    let mut size = std::mem::size_of::<libc::timeval>();
    let mut name = [libc::CTL_KERN, libc::KERN_BOOTTIME];
    // SAFETY: sysctl writes at most `size` bytes into `boot`.
    let result = unsafe {
        libc::sysctl(name.as_mut_ptr(), 2, (&mut boot as *mut libc::timeval).cast(), &mut size, std::ptr::null_mut(), 0)
    };
    (result == 0 && boot.tv_sec > 0).then(|| boot.tv_sec as u64 * 1000 + boot.tv_usec as u64 / 1000)
}

/// The `btime` line of `/proc/stat`.
#[cfg(target_os = "linux")]
pub fn booted_at() -> Option<u64> {
    boot_seconds(&std::fs::read_to_string("/proc/stat").ok()?).map(|seconds| seconds * 1000)
}

#[cfg(windows)]
pub fn booted_at() -> Option<u64> {
    win::booted_at()
}

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
pub fn booted_at() -> Option<u64> {
    None
}

/// The `starttime` field of `/proc/<pid>/stat`, in clock ticks after boot. The command name
/// before it is in parentheses and may hold spaces and parentheses itself, so fields are counted
/// from the last `)`: `starttime` is the 20th after it.
#[cfg(any(target_os = "linux", test))]
fn stat_start_ticks(stat: &str) -> Option<u64> {
    let (_, fields) = stat.rsplit_once(')')?;
    fields.split_whitespace().nth(19)?.parse().ok()
}

/// The boot time in `/proc/stat`, in seconds since the epoch.
#[cfg(any(target_os = "linux", test))]
fn boot_seconds(stat: &str) -> Option<u64> {
    stat.lines().find_map(|line| line.strip_prefix("btime "))?.trim().parse().ok()
}

/// One process of `process_table`. Its command line stays in memory: callers only test it, and
/// never show or keep it (a `claude "…"` carries the prompt).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessInfo {
    pub parent: u32,
    /// The command line; the executable's name when it can't be read.
    pub line: String,
    /// The executable's name (`iTerm2`, `tmux`, `WindowsTerminal.exe`).
    pub name: String,
    /// The program as it was started (the first argument), empty when it can't be read.
    pub program: String,
}

/// Every process's parent, command line and name, by pid; `None` when the table can't be read.
pub fn process_table() -> Option<HashMap<u32, ProcessInfo>> {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

    let mut system = System::new();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always).without_tasks());

    let table: HashMap<u32, ProcessInfo> = system
        .processes()
        .iter()
        .map(|(pid, process)| {
            let parent = process.parent().map_or(0, |parent| parent.as_u32());
            let args: Vec<String> = process.cmd().iter().map(|arg| arg.to_string_lossy().into_owned()).collect();
            let name = process.name().to_string_lossy().into_owned();
            let line = if args.is_empty() { name.clone() } else { args.join(" ") };
            let program = args.into_iter().next().unwrap_or_default();
            (pid.as_u32(), ProcessInfo { parent, line, name, program })
        })
        .collect();

    (!table.is_empty()).then_some(table)
}

/// One process of `open_table`: what tells whether a folder is in use. Its command line is only
/// tested.
#[derive(Debug, Clone)]
pub struct OpenProcess {
    pub info: ProcessInfo,
    /// The folder it works in and the program's own file; `None` when the system doesn't say.
    pub cwd: Option<std::path::PathBuf>,
    pub exe: Option<std::path::PathBuf>,
}

/// Every process that still runs, with the folder it works in and its program's file; `None` when
/// the table can't be read, or doesn't even tell where this process works.
pub fn open_table() -> Option<Vec<OpenProcess>> {
    use sysinfo::{ProcessRefreshKind, ProcessStatus, ProcessesToUpdate, System, UpdateKind};

    let mut system = System::new();
    let what = ProcessRefreshKind::nothing().with_cmd(UpdateKind::Always).with_cwd(UpdateKind::Always).with_exe(UpdateKind::Always).without_tasks();
    system.refresh_processes_specifics(ProcessesToUpdate::All, true, what);

    let own = system.process(sysinfo::Pid::from_u32(std::process::id()))?;
    own.cwd()?;
    let said = |path: Option<&Path>| path.filter(|path| !path.as_os_str().is_empty()).map(Path::to_path_buf);
    let table = system.processes().values().filter(|process| !matches!(process.status(), ProcessStatus::Zombie | ProcessStatus::Dead)).map(|process| {
        let args: Vec<String> = process.cmd().iter().map(|arg| arg.to_string_lossy().into_owned()).collect();
        let info = ProcessInfo {
            parent: process.parent().map_or(0, |parent| parent.as_u32()),
            line: args.join(" "),
            name: process.name().to_string_lossy().into_owned(),
            program: args.into_iter().next().unwrap_or_default(),
        };
        OpenProcess { info, cwd: said(process.cwd()), exe: said(process.exe()) }
    });
    Some(table.collect())
}

/// The folder process `pid` works in; none when the system doesn't say.
pub fn folder_of(pid: u32) -> Option<std::path::PathBuf> {
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

    let (pid, mut system) = (Pid::from_u32(pid), System::new());
    system.refresh_processes_specifics(ProcessesToUpdate::Some(&[pid]), true, ProcessRefreshKind::nothing().with_cwd(UpdateKind::Always).without_tasks());
    system.process(pid)?.cwd().filter(|path| !path.as_os_str().is_empty()).map(Path::to_path_buf)
}

/// `process` is one of `programs`', by its name or its program's (`.exe` or not, in any case).
pub fn runs_one_of(process: &ProcessInfo, programs: &[&str]) -> bool {
    programs.iter().any(|program| runs_program(process, program))
}

/// What the user's terminal has in the variable `name` (`terminal_env`; on Windows the app's own).
pub fn terminal_var(name: &str) -> Option<String> {
    #[cfg(unix)]
    let value = terminal_env(false).iter().find(|(own, _)| own == name).map(|(_, value)| value.clone());
    #[cfg(windows)]
    let value = std::env::var_os(name);

    value?.into_string().ok().filter(|value| !value.is_empty())
}

/// `process_table` for one pass (a sweep of tabs, a look at the board's cards), read the first
/// time the pass needs it and never again: `None` until then. Every decision of the pass looks at
/// that one moment, and nothing keeps it past the pass, so the next one reads afresh.
pub type PassTable = Option<Option<HashMap<u32, ProcessInfo>>>;

/// The table `pass` holds, read now if the pass hasn't needed it yet; `None` when it can't be read.
pub fn pass_table(pass: &mut PassTable) -> Option<&HashMap<u32, ProcessInfo>> {
    pass.get_or_insert_with(process_table).as_ref()
}

/// For a test that starts a stand-in process: waits until the table shows `pid` with `word` in
/// its command line. A process just started is listed before its arguments can be read, and a
/// test that looked at once took it for another program now and then.
#[cfg(all(test, unix))]
pub fn seen_with(pid: u32, word: &str) -> bool {
    let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        if process_table().is_some_and(|table| table.get(&pid).is_some_and(|process| process.line.contains(word))) {
            return true;
        }
        if std::time::Instant::now() >= until {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
}

/// Where `name` is on `PATH` (on Windows a terminal tab's, `windows_path`): on Windows as
/// `name.exe`, `.cmd` or `.bat` (the launchers editors install are `.cmd` files), elsewhere under
/// its own name. Relative entries are skipped.
#[cfg(not(target_os = "macos"))]
pub fn find_program(name: &str) -> Option<std::path::PathBuf> {
    let extensions: &[&str] = if cfg!(windows) { &[".exe", ".cmd", ".bat"] } else { &[""] };
    #[cfg(windows)]
    let path = windows_path();
    #[cfg(not(windows))]
    let path = std::env::var_os("PATH")?;

    std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .flat_map(|dir| extensions.iter().map(move |extension| dir.join(format!("{name}{extension}"))))
        .find(|file| file.is_file())
}

/// Whether `exe` is an installed app rather than a development build: inside an `.app` on
/// macOS; on Linux under `/usr` or `/opt`, or an AppImage (`appimage`, its `$APPIMAGE`); on
/// Windows anywhere but a cargo `target` folder (Program Files, `%LOCALAPPDATA%\Programs`).
pub fn installed_app(exe: &Path, appimage: bool) -> bool {
    if cfg!(target_os = "macos") {
        return exe.to_string_lossy().contains(".app/Contents/MacOS");
    }
    if cfg!(target_os = "linux") {
        return appimage || exe.starts_with("/usr") || exe.starts_with("/opt");
    }
    !cargo_build(exe)
}

/// `exe` lies in a cargo `target` folder: `target/debug`, `target/release`, or the same under a
/// target triple.
fn cargo_build(exe: &Path) -> bool {
    let names: Vec<String> = exe.components().map(|part| part.as_os_str().to_string_lossy().to_lowercase()).collect();

    names.iter().enumerate().any(|(at, name)| {
        (name == "debug" || name == "release") && ((at >= 1 && names[at - 1] == "target") || (at >= 2 && names[at - 2] == "target"))
    })
}

/// Ends whole process groups: SIGTERM, then SIGKILL for any still there after `grace`, then up
/// to `kill_wait` for those to go too. True once no group has a process left.
pub fn stop_groups(pgids: &[u32], grace: Duration, kill_wait: Duration) -> bool {
    let all_gone = || pgids.iter().all(|&pgid| !group_alive(pgid));

    for &pgid in pgids {
        kill_tree(pgid, false);
    }
    if wait_until(grace, all_gone) {
        return true;
    }

    for &pgid in pgids.iter().filter(|&&pgid| group_alive(pgid)) {
        kill_tree(pgid, true);
    }
    wait_until(kill_wait, all_gone)
}

pub fn wait_until(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + limit;

    while Instant::now() < deadline {
        if done() {
            return true;
        }
        thread::sleep(Duration::from_millis(20));
    }

    done()
}

/// Runs `command` for its output as `Command::output` does (stdin null), and gives up after
/// `limit`: what is left of it is stopped then (on macOS and Linux its whole process group, which
/// it leads) and reaped on a thread of its own, and the answer is `ErrorKind::TimedOut`. For a
/// program that must not hold its caller up, as git on a huge work tree or a mount that stopped
/// answering.
pub fn output_within(command: &mut Command, limit: Duration) -> std::io::Result<std::process::Output> {
    output_within_given(command, None, limit)
}

/// `output_within`, `input` written to its stdin (then closed) from a thread of its own, so that a
/// program that answers before it read it all can't hold its caller up. What a plugin's options
/// hold goes this way (`plugins::save_options`), never on a command line.
pub fn output_within_given(command: &mut Command, input: Option<Vec<u8>>, limit: Duration) -> std::io::Result<std::process::Output> {
    let deadline = Instant::now() + limit;
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(command, 0);
    let stdin = if input.is_some() { Stdio::piped() } else { Stdio::null() };
    let mut child = command.stdin(stdin).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        thread::spawn(move || {
            let _ = std::io::Write::write_all(&mut stdin, &input);
        });
    }

    // Each stream is read to its end on a thread of its own: both end as the process does.
    let (sender, streams) = std::sync::mpsc::channel();
    let streams_of: [(usize, Option<Box<dyn Read + Send>>); 2] =
        [(0, child.stdout.take().map(|stream| Box::new(stream) as _)), (1, child.stderr.take().map(|stream| Box::new(stream) as _))];
    for (at, stream) in streams_of {
        let sender = sender.clone();
        thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut stream) = stream {
                let _ = stream.read_to_end(&mut bytes);
            }
            let _ = sender.send((at, bytes));
        });
    }

    let mut read: [Option<Vec<u8>>; 2] = [None, None];
    while read.iter().any(Option::is_none) {
        match streams.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok((at, bytes)) => read[at] = Some(bytes),
            Err(_) => return Err(give_up(child)),
        }
    }
    // Its output closed: it has ended, or does in a moment.
    let status = loop {
        match child.try_wait()? {
            Some(status) => break status,
            None if Instant::now() < deadline => thread::sleep(Duration::from_millis(5)),
            None => return Err(give_up(child)),
        }
    };
    let [stdout, stderr] = read.map(Option::unwrap_or_default);
    Ok(std::process::Output { status, stdout, stderr })
}

/// The waits between tries of an agent's CLI call that writes its configuration: Claude Code's
/// `mcp add`, `add-json` and `remove` exit 1 when another of its processes holds the
/// configuration's lock (2.1.318), which it lets go of a moment later.
pub const CLI_RETRY_WAITS: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(2)];

/// `call`, made again after each of `CLI_RETRY_WAITS` while `again` says what it came to is worth
/// another try. The waits hold up the caller's thread, so never the main one's.
pub fn retried<T>(mut call: impl FnMut() -> T, again: impl Fn(&T) -> bool) -> T {
    let mut came = call();
    for wait in CLI_RETRY_WAITS {
        if !again(&came) {
            break;
        }
        thread::sleep(wait);
        came = call();
    }
    came
}

/// Stops a child `output_within` waited on too long, and leaves its reaping to a thread: one
/// stuck on a mount that stopped answering may not even end on a SIGKILL yet.
fn give_up(mut child: Child) -> std::io::Error {
    #[cfg(unix)]
    stop_groups(&[child.id()], Duration::from_millis(300), Duration::from_secs(1));
    #[cfg(windows)]
    let _ = child.kill();
    thread::spawn(move || {
        let _ = child.wait();
    });
    std::io::ErrorKind::TimedOut.into()
}

/// How many bytes at the end of `bytes` begin a UTF-8 character that isn't whole yet (0 to 3).
fn unfinished(bytes: &[u8]) -> usize {
    let tail = &bytes[bytes.len().saturating_sub(3)..];
    let Some(lead) = tail.iter().rposition(|byte| byte & 0xC0 != 0x80) else {
        return 0;
    };
    let wanted = match tail[lead] {
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF7 => 4,
        _ => 1,
    };
    let have = tail.len() - lead;
    if have < wanted { have } else { 0 }
}

/// Reads `stream` to its end on a thread of its own, handing over each line. A line ends at
/// `\n` (a `\r` before it is dropped). Text after a lone `\r` replaces the line so far, as on a
/// terminal, so a progress bar that redraws one line never makes it grow; and a line that
/// reaches `LINE_MAX` is handed over there.
pub fn read_lines(stream: impl Read + Send + 'static, mut line: impl FnMut(String) + Send + 'static) {
    thread::spawn(move || {
        let mut reader = BufReader::new(stream);
        let mut current: Vec<u8> = Vec::new();
        let mut carriage = false;

        loop {
            let chunk = match reader.fill_buf() {
                Ok([]) => break,
                Ok(chunk) => chunk,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            };
            let read = chunk.len();

            for &byte in chunk {
                match byte {
                    b'\n' => {
                        line(String::from_utf8_lossy(&current).into_owned());
                        current.clear();
                        carriage = false;
                    }
                    b'\r' => carriage = true,
                    _ => {
                        if carriage {
                            current.clear();
                            carriage = false;
                        }
                        current.push(byte);
                        if current.len() >= LINE_MAX {
                            // A character cut in two would come out as two broken halves: its
                            // first bytes begin the next line instead.
                            let rest = current.split_off(current.len() - unfinished(&current));
                            line(String::from_utf8_lossy(&current).into_owned());
                            current = rest;
                        }
                    }
                }
            }

            reader.consume(read);
        }

        if !current.is_empty() {
            line(String::from_utf8_lossy(&current).into_owned());
        }
    });
}

/// Windows: job objects per tree, and what is asked of single processes.
#[cfg(windows)]
mod win {
    use std::collections::HashMap;
    use std::ffi::OsString;
    use std::io;
    use std::os::windows::ffi::OsStringExt;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::process::Child;
    use std::sync::{LazyLock, Mutex, MutexGuard};

    use windows_sys::core::BOOL;
    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, FILETIME, HANDLE, INVALID_HANDLE_VALUE, WAIT_TIMEOUT};
    use windows_sys::Win32::Security::{TOKEN_DUPLICATE, TOKEN_IMPERSONATE, TOKEN_QUERY};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32};
    use windows_sys::Win32::System::Environment::{CreateEnvironmentBlock, DestroyEnvironmentBlock};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, IsProcessInJob, JobObjectBasicAccountingInformation, JobObjectExtendedLimitInformation,
        QueryInformationJobObject, SetInformationJobObject, TerminateJobObject, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::System::SystemInformation::GetTickCount64;
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetProcessTimes, OpenProcess, OpenProcessToken, OpenThread, QueryFullProcessImageNameW, ResumeThread, WaitForSingleObject, PROCESS_ACCESS_RIGHTS,
        PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SET_QUOTA, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE,
        THREAD_SUSPEND_RESUME,
    };

    pub use windows_sys::Win32::System::Threading::{CREATE_NO_WINDOW, CREATE_SUSPENDED};

    /// The variables Windows gives the user this process runs as when they sign in (the system's,
    /// the user's own and their profile's); none when it doesn't say.
    pub fn users_environment() -> Vec<(OsString, OsString)> {
        let mut token: HANDLE = std::ptr::null_mut();
        // SAFETY: this process's own handle, and a place for the token's.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_IMPERSONATE, &mut token) } == 0 {
            return Vec::new();
        }
        // SAFETY: a fresh handle that nothing else owns.
        let token = unsafe { OwnedHandle::from_raw_handle(token) };

        let mut block = std::ptr::null_mut();
        // SAFETY: the token is open and `block` takes the address; nothing of this process's own
        // environment goes in (`FALSE`).
        if unsafe { CreateEnvironmentBlock(&mut block, token.as_raw_handle(), 0) } == 0 {
            return Vec::new();
        }

        let mut variables = Vec::new();
        let mut at = block.cast::<u16>().cast_const();
        loop {
            // SAFETY: the block is `name=value` strings, each ended by a zero, and an empty one
            // ends it: `at` never goes past that one.
            let entry = unsafe {
                let length = (0..).take_while(|&index| *at.add(index) != 0).count();
                std::slice::from_raw_parts(at, length)
            };
            if entry.is_empty() {
                break;
            }
            // One that begins with `=` is a drive's folder (`=C:`), no variable.
            if let Some(equals) = entry.iter().position(|&unit| unit == u16::from(b'=')).filter(|&equals| equals > 0) {
                variables.push((OsString::from_wide(&entry[..equals]), OsString::from_wide(&entry[equals + 1..])));
            }
            // SAFETY: past this string and its zero, still inside the block.
            at = unsafe { at.add(entry.len() + 1) };
        }
        // SAFETY: the block CreateEnvironmentBlock made, let go once; `variables` holds copies.
        unsafe { DestroyEnvironmentBlock(block) };
        variables
    }

    /// 1601-01-01 (where `FILETIME` counts from) to the Unix epoch, in 100 ns units.
    const EPOCH_GAP: u64 = 116_444_736_000_000_000;

    /// A job object that ends its processes when its last handle closes: when the app ends, even
    /// by a crash, nothing it started stays behind.
    struct Job(OwnedHandle);

    impl Job {
        fn new() -> io::Result<Self> {
            // SAFETY: no name and default security; a null handle means failure.
            let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if raw.is_null() {
                return Err(io::Error::last_os_error());
            }
            // SAFETY: a fresh handle that nothing else owns.
            let job = Job(unsafe { OwnedHandle::from_raw_handle(raw) });

            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            // SAFETY: the struct and its size match the information class.
            let set = unsafe {
                SetInformationJobObject(
                    job.raw(),
                    JobObjectExtendedLimitInformation,
                    (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                )
            };
            if set == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(job)
        }

        fn raw(&self) -> HANDLE {
            self.0.as_raw_handle()
        }

        fn assign(&self, process: HANDLE) -> io::Result<()> {
            // SAFETY: both handles are open for the duration of the call.
            if unsafe { AssignProcessToJobObject(self.raw(), process) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }

        fn terminate(&self) -> bool {
            // SAFETY: the job handle is open.
            unsafe { TerminateJobObject(self.raw(), 1) != 0 }
        }

        /// How many of its processes still run; `None` when that can't be read.
        fn active(&self) -> Option<u32> {
            let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
            // SAFETY: the struct and its size match the information class.
            let read = unsafe {
                QueryInformationJobObject(
                    self.raw(),
                    JobObjectBasicAccountingInformation,
                    (&mut info as *mut JOBOBJECT_BASIC_ACCOUNTING_INFORMATION).cast(),
                    size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>() as u32,
                    std::ptr::null_mut(),
                )
            };
            (read != 0).then_some(info.ActiveProcesses)
        }
    }

    /// A tree we started, by its root's pid.
    enum Tree {
        Running(Job),
        /// Everything of it has ended; its job is closed. Kept so that its pid, which Windows
        /// may hand to another program now, is never stopped as ours.
        Ended,
    }

    static TREES: LazyLock<Mutex<HashMap<u32, Tree>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

    fn trees() -> MutexGuard<'static, HashMap<u32, Tree>> {
        TREES.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Takes the tree of `pid` on. One of ours that still holds the pid (its root is gone, the
    /// rest lingers) goes now, as its job closes.
    fn track(pid: u32, job: Job) {
        trees().insert(pid, Tree::Running(job));
    }

    /// `cmd.exe`, as `%ComSpec%` names it.
    pub fn comspec() -> OsString {
        std::env::var_os("ComSpec").filter(|value| !value.is_empty()).unwrap_or_else(|| "cmd.exe".into())
    }

    /// Puts a suspended child in a new job, then lets it run. Only a child that can't be let run
    /// is an error; one without a job runs untracked.
    pub fn start_in_job(child: &Child) -> io::Result<()> {
        let job = Job::new().and_then(|job| job.assign(child.as_raw_handle()).map(|()| job));
        resume(child.id())?;
        if let Ok(job) = job {
            track(child.id(), job);
        }
        Ok(())
    }

    pub fn contain(pid: u32) {
        let Some(process) = open(pid, PROCESS_SET_QUOTA | PROCESS_TERMINATE) else {
            return;
        };
        if let Ok(job) = Job::new().and_then(|job| job.assign(process.as_raw_handle()).map(|()| job)) {
            track(pid, job);
        }
    }

    /// Ends the tree of `pid`: `Some(ended)` for a tree of ours, `None` for a pid we hold no
    /// job for.
    pub fn terminate(pid: u32) -> Option<bool> {
        match trees().get(&pid)? {
            Tree::Running(job) => Some(job.terminate()),
            Tree::Ended => Some(false),
        }
    }

    /// The process that has `pid` now isn't in the running tree we hold for that pid. False
    /// when there is no such tree or process, or it can't be told.
    pub fn outside_tree(pid: u32) -> bool {
        let trees = trees();
        let Some(Tree::Running(job)) = trees.get(&pid) else {
            return false;
        };
        let Some(process) = open(pid, PROCESS_QUERY_LIMITED_INFORMATION) else {
            return false;
        };
        let mut inside: BOOL = 0;
        // SAFETY: both handles are open for the duration of the call.
        let asked = unsafe { IsProcessInJob(process.as_raw_handle(), job.raw(), &mut inside) };
        asked != 0 && inside == 0
    }

    /// Whether anything of the tree of `pid` runs; `None` for a pid we hold no job for. A job
    /// found empty is closed.
    pub fn job_alive(pid: u32) -> Option<bool> {
        let mut trees = trees();
        let alive = match trees.get(&pid)? {
            Tree::Running(job) => job.active().is_some_and(|count| count > 0),
            Tree::Ended => false,
        };
        if !alive {
            trees.insert(pid, Tree::Ended);
        }
        Some(alive)
    }

    fn open(pid: u32, access: PROCESS_ACCESS_RIGHTS) -> Option<OwnedHandle> {
        if pid == 0 {
            return None;
        }
        // SAFETY: a null handle means failure.
        let raw = unsafe { OpenProcess(access, 0, pid) };
        // SAFETY: a fresh handle that nothing else owns.
        (!raw.is_null()).then(|| unsafe { OwnedHandle::from_raw_handle(raw) })
    }

    pub fn process_alive(pid: u32) -> bool {
        match open(pid, PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE) {
            // SAFETY: waits zero ms on an open process handle.
            Some(process) => unsafe { WaitForSingleObject(process.as_raw_handle(), 0) == WAIT_TIMEOUT },
            None => pid != 0 && io::Error::last_os_error().raw_os_error() == Some(ERROR_ACCESS_DENIED as i32),
        }
    }

    /// The path of the program the process runs.
    pub fn image(pid: u32) -> Option<String> {
        let process = open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?;
        let mut buffer = vec![0u16; 32_768];
        let mut size = buffer.len() as u32;
        // SAFETY: the buffer holds `size` UTF-16 units; `size` comes back as the length written.
        let read = unsafe { QueryFullProcessImageNameW(process.as_raw_handle(), PROCESS_NAME_WIN32, buffer.as_mut_ptr(), &mut size) };
        (read != 0).then(|| OsString::from_wide(&buffer[..size as usize]).to_string_lossy().into_owned())
    }

    pub fn started_at(pid: u32) -> Option<u64> {
        began(&open(pid, PROCESS_QUERY_LIMITED_INFORMATION)?)
    }

    /// When the process an open handle leads to began, in ms since the epoch.
    fn began(process: &OwnedHandle) -> Option<u64> {
        let mut times = [FILETIME::default(); 4];
        let [created, exited, kernel, user] = &mut times;
        // SAFETY: four FILETIMEs to fill, on an open process handle.
        let read = unsafe { GetProcessTimes(process.as_raw_handle(), created, exited, kernel, user) };
        if read == 0 {
            return None;
        }
        let since_1601 = (u64::from(created.dwHighDateTime) << 32) | u64::from(created.dwLowDateTime);
        since_1601.checked_sub(EPOCH_GAP).map(|since_epoch| since_epoch / 10_000)
    }

    /// Both looked at through one handle, so the number can't go to another process in between.
    pub fn runs_since(pid: u32, at: u64) -> bool {
        let Some(process) = open(pid, PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE) else {
            return false;
        };
        // SAFETY: waits zero ms on an open process handle.
        began(&process) == Some(at) && unsafe { WaitForSingleObject(process.as_raw_handle(), 0) == WAIT_TIMEOUT }
    }

    /// Now less the time since boot (which counts sleep too).
    pub fn booted_at() -> Option<u64> {
        // SAFETY: no arguments; reads a counter.
        let uptime = unsafe { GetTickCount64() };
        crate::registry::now_ms().checked_sub(uptime)
    }

    /// Lets every thread of a process started suspended run (it has one: its first).
    fn resume(pid: u32) -> io::Result<()> {
        // SAFETY: a snapshot of every thread; INVALID_HANDLE_VALUE means failure.
        let raw = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) };
        if raw == INVALID_HANDLE_VALUE || raw.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: a fresh handle that nothing else owns.
        let snapshot = unsafe { OwnedHandle::from_raw_handle(raw) };

        let mut entry = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut resumed = false;
        // SAFETY: `entry` has its size set, as the API asks.
        let mut more = unsafe { Thread32First(snapshot.as_raw_handle(), &mut entry) } != 0;

        while more {
            if entry.th32OwnerProcessID == pid {
                // SAFETY: a null handle means failure.
                let thread = unsafe { OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID) };
                if !thread.is_null() {
                    // SAFETY: a fresh handle that nothing else owns.
                    let thread = unsafe { OwnedHandle::from_raw_handle(thread) };
                    // SAFETY: an open thread handle with THREAD_SUSPEND_RESUME.
                    resumed |= unsafe { ResumeThread(thread.as_raw_handle()) } != u32::MAX;
                }
            }
            // SAFETY: as for Thread32First.
            more = unsafe { Thread32Next(snapshot.as_raw_handle(), &mut entry) } != 0;
        }

        if resumed {
            Ok(())
        } else {
            Err(io::Error::other("the started process could not be resumed"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What runs a server on Windows: the command reaches `cmd.exe /S /C` whole, quotes and all;
    /// and only a `cmd.exe` is ever reaped or killed by pid there.
    #[test]
    fn windows_runs_the_command_line_whole_and_kills_only_its_shell() {
        assert_eq!(cmd_argument("npm run dev -- --port 5174"), r#""npm run dev -- --port 5174""#);
        assert_eq!(cmd_argument(r#"node -e "process.exit(3)""#), r#""node -e "process.exit(3)"""#);

        assert!(is_cmd_image(r"C:\Windows\System32\cmd.exe"));
        assert!(is_cmd_image(r"C:\WINDOWS\system32\CMD.EXE"));
        for other in [r"C:\Program Files\nodejs\node.exe", r"C:\tools\notcmd.exe", r"C:\cmd.exe\node.exe", ""] {
            assert!(!is_cmd_image(other), "{other}");
        }
    }

    /// The `.msi`'s cleanup may be started with the installer service's environment: what it takes
    /// instead has to be this user's, or the hooks stay behind in the home it never looked in.
    #[cfg(windows)]
    #[test]
    fn the_users_environment_names_the_users_own_home() {
        let variables = win::users_environment();
        let of = |name: &str| variables.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).map(|(_, value)| value.clone());

        assert_eq!(of("USERPROFILE").map(std::path::PathBuf::from), dirs::home_dir());
        assert!(of("PATH").is_some_and(|path| !path.is_empty()));
        assert!(variables.iter().all(|(name, _)| !name.is_empty() && !name.to_string_lossy().contains('=')));
    }

    /// The pid-reuse guard on Linux reads start and boot times from `/proc`; a command name with
    /// spaces and parentheses must not shift the fields.
    #[test]
    fn linux_start_and_boot_times_are_read_from_proc() {
        let stat = "4242 (node (dev) x) S 1 4242 4242 0 -1 4194560 1 0 0 0 0 0 0 0 20 0 1 0 987654 0 0";
        assert_eq!(stat_start_ticks(stat), Some(987_654));
        assert_eq!(stat_start_ticks("4242 (node"), None);
        assert_eq!(boot_seconds("cpu  1 2 3\nintr 5\nbtime 1790000000\nprocesses 9\n"), Some(1_790_000_000));
        assert_eq!(boot_seconds("cpu 1\n"), None);
    }
}
