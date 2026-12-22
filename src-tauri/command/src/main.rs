//! `pitwall` on Windows: the command line as a program of its own. The app is a windows program,
//! which a shell neither waits for nor gives a console, so the command that is the app's own
//! binary elsewhere is this small console program here, beside it in `cli\` (`build.rs` builds it,
//! `tauri.windows.conf.json` packs it). It holds nothing of its own: the app's modules, as they
//! are, and what is asked goes to the running app over the same line.

// Each module is the app's, which uses more of it.
#[allow(dead_code)]
#[path = "../../src/caller.rs"]
mod caller;
#[allow(dead_code)]
#[path = "../../src/cli.rs"]
mod cli;
#[allow(dead_code)]
#[path = "../../src/i18n.rs"]
mod i18n;
#[allow(dead_code)]
#[path = "../../src/line.rs"]
mod line;

/// The app's version, as its build gives it.
pub(crate) const VERSION: &str = match option_env!("PITWALL_VERSION") {
    Some(version) => version,
    None => env!("CARGO_PKG_VERSION"),
};

fn main() {
    let words: Vec<String> = std::env::args_os().skip(1).map(|word| word.to_string_lossy().into_owned()).collect();
    std::process::exit(cli::command(&words));
}
