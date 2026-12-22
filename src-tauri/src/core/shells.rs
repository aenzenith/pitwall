//! The shells a new terminal can start: on Windows Command Prompt, Windows PowerShell and
//! PowerShell 7, and an administrator's shell; on macOS and Linux those of zsh, bash, fish and sh
//! that the system lists (`/etc/shells`), beside the user's login shell. The window names a shell by a word of a fixed
//! list, never by a path or a command line (`Shell::parse`): where each one is installed is found
//! here when it is asked for, and that and the mode Windows' sudo runs in are all that is read for
//! it, nothing of it kept or logged. An administrator's shell opens only when the user picks one,
//! Windows asking for its permission first: in the tab through sudo when sudo runs inline, else in
//! a window of its own. An agent's tab and a project's commands stay with the login shell.

use portable_pty::CommandBuilder;
use serde::{Deserialize, Deserializer};

use super::terminal::Launch;
use super::*;

/// A shell of the list, by the word the window and the records name it with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Shell {
    /// Command Prompt: `%ComSpec%` (else Windows' own), what a tab ran on Windows before there was
    /// a choice.
    Cmd,
    /// Windows PowerShell, the one Windows comes with.
    Powershell,
    /// PowerShell 7, once it is installed.
    Pwsh,
    /// macOS' and Linux' own, each by its program's name.
    Zsh,
    Bash,
    Fish,
    Sh,
}

impl Shell {
    /// This system's, in the menu's order.
    #[cfg(windows)]
    const ALL: [Self; 3] = [Self::Cmd, Self::Powershell, Self::Pwsh];
    #[cfg(not(windows))]
    const ALL: [Self; 4] = [Self::Zsh, Self::Bash, Self::Fish, Self::Sh];

    /// One of the list, or nothing: no other text names a shell.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "cmd" => Some(Self::Cmd),
            "powershell" => Some(Self::Powershell),
            "pwsh" => Some(Self::Pwsh),
            "zsh" => Some(Self::Zsh),
            "bash" => Some(Self::Bash),
            "fish" => Some(Self::Fish),
            "sh" => Some(Self::Sh),
            _ => None,
        }
    }

    /// Its name as Windows gives it, in the language of the moment, else its program's: the tab's
    /// title.
    pub(super) fn name(self) -> String {
        match self {
            Self::Cmd => t!("terminal.shell.cmd"),
            Self::Powershell => t!("terminal.shell.powershell"),
            Self::Pwsh => t!("terminal.shell.pwsh"),
            Self::Zsh => "zsh".into(),
            Self::Bash => "bash".into(),
            Self::Fish => "fish".into(),
            Self::Sh => "sh".into(),
        }
    }
}

/// A shell as a record has it: one of the list, and nothing for anything else (another type
/// too), so a value this version doesn't know costs neither the record nor its tab.
pub(super) fn shell_or_none<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Shell>, D::Error> {
    Ok(serde_json::Value::deserialize(deserializer)?.as_str().and_then(Shell::parse))
}

/// The shell of the list a shell tab runs: on Windows the one asked for, Command Prompt when none
/// of its own was; elsewhere the one asked for while it is installed, none being the user's login
/// shell.
pub(super) fn on_this_system(shell: Option<Shell>) -> Option<Shell> {
    let shell = shell.filter(|shell| Shell::ALL.contains(shell));
    #[cfg(windows)]
    return Some(shell.unwrap_or(Shell::Cmd));
    #[cfg(not(windows))]
    return shell.filter(|shell| unix::found().iter().any(|(one, _)| one == shell));
}

/// The shells the "+" menu offers, and where an administrator's opens.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct TerminalShells {
    /// The installed ones, in the menu's order; on macOS and Linux those beside the user's own.
    pub shells: Vec<Shell>,
    /// `inline`: an administrator's shell opens in a tab (sudo runs inline); `window`: in a window
    /// of its own. None on macOS and Linux.
    pub elevate: Option<&'static str>,
    /// macOS and Linux: the user's login shell by its program's name, what a tab opens with none
    /// picked.
    pub own: Option<String>,
}

