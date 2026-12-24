//! What the Garage's Disk tab asks of the disk itself (`core/disk.rs` decides what and when): a
//! folder's real size, a volume's free space, and a folder taken away for good. No link is ever
//! followed: one counts as itself, and one is removed as itself.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

/// What tells a file or folder from every other on this computer, whatever its path is written as:
/// its volume and its number there.
pub type Id = (u64, u64);

/// `path`'s own, a link's being the link's; `None` when it isn't there or can't be read.
#[cfg(unix)]
pub fn id_of(path: &Path) -> Option<Id> {
    use std::os::unix::fs::MetadataExt;
    let meta = fs::symlink_metadata(path).ok()?;
    Some((meta.dev(), meta.ino()))
}

#[cfg(windows)]
pub fn id_of(path: &Path) -> Option<Id> {
    win::Entry::open(path)?.id()
}

/// What tells the folder at `path` from one put in its place, over hours too: a volume may give a
/// new folder the number of one that is gone, so when it was made counts as well. One word.
pub fn mark_of(path: &Path) -> Option<String> {
    let (volume, number) = id_of(path)?;
    let made = fs::symlink_metadata(path).ok()?.created().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok());
    Some(format!("{volume:x}-{number:x}-{:x}", made.map_or(0, |since| since.as_nanos())))
}

/// `path` is a folder itself, not a link (nor, on Windows, a junction) to one.
pub fn real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir())
}

/// A volume's space, in bytes: what is free for the user, and all of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct Volume {
    pub free: u64,
    pub total: u64,
}

#[cfg(unix)]
#[allow(clippy::unnecessary_cast)]
pub fn volume(path: &Path) -> Option<Volume> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(path.as_os_str().as_bytes()).ok()?;
    // SAFETY: plain integers; all zeros is a valid value.
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: a C string and a structure that both live across the call.
    if unsafe { libc::statvfs(path.as_ptr(), &mut stat) } != 0 {
        return None;
    }
    let block = stat.f_frsize as u64;
    Some(Volume { free: stat.f_bavail as u64 * block, total: stat.f_blocks as u64 * block })
}

#[cfg(windows)]
pub fn volume(path: &Path) -> Option<Volume> {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let path = win::wide(path);
    let (mut free, mut total) = (0, 0);
    // SAFETY: a string that ends in 0 and two integers, all living across the call.
    let read = unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut free, &mut total, std::ptr::null_mut()) };
    (read != 0).then_some(Volume { free, total })
}

/// What a walk through a folder found.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Walked {
    /// The blocks its files and folders take, a file with several names counted once.
    pub bytes: u64,
    /// Of those, the files last written at `since` or later.
    pub recent: u64,
    pub files: u64,
    /// The newest change in it (ms).
    pub newest: u64,
    /// A Git repository (a bare one and a worktree too) is in it, or it is one: it may hold commits
    /// that are nowhere else.
    pub repo: bool,
    /// Another volume is mounted in it.
    pub mount: bool,
    /// Something in it couldn't be read.
    pub unread: bool,
}

/// Walks through `dir`, a folder; `since` (ms) for `Walked::recent`.
pub fn walk(dir: &Path, since: u64) -> Walked {
    let mut found = Walked { mount: mounted_in(dir), ..Walked::default() };
    let Some(top) = id_of(dir) else {
        return Walked { unread: true, ..found };
    };
    let mut twice = std::collections::HashSet::new();
    let mut count = |path: &Path, meta: &fs::Metadata, found: &mut Walked| {
        let (bytes, shared) = weight(path, meta);
        if shared.is_some_and(|id| !twice.insert(id)) {
            return;
        }
        let changed = meta.modified().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok()).map_or(0, |since| since.as_millis() as u64);
        found.bytes += bytes;
        found.newest = found.newest.max(changed);
        if changed >= since {
            found.recent += bytes;
        }
    };
    if let Ok(meta) = fs::symlink_metadata(dir) {
        count(dir, &meta, &mut found);
    }

    let mut left = vec![dir.to_path_buf()];
    while let Some(at) = left.pop() {
        let Ok(entries) = fs::read_dir(&at) else {
            found.unread = true;
            continue;
        };
        // A repository without a work tree has no `.git`: these three make one.
        let mut bare = [("HEAD", false), ("objects", false), ("refs", false)];
        for entry in entries {
            let Some((entry, meta)) = entry.ok().and_then(|entry| entry.metadata().ok().map(|meta| (entry, meta))) else {
                found.unread = true;
                continue;
            };
            let name = entry.file_name();
            found.repo |= name.eq_ignore_ascii_case(".git");
            for (part, there) in &mut bare {
                *there |= name.eq_ignore_ascii_case(*part);
            }
            let path = entry.path();
            count(&path, &meta, &mut found);
            if !meta.is_dir() {
                found.files += 1;
            } else if volume_of(&path, &meta) == Some(top.0) {
                left.push(path);
            } else {
                found.mount = true;
            }
        }
        found.repo |= bare.iter().all(|(_, there)| *there);
    }
    found
}

