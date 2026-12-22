//! What the Files window writes (`src/window/files/`, `src/lib/fileEdit.ts`), each on the user's
//! word in the window and nowhere but inside a listed project's folder: a file saved from its
//! editor, and what the tree's menu makes, renames, copies or sends to the Trash.
//!
//! A path is resolved as a read resolves it (`explorer::inside`: every link and `..` followed,
//! never outside the project's folder or into `.git`); an entry the menu renames or sends away is
//! its folder resolved so and its own name kept, so that a link is renamed or trashed itself and
//! never what it leads to (`entry_at`). A save writes only a regular UTF-8 file the window could
//! show as text, at most `TEXT_BYTES`, and only while the file still holds what the window read
//! (`version_of`), unless the user said to write over it. Its bytes go into a file of their own
//! beside it first and that one takes its place (`write_file`), so a save cut short leaves the
//! file as it was. Nothing of a file is kept here or logged.

use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use sha2::{Digest, Sha256};

use super::explorer::{inside, BOM, SNIFF_BYTES, TEXT_BYTES};
use super::*;

/// A file's version as the window holds it: the head of what its bytes hash to.
pub fn version_of(bytes: &[u8]) -> String {
    Sha256::digest(bytes)[..8].iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A file's size and last change, which the window asks for again to see it changed on disk.
pub fn stamp_of(meta: &fs::Metadata) -> String {
    let time = meta.modified().ok().and_then(|time| time.duration_since(UNIX_EPOCH).ok()).map_or(0, |since| since.as_nanos());
    format!("{}-{time}", meta.len())
}

/// Why a write didn't happen, as the window says it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Refusal {
    /// Not inside the project's folder, in `.git`, or gone.
    Outside,
    /// A name that can't be one: empty, `.` or `..`, `.git`, with a separator or a control
    /// character.
    Name,
    /// Something is there by that name.
    Exists,
    /// Not a file the window shows as text: a folder, binary, not UTF-8.
    NotText,
    /// Larger than the window reads.
    TooLarge,
    /// The file or its folder can't be written.
    ReadOnly,
    /// The system said no.
    Failed,
}

/// What a save came to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SaveResult {
    /// Written: the file's new version and stamp.
    Saved { version: String, stamp: String },
    /// The file isn't what the window read any more (changed or gone): nothing was written.
    Changed,
    Refused { reason: Refusal },
}

impl Core {
    /// Each file's stamp (`stamp_of`), in the order asked; none for one that isn't a regular file
    /// inside the project's folder any more.
    pub fn explorer_stamps(&self, project: &str, files: &[String]) -> Vec<Option<String>> {
        let Some(root) = self.explorer_root(project) else {
            return vec![None; files.len()];
        };
        files
            .iter()
            .map(|file| {
                let meta = fs::metadata(inside(&root, file)?).ok()?;
                meta.is_file().then(|| stamp_of(&meta))
            })
            .collect()
    }

