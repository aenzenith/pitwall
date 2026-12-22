//! Pitwall among Claude Code's MCP servers: added and taken out through Claude Code's own CLI
//! (`claude mcp add | remove | get`), never by editing `~/.claude.json`, which Claude Code
//! rewrites all the time; and among Codex's the same way (`codex mcp add | remove | get`), never
//! by editing its `config.toml`. The CLI runs in the user's shell, as a dev server does, and is told
//! to write when the user turns the radio on or off; showing the state only asks, but for two
//! things it puts right: a server whose app is gone while the radio is on, and this app left
//! there by a removal that failed when the radio was turned off.

use std::sync::mpsc;

use super::*;
use crate::mcp::{MCP_FLAG, SERVER_NAME};

/// The CLI starts Claude Code whole, and `get` tries the server out before it answers.
const CLI_LIMIT: Duration = Duration::from_secs(30);
/// What a shell answers for a command it doesn't have (`cmd.exe`: 9009).
const NOT_FOUND: [i32; 2] = [127, 9009];
/// How the CLI says there is no such server, from `get` and from `remove`.
const NO_SERVER: &str = "No MCP server named";
/// How `add` says the name is taken.
const TAKEN: &str = "already exists";

/// What Claude Code has under Pitwall's name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Listed {
    /// The server, and it runs this app.
    Own,
    /// The server, and it runs another copy of the app, which is there.
    Other,
    /// The server, and the app it names is gone: it moved, or its build folder was cleaned.
    Gone,
    /// Nothing under the name.
    No,
    /// Claude Code's CLI isn't on the shell's PATH.
    Missing,
    /// It didn't say.
    Unknown,
}

/// What a command said and how it ended.
struct Said {
    code: Option<i32>,
    text: String,
}

/// Runs `line`, one of `agent`'s CLI, in the user's shell, in the home folder, for the account
/// whose folder is `account` (none: the main one, which never gets the variable from Pitwall).
/// `None`: no shell, or no answer in time. Tests never run it: it would be the user's own agent.
fn run(agent: Agent, line: &str, account: Option<&Path>) -> Option<Said> {
    let account = account.map(|dir| dir.to_string_lossy().into_owned());
    let extra: Vec<(&str, &str)> = account.as_deref().map(|dir| (agent.profile().account_var, dir)).into_iter().collect();
    run_with(line, &extra)
}

/// `run` for a line that writes Claude Code's configuration, run again after a moment while
/// it ends badly for no reason it names (`process::retried`): Claude Code turns `mcp add` and
/// `remove` away while another of its processes holds the configuration's lock (2.1.318). A name
/// taken or not there, no CLI, or no answer in time is answer enough.
fn write_in(line: &str, account: Option<&Path>) -> Option<Said> {
    process::retried(
        || run(Agent::Claude, line, account),
        |said| matches!(said, Some(Said { code: Some(code), text }) if *code != 0 && !NOT_FOUND.contains(code) && !text.contains(TAKEN) && !text.contains(NO_SERVER)),
    )
}

/// `run` with `extra` in the command's environment: an account's folder for its agent's CLI.
fn run_with(line: &str, extra: &[(&str, &str)]) -> Option<Said> {
    if process::clis_left_alone() {
        return None;
    }

    let home = dirs::home_dir()?;
    let child = process::spawn_shell_with(line, &home.to_string_lossy(), extra).ok()?;
    let pid = child.id();
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let _ = sender.send(child.wait_with_output());
    });

    match receiver.recv_timeout(CLI_LIMIT) {
        Ok(Ok(output)) => {
            let text = format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr));
            Some(Said { code: output.status.code(), text })
        }
        _ => {
            process::stop_groups(&[pid], Duration::from_millis(600), Duration::from_secs(2));
            None
        }
    }
}

/// `text` as one word for the shell `spawn_shell` runs: in single quotes (a `'` in it closes
/// them, stands escaped, and opens them again); for `cmd.exe`, in double quotes.
fn quote(text: &str) -> String {
    if cfg!(windows) {
        format!("\"{text}\"")
    } else {
        format!("'{}'", text.replace('\'', "'\\''"))
    }
}

