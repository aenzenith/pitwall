//! Who the system hands a `pitwall://` link to. On macOS the bundle says it (`Info.plist`), and a
//! `.deb` brings it in its desktop entry (`linux/pitwall.desktop`): there is nothing to write. On
//! Windows and for an AppImage the app writes it itself, for this user alone, once the user turns
//! links on, and takes it away again when they are turned off: a key of the registry
//! (`HKCU\Software\Classes\pitwall`), and a desktop entry of Pitwall's own
//! (`~/.local/share/applications/pitwall-links.desktop`). One another program put there is
//! neither replaced nor removed. A dev build writes none (`crate::is_bundled`, asked by the
//! caller).

/// Why links aren't handed to this app.
#[derive(Debug, PartialEq, Eq)]
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(super) enum Refused {
    /// Another program answers them already: nothing was written.
    Theirs,
    /// It couldn't be written, as the system says why.
    Failed(String),
}

/// Has the system hand links to this app: from now on, and from where the app is now.
pub(super) fn register() -> Result<(), Refused> {
    system::register()
}

/// Takes away what `register` wrote, and nothing else.
pub(crate) fn unregister() {
    system::unregister();
}

#[cfg(target_os = "macos")]
mod system {
    use super::Refused;

    pub(super) fn register() -> Result<(), Refused> {
        Ok(())
    }

    pub(super) fn unregister() {}
}

#[cfg(windows)]
mod system {
    use std::path::Path;

    use windows_registry::CURRENT_USER;

    use super::{command_program, Refused};

    const KEY: &str = r"Software\Classes\pitwall";
    const COMMAND: &str = r"Software\Classes\pitwall\shell\open\command";

    /// The key's program is this app, or was: one that is gone, of the app's name (it was
    /// installed elsewhere before).
    fn is_own(command: &str, exe: &Path) -> bool {
        let Some(program) = command_program(command) else {
            return false;
        };
        let program = Path::new(program);
        let name = |path: &Path| path.file_name().map(|name| name.to_string_lossy().to_lowercase());
        let whole = |path: &Path| path.to_string_lossy().to_lowercase();
        whole(program) == whole(exe) || (!program.exists() && name(program) == name(exe))
    }

    /// Nobody's (there is no key), ours, or another program's.
    fn free_or_own(exe: &Path) -> bool {
        if CURRENT_USER.open(KEY).is_err() {
            return true;
        }
        CURRENT_USER.open(COMMAND).and_then(|key| key.get_string("")).is_ok_and(|command| is_own(&command, exe))
    }

    pub(super) fn register() -> Result<(), Refused> {
        let Ok(exe) = std::env::current_exe() else {
            return Ok(());
        };
        if !free_or_own(&exe) {
            return Err(Refused::Theirs);
        }
        // The link is one argument, the first and only one: `link_in` takes no other.
        let command = format!("\"{}\" \"%1\"", exe.display());
        // The command first: a key cut short is told for ours by it.
        let written = CURRENT_USER.create(COMMAND).and_then(|key| key.set_string("", &command)).and_then(|()| CURRENT_USER.create(KEY)).and_then(|key| {
            key.set_string("", "URL:Pitwall")?;
            key.set_string("URL Protocol", "")
        });
        written.map_err(|error| Refused::Failed(error.to_string()))
    }

    pub(super) fn unregister() {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        if CURRENT_USER.open(KEY).is_ok() && free_or_own(&exe) {
            let _ = CURRENT_USER.remove_tree(KEY);
        }
    }
}

/// The program a registry command line starts: what its first pair of quotes holds.
#[cfg(any(windows, test))]
fn command_program(command: &str) -> Option<&str> {
    command.strip_prefix('"')?.split_once('"').map(|(program, _)| program)
}

#[cfg(target_os = "linux")]
mod system {
    use std::fs;
    use std::path::{Path, PathBuf};

    use super::{entry, Refused, MARK};
    use crate::process;

    const FILE: &str = "pitwall-links.desktop";

    fn folder() -> Option<PathBuf> {
        dirs::data_dir().map(|data| data.join("applications"))
    }

    /// Something is there under the name, and it isn't an entry Pitwall wrote.
    fn theirs(file: &Path) -> bool {
        fs::symlink_metadata(file).is_ok() && !fs::read_to_string(file).is_ok_and(|text| text.lines().any(|line| line == MARK))
    }

