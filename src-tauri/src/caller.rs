//! What this process was started from: inside an agent's session (told by the variables such a
//! session gives its commands), or from an AppImage. Shared with the `pitwall` command's own
//! program on Windows (`command/`), so nothing here needs the rest of the app.

/// What Claude Code hands every process it starts: the marks of running inside one of its
/// sessions, and that session's own id, socket and key. The app carries them when its start
/// goes back to such a process: a dev run from a shell Claude opened, or from a terminal of an
/// editor Claude launched. A card's Claude hands on what Pitwall gave it too: the card's text and
/// the folder of its images (`core/terminal.rs`).
pub const CLAUDE_SESSION_VARS: &[&str] = &[
    "CLAUDECODE",
    "CLAUDE_CODE_CHILD_SESSION",
    "CLAUDE_CODE_SESSION_ID",
    "CLAUDE_CODE_SESSION_ATTENDED",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_EXECPATH",
    "CLAUDE_CODE_MESSAGING_SOCKET",
    "CLAUDE_CODE_MESSAGING_TOKEN",
    "CLAUDE_PID",
    "CLAUDE_EFFORT",
    "AI_AGENT",
    "PITWALL_PROMPT",
    "PITWALL_IMAGES",
];

/// One of those is among `names` (the variables a process was started with, the empty ones
/// left out): it was started from inside a Claude Code session.
pub fn in_claude_session(mut names: impl Iterator<Item = String>) -> bool {
    names.any(|name| CLAUDE_SESSION_VARS.contains(&name.as_str()))
}

/// What Codex sets in the commands it runs for a session (`CODEX_THREAD_ID`, and the older
/// `CODEX_SESSION_ID`): the command line refuses to act from inside one, as from inside Claude's.
pub const CODEX_SESSION_VARS: [&str; 2] = ["CODEX_THREAD_ID", "CODEX_SESSION_ID"];

/// One of those is among `names` (the variables a process was started with, the empty ones
/// left out): it was started from inside a Codex session.
pub fn in_codex_session(mut names: impl Iterator<Item = String>) -> bool {
    names.any(|name| CODEX_SESSION_VARS.contains(&name.as_str()))
}

/// What `agy` sets in the commands it runs for a conversation: names only, never read for their
/// values (two of them carry its language server's address and token). The command line refuses
/// to act from inside one, as from inside Claude's, and nothing Pitwall starts inherits them.
pub const ANTIGRAVITY_SESSION_VARS: [&str; 11] = [
    "ANTIGRAVITY_AGENT",
    "ANTIGRAVITY_AGENTAPI_EXE",
    "ANTIGRAVITY_APP_DATA_DIR",
    "ANTIGRAVITY_CONVERSATION_ID",
    "ANTIGRAVITY_CSRF_TOKEN",
    "ANTIGRAVITY_LS_ADDRESS",
    "ANTIGRAVITY_LS_VERSION",
    "ANTIGRAVITY_PROJECT_ID",
    "ANTIGRAVITY_ROOT_CONVERSATION_ID",
    "ANTIGRAVITY_SOURCE_METADATA",
    "ANTIGRAVITY_TRAJECTORY_ID",
];

/// One of those is among `names`: it was started from inside an Antigravity conversation.
pub fn in_antigravity_session(mut names: impl Iterator<Item = String>) -> bool {
    names.any(|name| ANTIGRAVITY_SESSION_VARS.contains(&name.as_str()))
}

/// The AppImage this process runs from, the file itself; none when it is no AppImage's. An image's
/// `$APPIMAGE` is handed on to everything started from it (a terminal in one, which starts a dev
/// build), so it counts only for a program inside that image's own mount (`$APPDIR`).
#[cfg(target_os = "linux")]
pub fn appimage() -> Option<std::path::PathBuf> {
    let set = |name: &str| std::env::var_os(name).map(std::path::PathBuf::from).filter(|path| path.is_absolute());
    let (image, mount) = (set("APPIMAGE")?, set("APPDIR")?);
    let exe = std::env::current_exe().ok()?;
    (exe.starts_with(std::fs::canonicalize(mount).ok()?) && image.is_file()).then_some(image)
}
