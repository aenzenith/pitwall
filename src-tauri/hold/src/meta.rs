//! The meta file each holder keeps beside the others, and what tells a live holder from a dead one
//! (CONTRACT.md §5).

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::proto::{Intent, Kind, State};

#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct Meta {
    pub schema: u32,
    pub id: String,
    pub proto: [u32; 2],
    pub build: String,
    pub pid: u32,
    pub stamp: String,
    pub state: State,
    pub child: Option<u32>,
    pub endpoint: String,
    pub token: String,
    pub kind: Kind,
    pub intent: Intent,
    pub tied: bool,
    #[serde(default)]
    pub bin: String,
    #[serde(default)]
    pub tab: Value,
}

/// An id is a UUID's letters: nothing of it can leave the folder.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

/// The holders' folder: made 0700 if it isn't there; refused when it is a link, isn't a folder or
/// isn't the user's.
pub fn ensure_dir(dir: &Path) -> io::Result<()> {
    match fs::symlink_metadata(dir) {
        Ok(meta) => check_dir(&meta)?,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            if let Some(parent) = dir.parent() {
                fs::create_dir_all(parent)?;
            }
            make_private_dir(dir)?;
            check_dir(&fs::symlink_metadata(dir)?)?;
        }
        Err(error) => return Err(error),
    }
    // Windows: a folder's access list comes from its parent's; it is made the user's alone, the
    // one already there too, and one another account owns is refused.
    #[cfg(windows)]
    crate::link_win::protect_dir(dir)?;
    Ok(())
}

#[cfg(unix)]
fn make_private_dir(dir: &Path) -> io::Result<()> {
    use std::os::unix::fs::DirBuilderExt;
    match fs::DirBuilder::new().mode(0o700).create(dir) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        other => other,
    }
}

#[cfg(windows)]
fn make_private_dir(dir: &Path) -> io::Result<()> {
    match fs::create_dir(dir) {
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        other => other,
    }
}

#[cfg(unix)]
fn check_dir(meta: &fs::Metadata) -> io::Result<()> {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    // SAFETY: getuid never fails.
    let uid = unsafe { libc::getuid() };
    if meta.file_type().is_symlink() || !meta.is_dir() || meta.uid() != uid {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the holders' folder isn't the user's own"));
    }
    if meta.permissions().mode() & 0o077 != 0 {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the holders' folder is open to others"));
    }
    Ok(())
}

#[cfg(windows)]
fn check_dir(meta: &fs::Metadata) -> io::Result<()> {
    // A link or a junction (a name surrogate, which `is_symlink` counts) is never followed.
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "the holders' folder isn't a plain folder"));
    }
    Ok(())
}

pub fn path_of(dir: &Path, id: &str) -> PathBuf {
    dir.join(format!("{id}.json"))
}

/// Renames; on Windows, where a virus scanner or an indexer holding a file just written open for a
/// moment refuses it, it is tried again for as long as `patience`.
pub(crate) fn rename(from: &Path, to: &Path, patience: Duration) -> io::Result<()> {
    #[cfg(unix)]
    {
        let _ = patience;
        fs::rename(from, to)
    }
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION};
        let until = std::time::Instant::now() + patience;
        loop {
            let result = fs::rename(from, to);
            let held = result.as_ref().is_err_and(|error| {
                matches!(error.raw_os_error().map(|code| code as u32), Some(ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION))
            });
            if !held || std::time::Instant::now() >= until {
                return result;
            }
            std::thread::sleep(Duration::from_millis(25));
        }
    }
}