/// The app Claude Code is to run: this one. An AppImage runs from a new mount each launch, so
/// there it is the image file (as for the hook, `hooks.rs`).
fn own_app() -> Option<PathBuf> {
    let image = std::env::var_os("APPIMAGE").filter(|image| cfg!(target_os = "linux") && !image.is_empty());
    image.map(PathBuf::from).or_else(|| std::env::current_exe().ok())
}

/// The command line that adds `app` as the user's MCP server.
fn add_line(app: &Path) -> String {
    format!("claude mcp add --scope user {SERVER_NAME} -- {} {MCP_FLAG}", quote(&app.to_string_lossy()))
}

/// What a command of `agent`'s CLI that was to change something came to, as an error for Settings.
fn settled(agent: Agent, said: Option<Said>) -> Result<(), String> {
    match said {
        Some(Said { code: Some(0), .. }) => Ok(()),
        Some(Said { code: Some(code), .. }) if NOT_FOUND.contains(&code) => Err(t!(&agent_key(agent, "radio.missing"))),
        Some(said) => {
            let last = said.text.lines().rev().map(str::trim).find(|line| !line.is_empty()).unwrap_or_default();
            Err(t!(&agent_key(agent, "core.radio.cliFailed"), error = last))
        }
        None => Err(t!(&agent_key(agent, "core.radio.cliSilent"))),
    }
}

/// Asks Claude Code what it has under Pitwall's name. `get` starts the server to try it out,
/// which changes nothing: this app in `--mcp` mode answers and ends.
pub(in crate::core) fn listed() -> Listed {
    let Some(said) = run(Agent::Claude, &format!("claude mcp get {SERVER_NAME}"), None) else {
        return Listed::Unknown;
    };
    // The app its `Command:` line names, and this one, each as the file system names it.
    let real = |app: PathBuf| fs::canonicalize(app).ok();
    let app = || said.text.lines().find_map(|line| line.trim().strip_prefix("Command: ")).map(|app| real(PathBuf::from(app.trim())));

    match said.code {
        Some(0) => match app() {
            // The file is gone: an app that moved, a build folder cleaned.
            Some(None) => Listed::Gone,
            Some(app) if app == own_app().and_then(real) => Listed::Own,
            _ => Listed::Other,
        },
        Some(code) if NOT_FOUND.contains(&code) => Listed::Missing,
        _ if said.text.contains(NO_SERVER) => Listed::No,
        _ => Listed::Unknown,
    }
}

/// Adds this app as the MCP server `pitwall` of the Claude account whose folder is `account` (none:
/// the main one). A server already there under the name (an app that moved since) is taken out
/// first: `add` refuses a name that is taken.
pub(in crate::core) fn add(account: Option<&Path>) -> Result<(), String> {
    let app = own_app().ok_or_else(|| t!("core.radio.cliSilent"))?;
    let line = add_line(&app);

    match write_in(&line, account) {
        Some(said) if said.code != Some(0) && said.text.contains(TAKEN) => {
            remove(account)?;
            settled(Agent::Claude, write_in(&line, account))
        }
        said => settled(Agent::Claude, said),
    }
}

/// Takes Pitwall out of the MCP servers of the Claude account whose folder is `account` (none: the
/// main one); not being there is as good.
pub(in crate::core) fn remove(account: Option<&Path>) -> Result<(), String> {
    match write_in(&format!("claude mcp remove {SERVER_NAME} --scope user"), account) {
        Some(said) if said.text.contains(NO_SERVER) => Ok(()),
        said => settled(Agent::Claude, said),
    }
}

