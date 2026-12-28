mod accounts;
mod browser;
mod claude;
mod clock;
mod commands;
mod core;
mod deps;
mod disk;
mod extension;
mod fuel;
mod git;
mod hooks;
mod i18n;
mod links;
mod login_item;
// One API, one file per system: UserNotifications on macOS, toasts on Windows, D-Bus on Linux.
#[cfg_attr(target_os = "linux", path = "notify_linux.rs")]
#[cfg_attr(windows, path = "notify_windows.rs")]
mod notify;
mod ports;
mod prices;
mod process;
mod registry;
mod resolve;
mod sessions;
mod settings;
mod sound;
mod sound_file;
mod spend;
mod tray;
mod update;
mod usage;
mod whatsnew;
mod windows;
mod presence;
#[cfg(target_os = "linux")]
mod desktop_bus;
mod mcp;
mod flag;
mod unsaved;
mod shortcuts;
mod desk;
mod tower;
mod terminals;
mod chat;
mod plugins;
mod caller;
mod cli;
mod start;
mod files;
mod agent;
mod awake;
mod memory;
mod antigravity;
mod antigravity_hooks;
mod antigravity_usage;
mod codex;
mod codex_hooks;
mod codex_usage;
mod codex_spend;
mod voice;
mod calendar;
mod hosts;
mod net;
mod handover;
mod line;
mod mail;
mod gchat;
mod canvas;
mod capture;

use std::path::PathBuf;
use std::sync::Arc;
use std::thread;
use std::time::Duration;

use tauri::{AppHandle, DragDropEvent, Emitter, Manager, RunEvent, WindowEvent};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_global_shortcut::ShortcutState;
use tauri_plugin_opener::OpenerExt;

use crate::core::{Core, CoreConfig, CoreEvent};

pub use crate::hooks::hook_mode;
pub use crate::mcp::mcp_mode;
pub use crate::cli::cli_mode;
pub use crate::antigravity_hooks::antigravity_hook_mode;
pub use crate::codex_hooks::codex_hook_mode;
pub use crate::core::uninstall::uninstall_mode;

/// As the `pitwall` command says it: its own program on Windows has this too (`command/`).
pub(crate) const VERSION: &str = env!("CARGO_PKG_VERSION");

pub const POPOVER: &str = "popover";
pub const MAIN: &str = "main";
pub const SWITCHER: &str = "switcher";
/// The terminal panel's own window, while it stands there (`terminals.rs`).
pub const TERMINALS: &str = "terminals";
/// The canvases' own window, on Windows alone (`canvas.rs`).
pub const CANVAS: &str = "canvas";

pub struct AppState {
    pub core: Arc<Core>,
    pub fuel: fuel::Fuel,
    pub sessions: sessions::Sessions,
    pub update: update::Update,
    /// The backup file picked last (`commands::backup_pick`): the one an import reads.
    pub backup: std::sync::Mutex<Option<PathBuf>>,
    /// The CSV file the Today page saved last (`commands::day_export`): the one "Show in Finder"
    /// shows. In memory only.
    pub export: std::sync::Mutex<Option<PathBuf>>,
    /// Voice messages in the chat: the takes, the models and their download (`voice`).
    pub voice: voice::Voice,
}

#[derive(Clone, serde::Serialize)]
struct TerminalData {
    id: u64,
    seq: u64,
    data: String,
    answers: bool,
}

/// A terminal for the main window to show (`reveal-terminal`).
#[derive(Clone, serde::Serialize)]
struct TerminalReveal {
    path: String,
    id: u64,
}

/// Lines of output, batched per project and command (see `core::output::OUTPUT_BATCH`).
#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct OutputBatch {
    path: String,
    /// Empty for the dev server, the command id otherwise.
    job: Option<String>,
    lines: Vec<String>,
}

/// VS Code-family storage folders the extension used before `~/.pitwall/`.
fn old_extension_storage() -> Vec<PathBuf> {
    let Some(config) = dirs::config_dir() else {
        return Vec::new();
    };

    let mut sources = Vec::new();

    for editor in ["Code", "Code - Insiders", "Cursor", "Windsurf"] {
        for id in ["aenzenith.pitwall-vscode", "aenzenith.pitwall"] {
            sources.push(config.join(editor).join("User").join("globalStorage").join(id));
        }
    }

    sources
}