/// Writes the meta file whole or not at all: a temporary file beside it, readable by the user
/// alone, renamed over it.
pub fn write(dir: &Path, meta: &Meta) -> io::Result<()> {
    if !valid_id(&meta.id) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "holder id"));
    }
    let bytes = serde_json::to_vec(meta).map_err(io::Error::other)?;
    let temp = dir.join(format!(".{}.json.{}.tmp", meta.id, std::process::id()));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    let _ = fs::remove_file(&temp);
    let result = (|| {
        let mut file = options.open(&temp)?;
        file.write_all(&bytes)?;
        file.sync_all()?;
        rename(&temp, &path_of(dir, &meta.id), Duration::from_millis(500))
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

pub fn remove(dir: &Path, id: &str) {
    if valid_id(id) {
        let _ = fs::remove_file(path_of(dir, id));
    }
}

/// Removes the meta only while it is still this process's (its pid and stamp): a holder started
/// again under the same id (Linux's `systemd-run` retried) keeps the one it wrote.
pub fn remove_own(dir: &Path, id: &str, pid: u32, stamp: &str) {
    if !valid_id(id) {
        return;
    }
    let path = path_of(dir, id);
    let own = fs::read(&path).ok().and_then(|bytes| serde_json::from_slice::<Meta>(&bytes).ok()).is_none_or(|meta| meta.pid == pid && meta.stamp == stamp);
    if own {
        let _ = fs::remove_file(path);
    }
}

/// Every meta in the folder that parses, with its file's name checked against its id; the rest
/// are skipped (an unfinished write, another schema).
pub fn list(dir: &Path) -> Vec<Meta> {
    look(dir).map(|(metas, _)| metas).unwrap_or_default()
}

/// Reads a meta; on Windows, where another program may hold it for a moment, it is tried again.
fn read(path: &Path) -> io::Result<Vec<u8>> {
    let until = std::time::Instant::now() + Duration::from_millis(500);
    loop {
        match fs::read(path) {
            Err(error) if cfg!(windows) && error.kind() != io::ErrorKind::NotFound && std::time::Instant::now() < until => {
                std::thread::sleep(Duration::from_millis(25));
            }
            result => return result,
        }
    }
}

/// `list`, and the ids whose files are there but couldn't be read: their holders may run. An error:
/// the folder itself couldn't be.
pub fn look(dir: &Path) -> io::Result<(Vec<Meta>, Vec<String>)> {
    let mut out = Vec::new();
    let mut unread = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(id) = name.to_str().and_then(|n| n.strip_suffix(".json")) else {
            continue;
        };
        if !valid_id(id) || !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let bytes = match read(&entry.path()) {
            Ok(bytes) => bytes,
            // Its holder ended since the folder was read.
            Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
            Err(_) => {
                unread.push(id.to_string());
                continue;
            }
        };
        if let Ok(meta) = serde_json::from_slice::<Meta>(&bytes) {
            if meta.id == id {
                out.push(meta);
            }
        }
    }
    Ok((out, unread))
}

/// The discovery lock (CONTRACT.md §5): held from a core's first look at the metas until each
/// replacement's meta exists; the OS lets it go when the core ends.
pub struct DiscoveryLock {
    _file: fs::File,
}

pub fn lock_discovery(dir: &Path) -> io::Result<DiscoveryLock> {
    ensure_dir(dir)?;
    let file = fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("discovery.lock"))?;
    #[cfg(unix)]
    {
        use std::os::fd::AsRawFd;
        loop {
            // SAFETY: locks a file we hold open.
            if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } == 0 {
                break;
            }
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::Interrupted {
                return Err(error);
            }
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsRawHandle;
        use windows_sys::Win32::Storage::FileSystem::{LockFileEx, LOCKFILE_EXCLUSIVE_LOCK};
        use windows_sys::Win32::System::IO::OVERLAPPED;
        // SAFETY: a zeroed OVERLAPPED locks from offset 0; the call waits for the lock.
        let mut overlapped: OVERLAPPED = unsafe { std::mem::zeroed() };
        // SAFETY: locks a file we hold open.
        if unsafe { LockFileEx(file.as_raw_handle(), LOCKFILE_EXCLUSIVE_LOCK, 0, 1, 0, &mut overlapped) } == 0 {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(DiscoveryLock { _file: file })
}

/// What the OS says of a holder.
#[derive(Debug, PartialEq, Eq)]
pub enum Life {
    Alive,
    Dead,
    Unknown,
}

pub fn life(meta: &Meta) -> Life {
    match stamp(meta.pid) {
        Ok(Some(stamp)) if stamp == meta.stamp => Life::Alive,
        Ok(_) => Life::Dead,
        Err(_) if taken_by_another(meta.pid) => Life::Dead,
        Err(_) => Life::Unknown,
    }
}

/// Whether the process that has `pid`, and says nothing of itself to the user, is told by its name
/// to be no holder: after a restart of the computer a holder's pid is often a service's.
#[cfg(windows)]
fn taken_by_another(pid: u32) -> bool {
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS};
    // SAFETY: a snapshot of the process table, walked with a struct of the size it says.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return false;
        }
        let snapshot = crate::link_win::Owned(snapshot);
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snapshot.0, &mut entry);
        while more != 0 {
            if entry.th32ProcessID == pid {
                let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                // `pitwall-hold.exe`, or a Pitwall that holds on its own threads.
                return !String::from_utf16_lossy(&entry.szExeFile[..len]).to_ascii_lowercase().starts_with("pitwall");
            }
            more = Process32NextW(snapshot.0, &mut entry);
        }
        false
    }
}

