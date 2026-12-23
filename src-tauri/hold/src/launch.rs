//! Launching a holder (CONTRACT.md §2, §3): the boot and the ready line, the holder's own start (on
//! unix a fresh process that leaves Pitwall's session), its endpoint, the immutable copy of its
//! binary, and the core's side of it all.

use std::fs;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, SystemTime};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::auth;
use crate::child::Spawn;
use crate::link;
use crate::meta;
use crate::proto::{self, Intent, Kind};
use crate::server::{self, Config, Handle, Host};

pub const BUILD: &str = env!("CARGO_PKG_VERSION");
const BOOT_CAP: u64 = 64 << 20;
const READY_WAIT: Duration = Duration::from_secs(10);
/// How long a holder whose server stopped waits for `finish` to end it, after its clean-up.
const FINISH_WAIT: Duration = Duration::from_secs(5);
/// The longest socket path every unix takes (`sun_path` is 104 bytes on macOS).
#[cfg(unix)]
const SOCKET_PATH_MAX: usize = 100;

fn yes() -> bool {
    true
}

/// What the core hands a holder on its stdin: never on a command line, never written down.
#[derive(Serialize, Deserialize, Clone)]
pub struct Boot {
    pub v: u32,
    pub id: String,
    /// `<config>/hold`.
    pub dir: PathBuf,
    /// 64 hex digits.
    pub token: String,
    pub kind: Kind,
    pub spawn: Spawn,
    #[serde(default)]
    pub intent: Intent,
    #[serde(default)]
    pub tab: Value,
    /// The folder of `<app data>/hold/bin` the holder runs from.
    #[serde(default)]
    pub bin: String,
    /// The holder couldn't leave a job of Pitwall's (Windows): it ends with Pitwall.
    #[serde(default)]
    pub tied: bool,
    #[serde(default = "yes")]
    pub model: bool,
}

/// What the holder says once it can be connected to.
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq, Eq)]
pub struct Ready {
    pub v: u32,
    pub ok: bool,
    #[serde(default)]
    pub pid: Option<u32>,
    #[serde(default)]
    pub endpoint: Option<String>,
    #[serde(default)]
    pub tied: bool,
    #[serde(default)]
    pub scope: bool,
    #[serde(default)]
    pub error: Option<String>,
}

impl Ready {
    fn failed(code: &str) -> Ready {
        Ready { v: 1, ok: false, pid: None, endpoint: None, tied: false, scope: false, error: Some(code.into()) }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// unix: a launcher that leaves a holder behind and exits.
    Launch,
    /// Windows: the core started the holder itself, detached.
    Serve,
}

/// The `pitwall-hold` process: reads its boot, becomes the holder, says ready and serves until
/// its end.
pub fn holder(mode: Mode) -> ! {
    // A panic is caught and never a fault; nothing of it is printed or dumped.
    std::panic::set_hook(Box::new(|_| {}));
    quiet_faults();
    let boot = match read_boot(io::stdin().lock()) {
        Ok(boot) => boot,
        Err(code) => {
            say(&Ready::failed(code));
            std::process::exit(1);
        }
    };
    #[cfg(unix)]
    if mode == Mode::Launch {
        leave_session();
    }
    #[cfg(windows)]
    let boot = {
        let _ = mode;
        leave_pitwall();
        Boot { tied: boot.tied || in_job(), ..boot }
    };
    // Before any thread starts, so that every one of them leaves `SIGTERM` to its own.
    #[cfg(unix)]
    let terms = block_term();
    match serve(boot, Host::Detached) {
        Ok((handle, ready)) => {
            say(&ready);
            close_stdout();
            let handle = std::sync::Arc::new(handle);
            #[cfg(unix)]
            if terms {
                let on_term = std::sync::Arc::clone(&handle);
                let _ = thread::Builder::new().name("hold-term".into()).spawn(move || {
                    if wait_term() {
                        on_term.end(TERM_GRACE);
                    }
                });
            }
            handle.wait();
            // `finish` ends the process once its clean-up is done (what the child left in its
            // session hung up, the socket gone); ending here would cut that short.
            thread::sleep(FINISH_WAIT);
            std::process::exit(0);
        }
        Err(code) => {
            say(&Ready::failed(code));
            std::process::exit(1);
        }
    }
}

fn say(ready: &Ready) {
    let mut out = io::stdout().lock();
    let _ = serde_json::to_writer(&mut out, ready);
    let _ = out.write_all(b"\n");
    let _ = out.flush();
}

fn close_stdout() {
    #[cfg(unix)]
    // SAFETY: points fd 1 at /dev/null, so that the core's read of ready ends.
    unsafe {
        let null = libc::open(c"/dev/null".as_ptr(), libc::O_RDWR);
        if null >= 0 {
            libc::dup2(null, 1);
            libc::close(null);
        }
    }
}

fn read_boot(input: impl Read) -> Result<Boot, &'static str> {
    let mut line = Vec::new();
    BufReader::new(input.take(BOOT_CAP)).read_until(b'\n', &mut line).map_err(|_| "boot")?;
    let boot: Boot = serde_json::from_slice(&line).map_err(|_| "boot")?;
    check(&boot)?;
    Ok(boot)
}