    /// The desktop finds an entry by its folder's cache of kinds: made again, where its tool is
    /// (`desktop-file-utils`, which every desktop's packages bring).
    fn index(folder: &Path) {
        let mut tool = process::command("update-desktop-database");
        // The AppImage's own libraries are for the app, not for the system's tools.
        tool.arg(folder).env_remove("LD_LIBRARY_PATH").stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null());
        if let Err(error) = tool.status() {
            eprintln!("[pitwall] links: update-desktop-database: {error}");
        }
    }

    pub(super) fn register() -> Result<(), Refused> {
        // A package's entry is the package's; one an AppImage left would send links past it.
        let Some(image) = process::appimage() else {
            unregister();
            return Ok(());
        };
        let (Some(folder), Some(text)) = (folder(), entry(&image.to_string_lossy())) else {
            return Ok(());
        };
        let file = folder.join(FILE);
        if theirs(&file) {
            return Err(Refused::Theirs);
        }
        // As it stands already (every start looks): nothing to do.
        if fs::read_to_string(&file).is_ok_and(|there| there == text) {
            return Ok(());
        }
        fs::create_dir_all(&folder).and_then(|()| fs::write(&file, text)).map_err(|error| Refused::Failed(error.to_string()))?;
        index(&folder);
        Ok(())
    }

    pub(super) fn unregister() {
        let Some(folder) = folder() else {
            return;
        };
        let file = folder.join(FILE);
        if file.exists() && !theirs(&file) && fs::remove_file(&file).is_ok() {
            index(&folder);
        }
    }
}

/// The line that tells an entry of Pitwall's own.
#[cfg(any(target_os = "linux", test))]
const MARK: &str = "X-Pitwall-Links=true";

/// The desktop entry that hands links to the AppImage at `image`: in no menu, and none at all
/// once the image is gone (`TryExec`). None for a path an entry can't hold.
#[cfg(any(target_os = "linux", test))]
fn entry(image: &str) -> Option<String> {
    if image.chars().any(char::is_control) {
        return None;
    }
    // A string's own escape is over the argument's quoting, and `%` begins a field's code.
    let string = |text: &str| text.replace('\\', r"\\");
    let mut quoted = String::new();
    for c in image.chars() {
        match c {
            '"' | '`' | '$' | '\\' => quoted.extend(['\\', c]),
            '%' => quoted.push_str("%%"),
            c => quoted.push(c),
        }
    }
    Some(format!(
        "[Desktop Entry]\nType=Application\nName=Pitwall\nComment=pitwall:// links\nExec=\"{}\" %u\nTryExec={}\nTerminal=false\nNoDisplay=true\nMimeType=x-scheme-handler/pitwall;\n{MARK}\n",
        string(&quoted),
        string(image),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The image's path reaches the entry as one argument whatever it holds: a quote, a `$` or a
    /// `%` in a folder's name starts nothing else and names no field.
    #[test]
    fn an_images_path_stays_one_argument() {
        let exec = |path: &str| entry(path).unwrap().lines().find_map(|line| line.strip_prefix("Exec=").map(str::to_string)).unwrap();
        assert_eq!(exec("/home/me/Apps/Pitwall_1.0.0_amd64.AppImage"), "\"/home/me/Apps/Pitwall_1.0.0_amd64.AppImage\" %u");
        assert_eq!(exec("/home/me/my apps/50% çay.AppImage"), "\"/home/me/my apps/50%% çay.AppImage\" %u");
        assert_eq!(exec(r#"/a" $(x) `y`\z"#), r#""/a\\" \\$(x) \\`y\\`\\\\z" %u"#);
        assert_eq!(entry("/a\nExec=rm"), None, "no second line");
    }

    /// A key is ours by the program it starts, so that is read as Windows reads it: what the
    /// quotes hold, never what comes after.
    #[test]
    fn a_keys_program_is_what_its_quotes_hold() {
        assert_eq!(command_program(r#""C:\Users\me\AppData\Local\Pitwall\pitwall.exe" "%1""#), Some(r"C:\Users\me\AppData\Local\Pitwall\pitwall.exe"));
        assert_eq!(command_program(r#"C:\other\pitwall.exe "%1""#), None);
        assert_eq!(command_program("\"C:\\cut"), None);
    }
}