    /// `text` saved as the file `file` of the project, after UTF-8's mark when `bom`. Only while
    /// the file still holds the version `base` the window read; `force` writes over whatever is
    /// there, and makes the file again where it was when it is gone.
    pub fn explorer_save(&self, project: &str, file: &str, text: &str, bom: bool, base: Option<&str>, force: bool) -> SaveResult {
        let refused = |reason| SaveResult::Refused { reason };
        // One save at a time, from the check of its version to the write: two of the same file
        // (by two names of it) never both pass the same check.
        let _one = SAVES.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(root) = self.explorer_root(project) else {
            return refused(Refusal::Outside);
        };
        let mut bytes = Vec::with_capacity(text.len() + BOM.len());
        if bom {
            bytes.extend_from_slice(BOM);
        }
        bytes.extend_from_slice(text.as_bytes());
        if bytes.len() as u64 > TEXT_BYTES {
            return refused(Refusal::TooLarge);
        }

        let Some(path) = inside(&root, file) else {
            // Gone, or a link that leads out now: only a forced save makes it again, and only
            // where nothing stands by that name.
            if !force {
                return SaveResult::Changed;
            }
            let Some(path) = entry_at(&root, file) else {
                return refused(Refusal::Outside);
            };
            if fs::symlink_metadata(&path).is_ok() {
                return refused(Refusal::Outside);
            }
            return match create_file(&path, &bytes) {
                Ok(meta) => SaveResult::Saved { version: version_of(&bytes), stamp: stamp_of(&meta) },
                Err(reason) => refused(reason),
            };
        };

        let Ok(meta) = fs::metadata(&path) else {
            return SaveResult::Changed;
        };
        if !meta.is_file() {
            return refused(Refusal::NotText);
        }
        if meta.len() > TEXT_BYTES {
            return refused(Refusal::TooLarge);
        }
        if meta.permissions().readonly() {
            return refused(Refusal::ReadOnly);
        }
        let Some(current) = crate::files::read_regular(&path, TEXT_BYTES) else {
            return refused(Refusal::NotText);
        };
        if !is_text(&current) {
            return refused(Refusal::NotText);
        }
        let read = version_of(&current);
        if !force && base != Some(read.as_str()) {
            return SaveResult::Changed;
        }
        // Read again right before the file is replaced: written meanwhile by another program (an
        // editor, an agent), it stays as that program left it. No file system swaps a file only
        // if it is still what was read, so a write that lands between this read and the rename
        // (a moment, not the user's whole edit) is the one that can still be lost.
        let unchanged = || force || crate::files::read_regular(&path, TEXT_BYTES).is_some_and(|now| version_of(&now) == read);
        match write_file(&path, &bytes, &meta, &unchanged) {
            Ok(meta) => SaveResult::Saved { version: version_of(&bytes), stamp: stamp_of(&meta) },
            Err(Unwritten::Changed) => SaveResult::Changed,
            Err(Unwritten::Refused(reason)) => refused(reason),
        }
    }

    /// A new empty file, or a folder, named `name` in the folder `dir` of the project (`""` its
    /// root): its path in the project.
    pub fn explorer_create(&self, project: &str, dir: &str, name: &str, folder: bool) -> Result<String, Refusal> {
        let root = self.explorer_root(project).ok_or(Refusal::Outside)?;
        if !valid_name(name) {
            return Err(Refusal::Name);
        }
        let parent = inside(&root, dir).filter(|parent| parent.is_dir()).ok_or(Refusal::Outside)?;
        let path = parent.join(name);
        if fs::symlink_metadata(&path).is_ok() {
            return Err(Refusal::Exists);
        }
        if folder {
            fs::create_dir(&path).map_err(|error| refusal_of(&error))?;
        } else {
            create_file(&path, b"")?;
        }
        Ok(joined(dir, name))
    }

    /// The file or folder `file` of the project named `name` in the same folder: its new path.
    pub fn explorer_rename(&self, project: &str, file: &str, name: &str) -> Result<String, Refusal> {
        let root = self.explorer_root(project).ok_or(Refusal::Outside)?;
        if !valid_name(name) {
            return Err(Refusal::Name);
        }
        let from = entry_at(&root, file).ok_or(Refusal::Outside)?;
        fs::symlink_metadata(&from).map_err(|_| Refusal::Outside)?;
        let to = from.with_file_name(name);
        // The same entry by another case of its name, on a file system that doesn't tell them
        // apart, is no other entry.
        if fs::symlink_metadata(&to).is_ok() && !same_entry(&from, &to) {
            return Err(Refusal::Exists);
        }
        fs::rename(&from, &to).map_err(|error| refusal_of(&error))?;
        Ok(joined(parent_of(file), name))
    }

    /// A copy of the file `file` beside it, named as VS Code names one ("name copy.ext", "name
    /// copy 2.ext"): its path in the project. A file only; a link is copied as what it holds.
    pub fn explorer_duplicate(&self, project: &str, file: &str) -> Result<String, Refusal> {
        let root = self.explorer_root(project).ok_or(Refusal::Outside)?;
        let from = inside(&root, file).ok_or(Refusal::Outside)?;
        if !fs::metadata(&from).is_ok_and(|meta| meta.is_file()) {
            return Err(Refusal::NotText);
        }
        let entry = entry_at(&root, file).ok_or(Refusal::Outside)?;
        let folder = entry.parent().ok_or(Refusal::Outside)?;
        let name = entry.file_name().and_then(|name| name.to_str()).ok_or(Refusal::Name)?;
        let (stem, extension) = match name.rfind('.') {
            Some(dot) if dot > 0 => (&name[..dot], &name[dot..]),
            _ => (name, ""),
        };
        for n in 1..1000 {
            let copy = if n == 1 { format!("{stem} copy{extension}") } else { format!("{stem} copy {n}{extension}") };
            let to = folder.join(&copy);
            if fs::symlink_metadata(&to).is_ok() {
                continue;
            }
            // Made empty first, so a copy never lands on what appeared there meanwhile.
            create_file(&to, b"")?;
            if let Err(error) = fs::copy(&from, &to) {
                let _ = fs::remove_file(&to);
                return Err(refusal_of(&error));
            }
            return Ok(joined(parent_of(file), &copy));
        }
        Err(Refusal::Exists)
    }