/// What every boot must be, read from a stdin or handed over in-process.
fn check(boot: &Boot) -> Result<(), &'static str> {
    let spawn = &boot.spawn;
    if boot.v != 1 || !meta::valid_id(&boot.id) || (spawn.argv.is_empty() && !spawn.login) {
        return Err("boot");
    }
    if auth::unhex(&boot.token).is_none_or(|token| token.len() != 32) {
        return Err("boot");
    }
    if !proto::size_ok(spawn.cols, spawn.rows) {
        return Err("boot");
    }
    Ok(())
}

/// The holder leaves Pitwall's process group and session for one of its own, and then its
/// session too, so that no terminal it opens ever becomes its own (CONTRACT.md §3).
#[cfg(unix)]
fn leave_session() {
    // SAFETY: the launcher is single-threaded until here; between the forks only
    // async-signal-safe calls are made.
    unsafe {
        match libc::fork() {
            -1 => {
                say(&Ready::failed("fork"));
                libc::_exit(1);
            }
            0 => {}
            _ => libc::_exit(0),
        }
        libc::setsid();
        match libc::fork() {
            -1 => {
                say(&Ready::failed("fork"));
                libc::_exit(1);
            }
            0 => {}
            _ => libc::_exit(0),
        }
        // No core dump of the holder: the soft limit alone, which the child may raise again; the
        // umask is left as Pitwall's, which the child inherits (the meta and the folders are made
        // with their modes given).
        let mut core = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        if libc::getrlimit(libc::RLIMIT_CORE, &mut core) == 0 {
            core.rlim_cur = 0;
            libc::setrlimit(libc::RLIMIT_CORE, &core);
        }
        // Linux: not dumpable at all (systemd-coredump ignores the limit); an exec resets it.
        #[cfg(target_os = "linux")]
        libc::prctl(libc::PR_SET_DUMPABLE, 0);
        libc::chdir(c"/".as_ptr());
        let null = libc::open(c"/dev/null".as_ptr(), libc::O_RDWR);
        if null >= 0 {
            libc::dup2(null, 0);
            libc::dup2(null, 2);
            libc::close(null);
        }
    }
}

/// Nothing of how Pitwall started the holder reaches its child, and nothing of Pitwall's is held.
#[cfg(windows)]
fn leave_pitwall() {
    // `CREATE_NEW_PROCESS_GROUP` starts a process that ignores Ctrl+C, and its children would
    // ignore it too: no Ctrl+C typed in the terminal would stop anything.
    // SAFETY: sets this process's own, inheritable, Ctrl+C attribute.
    unsafe { windows_sys::Win32::System::Console::SetConsoleCtrlHandler(None, 0) };
    // A process keeps its working folder from being renamed or deleted: the holder's is its own,
    // never the one Pitwall ran in (its install folder, a project).
    if let Some(own) = std::env::current_exe().ok().as_deref().and_then(Path::parent) {
        let _ = std::env::set_current_dir(own);
    }
}

