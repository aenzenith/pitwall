//! Where the `pitwall` command is on Windows: a console program of its own (`command/`), which the
//! installer puts beside the app in a folder that holds nothing else (`cli\pitwall.exe`): with that
//! folder on the PATH, `pitwall` is the command and never the app. Installing it is putting the
//! folder on this user's `Path` (`HKCU\Environment`, no administrator rights), after everything
//! that is there; taking it out takes that one folder away again (`user_path.rs`). Terminals that
//! are open keep the PATH they began with.

use windows_registry::{Type, CURRENT_USER};

use super::*;

const KEY: &str = "Environment";
const VALUE: &str = "Path";
/// Windows' code for a value or a key that isn't there.
const NOT_THERE: u32 = 0x8007_0002;

/// Why the command wasn't installed.
pub(super) enum Refused {
    /// The PATH has a `pitwall` already, here, and it isn't this app's.
    Taken(PathBuf),
    /// The user's `Path` couldn't be read or written, or the folder can't stand in one.
    Path,
}

impl Refused {
    pub(super) fn said(self, places: &Places) -> String {
        match self {
            Self::Taken(other) => t!("core.cli.install.taken", path = places.shown(&other)),
            Self::Path => t!("core.cli.install.path"),
        }
    }
}

/// What installing goes by: the folder that holds the command's program.
pub(super) struct Places {
    folder: PathBuf,
}

/// The user's `Path` as the registry holds it, its type with it; `Ok(None)` when there is none.
/// One of a type that is no text is an error: it is never written over.
fn read() -> Result<Option<(Type, Vec<u16>)>, ()> {
    let key = match CURRENT_USER.open(KEY) {
        Ok(key) => key,
        Err(error) if error.code().0 as u32 == NOT_THERE => return Ok(None),
        Err(_) => return Err(()),
    };
    match key.get_value(VALUE) {
        Ok(value) if matches!(value.ty(), Type::String | Type::ExpandString) && value.len() % 2 == 0 => Ok(Some((value.ty(), value.as_wide().to_vec()))),
        Ok(_) => Err(()),
        Err(error) if error.code().0 as u32 == NOT_THERE => Ok(None),
        Err(_) => Err(()),
    }
}

/// Writes the user's `Path` with the type it had, and tells the programs that run.
fn write(kind: Type, value: &[u16]) -> Result<(), ()> {
    let bytes: Vec<u8> = value.iter().flat_map(|unit| unit.to_le_bytes()).collect();
    CURRENT_USER.create(KEY).and_then(|key| key.set_bytes(VALUE, kind, &bytes)).map_err(|_| ())?;
    tell();
    Ok(())
}

/// Explorer reads the PATH anew when it is told, and a terminal opened from it then has it. A
/// window that doesn't answer holds nothing up.
fn tell() {
    let told = thread::spawn(|| {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE};
        let what: Vec<u16> = KEY.encode_utf16().chain([0]).collect();
        // SAFETY: a zero-ended text that lives until the call is over, and no result asked for.
        unsafe { SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, 0, what.as_ptr() as isize, SMTO_ABORTIFHUNG, 1000, std::ptr::null_mut()) };
    });
    // An uninstall ends right after: it waits for the word to go, and never for long.
    let until = std::time::Instant::now() + Duration::from_secs(3);
    while !told.is_finished() && std::time::Instant::now() < until {
        thread::sleep(Duration::from_millis(20));
    }
}

impl Places {
    /// This app's; none when its program isn't there (a build without it).
    pub(super) fn here() -> Option<Self> {
        let folder = std::env::current_exe().ok()?.parent()?.join("cli");
        folder.join("pitwall.exe").is_file().then_some(Self { folder })
    }

    fn command(&self) -> PathBuf {
        self.folder.join("pitwall.exe")
    }

    fn name(&self) -> String {
        self.folder.to_string_lossy().into_owned()
    }

    /// No package puts the command on the PATH here.
    pub(super) fn packaged(&self) -> Option<PathBuf> {
        None
    }

    /// The PATH could be read: only then does its not holding the command say anything.
    pub(super) fn read() -> bool {
        read().is_ok()
    }

    /// The command, when its folder is on the user's `Path`.
    pub(super) fn found(&self) -> Option<PathBuf> {
        let on = read().ok().flatten().is_some_and(|(_, value)| user_path::has(&value, &self.name()));
        on.then(|| self.command())
    }

    /// Another program the shells would find under the name, anywhere on the PATH: one of the two
    /// would never be the one that runs.
    fn other(&self) -> Option<PathBuf> {
        let same = |folder: &Path| folder.to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase() == self.name().to_lowercase();
        let folders = process::terminal_path().into_iter().filter(|folder| folder.is_absolute() && !same(folder));
        folders.flat_map(|folder| ["com", "exe", "bat", "cmd", "ps1"].map(|kind| folder.join(format!("pitwall.{kind}")))).find(|file| file.is_file())
    }

    /// Puts the command's folder on the user's `Path` and says where the command is. There
    /// already, it stays as it is.
    pub(super) fn install(&self) -> Result<PathBuf, Refused> {
        if let Some(there) = self.found() {
            return Ok(there);
        }
        if let Some(other) = self.other() {
            return Err(Refused::Taken(other));
        }
        // Read right before it is written: what another installer put there meanwhile stays.
        let (kind, value) = read().map_err(|()| Refused::Path)?.unwrap_or((Type::ExpandString, vec![0]));
        let new = user_path::with(&value, &self.name()).ok_or(Refused::Path)?;
        write(kind, &new).map_err(|()| Refused::Path)?;
        Ok(self.command())
    }

    /// Takes the command's folder out of the user's `Path`, and nothing else.
    pub(super) fn remove(&self) {
        let Ok(Some((kind, value))) = read() else {
            return;
        };
        if user_path::has(&value, &self.name()) {
            let _ = write(kind, &user_path::without(&value, &self.name()));
        }
    }

    /// `file` as Settings shows it.
    pub(super) fn shown(&self, file: &Path) -> String {
        file.to_string_lossy().into_owned()
    }
}