    /// The file or folder `file` of the project sent to the Trash (the Recycle Bin), never
    /// deleted outright.
    pub fn explorer_trash(&self, project: &str, file: &str) -> Result<(), Refusal> {
        let root = self.explorer_root(project).ok_or(Refusal::Outside)?;
        let path = entry_at(&root, file).ok_or(Refusal::Outside)?;
        fs::symlink_metadata(&path).map_err(|_| Refusal::Outside)?;
        to_trash(&path)
    }
}

/// A name a file or folder may be given here: one part of a path, no `.git`, nothing the system
/// would read otherwise.
pub fn valid_name(name: &str) -> bool {
    let reserved = if cfg!(windows) { "<>:\"|?*" } else { "" };
    !name.is_empty()
        && name.len() <= 255
        && name != "."
        && name != ".."
        && !name.eq_ignore_ascii_case(".git")
        && !name.chars().any(|c| c == '/' || c == '\\' || c.is_control() || reserved.contains(c))
        && !(cfg!(windows) && (name.ends_with('.') || name.ends_with(' ')))
}

/// An entry of the project: its folder resolved as a read resolves one, its own name kept as it
/// is, so that a link is the link itself. None for the project's folder itself, a name that
/// can't be one, or a folder outside or in `.git`.
fn entry_at(root: &Path, relative: &str) -> Option<PathBuf> {
    let relative = relative.trim_start_matches(['/', '\\']);
    let (parent, name) = match relative.rfind(['/', '\\']) {
        Some(at) => (&relative[..at], &relative[at + 1..]),
        None => ("", relative),
    };
    if !valid_name(name) {
        return None;
    }
    let folder = inside(root, parent)?;
    folder.is_dir().then(|| folder.join(name))
}

/// The folder part of a path in the project (`""` for one at its root).
fn parent_of(file: &str) -> &str {
    let file = file.trim_end_matches('/');
    file.rfind('/').map_or("", |at| &file[..at])
}

fn joined(dir: &str, name: &str) -> String {
    let dir = dir.trim_matches('/');
    if dir.is_empty() {
        name.to_string()
    } else {
        format!("{dir}/{name}")
    }
}

/// Text the window could have shown and saved: no NUL in its head, valid UTF-8 after its mark.
fn is_text(bytes: &[u8]) -> bool {
    !bytes[..bytes.len().min(SNIFF_BYTES)].contains(&0) && std::str::from_utf8(bytes.strip_prefix(BOM).unwrap_or(bytes)).is_ok()
}

fn refusal_of(error: &std::io::Error) -> Refusal {
    match error.kind() {
        ErrorKind::AlreadyExists => Refusal::Exists,
        ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem => Refusal::ReadOnly,
        ErrorKind::NotFound => Refusal::Outside,
        _ => Refusal::Failed,
    }
}

/// A new file holding `bytes`, made only where nothing stands.
fn create_file(path: &Path, bytes: &[u8]) -> Result<fs::Metadata, Refusal> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path).map_err(|error| refusal_of(&error))?;
    file.write_all(bytes).and_then(|()| file.sync_all()).map_err(|error| refusal_of(&error))?;
    file.metadata().map_err(|error| refusal_of(&error))
}

/// One save at a time (`explorer_save`).
static SAVES: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Why a save wrote nothing.
enum Unwritten {
    /// The file changed after its version was checked.
    Changed,
    Refused(Refusal),
}