/// The limits of the job this process sits in, the innermost one; none: it is in no job. An error:
/// it can't be told.
#[cfg(windows)]
fn job_limits() -> io::Result<Option<u32>> {
    use windows_sys::Win32::System::JobObjects::{
        IsProcessInJob, JobObjectExtendedLimitInformation, QueryInformationJobObject,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut inside = 0;
    // SAFETY: asks whether this process is in any job.
    if unsafe { IsProcessInJob(GetCurrentProcess(), std::ptr::null_mut(), &mut inside) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if inside == 0 {
        return Ok(None);
    }
    // SAFETY: plain data; all zeroes is its start.
    let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: reads the limits of this process's own job (no handle) into a struct of the size given.
    let read = unsafe {
        QueryInformationJobObject(
            std::ptr::null_mut(),
            JobObjectExtendedLimitInformation,
            (&mut limits as *mut JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            std::ptr::null_mut(),
        )
    };
    if read == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Some(limits.BasicLimitInformation.LimitFlags))
}

/// Whether the holder still sits in a job: whoever holds it may end the holder with it. Only the
/// innermost job's limits can be read, never those of one around it, so any job counts, and so does
/// one that can't be told.
#[cfg(windows)]
pub fn in_job() -> bool {
    job_limits().map_or(true, |job| job.is_some())
}

/// No job on unix.
#[cfg(unix)]
pub fn in_job() -> bool {
    false
}

/// Whether a holder started from this process may outlive it, as far as the job it sits in tells:
/// one that lets no process leave keeps the holder too. Always so on unix.
pub fn can_leave() -> bool {
    #[cfg(unix)]
    return true;
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::JobObjects::{
            JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK,
        };
        let leaves = JOB_OBJECT_LIMIT_BREAKAWAY_OK | JOB_OBJECT_LIMIT_SILENT_BREAKAWAY_OK;
        job_limits().is_ok_and(|job| job.is_none_or(|flags| flags & leaves != 0))
    }
}

/// What the child's session is given between its `SIGTERM` and its `SIGKILL` when the holder
/// itself is told to end.
#[cfg(unix)]
const TERM_GRACE: Duration = Duration::from_millis(600);

/// A `SIGTERM` to the holder (a core that couldn't reach it, at an uninstall or after a start that
/// went unanswered) ends its child's whole session first, as a `Kill` would, then the holder: it is
/// held back from every thread and taken by one of its own (`wait_term`). Whether it was.
#[cfg(unix)]
fn block_term() -> bool {
    // SAFETY: a signal set of our own, given to the calling (and only) thread's mask.
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGTERM);
        libc::pthread_sigmask(libc::SIG_BLOCK, &set, std::ptr::null_mut()) == 0
    }
}

/// Waits for a `SIGTERM`; false if it can't.
#[cfg(unix)]
fn wait_term() -> bool {
    // SAFETY: sigwait on a set of our own, the signal blocked in every thread (`block_term`).
    unsafe {
        let mut set: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut set);
        libc::sigaddset(&mut set, libc::SIGTERM);
        let mut signal: libc::c_int = 0;
        loop {
            match libc::sigwait(&set, &mut signal) {
                0 => return true,
                libc::EINTR => {}
                _ => return false,
            }
        }
    }
}

/// No fault box, no crash report.
fn quiet_faults() {
    #[cfg(windows)]
    // SAFETY: process-wide error modes of the holder's own process.
    unsafe {
        use windows_sys::Win32::System::Diagnostics::Debug::{
            SetErrorMode, SEM_FAILCRITICALERRORS, SEM_NOGPFAULTERRORBOX, SEM_NOOPENFILEERRORBOX,
        };
        use windows_sys::Win32::System::ErrorReporting::{WerSetFlags, WER_FAULT_REPORTING_NO_UI};
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX | SEM_NOOPENFILEERRORBOX);
        WerSetFlags(WER_FAULT_REPORTING_NO_UI);
    }
}