fn handle_event(app: &AppHandle, event: CoreEvent) {
    match event {
        CoreEvent::State => {
            if let Some(state) = app.try_state::<AppState>() {
                let snapshot = state.core.snapshot();
                tray::refresh(app, &snapshot);
                let _ = app.emit("state", snapshot);
            }
        }
        // Only the window shows output.
        CoreEvent::Output { path, job, lines } => {
            let _ = app.emit_to(MAIN, "output", OutputBatch { path, job, lines });
        }
        CoreEvent::Open(url) => {
            let _ = app.opener().open_url(url, None::<&str>);
        }
        CoreEvent::Notify { path, title, body } => notify(app, path, title, body),
        CoreEvent::Sound(id) => play_sound(app, id),
        CoreEvent::Terminal { id, seq, data, answers } => {
            let _ = app.emit_to(MAIN, "terminal", TerminalData { id, seq, data, answers });
        }
        CoreEvent::TerminalExit { id } => {
            let _ = app.emit_to(MAIN, "terminal-exit", id);
        }
        // A chat is drawn where its terminal is: sent as a terminal's output is, it reaches the
        // terminals' own window too.
        CoreEvent::Chat { id, seq, frames } => {
            let _ = app.emit_to(MAIN, "chat", serde_json::json!({ "id": id, "seq": seq, "frames": frames }));
        }
        CoreEvent::FuelHeard { account, heard } => {
            if let Some(state) = app.try_state::<AppState>() {
                state.fuel.heard(&account, &heard);
            }
        }
        CoreEvent::ChatExit { id, code, reason, stderr } => {
            let _ = app.emit_to(MAIN, "chat-exit", serde_json::json!({ "id": id, "code": code, "reason": reason, "stderr": stderr }));
        }
        // Held for the main window's page until it listens (`windows::FOR_MAIN`). With the panel
        // in its own window, that window comes up instead, and its page hears it once it listens.
        CoreEvent::RevealTerminal { path, id } => {
            if terminals::out(app) {
                terminals::reveal(app, &TerminalReveal { path, id });
            } else {
                tray::show_main(app);
                let _ = app.emit("reveal-terminal", TerminalReveal { path, id });
            }
        }
        // Only the window shows the board.
        CoreEvent::Board(cards) => {
            let _ = app.emit_to(MAIN, "board", cards);
        }
        // Only the window shows the second eye.
        CoreEvent::SecondEyes(eyes) => {
            let _ = app.emit_to(MAIN, "second-eyes", eyes);
        }
        // Nor the pictures of a card's pages from before and after its work.
        CoreEvent::Captures(sets) => {
            let _ = app.emit_to(MAIN, "captures", sets);
        }
        // Only the window shows the laps.
        CoreEvent::Laps(state) => {
            let _ = app.emit_to(MAIN, "laps", state);
        }
        // The terminals' window shows them too, beside its terminals.
        CoreEvent::Deps(reports) => {
            if app.get_webview_window(TERMINALS).is_some() {
                let _ = app.emit_to(TERMINALS, "deps", &reports);
            }
            let _ = app.emit_to(MAIN, "deps", reports);
        }
        // Only the window's Garage shows the folders' sizes.
        CoreEvent::Disk(state) => {
            let _ = app.emit_to(MAIN, "disk", state);
        }
        // From a notification or the popover's list of what was missed: held for the main
        // window's page until it listens, as a terminal's is.
        CoreEvent::RevealProject { path, job } => {
            tray::show_main(app);
            let _ = match job {
                Some(job) => app.emit("reveal-output", serde_json::json!({ "path": path, "job": job })),
                None => app.emit("reveal-project", serde_json::json!({ "path": path })),
            };
        }
        // A click on a notification, or on the popover's or the switcher's project, with no
        // session to bring up where it runs: the project as Settings › Projects says.
        CoreEvent::OpenOutside { path, target } => tray::reveal_outside(app, &path, target),
        CoreEvent::Night(night) => {
            let _ = app.emit_to(MAIN, "night", night);
        }
        CoreEvent::RevealPage(page) => {
            tray::show_main(app);
            let _ = app.emit("reveal-page", serde_json::json!({ "page": page }));
        }
        // The checkpoint's page, as a page is shown, the project's row picked.
        CoreEvent::RevealCheckpoint(path) => {
            tray::show_main(app);
            let _ = app.emit("reveal-page", serde_json::json!({ "page": "checkpoint", "path": path }));
        }
        // The Fuel page, as a page is shown, on that agent's part.
        CoreEvent::RevealFuel(agent) => {
            tray::show_main(app);
            let _ = app.emit("reveal-page", serde_json::json!({ "page": "fuel", "agent": agent }));
        }
        // The Turlar page, as a page is shown, with the run's dialog open.
        CoreEvent::RevealLap(run) => {
            tray::show_main(app);
            let _ = app.emit("reveal-page", serde_json::json!({ "page": "laps", "run": run }));
        }
        // Only the window shows Posta: its list is asked for again, its outbox moved.
        CoreEvent::MailChanged(account) => {
            let _ = app.emit_to(MAIN, "mail-changed", serde_json::json!({ "account": account }));
        }
        CoreEvent::MailOutbox(outbox) => {
            let _ = app.emit_to(MAIN, "mail-outbox", outbox);
        }
        // A click on a mail's banner: the Posta page, with that mail open; held for the main
        // window's page until it listens, as a page is.
        CoreEvent::RevealMail(id) => {
            tray::show_main(app);
            let _ = app.emit("reveal-mail", serde_json::json!({ "id": id }));
        }
        // Only the window shows Google Chat: its list, a chat, what is on its way, the agents' cards.
        CoreEvent::GChatChanged => {
            let _ = app.emit_to(MAIN, "gchat-changed", ());
        }
        CoreEvent::GChatTalk(space) => {
            let _ = app.emit_to(MAIN, "gchat-talk", serde_json::json!({ "space": space }));
        }
        CoreEvent::GChatOutbox(outbox) => {
            let _ = app.emit_to(MAIN, "gchat-outbox", outbox);
        }
        CoreEvent::GChatAsks(asks) => {
            let _ = app.emit_to(MAIN, "gchat-asks", asks);
        }
        // A click on a message's banner: the Google Chat page, on that chat; held for the main
        // window's page until it listens, as a page is.
        CoreEvent::RevealGChat(space) => {
            tray::show_main(app);
            let _ = app.emit("reveal-gchat", serde_json::json!({ "space": space }));
        }
        // A click on the banner of a task's comment: the board, that card's task open; held for the
        // main window's page until it listens, as a page is.
        CoreEvent::RevealTask(card) => {
            tray::show_main(app);
            let _ = app.emit("reveal-task", serde_json::json!({ "card": card }));
        }
        // A click on a canvas's banner: that canvas, up.
        CoreEvent::RevealCanvas(id) => canvas::open(app, id.as_deref()),
        CoreEvent::CanvasUp(id) => canvas::come_up(app, &id),
    }
}

/// A system notification; clicking it brings the project's waiting Claude session up where it
/// runs (without one, the project's editor window) and counts the turn as seen. One about a
/// server, a command or the Garage opens Pitwall's window instead (`Core::open_banner`), and
/// carries no mark of Claude's.
pub(crate) fn notify(app: &AppHandle, path: String, title: String, body: String) {
    let image = if core::plain_banner(&path) { None } else { claude_mark(app) };
    notify::post(path, title, body, image.as_deref().map(std::path::Path::new));
}

/// Plays one of Pitwall's notification sounds (from a notification, or Settings' preview).
pub fn play_sound(app: &AppHandle, id: String) {
    let _ = app.run_on_main_thread(move || sound::play(&id));
}

