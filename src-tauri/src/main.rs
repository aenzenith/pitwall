// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // Claude Code's hook on Windows and Linux (`--claude-hook <Event>`): notes the event and
    // exits before anything of the app starts.
    if pitwall_lib::hook_mode(std::env::args_os().skip(1)) {
        return;
    }
    // Codex's hook there (`--codex-hook <Event>`), the same way (`codex_hooks.rs`).
    if pitwall_lib::codex_hook_mode(std::env::args_os().skip(1)) {
        return;
    }
    // Antigravity's hook there (`--antigravity-hook <Event>`), the same way (`antigravity_hooks.rs`).
    if pitwall_lib::antigravity_hook_mode(std::env::args_os().skip(1)) {
        return;
    }
    // The Windows uninstaller's cleanup (`--uninstall-cleanup`): Pitwall's hooks and team radio
    // taken out of Claude Code and Codex before the app is deleted (`core/uninstall.rs`).
    if pitwall_lib::uninstall_mode(std::env::args_os().skip(1)) {
        return;
    }
    // Claude Code's MCP server (`--mcp`), the team radio's other end: it answers Claude Code
    // until that closes it, and nothing of the app starts either.
    if pitwall_lib::mcp_mode(std::env::args_os().skip(1)) {
        return;
    }
    // The `pitwall` command (the app's binary through its link, or with a subcommand): it asks
    // the running app, prints the answer and ends, and nothing of the app starts here.
    if let Some(code) = pitwall_lib::cli_mode(std::env::args_os()) {
        std::process::exit(code);
    }

    pitwall_lib::run()
}