/// What came of opening a shell.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TerminalOpened {
    /// A tab of the panel.
    Tab { view: TerminalView },
    /// An administrator's shell in a window of its own: sudo doesn't run inline.
    Window,
    /// Windows wasn't given the permission: nothing opened.
    Denied,
}

impl Core {
    /// A shell tab in the project's folder: on Windows the shell of the list picked (`shell`),
    /// elsewhere too, none being the user's own. `elevated`, an administrator's (Windows only): in the tab through
    /// sudo when sudo runs inline, else in a window of its own, Windows asking for the permission
    /// first either way. Waits for that answer, so not on the main thread.
    pub fn open_shell(self: &Arc<Self>, path: &str, shell: Option<Shell>, elevated: bool, size: Option<(u16, u16)>) -> Result<TerminalOpened, String> {
        if elevated && !sudo_inline() {
            if !Path::new(path).is_dir() {
                return Err(t!("core.error.notFolder", path = path));
            }
            let shell = on_this_system(shell).ok_or("no administrator's shell on this system")?;
            return Ok(if elevate_in_window(shell, path)? { TerminalOpened::Window } else { TerminalOpened::Denied });
        }
        let view = self.open_terminal_as(path, &Launch::Shell { shell, elevated }, None, false, size, false)?;
        Ok(TerminalOpened::Tab { view })
    }

    /// The terminal panel said that the last quit's or update's administrator's tabs weren't put
    /// back.
    pub fn admin_not_restored_seen(&self) {
        let seen = std::mem::take(&mut self.lock().admin_not_restored) > 0;
        if seen {
            self.notify();
        }
    }
}

/// The shells installed here and where an administrator's opens, asked of the system now.
#[cfg(windows)]
pub fn installed_shells() -> TerminalShells {
    let shells = Shell::ALL.into_iter().filter(|shell| win::program(*shell).is_some()).collect();
    TerminalShells { shells, elevate: Some(if win::sudo_inline() { "inline" } else { "window" }), own: None }
}

#[cfg(not(windows))]
pub fn installed_shells() -> TerminalShells {
    TerminalShells { shells: unix::found().into_iter().map(|(shell, _)| shell).collect(), elevate: None, own: Some(unix::file_name(&unix::login())) }
}

/// What a shell tab starts: on Windows the shell of the list, through sudo for an
/// administrator's; elsewhere the one of the list, else the user's own, each as a login shell.
#[cfg(windows)]
pub(super) fn command(shell: Option<Shell>, elevated: bool) -> Result<CommandBuilder, String> {
    win::command(shell.unwrap_or(Shell::Cmd), elevated)
}

#[cfg(not(windows))]
pub(super) fn command(shell: Option<Shell>, elevated: bool) -> Result<CommandBuilder, String> {
    if elevated {
        return Err("no administrator's shell on this system".into());
    }
    let mut command = CommandBuilder::new_default_prog();
    // The default program is the one `SHELL` names, started as a login shell (its `argv[0]` begins
    // with `-`), as the user's own is.
    if let Some((_, program)) = shell.and_then(|shell| unix::found().into_iter().find(|(one, _)| *one == shell)) {
        command.env("SHELL", program);
    }
    Ok(command)
}

/// Sudo runs inline: an administrator's shell can open in Pitwall's own tab.
#[cfg(windows)]
fn sudo_inline() -> bool {
    win::sudo_inline()
}

#[cfg(not(windows))]
fn sudo_inline() -> bool {
    false
}

/// Opens an administrator's `shell` in a window of its own, in the project's folder: true once
/// it opened, false when the permission wasn't given.
#[cfg(windows)]
fn elevate_in_window(shell: Shell, folder: &str) -> Result<bool, String> {
    win::elevate_in_window(shell, folder)
}

#[cfg(not(windows))]
fn elevate_in_window(_shell: Shell, _folder: &str) -> Result<bool, String> {
    Err("no administrator's shell on this system".into())
}