/// Puts `text` on the clipboard.
pub fn copy_text(app: &AppHandle, text: String) {
    let _ = app.clipboard().write_text(text);
}

/// Claude's mark (components/ClaudeLogo) beside the notification text. The APIs take a file, so the bundled image is
/// written to the cache folder (again when it changed).
fn claude_mark(app: &AppHandle) -> Option<String> {
    const MARK: &[u8] = include_bytes!("../icons/claude-mark.png");
    let dir = app.path().app_cache_dir().ok()?;
    let file = dir.join("claude-mark.png");

    if std::fs::metadata(&file).map(|meta| meta.len()).ok() != Some(MARK.len() as u64) {
        std::fs::create_dir_all(&dir).ok()?;
        std::fs::write(&file, MARK).ok()?;
    }

    Some(file.to_string_lossy().into_owned())
}

/// Running as the installed app (an `.app`, Program Files, `/usr/bin`, an AppImage…), not from
/// `tauri dev`.
pub fn is_bundled() -> bool {
    let appimage = std::env::var_os("APPIMAGE").is_some_and(|path| !path.is_empty());
    std::env::current_exe().is_ok_and(|exe| process::installed_app(&exe, appimage))
}

/// Draws the windows' native side (menus, scroll bars, form controls) as Settings says:
/// `light`, `dark`, or as the system is. The pages follow the same setting themselves
/// (src/lib/theme.ts).
pub fn apply_theme(app: &AppHandle, theme: &str) {
    app.set_theme(match theme {
        "light" => Some(tauri::Theme::Light),
        "dark" => Some(tauri::Theme::Dark),
        _ => None,
    });
}

/// Registers the quick-switcher shortcut (or none when off). An error means the keys are
/// invalid or another app already owns them. The mini tower's own shortcut stays as it is
/// (`shortcuts.rs`).
pub fn apply_shortcut(app: &AppHandle, on: bool, keys: &str) -> Result<(), String> {
    shortcuts::apply(app, shortcuts::Which::Switcher, on, keys)
}

/// `pitwall://` links that came before the app was set up, until it is: in memory only.
fn early_links() -> std::sync::MutexGuard<'static, Vec<String>> {
    static EARLY: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    EARLY.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// A `pitwall://` link the system handed over (`Core::open_link`): it does one of its four
/// things or nothing at all, and nothing of it is logged. The window comes up when it asks.
fn open_link(app: &AppHandle, url: &str) {
    match app.try_state::<AppState>() {
        Some(state) => {
            if state.core.open_link(url) {
                tray::show_main(app);
            }
        }
        None => early_links().push(url.to_string()),
    }
}

/// The link among `args`, a start's words with the program first: Windows and Linux hand one over
/// by starting the app with it, and nothing beside it. Windows writes a slash after an address's
/// first word (`pitwall://show/`): taken off, so that it is read as it was opened.
#[cfg(any(not(target_os = "macos"), test))]
fn link_in(args: &[String]) -> Option<String> {
    let [_, link] = args else {
        return None;
    };
    let rest = link.strip_prefix("pitwall:")?;
    let word = rest.trim_start_matches('/').split(['/', '?']).next().unwrap_or_default();
    let slashed = format!("pitwall://{word}/");
    Some(match link.strip_prefix(&slashed) {
        Some(rest) if !word.is_empty() && (rest.is_empty() || rest.starts_with('?')) => format!("pitwall://{word}{rest}"),
        _ => link.clone(),
    })
}

/// The link this process was started with, if it was by one.
#[cfg(not(target_os = "macos"))]
fn own_link() -> Option<String> {
    link_in(&std::env::args_os().map(|arg| arg.to_string_lossy().into_owned()).collect::<Vec<_>>())
}

/// On macOS a link comes as an event (`RunEvent::Opened`), never as a word of the start's.
#[cfg(target_os = "macos")]
fn own_link() -> Option<String> {
    None
}

/// Pitwall was started while it runs: with a link, that is the core's to answer or not and nothing
/// more comes of it; else its window comes up.
fn started_again(app: &AppHandle, args: &[String]) {
    #[cfg(not(target_os = "macos"))]
    if let Some(link) = link_in(args) {
        return open_link(app, &link);
    }
    let _ = args;
    tray::show_main(app);
}