/// `bytes` as the file at `path` (`meta`: its own), while `unchanged` says the file is still what
/// was checked: into a file of their own beside it, which then takes its place with its
/// permissions, so the file is never left half written. A file with other names (hard links),
/// or in a folder that takes no new file, is written where it is. Anything else that goes wrong
/// (a full disk) leaves the file as it was.
fn write_file(path: &Path, bytes: &[u8], meta: &fs::Metadata, unchanged: &dyn Fn() -> bool) -> Result<fs::Metadata, Unwritten> {
    #[cfg(unix)]
    let linked = std::os::unix::fs::MetadataExt::nlink(meta) > 1;
    #[cfg(not(unix))]
    let linked = false;
    if !linked {
        match write_beside(path, bytes, meta) {
            Ok(temp) => {
                let put = if unchanged() { fs::rename(&temp, path).map_err(|error| Unwritten::Refused(refusal_of(&error))) } else { Err(Unwritten::Changed) };
                if let Err(why) = put {
                    let _ = fs::remove_file(&temp);
                    return Err(why);
                }
                return fs::metadata(path).map_err(|error| Unwritten::Refused(refusal_of(&error)));
            }
            Err(Beside::NoRoom) => {}
            Err(Beside::Failed(reason)) => return Err(Unwritten::Refused(reason)),
        }
    }
    if !unchanged() {
        return Err(Unwritten::Changed);
    }
    let mut file = OpenOptions::new().write(true).truncate(true).open(path).map_err(|error| Unwritten::Refused(refusal_of(&error)))?;
    file.write_all(bytes).and_then(|()| file.sync_all()).map_err(|_| Unwritten::Refused(Refusal::Failed))?;
    file.metadata().map_err(|error| Unwritten::Refused(refusal_of(&error)))
}

/// Why no file was written beside it.
enum Beside {
    /// Its folder takes no new file: the file may still be written where it is.
    NoRoom,
    /// Writing failed (a full disk): nothing is.
    Failed(Refusal),
}

/// `bytes` written in full into a new file beside `path`, with its permissions: that file's path.
fn write_beside(path: &Path, bytes: &[u8], meta: &fs::Metadata) -> Result<PathBuf, Beside> {
    let Some(folder) = path.parent() else {
        return Err(Beside::NoRoom);
    };
    // A short name of its own, never the file's: a file whose name is as long as names go must
    // still have one beside it.
    let nanos = std::time::SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.subsec_nanos());
    let temp = folder.join(format!(".pitwall-{}-{nanos}.tmp", std::process::id()));
    let mut file = match OpenOptions::new().write(true).create_new(true).open(&temp) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::PermissionDenied => return Err(Beside::NoRoom),
        Err(error) => return Err(Beside::Failed(refusal_of(&error))),
    };
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    drop(file);
    match written.and_then(|()| fs::set_permissions(&temp, meta.permissions())) {
        Ok(()) => Ok(temp),
        Err(error) => {
            let _ = fs::remove_file(&temp);
            Err(Beside::Failed(refusal_of(&error)))
        }
    }
}

/// Whether two paths are one entry (a name and another case of it).
fn same_entry(a: &Path, b: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        match (fs::symlink_metadata(a), fs::symlink_metadata(b)) {
            (Ok(a), Ok(b)) => a.dev() == b.dev() && a.ino() == b.ino(),
            _ => false,
        }
    }
    #[cfg(not(unix))]
    {
        a.to_string_lossy().to_lowercase() == b.to_string_lossy().to_lowercase()
    }
}

/// The entry at `path` into the system's Trash: on macOS through `NSFileManager`, as Finder
/// puts one there (and gives it back); elsewhere the Recycle Bin or the desktop's trash.
#[cfg(target_os = "macos")]
fn to_trash(path: &Path) -> Result<(), Refusal> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};

    let path = path.to_str().ok_or(Refusal::Name)?;
    let url = NSURL::fileURLWithPath(&NSString::from_str(path));
    let manager = NSFileManager::defaultManager();
    manager.trashItemAtURL_resultingItemURL_error(&url, None).map_err(|_| Refusal::Failed)
}

#[cfg(windows)]
fn to_trash(path: &Path) -> Result<(), Refusal> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{
        SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE, SHFILEOPSTRUCTW,
    };

    // The shell takes a plain path, never the `\\?\` form a canonical one has; its list ends
    // with two NULs.
    let plain = path.as_os_str().to_string_lossy();
    let plain = match plain.strip_prefix(r"\\?\UNC\") {
        Some(rest) => format!(r"\\{rest}"),
        None => plain.strip_prefix(r"\\?\").unwrap_or(&plain).to_string(),
    };
    let mut from: Vec<u16> = std::ffi::OsStr::new(&plain).encode_wide().collect();
    from.extend([0, 0]);
    let mut operation = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: from.as_ptr(),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT) as u16,
        ..Default::default()
    };
    // SAFETY: `operation` names one list, ended by two NULs, that lives through the call.
    let result = unsafe { SHFileOperationW(&mut operation) };
    if result == 0 && operation.fAnyOperationsAborted == 0 {
        Ok(())
    } else {
        Err(Refusal::Failed)
    }
}