/// Binds the endpoint, writes the pending meta and starts serving: detached in the holder's
/// process, or on threads of Pitwall's own (`Host::InProcess`).
pub fn serve(boot: Boot, host: Host) -> Result<(Handle, Ready), &'static str> {
    check(&boot)?;
    let token = auth::unhex(&boot.token).filter(|t| t.len() == 32).ok_or("boot")?;
    meta::ensure_dir(&boot.dir).map_err(|_| "dir")?;
    let endpoint = endpoint_for(&boot.dir, &boot.id).map_err(|_| "endpoint")?;
    let listener = link::bind(&endpoint).map_err(|_| "bind")?;
    let cfg = Config {
        id: boot.id,
        dir: boot.dir,
        token,
        kind: boot.kind,
        spawn: boot.spawn,
        intent: boot.intent,
        tab: boot.tab,
        endpoint: endpoint.clone(),
        build: BUILD.into(),
        bin: boot.bin,
        tied: boot.tied || host == Host::InProcess,
        model: boot.model,
        host,
    };
    let tied = cfg.tied;
    let handle = match server::start(cfg, listener) {
        Ok(handle) => handle,
        Err(_) => {
            #[cfg(unix)]
            let _ = fs::remove_file(&endpoint);
            return Err("start");
        }
    };
    Ok((handle, Ready { v: 1, ok: true, pid: Some(std::process::id()), endpoint: Some(endpoint), tied, scope: false, error: None }))
}

/// Where a holder listens (CONTRACT.md §6).
#[cfg(unix)]
pub fn endpoint_for(dir: &Path, id: &str) -> io::Result<String> {
    let direct = dir.join(format!("{id}.sock"));
    if direct.as_os_str().len() <= SOCKET_PATH_MAX {
        return direct.into_os_string().into_string().map_err(|_| io::Error::other("path"));
    }
    let base = runtime_dir().join("pwh");
    meta::ensure_dir(&base)?;
    let path = base.join(format!("{id}.sock"));
    if path.as_os_str().len() > SOCKET_PATH_MAX {
        return Err(io::Error::other("path"));
    }
    path.into_os_string().into_string().map_err(|_| io::Error::other("path"))
}

#[cfg(windows)]
pub fn endpoint_for(_dir: &Path, _id: &str) -> io::Result<String> {
    Ok(format!(r"\\.\pipe\pitwall-hold-{}", auth::hex(&auth::random(16))))
}

#[cfg(target_os = "macos")]
fn runtime_dir() -> PathBuf {
    let mut buf = vec![0u8; 1024];
    // SAFETY: confstr writes at most `buf.len()` bytes.
    let n = unsafe { libc::confstr(libc::_CS_DARWIN_USER_TEMP_DIR, buf.as_mut_ptr().cast(), buf.len()) };
    if n > 0 && n <= buf.len() {
        buf.truncate(n - 1);
        if let Ok(dir) = String::from_utf8(buf) {
            return PathBuf::from(dir);
        }
    }
    std::env::temp_dir()
}

#[cfg(all(unix, not(target_os = "macos")))]
fn runtime_dir() -> PathBuf {
    match std::env::var_os("XDG_RUNTIME_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        // SAFETY: getuid only reads.
        _ => std::env::temp_dir().join(format!("pwh-{}", unsafe { libc::getuid() })),
    }
}

// ---- The core's side ----