/// Every window's commands, past the gate of the window the canvases stand in: one it may not call
/// (`canvas::lets`), or that comes without its page's word (`canvas::proven`), is refused before it runs.
fn gated<R: tauri::Runtime>(handler: impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static) -> impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {
    move |invoke| {
        let (label, command) = (invoke.message.webview_ref().label(), invoke.message.command());
        let word = invoke.message.headers().get(canvas::PASS_HEADER).and_then(|word| word.to_str().ok());
        if canvas::lets(label, command) && canvas::proven(label, command, word) {
            return handler(invoke);
        }
        invoke.resolver.reject("not this window's");
        true
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
/// Passed by the login item, so a launch at login stays in the menu bar.
const AUTOSTART_ARG: &str = "--autostart";

pub fn run() {
    // Started from inside a Claude session or by npm (a dev run), the app is no part of either.
    process::leave_claude_session();
    // The installed app while a dev build runs, or the other way round: the one running hands
    // its sessions over and goes, before the single-instance check would send this one to it.
    // Not for a link, which any web page can open: that one goes to the Pitwall that runs.
    if let Some(config) = handover::config_dir().filter(|_| own_link().is_none()) {
        handover::ask(&config);
    }

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, args, _cwd| started_again(app, &args)))
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_positioner::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, Some(vec![AUTOSTART_ARG])))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    #[cfg(debug_assertions)]
                    eprintln!("[pitwall] shortcut {:?}", event.state());
                    // The switcher's or the mini tower's: `shortcuts` tells which.
                    if event.state() == ShortcutState::Pressed {
                        shortcuts::fired(app, shortcut);
                    }
                })
                .build(),
        )
        // The canvases' frames load from an address of their own (`canvas.rs`), read off the main thread.
        .register_asynchronous_uri_scheme_protocol(canvas::SCHEME, |context, request, responder| {
            let label = context.webview_label().to_string();
            thread::spawn(move || responder.respond(canvas::serve(&label, request.uri().path())));
        })
        .setup(|app| {
            // Menu bar app: no Dock icon until the window is opened.
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let home = dirs::home_dir().ok_or("no home folder")?;
            let registry_dir = home.join(".pitwall");

            // Bring favourites and seen state over from the extension's old storage, once.
            registry::adopt_old_storage(&registry_dir, &old_extension_storage());

            let clicks = app.handle().clone();
            notify::start(is_bundled(), move |path| {
                // The Fuel page's notification opens that page.
                if let Some(agent) = fuel::alert_of(&path) {
                    tray::show_main(&clicks);
                    let _ = clicks.emit("reveal-fuel", serde_json::json!({ "agent": agent }));
                } else if path == update::NOTIFICATION_ID || path == core::TEST_BANNER {
                    tray::show_main(&clicks);
                } else if let Some(state) = clicks.try_state::<AppState>() {
                    state.core.open_banner(&path);
                }
            });

            let handle = app.handle().clone();
            let legacy = old_extension_storage();
            let core = Core::new(
                CoreConfig {
                    registry_dir,
                    claude_dir: home.join(".claude").join("projects"),
                    codex_home: agent::Agent::Codex.home_in(&home),
                    antigravity_home: agent::Agent::Antigravity.home_in(&home),
                    settings_file: app.path().app_config_dir()?.join("settings.json"),
                    claude_settings: home.join(".claude").join("settings.json"),
                    legacy_registries: legacy,
                    title: "Pitwall".into(),
                },
                Arc::new(move |event| handle_event(&handle, event)),
            );

            let fuel = fuel::Fuel::new(app.handle(), home.join(".claude").join("projects"));
            let update = update::Update::new(app.handle());
            let ear = voice::Voice::new(app.path().app_data_dir()?.join("voice"));
            app.manage(AppState {
                core: Arc::clone(&core),
                fuel,
                sessions: sessions::Sessions::default(),
                update,
                backup: std::sync::Mutex::new(None),
                export: std::sync::Mutex::new(None),
                voice: ear.clone(),
            });
            fuel::Fuel::start(app.handle());
            sessions::Sessions::start(app.handle());
            update::Update::start(app.handle());
            prices::start(app.handle());
            let views = app.handle().clone();
            core.captures_lens(Arc::new(capture::Eye {
                main: Arc::new(move |step| {
                    let _ = views.run_on_main_thread(step);
                }),
                own: app.config().build.dev_url.clone().filter(|_| tauri::is_dev()),
            }));
            // What the phone's channel may go by here: on Linux the desktop says.
            thread::spawn(presence::learn);

            // The tabs whose holders a Pitwall before this one left running come back first, so
            // that the cleanup of processes after it leaves their sessions alone.
            core.reattach_holders();
            core.try_holders();
            core.reap_orphans();
            core.record_app("start");
            // The team radio's endpoint, when it is on.
            core.radio_start();
            // The command line's line, when the `pitwall` command is installed.
            core.cli_start();
            core.cli_links_start();
            // The phone app's door, when Settings › Telefon has it on; it reads the fuel as the
            // Fuel page has it, and a phone's voice take is written down by the chat's whisper.
            {
                let handle = app.handle().clone();
                core.phone_set_fuel(Box::new(move || handle.try_state::<AppState>().map(|state| serde_json::to_value(state.fuel.view()).unwrap_or_default()).unwrap_or_default()));
            }
            core.phone_set_ear(Arc::new(ear));
            core.phone_door_follow();
            // The agents that are on but Claude: their watches start (`core/agents.rs`).
            core.agents_changed();
            // After a restart for an update: the servers, tabs and Claude sessions it closed.
            let restored = core.restore();
            // After a quit: what was open, put back or offered as Settings says.
            core.resume_start(restored.is_some());
            core.discovery_over();
            // Not after that restart: what ran came back, and what was stopped stays stopped.
            if restored.is_none() {
                core.start_launch_teams();
            }

            // The login item points at whichever binary registered it; re-register from the
            // installed app so it never launches a stale or dev build. An agent written before it
            // named Pitwall's bundle gets the name here too (`login_item`).
            if is_bundled() && core.settings().launch_at_login {
                let _ = login_item::set(app.handle(), true);
            }
            let settings = core.settings();
            #[cfg(target_os = "linux")]
            desk::start(app.handle());
            // The quick switcher's and the mini tower's, each on its own.
            shortcuts::resume(app.handle(), &core);
            apply_theme(app.handle(), &settings.theme);
            // The popover and the switcher never bring Pitwall to the front, not even while they
            // are made (`tray::without_activating`).
            #[cfg(target_os = "macos")]
            tray::guard_activation();
            // The popover opens from the icon. Linux delivers no clicks on it (the tray has a
            // menu there instead), so it is made only on macOS and Windows.
            #[cfg(not(target_os = "linux"))]
            let _ = windows::get_or_create(app.handle(), POPOVER);
            tray::create(app.handle())?;
            // ⌘Q asks what is still open first, as the popover's quit button does (`flag.rs`).
            #[cfg(target_os = "macos")]
            flag::own_quit_item(app.handle());
            // AppKit's own quit (the Dock's, a logout) asks about unsaved files too (`unsaved.rs`).
            #[cfg(target_os = "macos")]
            unsaved::hold_terminate(app.handle());
            #[cfg(target_os = "macos")]
            tray::hide_popover_on_outside_click(app.handle());
            // The main window and the switcher are made on first use (`windows`).
            windows::setup(app.handle());
            // The mini tower comes back as it was left: shown or not, and where.
            tower::sync(app.handle());

            // One loop for everything periodic: commands and peers every second, heartbeat and
            // Claude every 5 s, health every 30 s.
            thread::spawn(move || {
                let mut tick: u64 = 0;
                loop {
                    core.tick(tick);
                    tick += 1;
                    thread::sleep(Duration::from_secs(1));
                }
            });

            // Opened by hand, the window comes up; at login the app stays in the menu bar.
            if !std::env::args().any(|arg| arg == AUTOSTART_ARG) {
                tray::show_main(app.handle());
            }
            if let Some(restored) = &restored {
                update::restored(app.handle(), restored);
            }
            // A link that started the app came before there was anything to answer it. A restart for
            // an update starts the app with the same words: its link was answered before it.
            if let Some(link) = own_link().filter(|_| restored.is_none()) {
                open_link(app.handle(), &link);
            }
            for url in std::mem::take(&mut *early_links()) {
                open_link(app.handle(), &url);
            }
            // Another binary's Pitwall that starts may ask for the sessions from now on.
            handover::listen(app.handle(), &app.path().app_config_dir()?);

            Ok(())
        })
        .on_window_event(|window, event| match event {
            // The popover behaves like a menu: it goes away when it loses focus (and, on macOS, at
            // any click outside Pitwall: `tray::hide_popover_on_outside_click`).
            WindowEvent::Focused(false) if window.label() == POPOVER => tray::hide_popover(window.app_handle()),
            // Its fuel, as the window's sidebar's.
            WindowEvent::Focused(true) if window.label() == POPOVER => {
                if let Some(state) = window.app_handle().try_state::<AppState>() {
                    state.fuel.looked(window.app_handle());
                }
            }
            // It sizes itself to its content; above a taskbar it grows upwards, away from the icon.
            #[cfg(windows)]
            WindowEvent::Resized(_) if window.label() == POPOVER => tray::keep_popover_by_icon(window.app_handle()),
            // The search goes away the moment it loses the keyboard: a click outside, another app.
            WindowEvent::Focused(_focused) if window.label() == SWITCHER => {
                #[cfg(debug_assertions)]
                eprintln!("[pitwall] switcher focused={_focused}");
                if !_focused {
                    let _ = window.hide();
                    windows::tell(window.app_handle(), SWITCHER, false);
                }
            }
            // Nor does it stay up behind Pitwall's window once that window has the keyboard.
            WindowEvent::Focused(true) if window.label() == MAIN => {
                #[cfg(windows)]
                windows::main_minimized(window);
                // The sidebar's fuel: read again if Claude worked since it was read.
                if let Some(state) = window.app_handle().try_state::<AppState>() {
                    state.fuel.looked(window.app_handle());
                }
                if let Some(switcher) = window.app_handle().get_webview_window(SWITCHER) {
                    if switcher.is_visible().unwrap_or(false) {
                        let _ = windows::hide(&switcher);
                    }
                }
            }
            // Minimised or brought back, its page is told so on Windows, where WebView2 isn't.
            #[cfg(windows)]
            WindowEvent::Moved(_) | WindowEvent::Resized(_) if window.label() == MAIN => windows::main_minimized(window),
            // Closing the window only hides it; the app lives in the menu bar. The Dock icon stays
            // while the terminals' window is up.
            WindowEvent::CloseRequested { api, .. } if window.label() == MAIN => {
                api.prevent_close();
                let _ = window.hide();
                windows::tell(window.app_handle(), MAIN, false);
                if !terminals::up(window.app_handle()) && !canvas::up(window.app_handle()) {
                    tray::set_dock_visible(window.app_handle(), false);
                }
            }
            // The terminals' window closes as asked, and the panel goes back where it stood.
            WindowEvent::CloseRequested { .. } if window.label() == TERMINALS => terminals::closing(window.app_handle()),
            WindowEvent::Destroyed if window.label() == TERMINALS => {
                windows::forget(TERMINALS);
                // The tabs its panel showed are shown by it no more (`set_tabs_shown`).
                if let Some(state) = window.app_handle().try_state::<AppState>() {
                    state.core.tabs_window_gone(TERMINALS);
                }
            }
            // Where it is left is where it comes back.
            WindowEvent::Moved(_) | WindowEvent::Resized(_) if window.label() == TERMINALS => terminals::frame_changed(window.app_handle()),
            // The canvases' window is put away: what is picked in it and not sent stays in its page.
            WindowEvent::CloseRequested { api, .. } if window.label() == CANVAS => {
                api.prevent_close();
                canvas::hide(window.app_handle());
            }
            WindowEvent::Destroyed if window.label() == CANVAS => windows::forget(CANVAS),
            WindowEvent::Moved(_) | WindowEvent::Resized(_) if window.label() == CANVAS => canvas::frame_changed(window.app_handle()),
            // Where the mini tower is left is where it comes back (`tower.rs`).
            WindowEvent::Moved(_) | WindowEvent::Resized(_) if window.label() == tower::LABEL => tower::frame_changed(window.app_handle()),
            // Folders dropped on the window become projects. On the window only: the mini tower
            // stands over everything else, where a folder on its way somewhere may be let go.
            WindowEvent::DragDrop(DragDropEvent::Drop { paths, .. }) if window.label() == MAIN => {
                if let Some(state) = window.app_handle().try_state::<AppState>() {
                    for path in paths.iter().filter(|p| p.is_dir()) {
                        let _ = state.core.add_project(&path.to_string_lossy());
                    }
                }
            }
            _ => {}
        })
        .invoke_handler(gated(tauri::generate_handler![
            commands::get_state,
            commands::get_output,
            commands::pick_folder,
            commands::add_project,
            commands::pick_projects_dir,
            commands::clear_projects_dir,
            commands::project_folders,
            commands::open_url,
            commands::copy_text,
            commands::link_suggestions,
            commands::extension_status,
            commands::open_extension_page,
            commands::installed_editors,
            commands::notification_access,
            commands::notification_test,
            commands::notification_settings,
            commands::day_summary,
            commands::claude_sessions,
            commands::claude_history,
            commands::claude_past,
            commands::resume_claude,
            commands::claude_last_message,
            commands::last_request,
            commands::continue_at_refill,
            commands::continue_now,
            commands::continue_let_go,
            commands::play_sound,
            commands::custom_sound_pick,
            commands::custom_sound_remove,
            commands::open_terminal,
            commands::terminal_shells,
            commands::take_first_job,
            commands::open_sudo_settings,
            commands::admin_not_restored_seen,
            commands::rename_terminal,
            commands::pin_terminal,
            commands::wake_rest,
            commands::set_terminal_layout,
            commands::set_panes_height,
            commands::set_terminal_place,
            commands::set_terminal_card,
            commands::panel_state,
            commands::keep_panel_state,
            commands::panel_ask,
            commands::set_terminals_on_top,
            commands::write_terminal,
            commands::send_to_tabs,
            commands::resize_terminal,
            commands::close_terminal,
            commands::open_chat,
            commands::chat_send,
            commands::assistant_open,
            commands::assistant_send,
            commands::assistant_clear,
            commands::assistant_set,
            commands::assistant_answer,
            commands::assistant_warm,
            commands::assistant_unwatch,
            commands::assistant_undo,
            commands::assistant_card_details,
            commands::assistant_always,
            commands::assistant_notice_seen,
            commands::assistant_past,
            commands::assistant_resume,
            commands::assistant_cost,
            commands::account_uses,
            commands::chat_answer,
            commands::chat_interrupt,
            commands::chat_control,
            commands::plugins_installed,
            commands::plugins_find,
            commands::plugins_forget,
            commands::plugin_details,
            commands::plugin_act,
            commands::plugin_options,
            commands::plugin_save_options,
            commands::marketplaces,
            commands::marketplace_act,
            commands::chat_buffer,
            commands::chat_older,
            commands::chat_pictures,
            commands::chat_to_terminal,
            commands::tab_move_account,
            commands::chat_restart,
            commands::chat_shell,
            commands::chat_shell_stop,
            commands::chat_export,
            commands::chat_pick_dir,
            commands::chat_trust,
            commands::chat_bookmarks,
            commands::chat_bookmark,
            commands::chat_terminal_text,
            commands::set_chat_settings,
            commands::set_chat_examples,
            commands::voice_status,
            commands::voice_download,
            commands::voice_download_cancel,
            commands::voice_delete,
            commands::voice_start,
            commands::voice_by_itself,
            commands::voice_stop,
            commands::voice_cancel,
            commands::voice_privacy,
            commands::calendar_view,
            commands::calendar_set_on,
            commands::calendar_pick,
            commands::calendar_option,
            commands::calendar_join,
            commands::calendar_privacy,
            commands::hosts_view,
            commands::bitbucket_connect,
            commands::bitbucket_disconnect,
            commands::hosts_option,
            commands::hosts_project,
            commands::hosts_hide,
            commands::hosts_refresh,
            commands::hosts_log,
            commands::hosts_open,
            commands::hosts_copy_pr,
            commands::hosts_card,
            commands::sessions_meta,
            commands::set_sessions_meta,
            commands::terminal_buffer,
            commands::conpty_bundled,
            commands::set_tabs_shown,
            commands::board_state,
            commands::laps_state,
            commands::lap_save,
            commands::lap_delete,
            commands::lap_switch,
            commands::lap_pause,
            commands::lap_run_now,
            commands::lap_skip_next,
            commands::lap_stop,
            commands::lap_day_off,
            commands::lap_day_on,
            commands::lap_preview,
            commands::lap_pick_folder,
            commands::lap_calendar,
            commands::lap_day,
            commands::lap_runs,
            commands::lap_summaries,
            commands::lap_result,
            commands::lap_terminal,
            commands::lap_terminal_left,
            commands::lap_read,
            commands::lap_reorder,
            commands::lap_duplicate,
            commands::lap_read_all,
            commands::lap_reveal,
            commands::board_add,
            commands::board_edit,
            commands::board_image,
            commands::board_move,
            commands::board_delete,
            commands::board_rehome,
            commands::board_give,
            commands::board_link,
            commands::captures,
            commands::capture_picture,
            commands::capture_again,
            commands::capture_open,
            commands::capture_send,
            commands::capture_means,
            commands::capture_try,
            commands::capture_sign_in,
            commands::capture_forget,
            commands::set_favourite,
            commands::remove_project,
            commands::act,
            commands::open_browser,
            commands::open_editor,
            commands::open_claude,
            commands::reveal_claude,
            commands::mark_seen,
            commands::mark_session_seen,
            commands::set_settings,
            commands::set_project_settings,
            commands::work_folder,
            commands::pick_work_folder,
            commands::reorder,
            commands::set_board_scope,
            commands::set_board_view,
            commands::set_favourites_only,
            commands::set_files_preview,
            commands::set_projects_column,
            commands::set_terminal_start,
            commands::set_shortcut,
            commands::waiting_shortcut,
            commands::waiting_shortcut_on,
            commands::suspend_shortcut,
            commands::resume_shortcut,
            commands::show_switcher,
            commands::run_command,
            commands::stop_command,
            commands::skip_held,
            commands::resolve_address,
            commands::open_window,
            commands::hide_popover,
            commands::hide_switcher,
            commands::window_ready,
            commands::fuel_state,
            commands::refresh_fuel,
            commands::account_use,
            commands::account_rename,
            commands::account_remove,
            commands::account_set_sync,
            commands::account_reveal,
            commands::account_folder,
            commands::account_pick_folder,
            commands::account_login,
            commands::account_login_cancel,
            commands::account_renew,
            commands::claude_login_ends,
            commands::account_sync,
            commands::account_sync_plan,
            commands::deps_state,
            commands::deps_check,
            commands::deps_install,
            commands::deps_migrate,
            commands::deps_scan,
            commands::deps_scan_details,
            commands::disk_state,
            commands::disk_measure,
            commands::disk_clean,
            commands::install_claude_hook,
            commands::uninstall_claude_hook,
            commands::update_state,
            commands::update_check,
            commands::update_plan,
            commands::update_install,
            commands::open_link,
            commands::team_create,
            commands::team_rename,
            commands::team_delete,
            commands::team_projects,
            commands::team_order,
            commands::team_launch,
            commands::team_clickup,
            commands::team_start,
            commands::team_stop,
            commands::discover_projects,
            commands::add_projects,
            commands::dismiss_suggestion,
            commands::set_onboarded,
            commands::whats_new,
            commands::whats_new_seen,
            commands::resume_restore,
            commands::resume_dismiss,
            commands::backup_export,
            commands::day_export_preview,
            commands::day_export,
            commands::day_export_reveal,
            commands::backup_pick,
            commands::backup_import,
            commands::missing_projects,
            commands::rehome_project,
            commands::forget_project,
            commands::quit,
            commands::phone_config,
            commands::phone_set,
            commands::phone_test,
            commands::clickup_view,
            commands::clickup_connect,
            commands::clickup_disconnect,
            commands::clickup_set_on,
            commands::clickup_lists,
            commands::clickup_statuses,
            commands::clickup_tasks,
            commands::clickup_task,
            commands::clickup_take,
            commands::clickup_add,
            commands::clickup_link,
            commands::clickup_unlink,
            commands::clickup_retry,
            commands::clickup_open,
            commands::clickup_create,
            commands::clickup_create_again,
            commands::clickup_create_drop,
            commands::clickup_check,
            commands::clickup_check_pick,
            commands::clickup_attach,
            commands::clickup_details,
            commands::clickup_set_news,
            commands::clickup_view_task,
            commands::clickup_choices,
            commands::clickup_change,
            commands::clickup_subtask_add,
            commands::clickup_subtask_delete,
            commands::clickup_check_change,
            commands::clickup_talk,
            commands::clickup_replies,
            commands::clickup_say,
            commands::clickup_said_edit,
            commands::clickup_said_delete,
            commands::clickup_said_resolve,
            commands::clickup_files_pick,
            commands::clickup_file_show,
            commands::clickup_file_open,
            commands::clickup_words_take,
            commands::clickup_words_keep,
            commands::clickup_draft,
            commands::clickup_draft_cancel,
            commands::phone_topic,
            commands::quiet_start,
            commands::quiet_end,
            commands::quiet_option,
            commands::quiet_hours,
            commands::notify_event,
            commands::notify_long_turn,
            commands::mute_project,
            commands::missed_open,
            commands::missed_clear,
            commands::radio_tools,
            commands::radio_state,
            commands::radio_set,
            commands::radio_tool,
            commands::radio_tools_all,
            commands::radio_calls,
            commands::open_reference,
            commands::explorer_list,
            commands::explorer_read,
            commands::explorer_image,
            commands::explorer_status,
            commands::explorer_diff,
            commands::explorer_files,
            commands::explorer_grep,
            commands::explorer_reveal,
            commands::reveal_folder,
            commands::explorer_log,
            commands::explorer_commit,
            commands::explorer_commit_diff,
            commands::explorer_stamps,
            commands::explorer_save,
            commands::explorer_create,
            commands::explorer_rename,
            commands::explorer_duplicate,
            commands::explorer_trash,
            commands::files_unsaved,
            commands::files_unsaved_shown,
            commands::files_quit_answer,
            commands::flag_state,
            commands::flag_set,
            commands::flag_shown,
            commands::flag_keep,
            commands::flag_quit,
            commands::flag_quit_keep,
            commands::flag_stop_all,
            commands::flag_terminal,
            commands::flag_board,
            commands::tower_show,
            commands::tower_option,
            commands::tower_form,
            commands::tower_shortcut,
            commands::tower_fit,
            commands::desk_view,
            commands::switcher_fit,
            commands::cli_state,
            commands::phone_status,
            commands::phone_door_set,
            commands::phone_pair_start,
            commands::phone_pair_answer,
            commands::phone_pair_cancel,
            commands::phone_device_set,
            commands::phone_device_voice,
            commands::phone_device_names,
            commands::phone_device_remove,
            commands::phone_cut,
            commands::phone_rekey,
            commands::cli_install,
            commands::cli_remove,
            commands::cli_links,
            commands::cli_copy_link,
            commands::last_looked,
            commands::board_schedule,
            commands::second_eyes,
            commands::second_eye_read,
            commands::second_eye_stop,
            commands::second_eye_send,
            commands::second_eye_again,
            commands::second_eye_told,
            commands::board_unschedule,
            commands::board_give_now,
            commands::night_state,
            commands::night_estimates,
            commands::night_start,
            commands::night_stopping,
            commands::night_end,
            commands::night_drop,
            commands::night_seen,
            commands::install_codex_hook,
            commands::uninstall_codex_hook,
            commands::install_antigravity_hook,
            commands::uninstall_antigravity_hook,
            commands::agent_models,
            commands::agent_radio_state,
            commands::agent_radio_set,
            commands::resume_antigravity,
            commands::check_codex_hook,
            commands::codex_past,
            commands::resume_codex,
            commands::agent_set_on,
            commands::agent_set_fuel,
            commands::agent_told,
            commands::look_for_agents,
            commands::agent_details,
            commands::codex_radio_state,
            commands::codex_radio_set,
            commands::mail_view,
            commands::mail_set_on,
            commands::mail_option,
            commands::mail_preset,
            commands::mail_account_add_imap,
            commands::mail_account_add_oauth,
            commands::mail_oauth_cancel,
            commands::mail_account_edit,
            commands::mail_account_password,
            commands::mail_account_renew,
            commands::mail_account_retry,
            commands::mail_account_remove,
            commands::mail_folders,
            commands::mail_list,
            commands::mail_list_more,
            commands::mail_open,
            commands::mail_images,
            commands::mail_links,
            commands::mail_attachment_save,
            commands::mail_attachment_reveal,
            commands::mail_mark,
            commands::mail_archive,
            commands::mail_trash,
            commands::mail_move,
            commands::mail_undo,
            commands::mail_mark_all,
            commands::mail_unsubscribe,
            commands::mail_attachments_save_all,
            commands::mail_contacts,
            commands::mail_agent_digest,
            commands::mail_attach_pick,
            commands::mail_forward_take,
            commands::mail_send,
            commands::mail_send_now,
            commands::mail_send_undo,
            commands::mail_attach_keep,
            commands::mail_attach_drop,
            commands::mail_outbox,
            commands::mail_outbox_park,
            commands::mail_outbox_drop,
            commands::mail_draft_save,
            commands::mail_draft_open,
            commands::mail_draft_discard,
            commands::mail_bind,
            commands::mail_unbind,
            commands::mail_rule_add,
            commands::mail_rule_remove,
            commands::mail_bonds_forget,
            commands::mail_card,
            commands::mail_card_open,
            commands::mail_agent_draft,
            commands::mail_agent_cancel,
            commands::gchat_set_on,
            commands::gchat_option,
            commands::gchat_client_set,
            commands::gchat_client_remove,
            commands::gchat_sign_in,
            commands::gchat_sign_out,
            commands::gchat_open,
            commands::gchat_talk,
            commands::gchat_older,
            commands::gchat_thread,
            commands::gchat_read,
            commands::gchat_read_all,
            commands::gchat_read_thread,
            commands::gchat_feed,
            commands::gchat_edit,
            commands::gchat_delete,
            commands::gchat_react,
            commands::gchat_reactors,
            commands::gchat_send,
            commands::gchat_retry,
            commands::gchat_discard,
            commands::gchat_attach_bytes,
            commands::gchat_media,
            commands::gchat_gif,
            commands::gchat_photo,
            commands::gchat_info,
            commands::gchat_space_edit,
            commands::gchat_member_add,
            commands::gchat_member_role,
            commands::gchat_member_remove,
            commands::gchat_leave,
            commands::gchat_space_tell,
            commands::gchat_pins,
            commands::gchat_pin,
            commands::gchat_shared,
            commands::gchat_space_new,
            commands::gchat_talk_with,
            commands::gchat_people,
            commands::gchat_names_in,
            commands::gchat_section,
            commands::gchat_status,
            commands::gchat_emojis,
            commands::gchat_emoji_new,
            commands::gchat_emoji_remove,
            commands::gchat_meet,
            commands::gchat_drive,
            commands::gchat_bind,
            commands::gchat_unbind,
            commands::gchat_answer,
            commands::gchat_draft,
            commands::gchat_view,
            commands::gchat_side,
            commands::gchat_watch,
            commands::gchat_sign_in_cancel,
            commands::gchat_outbox,
            commands::gchat_attach_keep,
            commands::gchat_attach_drop,
            commands::gchat_attach_picture,
            commands::gchat_page,
            commands::gchat_asks,
            commands::gchat_ask_picture,
            commands::gchat_draft_cancel,
            commands::gchat_search,
            commands::gchat_attach_pick,
            commands::gchat_file_save,
            commands::gchat_file_reveal,
            commands::canvas_window,
            commands::canvas_toggle,
            commands::canvas_pass,
            commands::canvas_open,
            commands::canvas_stamps,
            commands::canvas_page_close,
            commands::canvas_send,
            commands::canvas_let_go,
            commands::canvas_resume,
            commands::canvas_copy,
            commands::canvas_put_away,
            commands::canvas_gone,
            commands::canvas_dismiss,
            commands::canvas_link,
            commands::canvas_browser,
            commands::canvas_hide,
        ]))
        .build(tauri::generate_context!())
        .expect("error while building tauri application");

    app.run(|app, event| match event {
        RunEvent::Exit => {
            if let Some(state) = app.try_state::<AppState>() {
                // Where the mini tower and the terminals' window were left, should that not be
                // written yet.
                tower::flush(&state.core);
                terminals::flush(&state.core);
                canvas::flush(&state.core);
                // What is open, for the next start; then every server goes.
                state.core.save_last_session();
                state.core.dispose();
                if let Ok(config) = app.path().app_config_dir() {
                    handover::forget(&config);
                }
                // An update that waits goes in on the way out; a restart for it took it already.
                state.update.install_on_quit();
            }
        }
        // Opening the app again (Finder, Dock, Spotlight) while it runs brings the window up; the
        // reopen macOS sends behind a click on a notification doesn't (the click went elsewhere).
        #[cfg(target_os = "macos")]
        RunEvent::Reopen { .. } => {
            if !notify::reopened_by_click() {
                tray::show_main(app);
            }
        }
        // `pitwall://` links, from whatever opened them: each is the core's to answer or not.
        #[cfg(target_os = "macos")]
        RunEvent::Opened { urls } => {
            for url in urls {
                open_link(app, url.as_str());
            }
        }
        _ => {}
    });
}