/// Something is mounted on `dir` or in it. On Linux a folder of the same volume can be (a bind mount),
/// which `Id` doesn't tell from one of its own; mounts that can't be read count as one.
#[cfg(target_os = "linux")]
fn mounted_in(dir: &Path) -> bool {
    match (fs::read("/proc/self/mountinfo"), fs::canonicalize(dir)) {
        (Ok(table), Ok(real)) => mounts_in(&table, &real),
        _ => true,
    }
}

/// Elsewhere every mount is a volume of its own, seen in the walk.
#[cfg(not(target_os = "linux"))]
fn mounted_in(_dir: &Path) -> bool {
    false
}

/// `table` (`/proc/self/mountinfo`) has a mount point at `dir` or in it; so it is said of a table
/// that is empty or has a line that doesn't name one.
#[cfg(any(target_os = "linux", all(test, unix)))]
pub fn mounts_in(table: &[u8], dir: &Path) -> bool {
    use std::os::unix::ffi::OsStrExt;
    let mut lines = table.split(|byte| *byte == b'\n').filter(|line| !line.is_empty()).peekable();
    lines.peek().is_none()
        || lines.any(|line| {
            let Some(written) = line.split(|byte| *byte == b' ').nth(4) else {
                return true;
            };
            // A space, a tab, a newline and a backslash are written as `\` and three octal digits.
            let (mut point, mut at) = (Vec::with_capacity(written.len()), 0);
            while at < written.len() {
                let code = written.get(at + 1..at + 4).filter(|_| written[at] == b'\\').and_then(|code| std::str::from_utf8(code).ok());
                let byte = code.and_then(|code| u8::from_str_radix(code, 8).ok());
                point.push(byte.unwrap_or(written[at]));
                at += if byte.is_some() { 4 } else { 1 };
            }
            Path::new(std::ffi::OsStr::from_bytes(&point)).starts_with(dir)
        })
}

/// The volume a folder is on, as `Id` tells it.
#[cfg(unix)]
fn volume_of(_path: &Path, meta: &fs::Metadata) -> Option<u64> {
    Some(std::os::unix::fs::MetadataExt::dev(meta))
}

/// On Windows a volume mounted in a folder is a reparse point, which `is_dir` turns down as it does
/// a link: whatever is a folder is on its parent's.
#[cfg(windows)]
fn volume_of(path: &Path, _meta: &fs::Metadata) -> Option<u64> {
    id_of(path).map(|id| id.0)
}

/// The space `path` takes and, when it has other names too, what tells it under them.
#[cfg(unix)]
fn weight(_path: &Path, meta: &fs::Metadata) -> (u64, Option<Id>) {
    use std::os::unix::fs::MetadataExt;
    (meta.blocks() * 512, (!meta.is_dir() && meta.nlink() > 1).then(|| (meta.dev(), meta.ino())))
}

#[cfg(windows)]
fn weight(path: &Path, meta: &fs::Metadata) -> (u64, Option<Id>) {
    if !meta.is_file() {
        return (0, None);
    }
    match win::Entry::open(path).and_then(|entry| Some((entry.size()?, entry))) {
        Some(((bytes, names), entry)) => (bytes, (names > 1).then(|| entry.id()).flatten()),
        None => (meta.len(), None),
    }
}

/* ---------- taking a folder away ---------- */

/// A folder on its way out is named so, beside where it was: Pitwall's process and a random word
/// follow its own name.
const AWAY: &str = ".pitwall-clean-";
/// Written into it first, so that Git never offers what an interrupted removal leaves.
const IGNORE: &str = "# Pitwall was removing this folder.\n*\n";
/// What tells the folder for what it is goes last, so that one half gone is still known.
const LAST: &[&str] = &[".gitignore", "CACHEDIR.TAG", ".rustc_info.json"];

/// What a removal came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Removed {
    Whole,
    /// Some of it couldn't be removed and stands where it was.
    Partly,
    /// Nothing was removed: the system said no.
    Failed,
    /// Nothing was removed: another folder stood there by then.
    Changed,
}