/// Starts a holder from `bin` with `boot` and waits for its ready line (CONTRACT.md §3).
pub fn launch(bin: &Path, boot: &Boot) -> io::Result<Ready> {
    #[cfg(target_os = "linux")]
    if Path::new("/usr/bin/systemd-run").exists() || Path::new("/bin/systemd-run").exists() {
        let mut command = Command::new("systemd-run");
        command.args(["--user", "--scope", "--collect", "--quiet", "--"]).arg(bin).arg("launch");
        if let Ok(Some(ready)) = start(command, boot, true) {
            return Ok(Ready { scope: true, ..ready });
        }
        // The user manager didn't answer: the holder is launched without a scope.
    }
    #[cfg(unix)]
    {
        let mut command = Command::new(bin);
        command.arg("launch");
        start(command, boot, true)?.ok_or_else(|| io::Error::other("no ready"))
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        use windows_sys::Win32::System::Threading::{
            CREATE_BREAKAWAY_FROM_JOB, CREATE_NEW_PROCESS_GROUP, CREATE_NO_WINDOW, DETACHED_PROCESS,
        };
        let flags = DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW;
        let mut command = Command::new(bin);
        command.arg("serve").creation_flags(flags | CREATE_BREAKAWAY_FROM_JOB);
        match start(command, boot, false) {
            Ok(Some(ready)) => Ok(ready),
            // Pitwall's job refused the breakaway: the holder stays in it, and says so (`in_job`).
            Err(error) if error.raw_os_error() == Some(5) => {
                let mut command = Command::new(bin);
                command.arg("serve").creation_flags(flags);
                start(command, boot, false)?.ok_or_else(|| io::Error::other("no ready"))
            }
            Ok(None) => Err(io::Error::other("no ready")),
            Err(error) => Err(error),
        }
    }
}

/// Runs the launcher, hands it the boot and reads its ready line; `None` when it ended without one.
/// The boot and the ready line go within `READY_WAIT` together: past it the launcher is ended,
/// and it is never waited for on the caller's thread.
fn start(mut command: Command, boot: &Boot, reap: bool) -> io::Result<Option<Ready>> {
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    // macOS's allocator gives back the room a trimmed model frees only so (`server::trim`). The
    // holder's own: its child's environment is the boot's alone (`child.rs`).
    #[cfg(target_os = "macos")]
    command.env("MallocSpaceEfficient", "1");
    let mut line = serde_json::to_vec(boot).map_err(io::Error::other)?;
    line.push(b'\n');
    let mut child = command.spawn()?;
    let stdin = child.stdin.take();
    let stdout = child.stdout.take().ok_or_else(|| io::Error::other("stdout"));
    let (tx, rx) = mpsc::channel();
    let talk = thread::Builder::new().name("hold-ready".into()).spawn(move || {
        let read = stdout.and_then(|stdout| {
            if let Some(mut stdin) = stdin {
                stdin.write_all(&line)?;
            }
            let mut line = String::new();
            BufReader::new(stdout.take(1 << 16)).read_line(&mut line).map(|_| line)
        });
        let _ = tx.send(read);
    });
    let answer = match talk {
        Ok(_) => rx.recv_timeout(READY_WAIT).map_err(|_| ()),
        Err(_) => Err(()),
    };
    if answer.is_err() {
        let _ = child.kill();
    }
    if reap || answer.is_err() {
        // The launcher exits as soon as it has left the holder behind; it is reaped off this
        // thread, so that one that doesn't end never holds the caller.
        let _ = thread::Builder::new().name("hold-reap".into()).spawn(move || {
            let _ = child.wait();
        });
    }
    match answer {
        Ok(Ok(line)) if line.trim().is_empty() => Ok(None),
        Ok(Ok(line)) => serde_json::from_str(line.trim()).map(Some).map_err(io::Error::other),
        Ok(Err(error)) => Err(error),
        Err(()) => Err(io::Error::new(io::ErrorKind::TimedOut, "ready")),
    }
}

/// The first 16 hex digits of the SHA-256 of these files, one after the other.
fn sha16<'a>(files: impl Iterator<Item = &'a Path>) -> io::Result<String> {
    let mut digest = Sha256::new();
    for file in files {
        io::copy(&mut fs::File::open(file)?, &mut digest)?;
    }
    Ok(auth::hex(&digest.finalize()[..8]))
}