/// `agent`'s sessions with a line to Pitwall now: this app's `--mcp` processes, one per session. A
/// command line is only tested. A line whose server a process of Codex's started is Codex's
/// (`AgentCore::is_own`), any other Claude's, as before there were agents.
pub(super) fn lines_of(agent: Agent) -> usize {
    let names: Vec<std::ffi::OsString> =
        [own_app(), std::env::current_exe().ok()].into_iter().flatten().filter_map(|app| app.file_name().map(|name| name.to_owned())).collect();
    let Some(table) = process::process_table() else {
        return 0;
    };

    table
        .values()
        .filter(|process| Path::new(&process.program).file_name().is_some_and(|name| names.iter().any(|own| own == name)))
        .filter(|process| process.line.strip_prefix(&process.program).is_some_and(|rest| rest.trim() == MCP_FLAG))
        .filter(|process| {
            let parent = table.get(&process.parent);
            let whose = Agent::ALL.into_iter().find(|other| other.told_apart() && parent.is_some_and(|parent| other.module().is_own(parent)));
            whose.unwrap_or_default() == agent
        })
        .count()
}


/// Whether `process`, Codex's, is its shared server (`codex app-server`), which runs many
/// sessions: a call under it is told apart by its folder alone. Its command line is only tested.
pub(super) fn is_codex_daemon(process: &process::ProcessInfo) -> bool {
    process.line.split_whitespace().any(|word| word == "app-server")
}

/// What `agent`'s CLI says its version is (`Profile::version`: `claude --version`,
/// `codex --version`), for its line in Settings › Agents: the first version in what it printed,
/// nothing else of it.
pub(in crate::core) fn cli_version(agent: Agent) -> Option<String> {
    let said = run(agent, agent.profile().version, None)?;
    if said.code != Some(0) {
        return None;
    }
    crate::deps::version_in(&said.text)
}

/// The command line that adds `app` as Codex's MCP server; `add` puts it in the place of
/// whatever is there under the name, as Codex's CLI does.
fn codex_add_line(app: &Path) -> String {
    format!("codex mcp add {SERVER_NAME} -- {} {MCP_FLAG}", quote(&app.to_string_lossy()))
}

/// What Codex has under Pitwall's name in `home`: `get --json`, whose `transport.command` names
/// the app. It changes nothing.
pub(in crate::core) fn codex_listed(home: Option<&Path>) -> Listed {
    let Some(said) = run(Agent::Codex, &format!("codex mcp get {SERVER_NAME} --json"), home) else {
        return Listed::Unknown;
    };

    match said.code {
        Some(0) => {
            // The JSON is all it prints; a line before it (a warning) is skipped.
            let json = said.text.find('{').map_or("", |start| &said.text[start..]);
            let command = serde_json::from_str::<serde_json::Value>(json)
                .ok()
                .and_then(|server| server.pointer("/transport/command").and_then(serde_json::Value::as_str).map(PathBuf::from));
            match command.map(fs::canonicalize) {
                None => Listed::Unknown,
                Some(Err(_)) => Listed::Gone,
                Some(Ok(app)) if Some(app.clone()) == own_app().and_then(|own| fs::canonicalize(own).ok()) => Listed::Own,
                Some(Ok(_)) => Listed::Other,
            }
        }
        Some(code) if NOT_FOUND.contains(&code) => Listed::Missing,
        _ if said.text.contains(NO_SERVER) => Listed::No,
        _ => Listed::Unknown,
    }
}

/// Adds this app as Codex's MCP server `pitwall` in `home`.
pub(in crate::core) fn codex_add(home: Option<&Path>) -> Result<(), String> {
    let app = own_app().ok_or_else(|| t!("core.radio.cliSilent.codex"))?;
    settled(Agent::Codex, run(Agent::Codex, &codex_add_line(&app), home))
}

/// Takes Pitwall out of Codex's MCP servers in `home`; not being there is as good.
pub(in crate::core) fn codex_remove(home: Option<&Path>) -> Result<(), String> {
    match run(Agent::Codex, &format!("codex mcp remove {SERVER_NAME}"), home) {
        Some(said) if said.text.contains(NO_SERVER) => Ok(()),
        said => settled(Agent::Codex, said),
    }
}

/// Runs `line`, one of Antigravity's CLI (`agy`), in the user's shell: how it ended and what it
/// printed. `None`: no shell, or no answer in time.
pub(in crate::core) fn agy(line: &str) -> Option<(Option<i32>, String)> {
    run(Agent::Antigravity, line, None).map(|said| (said.code, said.text))
}