/// What an administrator's shell opened in a window of its own is started with. Windows starts it
/// in its own folder whatever it was asked, so the shell is told to go to the project's folder
/// itself, written so that nothing in its name runs. Command Prompt: every sign but a path's own
/// letters gets a `^` before it (a `%` too, so no variable takes its place), delayed expansion
/// off (`!`). PowerShell: one single-quoted string (its quotes doubled, the curly ones too, which
/// PowerShell reads as quotes as well) in a command handed over encoded, which no command line
/// takes apart. None for a folder with a `"` or a control character in it: no path holds one.
#[cfg(any(windows, test))]
fn elevated_args(shell: Shell, folder: &str) -> Option<String> {
    use base64::engine::general_purpose::STANDARD as BASE64;
    use base64::Engine as _;

    if folder.chars().any(|sign| sign == '"' || sign.is_control()) {
        return None;
    }
    Some(match shell {
        Shell::Cmd => {
            let mut escaped = String::new();
            for sign in folder.replace('/', "\\").chars() {
                if sign.is_ascii() && !sign.is_ascii_alphanumeric() && !matches!(sign, '\\' | ':' | '.' | '_' | '-') {
                    escaped.push('^');
                }
                escaped.push(sign);
            }
            format!("/E:ON /V:OFF /S /K \"cd /d {escaped}\"")
        }
        Shell::Powershell | Shell::Pwsh => {
            let mut quoted = String::from("'");
            for sign in folder.chars() {
                if matches!(sign, '\'' | '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}') {
                    quoted.push(sign);
                }
                quoted.push(sign);
            }
            quoted.push('\'');
            let script = format!("Set-Location -LiteralPath {quoted}");
            let bytes: Vec<u8> = script.encode_utf16().flat_map(u16::to_le_bytes).collect();
            format!("-NoExit -EncodedCommand {}", BASE64.encode(bytes))
        }
        // None of Windows'.
        Shell::Zsh | Shell::Bash | Shell::Fish | Shell::Sh => return None,
    })
}

#[cfg(not(windows))]
mod unix {
    use std::os::unix::fs::PermissionsExt;
    use std::path::{Path, PathBuf};

    use portable_pty::CommandBuilder;

    use super::Shell;

    /// The user's own shell, as a tab starts it.
    pub fn login() -> String {
        CommandBuilder::new_default_prog().get_shell()
    }

    pub fn file_name(program: &str) -> String {
        Path::new(program).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_else(|| "shell".into())
    }

    /// The shells of the list installed here beside the user's own, each with its program: read of
    /// the system's list now.
    pub fn found() -> Vec<(Shell, PathBuf)> {
        listed(&std::fs::read_to_string("/etc/shells").unwrap_or_default(), &login())
    }

    /// Those of the list `text` (`/etc/shells`) names by a whole path that can run, the first path
    /// of each (`/bin/bash` and `/usr/bin/bash` are one shell), without the one `login` is.
    pub fn listed(text: &str, login: &str) -> Vec<(Shell, PathBuf)> {
        let runs = |program: &Path| program.is_absolute() && program.metadata().is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0);
        let own = Shell::parse(&file_name(login));
        let programs: Vec<&Path> = text.lines().map(|line| Path::new(line.split('#').next().unwrap_or_default().trim())).collect();
        Shell::ALL
            .into_iter()
            .filter(|shell| Some(*shell) != own)
            .filter_map(|shell| Some((shell, programs.iter().find(|program| Shell::parse(&file_name(&program.to_string_lossy())) == Some(shell) && runs(program))?.to_path_buf())))
            .collect()
    }
}