#[cfg(target_os = "linux")]
fn to_trash(path: &Path) -> Result<(), Refusal> {
    trash::delete(path).map_err(|_| Refusal::Failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A listed project in a folder of its own, and a core that lists it.
    fn project() -> (tempfile::TempDir, Arc<Core>, String) {
        let dir = tempfile::tempdir().unwrap();
        let root = fs::canonicalize(dir.path()).unwrap().join("app");
        fs::create_dir_all(root.join("src")).unwrap();
        let core = Core::new(
            CoreConfig {
                registry_dir: dir.path().join("registry"),
                claude_dir: dir.path().join("claude"),
                codex_home: dir.path().join("codex"),
                antigravity_home: dir.path().join("antigravity"),
                settings_file: dir.path().join("settings.json"),
                claude_settings: dir.path().join("claude-settings.json"),
                legacy_registries: Vec::new(),
                title: "Pitwall".into(),
            },
            Arc::new(|_| {}),
        );
        let root = root.to_string_lossy().into_owned();
        core.add_project(&root).unwrap();
        (dir, core, root)
    }

    fn read_version(core: &Core, project: &str, file: &str) -> String {
        match core.explorer_read(project, file) {
            Some(FileView::Text { version, .. }) => version,
            other => panic!("not text: {other:?}"),
        }
    }

    #[test]
    fn a_file_written_after_its_check_is_never_written_over() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("a.txt");
        fs::write(&path, "theirs\n").unwrap();
        let meta = fs::metadata(&path).unwrap();

        // Another program wrote it between the check and the write: nothing is written, and no
        // file is left beside it.
        assert!(matches!(write_file(&path, b"mine\n", &meta, &|| false), Err(Unwritten::Changed)));
        assert_eq!(fs::read_to_string(&path).unwrap(), "theirs\n");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);

        assert!(write_file(&path, b"mine\n", &meta, &|| true).is_ok());
        assert_eq!(fs::read_to_string(&path).unwrap(), "mine\n");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn a_save_writes_only_over_the_version_read() {
        let (_dir, core, root) = project();
        fs::write(Path::new(&root).join("src/a.txt"), "one\n").unwrap();
        let read = read_version(&core, &root, "src/a.txt");

        // Something else writes the file after the window read it: the save leaves it be.
        fs::write(Path::new(&root).join("src/a.txt"), "agent\n").unwrap();
        assert_eq!(core.explorer_save(&root, "src/a.txt", "mine\n", false, Some(&read), false), SaveResult::Changed);
        assert_eq!(fs::read_to_string(Path::new(&root).join("src/a.txt")).unwrap(), "agent\n");

        // Over the version there now, or by the user's word, it writes.
        let now = read_version(&core, &root, "src/a.txt");
        assert!(matches!(core.explorer_save(&root, "src/a.txt", "mine\n", false, Some(&now), false), SaveResult::Saved { .. }));
        assert_eq!(fs::read_to_string(Path::new(&root).join("src/a.txt")).unwrap(), "mine\n");
        fs::write(Path::new(&root).join("src/a.txt"), "agent again\n").unwrap();
        assert!(matches!(core.explorer_save(&root, "src/a.txt", "forced\n", false, Some(&now), true), SaveResult::Saved { .. }));
        assert_eq!(fs::read_to_string(Path::new(&root).join("src/a.txt")).unwrap(), "forced\n");
        // Nothing of the write is left beside it.
        assert_eq!(fs::read_dir(Path::new(&root).join("src")).unwrap().count(), 1);
    }

    #[test]
    fn a_save_keeps_the_marks_and_endings_it_was_given() {
        let (_dir, core, root) = project();
        let path = Path::new(&root).join("win.txt");
        fs::write(&path, b"\xEF\xBB\xBFa\r\nb\r\n").unwrap();
        let (text, version, bom) = match core.explorer_read(&root, "win.txt") {
            Some(FileView::Text { text, version, bom, .. }) => (text, version, bom),
            other => panic!("{other:?}"),
        };
        assert!(bom);
        assert_eq!(text, "a\r\nb\r\n");
        let saved = core.explorer_save(&root, "win.txt", &text.replace('b', "c"), bom, Some(&version), false);
        let SaveResult::Saved { version: after, .. } = saved else { panic!("{saved:?}") };
        let bytes = fs::read(&path).unwrap();
        assert_eq!(bytes, b"\xEF\xBB\xBFa\r\nc\r\n");
        assert_eq!(after, version_of(&bytes));
    }

    #[cfg(unix)]
    #[test]
    fn a_save_keeps_the_files_permissions_and_its_other_names() {
        use std::os::unix::fs::PermissionsExt;
        let (_dir, core, root) = project();
        let path = Path::new(&root).join("run.sh");
        fs::write(&path, "echo 1\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o750)).unwrap();
        let version = read_version(&core, &root, "run.sh");
        assert!(matches!(core.explorer_save(&root, "run.sh", "echo 2\n", false, Some(&version), false), SaveResult::Saved { .. }));
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o750);

        // A hard link elsewhere in the project sees the save: the file was written where it is.
        fs::hard_link(&path, Path::new(&root).join("src/also.sh")).unwrap();
        let version = read_version(&core, &root, "run.sh");
        assert!(matches!(core.explorer_save(&root, "run.sh", "echo 3\n", false, Some(&version), false), SaveResult::Saved { .. }));
        assert_eq!(fs::read_to_string(Path::new(&root).join("src/also.sh")).unwrap(), "echo 3\n");
    }

    #[test]
    fn nothing_is_written_outside_the_project_or_into_git() {
        let (dir, core, root) = project();
        let outside = dir.path().join("outside.txt");
        fs::write(&outside, "theirs\n").unwrap();
        let version = version_of(b"theirs\n");
        fs::create_dir_all(Path::new(&root).join(".git")).unwrap();
        fs::write(Path::new(&root).join(".git/config"), "[core]\n").unwrap();

        for file in ["../outside.txt", "/etc/hosts", ".git/config", "src/../../outside.txt"] {
            let saved = core.explorer_save(&root, file, "x", false, Some(&version), true);
            assert!(matches!(saved, SaveResult::Refused { reason: Refusal::Outside }), "{file}: {saved:?}");
            assert_eq!(core.explorer_create(&root, file, "new.txt", false), Err(Refusal::Outside), "{file}");
            assert!(core.explorer_rename(&root, file, "renamed").is_err(), "{file}");
            assert!(core.explorer_trash(&root, file).is_err(), "{file}");
            assert!(core.explorer_duplicate(&root, file).is_err(), "{file}");
        }
        assert_eq!(fs::read_to_string(&outside).unwrap(), "theirs\n");
        assert_eq!(fs::read_to_string(Path::new(&root).join(".git/config")).unwrap(), "[core]\n");
        // A project that isn't listed is no project.
        let other = dir.path().join("other");
        fs::create_dir_all(&other).unwrap();
        assert_eq!(core.explorer_create(other.to_str().unwrap(), "", "a.txt", false), Err(Refusal::Outside));
        assert!(!other.join("a.txt").exists());
    }

    #[cfg(unix)]
    #[test]
    fn a_link_out_of_the_project_is_never_written_through() {
        let (dir, core, root) = project();
        let outside = dir.path().join("secret.txt");
        fs::write(&outside, "theirs\n").unwrap();
        std::os::unix::fs::symlink(&outside, Path::new(&root).join("link.txt")).unwrap();
        std::os::unix::fs::symlink(dir.path(), Path::new(&root).join("up")).unwrap();

        let version = version_of(b"theirs\n");
        let saved = core.explorer_save(&root, "link.txt", "mine", false, Some(&version), true);
        assert!(matches!(saved, SaveResult::Refused { reason: Refusal::Outside }), "{saved:?}");
        assert_eq!(core.explorer_create(&root, "up", "planted.txt", false), Err(Refusal::Outside));
        assert!(core.explorer_rename(&root, "up/secret.txt", "moved.txt").is_err());
        assert!(core.explorer_duplicate(&root, "link.txt").is_err());
        assert_eq!(fs::read_to_string(&outside).unwrap(), "theirs\n");
        assert!(!dir.path().join("planted.txt").exists());

        // The link itself is the project's: it is renamed, and what it leads to stays.
        assert_eq!(core.explorer_rename(&root, "link.txt", "link2.txt"), Ok("link2.txt".into()));
        assert!(fs::symlink_metadata(Path::new(&root).join("link2.txt")).unwrap().file_type().is_symlink());
        assert_eq!(fs::read_to_string(&outside).unwrap(), "theirs\n");
    }

    #[test]
    fn a_save_writes_text_alone() {
        let (_dir, core, root) = project();
        let path = Path::new(&root).join("blob.bin");
        fs::write(&path, b"\x00\x01binary").unwrap();
        let saved = core.explorer_save(&root, "blob.bin", "text", false, None, true);
        assert!(matches!(saved, SaveResult::Refused { reason: Refusal::NotText }), "{saved:?}");
        fs::write(Path::new(&root).join("latin.txt"), b"caf\xe9\n").unwrap();
        let saved = core.explorer_save(&root, "latin.txt", "cafe\n", false, None, true);
        assert!(matches!(saved, SaveResult::Refused { reason: Refusal::NotText }), "{saved:?}");
        assert_eq!(fs::read(Path::new(&root).join("latin.txt")).unwrap(), b"caf\xe9\n");
        let big = "x".repeat(TEXT_BYTES as usize + 1);
        let saved = core.explorer_save(&root, "src/new.txt", &big, false, None, true);
        assert!(matches!(saved, SaveResult::Refused { reason: Refusal::TooLarge }), "{saved:?}");
        assert!(core.explorer_save(&root, "src", "x", false, None, true) == SaveResult::Refused { reason: Refusal::NotText });
    }

    #[test]
    fn a_file_gone_is_made_again_only_by_the_users_word() {
        let (_dir, core, root) = project();
        let path = Path::new(&root).join("src/gone.txt");
        fs::write(&path, "a\n").unwrap();
        let version = read_version(&core, &root, "src/gone.txt");
        fs::remove_file(&path).unwrap();
        assert_eq!(core.explorer_save(&root, "src/gone.txt", "b\n", false, Some(&version), false), SaveResult::Changed);
        assert!(!path.exists());
        assert!(matches!(core.explorer_save(&root, "src/gone.txt", "b\n", false, Some(&version), true), SaveResult::Saved { .. }));
        assert_eq!(fs::read_to_string(&path).unwrap(), "b\n");
    }

    #[test]
    fn the_trees_menu_makes_renames_copies_and_trashes_inside_the_project() {
        let (_dir, core, root) = project();
        let root_path = Path::new(&root);
        assert_eq!(core.explorer_create(&root, "src", "a.ts", false), Ok("src/a.ts".into()));
        assert_eq!(core.explorer_create(&root, "src", "a.ts", false), Err(Refusal::Exists));
        assert_eq!(core.explorer_create(&root, "", "lib", true), Ok("lib".into()));
        assert!(root_path.join("lib").is_dir());
        for name in ["", ".", "..", ".git", ".GIT", "a/b", "a\\b", "bad\nname"] {
            assert_eq!(core.explorer_create(&root, "src", name, false), Err(Refusal::Name), "{name:?}");
            assert_eq!(core.explorer_rename(&root, "src/a.ts", name), Err(Refusal::Name), "{name:?}");
        }

        fs::write(root_path.join("src/a.ts"), "let a = 1;\n").unwrap();
        assert_eq!(core.explorer_duplicate(&root, "src/a.ts"), Ok("src/a copy.ts".into()));
        assert_eq!(core.explorer_duplicate(&root, "src/a.ts"), Ok("src/a copy 2.ts".into()));
        assert_eq!(fs::read_to_string(root_path.join("src/a copy 2.ts")).unwrap(), "let a = 1;\n");
        assert_eq!(core.explorer_rename(&root, "src/a copy.ts", "a copy 2.ts"), Err(Refusal::Exists));
        assert_eq!(core.explorer_rename(&root, "src/a copy.ts", "b.ts"), Ok("src/b.ts".into()));
        assert!(root_path.join("src/b.ts").exists() && !root_path.join("src/a copy.ts").exists());
        // Another case of its own name is the same entry.
        assert_eq!(core.explorer_rename(&root, "src/b.ts", "B.ts"), Ok("src/B.ts".into()));
        assert!(core.explorer_rename(&root, "", "x").is_err());
        assert!(core.explorer_trash(&root, "").is_err());
        assert!(root_path.exists());
    }
}