/// `agy`'s exit code for `line` alone: what it prints, on either stream, goes nowhere (the shell
/// sends both to the null device), so nothing of it is read.
pub(in crate::core) fn agy_code(line: &str) -> Option<i32> {
    let quiet = if cfg!(windows) { format!("{line} >NUL 2>&1") } else { format!("{line} >/dev/null 2>&1") };
    run(Agent::Antigravity, &quiet, None).and_then(|said| said.code)
}

fn agy_add_line(app: &Path) -> String {
    format!("agy mcp add {SERVER_NAME} -- {} {MCP_FLAG}", quote(&app.to_string_lossy()))
}

/// Whether `agy mcp list` names the radio, and which app it runs: its table's `COMMAND/URL` column
/// (columns two spaces apart), the app being its words before ` --mcp`.
pub(in crate::core) fn agy_listed() -> Listed {
    let Some(said) = run(Agent::Antigravity, "agy mcp list", None) else {
        return Listed::Unknown;
    };
    match said.code {
        Some(0) => {
            let row = said.text.lines().find(|line| line.split_whitespace().next() == Some(SERVER_NAME));
            let Some(row) = row else {
                return Listed::No;
            };
            let command = row.split("  ").map(str::trim).filter(|cell| !cell.is_empty()).nth(3).unwrap_or_default();
            let app = command.strip_suffix(&format!(" {MCP_FLAG}")).unwrap_or(command).trim_matches(['\'', '"']);
            match fs::canonicalize(app) {
                Err(_) => Listed::Gone,
                Ok(app) if Some(app.clone()) == own_app().and_then(|own| fs::canonicalize(own).ok()) => Listed::Own,
                Ok(_) => Listed::Other,
            }
        }
        Some(code) if NOT_FOUND.contains(&code) => Listed::Missing,
        _ => Listed::Unknown,
    }
}

pub(in crate::core) fn agy_add() -> Result<(), String> {
    let app = own_app().ok_or_else(|| t!("core.radio.cliSilent.antigravity"))?;
    settled(Agent::Antigravity, run(Agent::Antigravity, &agy_add_line(&app), None))
}

/// Takes the radio out of `agy` (`agy mcp remove`, which ends badly for a name that isn't there:
/// looked for first).
pub(in crate::core) fn agy_remove() -> Result<(), String> {
    if agy_listed() == Listed::No {
        return Ok(());
    }
    settled(Agent::Antigravity, run(Agent::Antigravity, &format!("agy mcp remove {SERVER_NAME}"), None))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// The app's path goes into a command line the user's shell runs, and is then written into
    /// Claude Code's configuration: whatever the path holds, it stays one word and runs nothing.
    #[test]
    fn the_apps_path_reaches_the_shell_as_one_word() {
        for path in ["/Applications/Pitwall.app/Contents/MacOS/pitwall", "/Users/o'brien/My Apps/pit wall", "/tmp/$(echo pwned)/`id`/a;b&&c|d\"e\\f"] {
            let line = add_line(Path::new(path)).replacen("claude", "printf '%s\\n'", 1);
            let output = std::process::Command::new("/bin/sh").args(["-c", &line]).output().unwrap();
            let words: Vec<&str> = std::str::from_utf8(&output.stdout).unwrap().lines().collect();

            assert_eq!(words, ["mcp", "add", "--scope", "user", "pitwall", "--", path, "--mcp"], "{line}");

            let line = codex_add_line(Path::new(path)).replacen("codex", "printf '%s\\n'", 1);
            let output = std::process::Command::new("/bin/sh").args(["-c", &line]).output().unwrap();
            let words: Vec<&str> = std::str::from_utf8(&output.stdout).unwrap().lines().collect();

            assert_eq!(words, ["mcp", "add", "pitwall", "--", path, "--mcp"], "{line}");

            let line = agy_add_line(Path::new(path)).replacen("agy", "printf '%s\\n'", 1);
            let output = std::process::Command::new("/bin/sh").args(["-c", &line]).output().unwrap();
            let words: Vec<&str> = std::str::from_utf8(&output.stdout).unwrap().lines().collect();
            assert_eq!(words, ["mcp", "add", "pitwall", "--", path, "--mcp"], "{line}");
        }
    }
}