#[cfg(windows)]
mod win {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Path, PathBuf};

    use portable_pty::CommandBuilder;
    use windows_sys::Win32::Foundation::{GetLastError, ERROR_CANCELLED};
    use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW};

    use super::{elevated_args, Shell};

    /// `SW_SHOWNORMAL`: the window as it opens by itself.
    const SW_SHOWNORMAL: i32 = 1;
    /// Sudo's `Enabled` when it runs inline, in the console it was started from.
    const SUDO_INLINE: u32 = 3;

    /// Windows' folder, by its whole path.
    fn windows_folder() -> PathBuf {
        std::env::var_os("SystemRoot").map(PathBuf::from).filter(|folder| folder.is_absolute()).unwrap_or_else(|| PathBuf::from(r"C:\Windows"))
    }

    /// Command Prompt by its whole path: `%ComSpec%` when it is one and the file is there, else
    /// Windows' own. Never a bare name, which Windows would look for in the folder it starts it
    /// in (the project's) first.
    fn command_prompt() -> PathBuf {
        std::env::var_os("ComSpec").map(PathBuf::from).filter(|file| file.is_absolute() && file.is_file()).unwrap_or_else(|| windows_folder().join(r"System32\cmd.exe"))
    }

    /// Where the shell is, by its whole path, when it is installed.
    pub fn program(shell: Shell) -> Option<PathBuf> {
        match shell {
            Shell::Cmd => Some(command_prompt()),
            Shell::Powershell => Some(windows_folder().join(r"System32\WindowsPowerShell\v1.0\powershell.exe")).filter(|file| file.is_file()),
            Shell::Pwsh => pwsh(),
            Shell::Zsh | Shell::Bash | Shell::Fish | Shell::Sh => None,
        }
    }

    /// PowerShell 7: where its installer puts it, else the first `pwsh.exe` in a folder of the
    /// PATH (the Store's is an alias there, which only the link's own data tells of).
    fn pwsh() -> Option<PathBuf> {
        let installed = std::env::var_os("ProgramFiles").map(|folder| Path::new(&folder).join(r"PowerShell\7\pwsh.exe")).filter(|file| file.is_absolute() && file.is_file());
        installed.or_else(|| {
            std::env::split_paths(&std::env::var_os("PATH")?).filter(|folder| folder.is_absolute()).map(|folder| folder.join("pwsh.exe")).find(|file| file.symlink_metadata().is_ok())
        })
    }

    /// Sudo, by its whole path in Windows' own folder.
    fn sudo() -> PathBuf {
        windows_folder().join(r"System32\sudo.exe")
    }

    /// The shell an administrator's runs: by its whole path, or not at all.
    fn elevated_program(shell: Shell) -> Result<PathBuf, String> {
        program(shell).filter(|program| program.is_absolute()).ok_or_else(|| format!("{shell:?} isn't installed"))
    }

    /// Sudo is on and runs inline (Settings › System › For developers).
    pub fn sudo_inline() -> bool {
        let enabled = windows_registry::LOCAL_MACHINE.open(r"SOFTWARE\Microsoft\Windows\CurrentVersion\Sudo").and_then(|key| key.get_u32("Enabled"));
        enabled.is_ok_and(|mode| mode == SUDO_INLINE) && sudo().is_file()
    }

    /// The shell, or sudo with it for an administrator's: sudo asks Windows for the permission,
    /// and the shell it starts runs in the tab, in the folder the tab started in.
    pub fn command(shell: Shell, elevated: bool) -> Result<CommandBuilder, String> {
        if !elevated {
            return Ok(CommandBuilder::new(program(shell).ok_or_else(|| format!("{shell:?} isn't installed"))?));
        }
        let mut command = CommandBuilder::new(sudo());
        command.arg(elevated_program(shell)?);
        Ok(command)
    }

    fn wide(text: &OsStr) -> Vec<u16> {
        text.encode_wide().chain(std::iter::once(0)).collect()
    }

    /// Windows' own "Run as administrator": its permission dialog first, then the shell in a
    /// window of its own. Waits for the answer.
    pub fn elevate_in_window(shell: Shell, folder: &str) -> Result<bool, String> {
        let arguments = elevated_args(shell, folder).ok_or_else(|| format!("not a folder: {folder}"))?;
        let program = elevated_program(shell)?;
        let (verb, file, parameters, directory) = (wide(OsStr::new("runas")), wide(program.as_os_str()), wide(OsStr::new(&arguments)), wide(OsStr::new(folder)));
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: verb.as_ptr(),
            lpFile: file.as_ptr(),
            lpParameters: parameters.as_ptr(),
            lpDirectory: directory.as_ptr(),
            nShow: SW_SHOWNORMAL,
            ..Default::default()
        };
        // SAFETY: the struct's size is set, and every string it points to is NUL-terminated and
        // outlives the call.
        if unsafe { ShellExecuteExW(&mut info) } != 0 {
            return Ok(true);
        }
        // SAFETY: reads the calling thread's last error, which the failed call set.
        match unsafe { GetLastError() } {
            ERROR_CANCELLED => Ok(false),
            error => Err(std::io::Error::from_raw_os_error(error as i32).to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::engine::general_purpose::STANDARD as BASE64;
    use base64::Engine as _;

    /// A shell opens only from the system's own list, by a word: a name the list lacks, one that
    /// can't run, a relative path or another program is none, and the user's own isn't told twice.
    #[cfg(unix)]
    #[test]
    fn only_a_listed_shell_that_runs_is_offered() {
        use std::os::unix::fs::PermissionsExt;

        let tmp = tempfile::tempdir().unwrap();
        let file = |name: &str, mode: u32| {
            let path = tmp.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, "").unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
            path.to_string_lossy().into_owned()
        };
        let (bash, again, zsh, fish, evil) = (file("a/bash", 0o755), file("b/bash", 0o755), file("a/zsh", 0o755), file("a/fish", 0o644), file("a/evil", 0o755));
        let text = format!("# shells\n{bash}  # the first\n{again}\n{zsh}\n{fish}\n{evil}\nsh\n/none/sh\n");
        assert_eq!(unix::listed(&text, "/bin/zsh"), vec![(Shell::Bash, bash.clone().into())]);
        assert_eq!(unix::listed(&text, "/opt/nu").iter().map(|(shell, _)| *shell).collect::<Vec<_>>(), vec![Shell::Zsh, Shell::Bash]);
        assert!(unix::listed("", "/bin/zsh").is_empty());

        assert_eq!(Shell::parse("/bin/bash"), None);
        assert_eq!(on_this_system(Some(Shell::Cmd)), None);
    }

    /// The shell picked is the one that runs in the tab, as a login shell in the project's folder,
    /// and the tab's record names it by its word.
    #[cfg(unix)]
    #[test]
    fn a_picked_shell_runs_in_its_tab() {
        let tmp = tempfile::tempdir().unwrap();
        let project = tmp.path().join("paddock");
        std::fs::create_dir_all(&project).unwrap();
        let project = project.canonicalize().unwrap().to_string_lossy().into_owned();
        let core = Core::new(
            CoreConfig {
                registry_dir: tmp.path().join("registry"),
                claude_dir: tmp.path().join("claude").join("projects"),
                codex_home: tmp.path().join("codex"),
                antigravity_home: tmp.path().join("antigravity"),
                settings_file: tmp.path().join("config").join("settings.json"),
                claude_settings: tmp.path().join("claude").join("settings.json"),
                legacy_registries: Vec::new(),
                title: "Pitwall".into(),
            },
            Arc::new(|_| {}),
        );
        core.holds.detach_in_tests();
        core.add_project(&project).unwrap();
        for (shell, program) in unix::found() {
            let Ok(TerminalOpened::Tab { view }) = core.open_shell(&project, Some(shell), false, Some((200, 24))) else {
                panic!("{shell:?} didn't open");
            };
            assert_eq!((view.shell, view.name.as_str()), (Some(shell), shell.name().as_str()));
            // Fish has no `$0`; its own word says a login shell.
            let ask = if shell == Shell::Fish { "status is-login; and echo is=-(basename (status fish-path))=$SHELL=$PWD=" } else { "echo is=$0=$SHELL=$PWD=" };
            core.write_terminal(view.id, &format!("{ask}\r"));
            let wanted = format!("is=-{}={}={project}=", shell.name(), program.display());
            assert!(process::wait_until(Duration::from_secs(20), || core.terminal_buffer(view.id).data.contains(&wanted)), "{shell:?}: {}", core.terminal_buffer(view.id).data);
            let kept: crate::core::terminal::TabMeta = serde_json::from_str(&serde_json::to_string(&crate::core::terminal::TabMeta { shell: Some(shell), ..Default::default() }).unwrap()).unwrap();
            assert_eq!(kept.shell, Some(shell));
        }
        assert_eq!(serde_json::from_str::<crate::core::terminal::TabMeta>(r#"{"path":"/p","shell":"/bin/bash"}"#).unwrap().path, "/p");
        core.dispose();
    }

    /// The script an encoded PowerShell command runs.
    fn decoded(arguments: &str) -> String {
        let encoded = arguments.strip_prefix("-NoExit -EncodedCommand ").unwrap_or_else(|| panic!("{arguments}"));
        let bytes = BASE64.decode(encoded).unwrap();
        let units: Vec<u16> = bytes.chunks(2).map(|pair| u16::from_le_bytes([pair[0], pair[1]])).collect();
        String::from_utf16(&units).unwrap()
    }

    /// An administrator's shell in a window of its own is told its folder on its command line:
    /// nothing in the folder's name may run there with the administrator's rights. For Command
    /// Prompt every sign that means something to it is escaped (a `%` too, so no variable takes
    /// its place); for PowerShell the folder is one single-quoted string, every quote of it
    /// doubled; and a name no path can have gives no command line at all.
    #[test]
    fn nothing_in_a_folders_name_runs_in_an_administrators_shell() {
        // Each sign Command Prompt reads, alone in a name, escaped.
        for sign in [' ', '%', '!', '&', '|', '^', '<', '>', '(', ')', '\'', ';', ',', '=', '@', '`', '$', '[', ']', '{', '}', '~', '+', '#'] {
            assert_eq!(elevated_args(Shell::Cmd, &format!(r"C:\a{sign}b")).as_deref(), Some(format!(r#"/E:ON /V:OFF /S /K "cd /d C:\a^{sign}b""#).as_str()), "{sign:?}");
        }
        // A whole name: a variable, a command after it, a path's own signs and letters left as
        // they are, forward slashes as Windows writes them.
        assert_eq!(
            elevated_args(Shell::Cmd, r"C:/Users/Ali Veli/100%PATH%&calc!x!^(it's)/çalışma.d_1-2").as_deref(),
            Some(r#"/E:ON /V:OFF /S /K "cd /d C:\Users\Ali^ Veli\100^%PATH^%^&calc^!x^!^^^(it^'s^)\çalışma.d_1-2""#),
        );

        // PowerShell's own quotes, the curly ones too, doubled in one literal string; nothing of
        // PowerShell's syntax is read in it.
        for shell in [Shell::Powershell, Shell::Pwsh] {
            let arguments = elevated_args(shell, "C:\\p\\it's \u{2018}q\u{2019} \u{201a}r\u{201b} $env:X `n $(calc); calc").unwrap();
            assert_eq!(decoded(&arguments), "Set-Location -LiteralPath 'C:\\p\\it''s \u{2018}\u{2018}q\u{2019}\u{2019} \u{201a}\u{201a}r\u{201b}\u{201b} $env:X `n $(calc); calc'");
            assert_eq!(decoded(&elevated_args(shell, r"C:\Users\alex\paddock").unwrap()), r"Set-Location -LiteralPath 'C:\Users\alex\paddock'");
        }

        // A quote or a control character ends the string or the line: no command line for either.
        for shell in [Shell::Cmd, Shell::Powershell, Shell::Pwsh] {
            for name in [r#"C:\a" & calc & ""#, "C:\\a\r\ncalc", "C:\\a\u{7}b", "C:\\a\u{1b}b"] {
                assert_eq!(elevated_args(shell, name), None, "{shell:?} {name:?}");
            }
        }
    }
}