#[cfg(not(windows))]
fn taken_by_another(_pid: u32) -> bool {
    false
}

/// A process's identity as the OS gives it, so that a pid used again is told apart: `None` when
/// no process has the pid, an error when it can't be told.
#[cfg(target_os = "macos")]
pub fn stamp(pid: u32) -> io::Result<Option<String>> {
    if pid == 0 || pid > i32::MAX as u32 {
        return Ok(None);
    }
    // SAFETY: a plain C struct; all zeroes is a valid value.
    let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
    // SAFETY: proc_pidinfo writes at most `size` bytes into `info`.
    let written = unsafe {
        libc::proc_pidinfo(pid as libc::c_int, libc::PROC_PIDTBSDINFO, 0, (&mut info as *mut libc::proc_bsdinfo).cast(), size)
    };
    if written == size {
        return Ok(Some(format!("{}.{:06}", info.pbi_start_tvsec, info.pbi_start_tvusec)));
    }
    let error = io::Error::last_os_error();
    if error.raw_os_error() == Some(libc::ESRCH) {
        return Ok(None);
    }
    // proc_pidinfo says nothing for a pid no process holds on some systems: ask kill(0).
    // SAFETY: signal 0 only checks that the process is there.
    if unsafe { libc::kill(pid as libc::pid_t, 0) } == -1 && io::Error::last_os_error().raw_os_error() == Some(libc::ESRCH) {
        return Ok(None);
    }
    Err(error)
}

#[cfg(target_os = "linux")]
pub fn stamp(pid: u32) -> io::Result<Option<String>> {
    let stat = match fs::read_to_string(format!("/proc/{pid}/stat")) {
        Ok(stat) => stat,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    // The command may hold spaces and parentheses: fields count from the last ')'.
    let rest = stat.rsplit_once(')').map(|(_, rest)| rest).ok_or_else(|| io::Error::other("stat"))?;
    let start = rest.split_whitespace().nth(19).ok_or_else(|| io::Error::other("stat"))?;
    let boot = fs::read_to_string("/proc/sys/kernel/random/boot_id")?;
    Ok(Some(format!("{}:{start}", boot.trim())))
}

#[cfg(windows)]
pub fn stamp(pid: u32) -> io::Result<Option<String>> {
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_INVALID_PARAMETER, FILETIME, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    // SAFETY: opens the process for query only.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        // SAFETY: reads the thread's last error.
        return if unsafe { GetLastError() } == ERROR_INVALID_PARAMETER {
            Ok(None)
        } else {
            Err(io::Error::last_os_error())
        };
    }
    let handle = crate::link_win::Owned(handle);
    let mut code = 0u32;
    // SAFETY: reads the exit code of a process we hold a handle to.
    if unsafe { GetExitCodeProcess(handle.0, &mut code) } != 0 && code != STILL_ACTIVE as u32 {
        return Ok(None);
    }
    let zero = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
    // SAFETY: reads the process's times.
    if unsafe { GetProcessTimes(handle.0, &mut created, &mut exited, &mut kernel, &mut user) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Some(format!("{}", (created.dwHighDateTime as u64) << 32 | created.dwLowDateTime as u64)))
}

#[cfg(test)]
mod tests {
    use super::*;

    // A pid taken again by another process must read as dead, never as the holder.
    #[test]
    fn a_holder_is_told_by_its_stamp() {
        let dir = tempfile::tempdir().unwrap();
        let hold = dir.path().join("hold");
        ensure_dir(&hold).unwrap();
        let me = std::process::id();
        let mut meta = Meta {
            schema: 1,
            id: "abc-1".into(),
            proto: [1, 1],
            build: "test".into(),
            pid: me,
            stamp: stamp(me).unwrap().unwrap(),
            state: State::Running,
            child: None,
            endpoint: "x".into(),
            token: "00".into(),
            kind: Kind::Pty,
            intent: Intent::End,
            tied: false,
            bin: String::new(),
            tab: Value::Null,
        };
        write(&hold, &meta).unwrap();
        assert_eq!(list(&hold), vec![meta.clone()]);
        assert_eq!(life(&meta), Life::Alive);
        meta.stamp.push('9');
        assert_eq!(life(&meta), Life::Dead);
        meta.pid = 0x7fff_fff0;
        assert_eq!(life(&meta), Life::Dead);
        // Windows' own System process, which tells a user nothing of itself.
        #[cfg(windows)]
        {
            meta.pid = 4;
            assert_eq!(life(&meta), Life::Dead);
        }
        remove(&hold, "abc-1");
        assert!(list(&hold).is_empty());
    }
}