/// Removes the folder `name` in `parent` for good, only while it is still the one `id` tells. It is
/// first renamed beside itself, to a name nothing else has, and looked at once more under it: a
/// folder (or a link) put in its place meanwhile is never what goes. An interrupted removal leaves
/// that name behind, for `recover`.
pub fn remove(parent: &Path, name: &str, id: Id) -> Removed {
    let from = parent.join(name);
    let word = crate::start::new_uuid();
    let away = match away_of(name) {
        Some(_) => from.clone(),
        None => parent.join(format!("{AWAY}{name}-{}-{}", std::process::id(), &word[..8])),
    };
    if away != from && fs::rename(&from, &away).is_err() {
        return Removed::Failed;
    }
    if !real_dir(&away) || id_of(&away) != Some(id) || mounted_in(&away) {
        put_back(&away, &from);
        return Removed::Changed;
    }

    // A file of its own, never written through one that stands there: that may be a link, or have
    // other names (a package manager's store).
    let ignore = away.join(".gitignore");
    let _ = remove_entry(&ignore);
    let written = fs::OpenOptions::new().write(true).create_new(true).open(&ignore).and_then(|mut file| io::Write::write_all(&mut file, IGNORE.as_bytes()));
    match written {
        Ok(()) => {}
        // A full disk is what a clean-up is for: it goes on without the file.
        Err(error) if matches!(error.kind(), io::ErrorKind::StorageFull | io::ErrorKind::QuotaExceeded) => {
            let _ = remove_entry(&ignore);
        }
        // Not even that can be written there: nothing in it can be removed.
        Err(_) => {
            put_back(&away, &from);
            return Removed::Failed;
        }
    }
    let entries = |dir: &Path| -> Vec<PathBuf> { fs::read_dir(dir).into_iter().flatten().flatten().map(|entry| entry.path()).collect() };
    let mut removed = false;
    for path in entries(&away) {
        if path.file_name().is_some_and(|name| LAST.iter().any(|last| name == *last)) {
            continue;
        }
        removed |= remove_entry(&path).is_ok();
    }
    let rest = entries(&away).into_iter().any(|path| path.file_name().is_none_or(|name| LAST.iter().all(|last| name != *last)));
    if !rest && fs::remove_dir_all(&away).is_ok() {
        return Removed::Whole;
    }
    put_back(&away, &from);
    if removed {
        Removed::Partly
    } else {
        Removed::Failed
    }
}

/// One entry of a folder on its way out: a link as itself, never what it leads to.
fn remove_entry(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if meta.is_dir() {
        return fs::remove_dir_all(path);
    }
    // A link to a folder (or a junction) goes as a folder on Windows.
    fs::remove_file(path).or_else(|error| if cfg!(windows) && meta.is_symlink() { fs::remove_dir(path) } else { Err(error) })
}

/// Gives a folder its own name back, unless something stands there by now.
fn put_back(away: &Path, name: &Path) -> bool {
    if away == name || fs::symlink_metadata(name).is_ok() || fs::rename(away, name).is_err() {
        return false;
    }
    let ours = name.join(".gitignore");
    if crate::files::read_regular(&ours, 1024).is_some_and(|text| text == IGNORE.as_bytes()) {
        let _ = fs::remove_file(ours);
    }
    true
}

/// The folder's own name and the process that was removing it, when `name` is one `remove` gave.
pub fn away_of(name: &str) -> Option<(&str, u32)> {
    let mut parts = name.strip_prefix(AWAY)?.rsplitn(3, '-');
    let word = parts.next()?;
    let pid = parts.next()?.parse().ok()?;
    let own = parts.next()?;
    (word.len() == 8 && word.bytes().all(|byte| byte.is_ascii_hexdigit()) && !own.is_empty()).then_some((own, pid))
}

/// What an interrupted removal left in `parent` as `name` gets its own name back, to be looked at
/// as any other folder; false while its process still runs, or something new stands there.
pub fn recover(parent: &Path, name: &str) -> bool {
    let Some((own, pid)) = away_of(name) else {
        return false;
    };
    (pid == std::process::id() || !crate::process::process_alive(pid)) && real_dir(&parent.join(name)) && put_back(&parent.join(name), &parent.join(own))
}

#[cfg(windows)]
mod win {
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::OpenOptionsExt;
    use std::os::windows::io::AsRawHandle;
    use std::path::Path;

    use windows_sys::Win32::Storage::FileSystem::{
        FileStandardInfo, GetFileInformationByHandle, GetFileInformationByHandleEx, BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_REPARSE_POINT, FILE_STANDARD_INFO,
    };

    pub fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain([0]).collect()
    }

    /// A file or folder opened for what the system says of it, nothing of it read; a link itself.
    pub struct Entry(std::fs::File);

    impl Entry {
        pub fn open(path: &Path) -> Option<Self> {
            std::fs::OpenOptions::new().access_mode(0).custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).open(path).ok().map(Self)
        }

        pub fn id(&self) -> Option<super::Id> {
            // SAFETY: plain integers; all zeros is a valid value.
            let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
            // SAFETY: an open handle and a structure that both live across the call.
            let read = unsafe { GetFileInformationByHandle(self.0.as_raw_handle(), &mut info) };
            (read != 0).then_some((u64::from(info.dwVolumeSerialNumber), u64::from(info.nFileIndexHigh) << 32 | u64::from(info.nFileIndexLow)))
        }

        /// The space it takes on the disk, and how many names it has.
        pub fn size(&self) -> Option<(u64, u32)> {
            // SAFETY: plain integers; all zeros is a valid value.
            let mut info: FILE_STANDARD_INFO = unsafe { std::mem::zeroed() };
            let length = std::mem::size_of::<FILE_STANDARD_INFO>() as u32;
            // SAFETY: an open handle, and the structure the class names with its own length.
            let read = unsafe { GetFileInformationByHandleEx(self.0.as_raw_handle(), FileStandardInfo, (&mut info as *mut FILE_STANDARD_INFO).cast(), length) };
            (read != 0).then_some((u64::try_from(info.AllocationSize).unwrap_or(0), info.NumberOfLinks))
        }
    }
}