#[cfg(test)]
mod link_tests {
    use super::link_in;

    /// Any page can have the app started with a link: it is the one word beside the program, or
    /// nothing of it is read, so no flag of the app's ever comes in with one.
    #[test]
    fn a_link_is_a_starts_only_word() {
        let read = |words: &[&str]| link_in(&std::iter::once("pitwall").chain(words.iter().copied()).map(str::to_string).collect::<Vec<_>>());
        let is = |link: &str| Some(link.to_string());

        assert_eq!(read(&["pitwall://start?project=web"]), is("pitwall://start?project=web"));
        // As Windows writes the address.
        assert_eq!(read(&["pitwall://show/"]), is("pitwall://show"));
        assert_eq!(read(&["pitwall://start/?project=my%20web"]), is("pitwall://start?project=my%20web"));
        // Only that slash: the rest stays what is no link (`scheme::parse`).
        for link in ["pitwall://start/web", "pitwall://show//", "pitwall:///", "pitwall:show/", "pitwall://start?project=a/"] {
            assert_eq!(read(&[link]), is(link));
        }
        for words in [&[][..], &["--autostart"], &["status"], &["pitwall://show", "--uninstall-cleanup"], &["--mcp", "pitwall://show"], &["https://show"]] {
            assert_eq!(read(words), None, "{words:?}");
        }
    }
}