/// Opens a folder so that its time can be set.
fn open_folder(dir: &Path) -> io::Result<fs::File> {
    #[cfg(unix)]
    return fs::File::open(dir);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_BACKUP_SEMANTICS, FILE_WRITE_ATTRIBUTES};
        fs::OpenOptions::new().access_mode(FILE_WRITE_ATTRIBUTES).custom_flags(FILE_FLAG_BACKUP_SEMANTICS).open(dir)
    }
}

/// Copies the bundled holder (and on Windows its ConPTY files) into
/// `<app data>/hold/bin/<sha16>/`, unless it is there already; the binary's path and its folder's
/// name (CONTRACT.md §2).
pub fn install(binary: &Path, beside: &[PathBuf], data: &Path) -> io::Result<(PathBuf, String)> {
    let files = || std::iter::once(binary).chain(beside.iter().map(PathBuf::as_path));
    let sha = sha16(files())?;
    let hold = data.join("hold");
    meta::ensure_dir(&hold)?;
    let bins = hold.join("bin");
    meta::ensure_dir(&bins)?;
    let name = binary.file_name().ok_or_else(|| io::Error::other("name"))?;
    let dest = bins.join(&sha);
    if dest.join(name).is_file() {
        // Its time is its last use: a sweep (`sweep_bins`) takes only old folders no holder runs
        // from, never one a Pitwall just picked.
        if let Ok(folder) = open_folder(&dest) {
            let _ = folder.set_modified(SystemTime::now());
        }
        return Ok((dest.join(name), sha));
    }
    let temp = bins.join(format!(".tmp-{}", auth::hex(&auth::random(4))));
    fs::create_dir(&temp)?;
    let copied = (|| -> io::Result<()> {
        let mut copies = Vec::new();
        for file in files() {
            let to = temp.join(file.file_name().ok_or_else(|| io::Error::other("name"))?);
            fs::copy(file, &to)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&to, fs::Permissions::from_mode(0o700))?;
            }
            copies.push(to);
        }
        // The copy is the one named: a binary replaced between the hash and the copy (an update
        // on disk) never runs under another's name.
        if sha16(copies.iter().map(PathBuf::as_path))? != sha {
            return Err(io::Error::other("the holder changed while it was copied"));
        }
        meta::rename(&temp, &dest, Duration::from_secs(3))
    })();
    if let Err(error) = copied {
        let _ = fs::remove_dir_all(&temp);
        if !dest.join(name).is_file() {
            return Err(error);
        }
    }
    Ok((dest.join(name), sha))
}

/// Removes the copies no meta names that are older than a minute; under the discovery lock.
pub fn sweep_bins(data: &Path, named: &[String]) {
    let Ok(entries) = fs::read_dir(data.join("hold").join("bin")) else {
        return;
    };
    let old = |path: &Path| {
        fs::symlink_metadata(path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|at| SystemTime::now().duration_since(at).ok())
            .is_some_and(|age| age > Duration::from_secs(60))
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if named.contains(&name) || !old(&entry.path()) {
            continue;
        }
        // Whole or not at all: Windows moves no folder a program in it still runs from, where a
        // delete would take the files beside that program and leave a copy that looks complete.
        let gone = entry.path().with_file_name(format!(".old-{}", auth::hex(&auth::random(4))));
        if fs::rename(entry.path(), &gone).is_ok() {
            let _ = fs::remove_dir_all(gone);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_boot_without_a_proper_token_or_program_is_refused() {
        let good = r#"{"v":1,"id":"0d3e8a5e-8f7c-4a4e-9d5e-0123456789ab","dir":"/tmp/x","token":"TOKEN","kind":"pty","spawn":{"argv":["sh"],"env":[]}}"#;
        let token = "ab".repeat(32);
        assert!(read_boot(good.replace("TOKEN", &token).as_bytes()).is_ok());
        assert!(read_boot(good.replace("TOKEN", "abcd").as_bytes()).is_err());
        assert!(read_boot(good.replace("TOKEN", &token).replace(r#"["sh"]"#, "[]").as_bytes()).is_err());
        assert!(read_boot(good.replace("TOKEN", &token).replace("0d3e8a5e", "../../x").as_bytes()).is_err());
    }
}
