//! Everything the UI may do. The UI never spawns processes or touches files itself.

use tauri::{AppHandle, State};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

use crate::core::{Action, ClickUpFailure, Origin, Snapshot};
use crate::i18n::t;
use crate::settings::{ProjectSettings, Settings};
use crate::{apply_shortcut, tray, AppState, POPOVER, SWITCHER};
use tauri::Manager;

#[tauri::command]
pub fn get_state(state: State<'_, AppState>) -> Snapshot {
    state.core.snapshot()
}

/// The dev server's output, or a custom command's when `job` is its id.
#[tauri::command]
pub fn get_output(state: State<'_, AppState>, path: String, job: Option<String>) -> Vec<String> {
    match job {
        Some(id) => state.core.command_output(&path, &id),
        None => state.core.output(&path),
    }
}

#[tauri::command]
pub fn run_command(state: State<'_, AppState>, path: String, id: String) {
    let core = state.core.clone();
    std::thread::spawn(move || core.run_command(&path, &id));
}

#[tauri::command]
pub fn stop_command(state: State<'_, AppState>, path: String, id: String) {
    let core = state.core.clone();
    std::thread::spawn(move || core.stop_command(&path, &id));
}

/// A command that started with its server and waits for the user, skipped: nothing runs.
#[tauri::command]
pub fn skip_held(state: State<'_, AppState>, path: String, id: String) {
    state.core.skip_held(&path, &id);
}

/// The address "Open in browser" would open, to show it on the dev server row. Off the main
/// thread, as the project's `.env` is read for it.
#[tauri::command]
pub async fn resolve_address(app: AppHandle, path: String) -> Option<String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || {
        let local = core.snapshot().projects.into_iter().find(|p| p.path == path).and_then(|p| p.url);
        core.resolve_url(&path, local)
    })
    .await
    .ok()
    .flatten()
}

/// Folder picker; the chosen folder becomes a project. It opens in the projects folder when one
/// is set.
#[tauri::command]
pub fn pick_folder(app: AppHandle, state: State<'_, AppState>) {
    let core = state.core.clone();
    let mut dialog = app.dialog().file().set_title(t!("common.addProject"));

    if let Some(dir) = core.settings().projects_dir.filter(|dir| std::path::Path::new(dir).is_dir()) {
        dialog = dialog.set_directory(dir);
    }

    dialog.pick_folder(move |folder| {
        if let Some(path) = folder.and_then(|f| f.into_path().ok()) {
            let _ = core.add_project(&path.to_string_lossy());
        }
    });
}

/// Folder picker for the projects folder the quick switcher falls back to.
#[tauri::command]
pub fn pick_projects_dir(app: AppHandle, state: State<'_, AppState>) {
    let core = state.core.clone();

    app.dialog().file().set_title(t!("core.dialog.projectsFolder")).pick_folder(move |folder| {
        if let Some(path) = folder.and_then(|f| f.into_path().ok()) {
            core.set_projects_dir(Some(path.to_string_lossy().into_owned()));
        }
    });
}

#[tauri::command]
pub fn clear_projects_dir(state: State<'_, AppState>) {
    state.core.set_projects_dir(None);
}

#[tauri::command]
pub fn project_folders(state: State<'_, AppState>) -> Vec<crate::core::Folder> {
    state.core.project_folders()
}

/// Opens one of a project's links; a tab that already shows it comes forward. Only web and mail
/// addresses open.
#[tauri::command]
pub fn open_url(app: AppHandle, state: State<'_, AppState>, url: String) -> Result<(), String> {
    // A refused link leaves the popover where it is.
    if crate::links::normalize(&url).is_some() {
        step_aside(&app);
    }
    state.core.open_url(&url)
}

#[tauri::command]
pub fn copy_text(app: AppHandle, text: String) {
    crate::copy_text(&app, text);
}

/// Addresses the project names itself (git remote, `.env`, `package.json`), offered as links.
#[tauri::command]
pub async fn link_suggestions(app: AppHandle, path: String) -> Vec<crate::links::LinkSuggestion> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || crate::links::suggestions(&path, core.work_dir(&path).as_deref())).await.unwrap_or_default()
}

/// Whether `editor` (as in Settings) has Pitwall for VS Code.
#[tauri::command]
pub fn extension_status(editor: String) -> crate::extension::ExtensionStatus {
    crate::extension::status(&editor)
}

/// Where to get Pitwall for VS Code for `editor`: its page in the editor, or in the browser. An
/// editor's link that nothing here opens (an editor removed since) falls back to the browser.
#[tauri::command]
pub fn open_extension_page(app: AppHandle, editor: String) -> Result<(), String> {
    let page = crate::extension::page(&editor);
    let web = crate::extension::web_page(&editor);
    if app.opener().open_url(&page, None::<&str>).is_ok() || (page != web && app.opener().open_url(web, None::<&str>).is_ok()) {
        return Ok(());
    }
    Err(t!("core.error.extensionPage"))
}

/* ---------- the first run's last step: the editors here, and notifications ---------- */

/// Which of the editors Settings offers are on this machine, in Settings' order.
#[tauri::command]
pub async fn installed_editors() -> Result<Vec<&'static str>, String> {
    tauri::async_runtime::spawn_blocking(crate::extension::installed_editors).await.map_err(|error| error.to_string())
}

/// Whether the system lets Pitwall post notifications, asked of it now: `allowed`, `off`,
/// `notAsked`, `borrowed` (a dev build posts as another app, whose permission it is) or `unknown`.
#[tauri::command]
pub async fn notification_access() -> Result<&'static str, String> {
    tauri::async_runtime::spawn_blocking(crate::notify::access).await.map_err(|error| error.to_string())
}

/// "Send a test": one banner through the door (`Core::test_banner`) once the system lets Pitwall
/// post (macOS asks first when it never had an answer). What it allows then comes back.
#[tauri::command]
pub async fn notification_test(app: AppHandle) -> Result<&'static str, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    let tested = move || {
        if crate::notify::ask() {
            core.test_banner();
        }
        crate::notify::access()
    };
    tauri::async_runtime::spawn_blocking(tested).await.map_err(|error| error.to_string())
}

/// The system's notification settings, at the entry whose permission it is.
#[tauri::command]
pub fn notification_settings(app: AppHandle) -> Result<(), String> {
    let url = crate::notify::settings_url(&app.config().identifier).ok_or("no notification settings here")?;
    app.opener().open_url(url, None::<&str>).map_err(|error| error.to_string())
}

/// Settings' preview of a notification sound.
#[tauri::command]
pub fn play_sound(app: AppHandle, id: String) {
    crate::play_sound(&app, id);
}

/// A sound file picked in the system's dialog, added to the user's own sounds; None when the
/// dialog was cancelled. The page never names a path.
#[tauri::command]
pub async fn custom_sound_pick(app: AppHandle) -> Result<Option<crate::settings::CustomSound>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let picked = app.dialog().file().set_title(t!("core.dialog.soundOpen")).add_filter(t!("core.dialog.soundFilter"), crate::sound_file::EXTENSIONS).blocking_pick_file();
        let Some(file) = picked.and_then(|file| file.into_path().ok()) else {
            return Ok(None);
        };
        state.core.custom_sound_add(&file).map(Some)
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Takes one of the user's own sounds out, its file with it.
#[tauri::command]
pub fn custom_sound_remove(state: State<'_, AppState>, id: String) {
    state.core.custom_sound_remove(&id);
}

/// The day's timeline (`YYYY-MM-DD`; today without one). It asks every project's git, so it
/// runs off the main thread.
#[tauri::command]
pub async fn day_summary(state: State<'_, AppState>, date: Option<String>) -> Result<crate::core::DaySummary, String> {
    let core = std::sync::Arc::clone(&state.core);
    tauri::async_runtime::spawn_blocking(move || core.day_summary(date.as_deref())).await.map_err(|error| error.to_string())
}

/// The Sessions page: every Claude session Pitwall knows of. From the first call on, the main
/// window also gets `sessions` (the same) whenever it changes.
#[tauri::command]
pub async fn claude_sessions(app: AppHandle) -> Result<crate::core::SessionsView, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        state.sessions.ask(&app)
    })
    .await
    .map_err(|error| error.to_string())
}

/// The Sessions page looking back: the sessions of an earlier day (`YYYY-MM-DD`) or of every day
/// there is something kept of (`all`). It goes through Claude Code's log folders, so it runs off
/// the main thread.
#[tauri::command]
pub async fn claude_history(app: AppHandle, period: String) -> Result<crate::core::SessionsView, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.sessions_history(&period)).await.map_err(|error| error.to_string())
}

/// The terminal's history: the sessions of a listed project that open again in its terminals. It
/// goes through Claude Code's log folders, so it runs off the main thread.
#[tauri::command]
pub async fn claude_past(app: AppHandle, path: String) -> Result<Vec<crate::core::PastSession>, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.claude_past(&path)).await.map_err(|error| error.to_string())
}

/// A session of the terminal's history brought up where it runs, or opened again in a new tab of
/// the project's terminals once it has ended.
#[tauri::command]
pub async fn resume_claude(app: AppHandle, path: String, session: String) -> Result<crate::core::Resumed, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.resume_claude(&path, &session)).await.map_err(|error| error.to_string())
}

/// What Claude last said in a session, for its details (the Sessions page's, a board card's):
/// read from its log off the main thread, never kept.
#[tauri::command]
pub async fn claude_last_message(app: AppHandle, session: String) -> Option<String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.last_message(&session)).await.ok().flatten()
}

/// What the user last asked in a session, for the Overview's call of one that finished a while ago:
/// read from its log off the main thread, never kept.
#[tauri::command]
pub async fn last_request(app: AppHandle, session: String) -> Option<String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.last_request(&session)).await.ok().flatten()
}

/// The sessions their usage limit cut go on once it refills (`core/continues.rs`): the moment is
/// the core's own reading, never the window's.
#[tauri::command]
pub fn continue_at_refill(state: State<'_, AppState>, sessions: Vec<String>) -> Result<(), String> {
    match state.core.continue_at_refill(&sessions, |agent, account, cut| state.fuel.refill_after(agent, account, cut)) {
        0 => Err(t!("core.start.noRefill")),
        _ => Ok(()),
    }
}

/// They go on now, with `account` when one is named (each moved to it first). Off the main thread.
#[tauri::command]
pub async fn continue_now(app: AppHandle, sessions: Vec<String>, account: Option<String>) -> Result<(), String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.continue_now(&sessions, account.as_deref())).await.map_err(|error| error.to_string())?.map(|_| ())
}

/// They don't go on by themselves any more.
#[tauri::command]
pub fn continue_let_go(state: State<'_, AppState>, sessions: Vec<String>) {
    state.core.continue_let_go(&sessions);
}

/* ---------- project terminals ---------- */

/// `start`: for an agent's tab, the agent and its model and mode chosen from the "+" menu (a
/// Codex start opens a Codex tab); without it, Claude with the project's own. `account`: for an
/// agent's tab, that agent's account it runs with; without it, the one in use. `shell`: the shell of the
/// list a shell tab runs, by its word (`Shell::parse`; any other is none: the user's own shell,
/// Command Prompt on Windows), never a path or a command line;
/// `elevated`, an administrator's, which waits for Windows' permission: off the main thread.
/// `prompt`: for an agent's tab, its first job (the empty panel's box), handed to the agent as a
/// board card's text is, never written into its command line; a shell tab takes none. `images`:
/// the pictures pasted into that box (`data:` URLs), written by the core and named under it.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn open_terminal(
    app: AppHandle,
    path: String,
    claude: Option<bool>,
    cols: Option<u16>,
    rows: Option<u16>,
    start: Option<StartChoice>,
    shell: Option<String>,
    elevated: Option<bool>,
    account: Option<String>,
    prompt: Option<String>,
    images: Option<Vec<String>>,
) -> Result<crate::core::TerminalOpened, String> {
    use crate::core::TerminalOpened;

    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    let images = images.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || match (claude.unwrap_or(false), start.as_ref().map(StartChoice::gated)) {
        (true, start) => {
            let agent = start.map(|start| start.agent).unwrap_or_default();
            core.open_agent_terminal_with(&path, agent, start, cols.zip(rows), account.as_deref(), prompt, &images).map(|view| TerminalOpened::Tab { view })
        }
        (false, _) => core.open_shell(&path, shell.as_deref().and_then(crate::core::Shell::parse), elevated.unwrap_or(false), cols.zip(rows)),
    })
    .await
    .map_err(|error| error.to_string())?
}

/// The shells the terminal panel's "+" offers, and where an administrator's opens (Windows): asked
/// of the system now, nothing kept.
#[tauri::command]
pub async fn terminal_shells() -> Result<crate::core::TerminalShells, String> {
    tauri::async_runtime::spawn_blocking(crate::core::installed_shells).await.map_err(|error| error.to_string())
}

/// The first job tab `id`'s agent couldn't be given yet (Windows, `core/first_job.rs`), for the
/// clipboard: the user pastes it themselves, and Pitwall gives it no more.
#[tauri::command]
pub fn take_first_job(app: AppHandle, id: u64) -> Option<String> {
    app.state::<AppState>().core.take_first_job(id)
}

/// Windows' settings for sudo (System › For developers), from the panel's line about an
/// administrator's shell that opened in a window of its own: that page, and nothing else.
#[tauri::command]
pub fn open_sudo_settings(app: AppHandle) -> Result<(), String> {
    if !cfg!(windows) {
        return Err("no sudo settings here".into());
    }
    app.opener().open_url("ms-settings:developers", None::<&str>).map_err(|error| error.to_string())
}

/// The terminal panel said that the last quit's or update's administrator's tabs weren't put back.
#[tauri::command]
pub fn admin_not_restored_seen(state: State<'_, AppState>) {
    state.core.admin_not_restored_seen();
}

#[tauri::command]
pub fn rename_terminal(state: State<'_, AppState>, id: u64, name: String) {
    state.core.rename_terminal(id, &name);
}

/// A tab pinned from its menu, or its pin taken off.
#[tauri::command]
pub fn pin_terminal(state: State<'_, AppState>, id: u64, pinned: bool) {
    state.core.pin_terminal(id, pinned);
}

/// The strip under a tab whose session rests was clicked: the session starts again there.
#[tauri::command]
pub fn wake_rest(state: State<'_, AppState>, id: u64) -> bool {
    state.core.wake_rest(id)
}

/// The terminal panel's height for its panes, kept for the next start.
#[tauri::command]
pub fn set_panes_height(state: State<'_, AppState>, height: u32) {
    state.core.set_panes_height(height);
}

/// Where the terminal panel stands: `dock`, `float` or `window`, taking `panel` (its page's
/// state, the UI's own) along; `at`, a point of the screen it was let go at, places its window
/// there. Async, as is every command that can make a window.
#[tauri::command]
pub async fn set_terminal_place(app: AppHandle, mode: String, panel: Option<String>, at: Option<[i32; 2]>) -> Result<(), String> {
    crate::terminals::set_place(&app, &mode, panel, at)
}

/// Where the floating terminal card stands and how large it is: right, bottom, width, height.
#[tauri::command]
pub fn set_terminal_card(state: State<'_, AppState>, card: Option<[i32; 4]>) {
    state.core.set_terminal_card(card);
}

/// The panel's state its window's page starts from; none when nothing was handed over.
#[tauri::command]
pub fn panel_state() -> Option<String> {
    crate::terminals::panel()
}

/// The terminals' window's page leaves its panel's state, for a reload and for the main window
/// when the panel goes back. Only that page may.
#[tauri::command]
pub fn keep_panel_state(window: tauri::WebviewWindow, panel: String) {
    if window.label() == crate::TERMINALS {
        crate::terminals::keep_panel(panel);
    }
}

/// Passes something the main window asks of the panel on to the terminals' window (`ask`,
/// JSON), which comes up with the keyboard when `show`. Async: it can make that window.
#[tauri::command]
pub async fn panel_ask(app: AppHandle, ask: String, show: bool) {
    crate::terminals::ask(&app, &ask, show);
}

/// The terminals' window stays above other windows, or not.
#[tauri::command]
pub fn set_terminals_on_top(app: AppHandle, state: State<'_, AppState>, on: bool) {
    state.core.set_terminals_on_top(on);
    crate::terminals::apply_on_top(&app, on);
}

/// How the panel lays a project's terminals out; none: one at a time.
#[tauri::command]
pub fn set_terminal_layout(state: State<'_, AppState>, path: String, layout: Option<crate::core::TerminalLayout>) {
    state.core.set_terminal_layout(&path, layout);
}

#[tauri::command]
pub fn write_terminal(state: State<'_, AppState>, id: u64, data: String) {
    state.core.write_terminal(id, &data);
}

/// One message to several tabs (the panel's send box): each judged and written to in turn, an
/// agent's Return a moment after its paste. Off the main thread.
#[tauri::command]
pub async fn send_to_tabs(app: AppHandle, ids: Vec<u64>, text: String) -> Result<Vec<crate::core::SendResult>, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.send_to_tabs(&ids, &text)).await.map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn resize_terminal(state: State<'_, AppState>, id: u64, cols: u16, rows: u16) {
    state.core.resize_terminal_here(id, cols, rows);
}

#[tauri::command]
pub fn close_terminal(state: State<'_, AppState>, id: u64) {
    state.core.close_terminal(id);
}

/// The terminal panel's tabs whose content is on screen now in the window that asks, from its
/// page, which hosts a panel (`Core::set_tabs_shown`): each window speaks for itself alone.
#[tauri::command]
pub fn set_tabs_shown(window: tauri::WebviewWindow, state: State<'_, AppState>, ids: Vec<u64>) {
    state.core.set_tabs_shown(window.label(), ids);
}

#[tauri::command]
pub fn terminal_buffer(state: State<'_, AppState>, id: u64) -> crate::core::TerminalBuffer {
    state.core.terminal_buffer(id)
}

/// Whether the terminals run on the ConPTY bundled beside the app (Windows only).
#[tauri::command]
pub fn conpty_bundled() -> bool {
    crate::core::conpty_bundled()
}

/* ---------- the board ---------- */

#[tauri::command]
pub fn board_state(state: State<'_, AppState>) -> Vec<crate::core::Card> {
    state.core.board_state()
}

/// `images`: those pasted into the note, each a `data:` URL. Their files are written, so it runs
/// off the main thread.
#[tauri::command]
pub async fn board_add(app: AppHandle, path: String, title: String, note: String, images: Vec<crate::core::NewImage>) -> Result<crate::core::Card, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.board_add(&path, &title, &note, &images)).await.map_err(|error| error.to_string())?
}

/// `images`: those pasted into the note since the card was saved.
#[tauri::command]
pub async fn board_edit(app: AppHandle, id: String, title: String, note: String, images: Vec<crate::core::NewImage>) -> Result<(), String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.board_edit(&id, &title, &note, &images)).await.map_err(|error| error.to_string())?
}

/// One of a card's images (`[Image #n]` in its note) as a `data:` URL.
#[tauri::command]
pub async fn board_image(app: AppHandle, id: String, n: u32) -> Result<String, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.board_image(&id, n)).await.map_err(|error| error.to_string())?
}

/// `index`: the card's place among `column`'s cards, itself left out.
#[tauri::command]
pub fn board_move(state: State<'_, AppState>, id: String, column: String, index: usize) -> Result<(), String> {
    state.core.board_move(&id, &column, index)
}

#[tauri::command]
pub fn board_delete(state: State<'_, AppState>, id: String) {
    state.core.board_delete(&id);
}

/// Gives a card to Claude. `mode` is `new` or `plan` (a new terminal tab of its project), or
/// `continue`: the session it holds goes on, and no tab opens for one that still runs. It
/// starts a shell and reads the process table, so it runs off the main thread. `start`: the
/// model and the mode chosen for a new session; without it, the project's own.
#[tauri::command]
pub async fn board_give(app: AppHandle, id: String, mode: String, cols: Option<u16>, rows: Option<u16>, start: Option<StartChoice>) -> Result<Option<crate::core::TerminalView>, String> {
    let give = crate::core::Give::parse(&mode).ok_or_else(|| format!("unknown mode: {mode}"))?;
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    let start = start.map(|start| start.gated());
    tauri::async_runtime::spawn_blocking(move || core.board_give_with(&id, give, start, cols.zip(rows))).await.map_err(|error| error.to_string())?
}

/// Every card of the folder `from` goes to the listed project `to`.
#[tauri::command]
pub fn board_rehome(state: State<'_, AppState>, from: String, to: String) -> Result<(), String> {
    state.core.board_rehome(&from, &to)
}

/// Hands a card to a Claude session that already runs.
#[tauri::command]
pub async fn board_link(app: AppHandle, id: String, session: String) -> Result<(), String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.board_link(&id, &session)).await.map_err(|error| error.to_string())?
}

/// The pictures of the cards' pages from before and after their work ("Önce / Sonra").
#[tauri::command]
pub fn captures(state: State<'_, AppState>) -> Vec<crate::core::CaptureView> {
    state.core.captures()
}

/// One of them, as a `data:` address.
#[tauri::command]
pub async fn capture_picture(app: AppHandle, card: String, at: usize, which: crate::core::CaptureWhich) -> Result<Option<String>, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.capture_picture(&card, at, which)).await.map_err(|error| error.to_string())
}

/// Takes a card's later pictures once more.
#[tauri::command]
pub fn capture_again(state: State<'_, AppState>, card: String) {
    state.core.capture_again(&card);
}

/// Opens a card's page in the browser; else why not.
#[tauri::command]
pub async fn capture_open(app: AppHandle, card: String, at: usize) -> Result<Option<crate::capture::Why>, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.capture_open(&card, at).err()).await.map_err(|error| error.to_string())
}

/// Gives the card's session the marked picture and the note.
#[tauri::command]
pub async fn capture_send(app: AppHandle, card: String, at: usize, image: String, note: String) -> Result<crate::core::CaptureSent, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.capture_send(&card, at, &image, &note)).await.map_err(|error| error.to_string())?
}

/// What a project's dialog may offer on this computer.
#[tauri::command]
pub fn capture_means(state: State<'_, AppState>, path: String) -> crate::core::CaptureMeans {
    state.core.capture_means(&path)
}

/// Opens each page once, keeping nothing: what it gave.
#[tauri::command]
pub async fn capture_try(app: AppHandle, path: String, wanted: crate::settings::ProjectCapture) -> Result<Vec<crate::core::CaptureTry>, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.capture_try(&path, wanted)).await.map_err(|error| error.to_string())
}

/// The window the user signs in at for the project's captures, until they close it; else why it
/// couldn't be opened.
#[tauri::command]
pub async fn capture_sign_in(app: AppHandle, path: String, page: String) -> Result<Option<crate::capture::Why>, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.capture_sign_in(&path, &page).err()).await.map_err(|error| error.to_string())
}

/// Deletes that sign-in; false when something of it is still there.
#[tauri::command]
pub async fn capture_forget(app: AppHandle, path: String) -> Result<bool, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.capture_forget(&path)).await.map_err(|error| error.to_string())
}

/// A folder of the projects folder added from the quick switcher: listed, not starred.
#[tauri::command]
pub fn add_project(state: State<'_, AppState>, path: String) -> Result<(), String> {
    state.core.add_unstarred(&path)
}

#[tauri::command]
pub fn set_favourite(state: State<'_, AppState>, path: String, on: bool) {
    state.core.set_favourite(&path, on);
}

/// "Remove from Pitwall" on a row.
#[tauri::command]
pub fn remove_project(state: State<'_, AppState>, path: String) {
    state.core.remove_project(&path);
}

#[tauri::command]
pub fn act(state: State<'_, AppState>, path: String, action: String) -> Result<(), String> {
    let action = Action::parse(&action).ok_or_else(|| format!("unknown action: {action}"))?;
    state.core.act(&path, action, Origin::User);
    Ok(())
}

/// Off the main thread, as the project's `.env` is read for the address.
#[tauri::command]
pub fn open_browser(app: AppHandle, state: State<'_, AppState>, path: String) {
    step_aside(&app);
    let core = state.core.clone();
    std::thread::spawn(move || core.open_browser(&path));
}

#[tauri::command]
pub fn open_editor(app: AppHandle, state: State<'_, AppState>, path: String) {
    step_aside(&app);
    state.core.open_editor(&path);
}

/// A project whose Claude waits on you, opened from the popover or the switcher: its waiting
/// session comes up where it runs (`Core::open_claude`).
#[tauri::command]
pub fn open_claude(app: AppHandle, state: State<'_, AppState>, path: String) {
    step_aside(&app);
    state.core.open_claude(&path);
}

/// Brings a Claude session up where it runs: `path` is its project, or the folder it runs in when
/// that isn't listed.
#[tauri::command]
pub fn reveal_claude(app: AppHandle, state: State<'_, AppState>, path: String, session: String) {
    step_aside(&app);
    state.core.reveal_claude(&path, &session);
}

#[tauri::command]
pub fn mark_seen(state: State<'_, AppState>, path: String) {
    state.core.mark_seen(&path);
}

/// One session's tab looked at (`Core::mark_session_seen`); the state is read again off the main
/// thread.
#[tauri::command]
pub fn mark_session_seen(state: State<'_, AppState>, id: String) {
    let core = state.core.clone();
    std::thread::spawn(move || core.mark_session_seen(&id));
}

#[tauri::command]
pub fn set_settings(app: AppHandle, state: State<'_, AppState>, settings: Settings) -> Result<(), String> {
    let before = state.core.settings();

    if settings.launch_at_login != before.launch_at_login {
        if settings.launch_at_login && !crate::is_bundled() {
            return Err(t!("core.error.launchAtLoginDev"));
        }

        crate::login_item::set(&app, settings.launch_at_login)?;
    }

    if settings.shortcut != before.shortcut {
        apply_shortcut(&app, settings.shortcut, &before.shortcut_keys)?;
    }

    let theme = (settings.theme != before.theme).then(|| settings.theme.clone());
    let suggest = settings.suggest_projects != before.suggest_projects;

    // What has a command of its own stays as the core holds it, whatever the form says.
    state.core.set_settings_form(settings);

    if let Some(theme) = theme {
        crate::apply_theme(&app, &theme);
    }
    if suggest {
        // It reads the projects folder: off the caller's thread.
        let core = state.core.clone();
        std::thread::spawn(move || core.refresh_suggestions());
    }
    Ok(())
}

/// New quick-switcher keys. If they can't be registered (another app holds them, or the mini
/// tower's shortcut does) the old ones come back. Either way the mini tower's shortcut, dropped
/// while the keys were recorded, is registered again.
#[tauri::command]
pub fn set_shortcut(app: AppHandle, state: State<'_, AppState>, keys: String) -> Result<(), String> {
    let taken = crate::shortcuts::take(&app, crate::shortcuts::Which::Switcher, &keys, &state.core.settings());
    if taken.is_ok() {
        state.core.set_shortcut_keys(keys);
    }
    crate::shortcuts::resume(&app, &state.core);
    taken
}

/// Whether a global shortcut of its own brings up the first session that waits on the user. An
/// error when its keys can't be registered, and the switch stays off.
#[tauri::command]
pub fn waiting_shortcut_on(app: AppHandle, state: State<'_, AppState>, on: bool) -> Result<(), String> {
    crate::shortcuts::apply(&app, crate::shortcuts::Which::Waiting, on, &state.core.settings().waiting_shortcut_keys)?;
    state.core.set_waiting_shortcut(on, None);
    Ok(())
}

/// New keys for it, which is on from then; the old ones come back when they can't be had.
#[tauri::command]
pub fn waiting_shortcut(app: AppHandle, state: State<'_, AppState>, keys: String) -> Result<(), String> {
    let taken = crate::shortcuts::take(&app, crate::shortcuts::Which::Waiting, &keys, &state.core.settings());
    if taken.is_ok() {
        state.core.set_waiting_shortcut(true, Some(keys));
    }
    crate::shortcuts::resume(&app, &state.core);
    taken
}

/// The quick switcher, from the popover's search button. Async, as is every command that can make
/// a window: made from a synchronous command, WebView2 deadlocks (wry#583).
#[tauri::command]
pub async fn show_switcher(app: AppHandle) {
    tray::toggle_switcher(&app);
}

/// While a new shortcut is being recorded, the current ones must not fire: neither the quick
/// switcher's nor the mini tower's, whichever is being recorded.
#[tauri::command]
pub fn suspend_shortcut(app: AppHandle) {
    crate::shortcuts::suspend(&app);
}

#[tauri::command]
pub fn resume_shortcut(app: AppHandle, state: State<'_, AppState>) {
    crate::shortcuts::resume(&app, &state.core);
}

#[tauri::command]
pub fn reorder(state: State<'_, AppState>, paths: Vec<String>) {
    state.core.reorder(paths);
}

/// The board picked on the Board page: `all`, or a project's path.
#[tauri::command]
pub fn set_board_scope(state: State<'_, AppState>, scope: String) {
    state.core.set_board_scope(scope);
}

/// How the Board page draws a project's board: `columns` or `list`.
#[tauri::command]
pub fn set_board_view(state: State<'_, AppState>, view: String) {
    state.core.set_board_view(view);
}

/// The list's "Only favourites and open", kept until it is turned off.
#[tauri::command]
pub fn set_favourites_only(state: State<'_, AppState>, on: bool) {
    state.core.set_favourites_only(on);
}

/// Whether the Files window shows a Markdown or SVG file as its preview, kept until it is turned off.
#[tauri::command]
pub fn set_files_preview(state: State<'_, AppState>, on: bool) {
    state.core.set_files_preview(on);
}

/// Whether the terminal panel's project column shows, kept as the user last left it.
#[tauri::command]
pub fn set_projects_column(state: State<'_, AppState>, on: bool) {
    state.core.set_projects_column(on);
}

/// What the empty terminal panel's box opened, by its word (`shell`, `chat`, `claude`, `codex`),
/// picked again at its next start.
#[tauri::command]
pub fn set_terminal_start(state: State<'_, AppState>, kind: String) {
    state.core.set_terminal_start(&kind);
}

#[tauri::command]
pub fn set_project_settings(state: State<'_, AppState>, path: String, settings: ProjectSettings) {
    state.core.set_project_settings(&path, settings);
}

/// The folder typed for the project at `path` to run in, as its settings keep it
/// (`ProjectSettings::folder`; `""` for the project's own), or why it can't be.
#[tauri::command]
pub async fn work_folder(path: String, folder: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || work_folder_within(&path, &folder)).await.map_err(|error| error.to_string())?
}

/// Asks for that folder, the project's own shown first: as `work_folder` gives it, or None
/// when the dialog was cancelled.
#[tauri::command]
pub async fn pick_work_folder(app: AppHandle, path: String) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dialog = app.dialog().file().set_title(t!("core.dialog.workFolder")).set_directory(&path);
        let Some(picked) = dialog.blocking_pick_folder().and_then(|folder| folder.into_path().ok()) else {
            return Ok(None);
        };
        work_folder_within(&path, &picked.to_string_lossy()).map(Some)
    })
    .await
    .map_err(|error| error.to_string())?
}

fn work_folder_within(path: &str, folder: &str) -> Result<String, String> {
    match crate::settings::folder_within(std::path::Path::new(path), folder) {
        Ok(folder) => Ok(folder.unwrap_or_default()),
        Err(crate::settings::FolderRefused::Missing) => Err(t!("core.error.workFolderMissing", folder = folder.trim())),
        Err(crate::settings::FolderRefused::Outside) => Err(t!("core.error.workFolderOutside")),
    }
}

#[tauri::command]
pub async fn open_window(app: AppHandle) {
    tray::show_main(&app);
}

/// What a page is told once, as it comes up: the home folder, for showing a folder under it as
/// `~/…` (none where there is no home folder). Nothing of it is kept.
#[derive(serde::Serialize)]
pub struct WindowStart {
    home: Option<String>,
}

/// A window's page is up and listening; a window made on first use comes up now. The main
/// window's brings the terminals' window along when the panel stands there, made off this
/// thread: made from a synchronous command, WebView2 deadlocks (wry#583).
#[tauri::command]
pub fn window_ready(window: tauri::WebviewWindow) -> WindowStart {
    crate::windows::ready(window.app_handle(), window.label());
    if window.label() == crate::MAIN {
        let app = window.app_handle().clone();
        std::thread::spawn(move || crate::terminals::main_ready(&app));
    }
    WindowStart { home: dirs::home_dir().map(|home| home.to_string_lossy().into_owned()) }
}

/// The Fuel page: Claude's plan limits and today's tokens, as last read.
#[tauri::command]
pub fn fuel_state(state: State<'_, AppState>) -> crate::fuel::FuelView {
    state.fuel.view()
}

/// The Fuel page opened, or its refresh button: read again (`force` skips Settings' wait, not
/// the minute between two requests).
#[tauri::command]
pub fn refresh_fuel(app: AppHandle, state: State<'_, AppState>, force: bool) {
    state.fuel.refresh(&app, force, state.core.settings().fuel_every_ms());
}

/* ---------- Claude's and Codex's accounts ---------- */

/// What does the account commands of the agent `agent` names (`AccountCommands`): none (or a name
/// Pitwall doesn't know) is Claude, as before.
///
/// Picked here and not asked of the agent (`AgentCore`), which the core's tests reach: these open
/// the system's folder dialog, whose entry of Windows' common controls only a program with the
/// app's manifest gets, and a test program that holds one doesn't start there.
fn accounts_of(agent: Option<&str>) -> Result<&'static crate::accounts::AccountCommands, String> {
    use crate::agent::Agent;
    match agent.and_then(Agent::parse).unwrap_or_default() {
        Agent::Claude => Ok(&crate::accounts::app::COMMANDS),
        Agent::Codex => Ok(&crate::accounts::codex_app::COMMANDS),
        // No accounts of Pitwall's (`Caps::accounts`).
        Agent::Antigravity => Err(t!("core.accounts.none")),
    }
}

/// The account the sessions Pitwall starts use from now on (`accounts::MAIN` for the main one).
#[tauri::command]
pub fn account_use(app: AppHandle, id: String, agent: Option<String>) -> Result<(), String> {
    (accounts_of(agent.as_deref())?.use_account)(&app, &id)
}

#[tauri::command]
pub fn account_rename(app: AppHandle, id: String, name: String, agent: Option<String>) -> Result<(), String> {
    (accounts_of(agent.as_deref())?.rename)(&app, &id, &name)
}

/// Takes an account off the list; Claude Code's CLI takes the radio's entry out, so off the main
/// thread.
#[tauri::command]
pub async fn account_remove(app: AppHandle, id: String, agent: Option<String>) -> Result<(), String> {
    let accounts = accounts_of(agent.as_deref())?;
    tauri::async_runtime::spawn_blocking(move || (accounts.remove)(&app, &id)).await.map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn account_set_sync(app: AppHandle, id: String, on: bool, agent: Option<String>) -> Result<(), String> {
    (accounts_of(agent.as_deref())?.set_sync)(&app, &id, on)
}

#[tauri::command]
pub fn account_reveal(app: AppHandle, id: String, agent: Option<String>) -> Result<(), String> {
    (accounts_of(agent.as_deref())?.reveal)(&app, &id)
}

/// The folder a new account of this name gets.
#[tauri::command]
pub fn account_folder(app: AppHandle, name: String, agent: Option<String>) -> Result<crate::accounts::app::NewFolder, String> {
    (accounts_of(agent.as_deref())?.folder)(&app, &name)
}

/// A folder picked for an account: the system's dialog waits for the user, so off the main thread.
#[tauri::command]
pub async fn account_pick_folder(app: AppHandle, agent: Option<String>) -> Result<Option<crate::accounts::app::PickedFolder>, String> {
    let accounts = accounts_of(agent.as_deref())?;
    tauri::async_runtime::spawn_blocking(move || (accounts.pick_folder)(&app)).await.map_err(|error| error.to_string())?
}

/// Starts adding an account; `account-login` (Codex's: `codex-account-login`) tells how it goes.
#[tauri::command]
pub fn account_login(app: AppHandle, name: String, dir: Option<String>, shared: bool, sync: bool, agent: Option<String>) -> Result<(), String> {
    (accounts_of(agent.as_deref())?.login)(&app, &name, dir, shared, sync)
}

#[tauri::command]
pub fn account_login_cancel() {
    crate::accounts::app::login_cancel();
}

/// Claude's account `id` signed in again (`account-renew` tells how it goes); stopped as a new
/// one's sign-in is, by `account_login_cancel`.
#[tauri::command]
pub fn account_renew(app: AppHandle, id: String) -> Result<(), String> {
    crate::accounts::app::renew(&app, &id)
}

/// When each Claude account's sign-in ends, as Claude Code says it, for Settings › Claude and the
/// Fuel page. It asks Claude Code's CLI, so it runs off the main thread.
#[tauri::command]
pub async fn claude_login_ends(app: AppHandle) -> Result<Vec<crate::core::AccountLoginEnd>, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.claude_login_ends()).await.map_err(|error| error.to_string())
}

/// An account's MCP servers brought level with the main account's now, through its agent's CLI.
#[tauri::command]
pub async fn account_sync(app: AppHandle, id: String, agent: Option<String>) -> Result<crate::accounts::sync::SyncReport, String> {
    let accounts = accounts_of(agent.as_deref())?;
    tauri::async_runtime::spawn_blocking(move || (accounts.sync_now)(&app, &id)).await.map_err(|error| error.to_string())?
}

/// What a sync would do, writing nothing.
#[tauri::command]
pub async fn account_sync_plan(app: AppHandle, id: String, agent: Option<String>) -> Result<crate::accounts::sync::SyncReport, String> {
    let accounts = accounts_of(agent.as_deref())?;
    tauri::async_runtime::spawn_blocking(move || (accounts.sync_plan)(&app, &id)).await.map_err(|error| error.to_string())?
}

/* ---------- dependencies ---------- */

/// The Dependencies page: every listed project's report, in list order. From then on the main
/// window also gets `deps` (the same) whenever it changes. A project not checked yet is checked
/// first, so it runs off the main thread.
#[tauri::command]
pub async fn deps_state(state: State<'_, AppState>) -> Result<Vec<crate::deps::DepReport>, String> {
    let core = std::sync::Arc::clone(&state.core);
    tauri::async_runtime::spawn_blocking(move || core.deps_state()).await.map_err(|error| error.to_string())
}

/// Checks one project (`path`) or every listed one again, with the login shell asked anew for
/// the runtimes' versions and the managers' executables; resolves once done (the reports come
/// as `deps`). A project's pending migrations are read again too (its migration tools' status
/// commands) on a thread of their own: `running` in its `migrations` till then.
#[tauri::command]
pub async fn deps_check(state: State<'_, AppState>, path: Option<String>) -> Result<(), String> {
    let core = std::sync::Arc::clone(&state.core);
    tauri::async_runtime::spawn_blocking(move || core.deps_check(path.as_deref())).await.map_err(|error| error.to_string())
}

/// Installs a project's packages of one ecosystem (`npm`, `composer`: the check's
/// `installCommand`) as its job `deps:<ecosystem>`; the output is that job's (`get_output`),
/// stopped with `stop_command`.
#[tauri::command]
pub async fn deps_install(state: State<'_, AppState>, path: String, ecosystem: String) -> Result<(), String> {
    let core = std::sync::Arc::clone(&state.core);
    tauri::async_runtime::spawn_blocking(move || core.deps_install(&path, &ecosystem)).await.map_err(|error| error.to_string())?
}

/// A migration tool's forward-only migrate command, exactly (`laravel`: `php artisan migrate`;
/// the report's `migrations[].command`), as the job `deps:migrate:<tool>`: only from the user's
/// confirm.
#[tauri::command]
pub async fn deps_migrate(state: State<'_, AppState>, path: String, tool: String) -> Result<(), String> {
    let core = std::sync::Arc::clone(&state.core);
    tauri::async_runtime::spawn_blocking(move || core.deps_migrate(&path, &tool)).await.map_err(|error| error.to_string())?
}

/// The network scan (outdated, vulnerable) of one ecosystem of a project; its `running` shows
/// in the reports until it ends.
#[tauri::command]
pub async fn deps_scan(state: State<'_, AppState>, path: String, ecosystem: String) -> Result<(), String> {
    let core = std::sync::Arc::clone(&state.core);
    tauri::async_runtime::spawn_blocking(move || core.deps_scan(&path, &ecosystem)).await.map_err(|error| error.to_string())?
}

/// What a project's last scan of one ecosystem listed: the outdated packages and the advisories
/// its counts are of. `null` for a scan kept from before they were listed.
#[tauri::command]
pub async fn deps_scan_details(state: State<'_, AppState>, path: String, ecosystem: String) -> Result<Option<crate::deps::ScanDetails>, String> {
    let core = std::sync::Arc::clone(&state.core);
    tauri::async_runtime::spawn_blocking(move || core.deps_scan_details(&path, &ecosystem)).await.map_err(|error| error.to_string())
}

/* ---------- disk ---------- */

/// The Garage's Disk tab: each folder of the listed projects that can be made again, what it takes
/// as last measured, and why one can't be deleted, what runs looked at now. The main window also
/// gets `disk` (the same) as it changes.
#[tauri::command]
pub async fn disk_state(state: State<'_, AppState>) -> Result<crate::core::DiskState, String> {
    let core = std::sync::Arc::clone(&state.core);
    tauri::async_runtime::spawn_blocking(move || core.disk_state()).await.map_err(|error| error.to_string())
}

/// Measures everything again, on a thread of its own; each size comes as `disk`.
#[tauri::command]
pub async fn disk_measure(state: State<'_, AppState>) -> Result<(), String> {
    let core = std::sync::Arc::clone(&state.core);
    tauri::async_runtime::spawn_blocking(move || core.disk_measure(None)).await.map_err(|error| error.to_string())
}

/// Deletes the folders `ids` for good, each only once every check said yes to it again: only from
/// the user's confirm. Resolves once it is over; what came of each is in `disk`'s `done`.
#[tauri::command]
pub async fn disk_clean(state: State<'_, AppState>, ids: Vec<String>) -> Result<(), String> {
    let core = std::sync::Arc::clone(&state.core);
    tauri::async_runtime::spawn_blocking(move || core.disk_clean(&ids)).await.map_err(|error| error.to_string())?
}

/* ---------- teams ---------- */

/// A new team, last in the list, with these projects (each leaves the team it was in).
#[tauri::command]
pub fn team_create(state: State<'_, AppState>, name: String, projects: Vec<String>) -> Result<crate::settings::Team, String> {
    state.core.team_create(&name, projects)
}

#[tauri::command]
pub fn team_rename(state: State<'_, AppState>, id: String, name: String) -> Result<(), String> {
    state.core.team_rename(&id, &name)
}

/// The team goes; its projects stay listed, in no team.
#[tauri::command]
pub fn team_delete(state: State<'_, AppState>, id: String) {
    state.core.team_delete(&id);
}

/// The team's projects, in order: a reorder, one added or one dropped.
#[tauri::command]
pub fn team_projects(state: State<'_, AppState>, id: String, projects: Vec<String>) {
    state.core.team_projects(&id, projects);
}

/// The teams' own order.
#[tauri::command]
pub fn team_order(state: State<'_, AppState>, ids: Vec<String>) {
    state.core.team_order(ids);
}

/// The ClickUp list the team's projects that have none of their own work with, or none.
#[tauri::command]
pub fn team_clickup(state: State<'_, AppState>, id: String, clickup: Option<crate::settings::ProjectClickUp>) {
    state.core.team_clickup(&id, clickup);
}

/// Whether the team's servers start when Pitwall does.
#[tauri::command]
pub fn team_launch(state: State<'_, AppState>, id: String, on: bool) {
    state.core.team_launch(&id, on);
}

/// Starts the team's projects that don't run, one after the other.
#[tauri::command]
pub fn team_start(state: State<'_, AppState>, id: String) {
    state.core.team_start(&id);
}

#[tauri::command]
pub fn team_stop(state: State<'_, AppState>, id: String) {
    state.core.team_stop(&id);
}

/* ---------- the first run and the projects folder ---------- */

/// The projects folder's subfolders that have the dev script. It reads every one's
/// `package.json`, so it runs off the main thread.
#[tauri::command]
pub async fn discover_projects(state: State<'_, AppState>) -> Result<crate::core::Discovery, String> {
    let core = std::sync::Arc::clone(&state.core);
    tauri::async_runtime::spawn_blocking(move || core.discover_projects()).await.map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn add_projects(state: State<'_, AppState>, paths: Vec<String>) -> Result<(), String> {
    let core = std::sync::Arc::clone(&state.core);
    tauri::async_runtime::spawn_blocking(move || core.add_projects(&paths)).await.map_err(|error| error.to_string())
}

/// A project offered under the list isn't offered again.
#[tauri::command]
pub fn dismiss_suggestion(state: State<'_, AppState>, path: String) {
    state.core.dismiss_suggestion(&path);
}

/// The first run's steps are over: finished or put off.
#[tauri::command]
pub fn set_onboarded(_app: AppHandle, state: State<'_, AppState>) {
    state.core.set_onboarded();
    // Under Wayland the desktop asks the user about the shortcuts: not before these steps are over.
    #[cfg(target_os = "linux")]
    crate::shortcuts::resume(&_app, &state.core);
}

/* ---------- what's new, and what was open at the last quit ---------- */

/// This version's notes (`src/whats-new.json`), in the language spoken.
#[tauri::command]
pub fn whats_new(state: State<'_, AppState>) -> crate::whatsnew::WhatsNew {
    state.core.whats_new()
}

#[tauri::command]
pub fn whats_new_seen(state: State<'_, AppState>) {
    state.core.whats_new_seen();
}

/// Puts back what was open at the last quit (`always`: from now on without asking). It opens
/// shells, so it runs off the main thread.
#[tauri::command]
pub async fn resume_restore(app: AppHandle, always: bool) -> Result<(), String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.resume_restore(always)).await.map_err(|error| error.to_string())
}

#[tauri::command]
pub fn resume_dismiss(state: State<'_, AppState>) {
    state.core.resume_dismiss();
}

/* ---------- backup, and projects whose folder moved ---------- */

/// Asks where to save and writes a backup of the chosen parts there. The file's path, or None
/// when the dialog was cancelled. The dialog waits for the user, so it runs off the main thread.
#[tauri::command]
pub async fn backup_export(app: AppHandle, parts: crate::core::BackupParts) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let mut dialog = app
            .dialog()
            .file()
            .set_title(t!("core.dialog.backupSave"))
            .set_file_name(format!("Pitwall {}.pitwall-backup", crate::clock::day_name(crate::registry::now_ms())))
            .add_filter(t!("core.dialog.backupFilter"), &["pitwall-backup"]);
        if let Some(downloads) = dirs::download_dir().filter(|dir| dir.is_dir()) {
            dialog = dialog.set_directory(downloads);
        }

        let Some(file) = dialog.blocking_save_file().and_then(|file| file.into_path().ok()) else {
            return Ok(None);
        };
        state.core.backup_write(&file, parts)?;
        Ok(Some(file.to_string_lossy().into_owned()))
    })
    .await
    .map_err(|error| error.to_string())?
}

/* ---------- the Today page's CSV export (core/export.rs) ---------- */

/// What a CSV export of the days `from`..=`to` (`YYYY-MM-DD`) would hold. It reads the day files,
/// so it runs off the main thread.
#[tauri::command]
pub async fn day_export_preview(app: AppHandle, from: String, to: String) -> Result<crate::core::ExportPreview, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.export_preview(&from, &to)).await.map_err(|error| error.to_string())?
}

/// Asks where to save and writes the CSV export of `from`..=`to` there. The file's path, or None
/// when the dialog was cancelled; it is kept in memory for `day_export_reveal`.
#[tauri::command]
pub async fn day_export(app: AppHandle, from: String, to: String) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let mut dialog = app
            .dialog()
            .file()
            .set_title(t!("core.dialog.exportSave"))
            .set_file_name(crate::core::export_file_name(&from, &to)?)
            .add_filter(t!("core.dialog.csvFilter"), &["csv"]);
        if let Some(downloads) = dirs::download_dir().filter(|dir| dir.is_dir()) {
            dialog = dialog.set_directory(downloads);
        }

        let Some(file) = dialog.blocking_save_file().and_then(|file| file.into_path().ok()) else {
            return Ok(None);
        };
        state.core.export_write(&file, &from, &to)?;
        let shown = file.to_string_lossy().into_owned();
        *state.export.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(file);
        Ok(Some(shown))
    })
    .await
    .map_err(|error| error.to_string())?
}

/// The CSV file saved last, in Finder (Explorer, the file manager); the page never names a path.
#[tauri::command]
pub fn day_export_reveal(state: State<'_, AppState>) -> bool {
    let saved = state.export.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone();
    saved.filter(|file| file.is_file()).is_some_and(|file| tauri_plugin_opener::reveal_item_in_dir(file).is_ok())
}

/// Asks for a backup file and says what it holds; None when the dialog was cancelled. The file
/// is the one `backup_import` reads: the page never names a path.
#[tauri::command]
pub async fn backup_pick(app: AppHandle) -> Result<Option<crate::core::BackupInfo>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let picked = app.dialog().file().set_title(t!("core.dialog.backupOpen")).add_filter(t!("core.dialog.backupFilter"), &["pitwall-backup", "json"]).blocking_pick_file();
        let Some(file) = picked.and_then(|file| file.into_path().ok()) else {
            return Ok(None);
        };

        let info = state.core.backup_read(&file)?;
        *state.backup.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(file);
        Ok(Some(info))
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Puts the chosen parts of the file picked last back (`core/backup.rs`). Imported settings take
/// hold at once: the shortcut is registered again and the theme drawn.
#[tauri::command]
pub async fn backup_import(app: AppHandle, parts: crate::core::BackupParts) -> Result<crate::core::ImportReport, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let picked = || state.backup.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let file = picked().clone().ok_or_else(|| t!("core.error.backupNoFile"))?;
        // A file that failed stays the one picked, for another try.
        let root = state.core.root_place();
        let report = state.core.backup_import(&file, parts)?;
        picked().take();

        if report.settings {
            let settings = state.core.settings();
            // Keys another machine could register may be taken here: the switcher then has none
            // until new ones are recorded in Settings. Should they be the mini tower's keys here,
            // the switcher has them and the tower's shortcut is switched off (`shortcuts::resume`).
            crate::shortcuts::resume(&app, &state.core);
            crate::apply_theme(&app, &settings.theme);
            // The projects folder may be another one now: the old one's tabs close.
            state.core.projects_dir_changed();
            state.core.root_left(root);
        } else if report.projects > 0 {
            // The projects it listed are no longer offered under the list.
            state.core.refresh_suggestions();
        }
        Ok(report)
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Projects whose folder is gone, with what is still kept for them.
#[tauri::command]
pub async fn missing_projects(state: State<'_, AppState>) -> Result<Vec<crate::core::MissingProject>, String> {
    let core = std::sync::Arc::clone(&state.core);
    tauri::async_runtime::spawn_blocking(move || core.missing_projects()).await.map_err(|error| error.to_string())
}

/// Asks for the folder a project is in now and hands it everything kept for `from`. The new
/// path, or None when the dialog was cancelled.
#[tauri::command]
pub async fn rehome_project(app: AppHandle, from: String) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let mut dialog = app.dialog().file().set_title(t!("core.dialog.rehome"));
        if let Some(dir) = state.core.settings().projects_dir.filter(|dir| std::path::Path::new(dir).is_dir()) {
            dialog = dialog.set_directory(dir);
        }

        let Some(to) = dialog.blocking_pick_folder().and_then(|folder| folder.into_path().ok()) else {
            return Ok(None);
        };
        let to = to.to_string_lossy().into_owned();
        state.core.rehome_project(&from, &to)?;
        state.core.capture_let_go(&from);
        Ok(Some(to))
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Drops what is kept for a project whose folder is gone (its cards stay on the board).
#[tauri::command]
pub fn forget_project(state: State<'_, AppState>, path: String) -> Result<(), String> {
    state.core.forget_project(&path)?;
    // Nothing was dropped of one whose folder is there.
    if !std::path::Path::new(&path).is_dir() {
        state.core.capture_let_go(&path);
    }
    Ok(())
}

/// Esc in the popover: close it and go back to the app from before.
#[tauri::command]
pub fn hide_popover(app: AppHandle) {
    tray::hide_popover(&app);
}

/// Esc in the switcher: close it and go back to the app from before.
#[tauri::command]
pub fn hide_switcher(app: AppHandle) {
    tray::dismiss_switcher(&app);
}

/// Before opening something (editor, Claude, a link): the popover and switcher get out of the
/// way. While Pitwall is the active app they go when the opened app takes focus, since hidden
/// right away Pitwall's own window would come up for a moment. When it isn't (both are panels
/// that leave the app you are in in front), they go at once rather than linger while that app
/// starts.
fn step_aside(app: &AppHandle) {
    let wait = tray::pitwall_active();
    for label in [POPOVER, SWITCHER] {
        if let Some(window) = app.get_webview_window(label) {
            if window.is_visible().unwrap_or(false) {
                if wait {
                    tray::hide_once_focus_moves(window, std::time::Duration::from_millis(1500));
                } else {
                    let _ = crate::windows::hide(&window);
                }
            }
        }
    }
}

/// Adds the Notification hook to `~/.claude/settings.json` (backed up first).
#[tauri::command]
pub fn install_claude_hook(state: State<'_, AppState>) -> Result<(), String> {
    state.core.install_claude_hook()
}

#[tauri::command]
pub fn uninstall_claude_hook(state: State<'_, AppState>) -> Result<(), String> {
    state.core.uninstall_claude_hook()
}

/* ---------- Pitwall's own update ---------- */

#[tauri::command]
pub fn update_state(state: State<'_, AppState>) -> crate::update::UpdateView {
    state.update.view()
}

/// "Check now" in Settings; the answer arrives as `update` events.
#[tauri::command]
pub fn update_check(app: AppHandle, state: State<'_, AppState>) {
    state.update.check(&app);
}

/// What a restart for the update would cut off and bring back, for the dialog that asks. It
/// reads the process table, so it runs off the main thread.
#[tauri::command]
pub async fn update_plan(app: AppHandle) -> Result<crate::core::RestartPlan, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.restart_plan()).await.map_err(|error| error.to_string())
}

/// Installs the waiting update and restarts. Answers only when that failed, with the step.
#[tauri::command]
pub async fn update_install(app: AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        state.update.install(&app).map_err(str::to_string)
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Opens one of the About links in the browser. The UI names a link, never an address.
#[tauri::command]
pub fn open_link(app: AppHandle, link: String) -> Result<(), String> {
    let url = match link.as_str() {
        "site" => "https://aenzenith.com",
        "coffee" => "https://buymeacoffee.com/aenzenith",
        "releases" => "https://github.com/aenzenith/pitwall/releases/latest",
        _ => return Err(format!("Unknown link: {link}")),
    };
    app.opener().open_url(url, None::<&str>).map_err(|error| error.to_string())
}

/// The popover's quit button. With something still open it brings the window up with the
/// chequered flag's dialog first, while Settings says so (`flag::request_quit`).
#[tauri::command]
pub fn quit(app: AppHandle) {
    crate::flag::request_quit(&app);
}

/* ---------- the phone's channel (core/relay.rs) ---------- */

/// The channel as Settings shows it. The Telegram token never comes along: only whether one is
/// stored.
#[tauri::command]
pub async fn phone_config(app: AppHandle) -> Result<crate::core::PhoneView, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    let read = move || {
        // Which moments a Linux desktop can tell, asked again: it may not have been up at the start.
        crate::presence::learn();
        core.phone_view()
    };
    tauri::async_runtime::spawn_blocking(read).await.map_err(|error| error.to_string())
}

/// Settings' form, kept. An empty Telegram token keeps the stored one.
#[tauri::command]
pub fn phone_set(state: State<'_, AppState>, config: crate::core::PhoneConfig) -> Result<crate::core::PhoneView, String> {
    state.core.phone_set(config)
}

/// "Send a test": answers once the channel did, with the error's text when it refused or
/// wasn't reached.
#[tauri::command]
pub async fn phone_test(app: AppHandle) -> Result<(), String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.phone_test()).await.map_err(|error| error.to_string())?
}

/// A fresh ntfy topic, made here.
#[tauri::command]
pub fn phone_topic(state: State<'_, AppState>) -> String {
    state.core.phone_topic()
}

/* ---------- ClickUp (`core/clickup.rs`) ---------- */

/// A ClickUp command run off the main thread; one that didn't come back fails as a lost line.
async fn clickup_blocking<T: Send + 'static>(app: AppHandle, run: impl FnOnce(&std::sync::Arc<crate::core::Core>) -> Result<T, ClickUpFailure> + Send + 'static) -> Result<T, ClickUpFailure> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || run(&core)).await.unwrap_or(Err(ClickUpFailure { kind: "network", until: None, text: None, theirs: None }))
}

/// Settings › Integrations › ClickUp: the token's head only, never the token.
#[tauri::command]
pub fn clickup_view(state: State<'_, AppState>) -> crate::core::ClickUpView {
    state.core.clickup_view()
}

/// "Bağlan": the token checked with ClickUp and, taken, kept.
#[tauri::command]
pub async fn clickup_connect(app: AppHandle, token: String) -> Result<crate::core::ClickUpView, ClickUpFailure> {
    clickup_blocking(app, move |core| core.clickup_connect(&token)).await
}

/// "Bağlantıyı kes".
#[tauri::command]
pub fn clickup_disconnect(state: State<'_, AppState>) -> Result<crate::core::ClickUpView, String> {
    state.core.clickup_disconnect()
}

/// ClickUp's switch in Settings › Integrations.
#[tauri::command]
pub fn clickup_set_on(state: State<'_, AppState>, on: bool) {
    state.core.clickup_set_on(on);
}

/// Every list the token reaches, for Settings › Integrations › ClickUp.
#[tauri::command]
pub async fn clickup_lists(app: AppHandle) -> Result<Vec<crate::core::ListPlace>, ClickUpFailure> {
    clickup_blocking(app, |core| core.clickup_lists()).await
}

/// A list's statuses, and the one offered for each column.
#[tauri::command]
pub async fn clickup_statuses(app: AppHandle, list: String) -> Result<crate::core::ListStatuses, ClickUpFailure> {
    clickup_blocking(app, move |core| core.clickup_statuses(&list)).await
}

/// The open tasks of the list the project is bound to.
#[tauri::command]
pub async fn clickup_tasks(app: AppHandle, path: String) -> Result<Vec<crate::core::TaskRow>, ClickUpFailure> {
    clickup_blocking(app, move |core| core.clickup_tasks(&path)).await
}

/// One task, by its id or its link, for a card's ClickUp row.
#[tauri::command]
pub async fn clickup_task(app: AppHandle, task: String) -> Result<crate::core::TaskPicked, ClickUpFailure> {
    clickup_blocking(app, move |core| core.clickup_task(&task)).await
}

/// "ClickUp'tan al": the tasks picked made cards up next.
#[tauri::command]
pub async fn clickup_take(app: AppHandle, path: String, ids: Vec<String>) -> Result<Vec<crate::core::Card>, ClickUpFailure> {
    clickup_blocking(app, move |core| core.clickup_take(&path, &ids)).await
}

/// A new card bound to a task, from the card's dialog.
#[tauri::command]
pub async fn clickup_add(app: AppHandle, path: String, title: String, note: String, images: Vec<crate::core::NewImage>, task: String) -> Result<crate::core::Card, ClickUpFailure> {
    clickup_blocking(app, move |core| core.clickup_add(&path, &title, &note, &images, &task)).await
}

/// A card bound to a task from its edit dialog.
#[tauri::command]
pub async fn clickup_link(app: AppHandle, card: String, task: String) -> Result<(), ClickUpFailure> {
    clickup_blocking(app, move |core| core.clickup_link(&card, &task)).await
}

/// "ClickUp bağını kaldır".
#[tauri::command]
pub fn clickup_unlink(state: State<'_, AppState>, card: String) {
    state.core.clickup_unlink(&card);
}

/// "Tekrar dene": a card's failed write made again.
#[tauri::command]
pub fn clickup_retry(state: State<'_, AppState>, card: String) {
    state.core.clickup_retry(&card);
}

/// "ClickUp'ta aç": a task's page in the browser.
#[tauri::command]
pub fn clickup_open(state: State<'_, AppState>, task: String) -> Result<(), String> {
    state.core.clickup_open(&task)
}

/// "ClickUp'ta görev aç": a new task for each of `cards`, in its project's list; how many wait
/// their turn.
#[tauri::command]
pub async fn clickup_create(app: AppHandle, cards: Vec<String>, status: Option<String>, note: bool, images: bool, assign: bool) -> Result<usize, ClickUpFailure> {
    clickup_blocking(app, move |core| core.clickup_create(&cards, status.as_deref(), note, images, assign)).await
}

/// "Yeniden dene" of a task that isn't there.
#[tauri::command]
pub fn clickup_create_again(state: State<'_, AppState>, card: String) {
    state.core.clickup_create_again(&card);
}

/// "Vazgeç" / "Bağı bırak" of a task being opened.
#[tauri::command]
pub fn clickup_create_drop(state: State<'_, AppState>, card: String) {
    state.core.clickup_create_drop(&card);
}

/// "Listeye bak": a task sent without a clear answer, looked for in its list.
#[tauri::command]
pub async fn clickup_check(app: AppHandle, card: String) -> Result<crate::core::ClickUpCheck, ClickUpFailure> {
    clickup_blocking(app, move |core| core.clickup_check(&card)).await
}

/// One of the tasks "Listeye bak" found, picked by the user as the card's.
#[tauri::command]
pub async fn clickup_check_pick(app: AppHandle, card: String, task: String) -> Result<(), ClickUpFailure> {
    clickup_blocking(app, move |core| core.clickup_check_pick(&card, &task)).await
}

/// "Yeniden dene" of the images a task didn't take.
#[tauri::command]
pub async fn clickup_attach(app: AppHandle, card: String) -> Result<(), ClickUpFailure> {
    clickup_blocking(app, move |core| core.clickup_attach(&card)).await
}

/// A bound card's task as its row shows it: status, due date, priority, last comments.
#[tauri::command]
pub async fn clickup_details(app: AppHandle, card: String) -> Result<crate::core::TaskDetails, ClickUpFailure> {
    clickup_blocking(app, move |core| core.clickup_details(&card)).await
}

/* ---------- a card's task, whole (`core/clickup/task.rs`) ---------- */

/// The task window's task, as ClickUp has it now.
#[tauri::command]
pub async fn clickup_view_task(app: AppHandle, task: String) -> Result<crate::core::TaskView, ClickUpFailure> {
    clickup_blocking(app, move |core| core.clickup_view_task(&task)).await
}

/// What a task of this list can be given.
#[tauri::command]
pub async fn clickup_choices(app: AppHandle, list: String, space: String) -> Result<crate::core::TaskChoices, ClickUpFailure> {
    clickup_blocking(app, move |core| core.clickup_choices(&list, &space)).await
}

/// One change of a task; the task as it stands after it, when it could be read.
#[tauri::command]
pub async fn clickup_change(app: AppHandle, task: String, change: crate::core::TaskChange) -> Result<Option<crate::core::TaskView>, ClickUpFailure> {
    clickup_blocking(app, move |core| core.clickup_change(&task, change)).await
}

/// A new subtask.
#[tauri::command]
pub async fn clickup_subtask_add(app: AppHandle, task: String, name: String) -> Result<Option<crate::core::TaskView>, ClickUpFailure> {
    clickup_blocking(app, move |core| core.clickup_subtask_add(&task, &name)).await
}

/// A subtask deleted in ClickUp, asked first by the window.
#[tauri::command]
pub async fn clickup_subtask_delete(app: AppHandle, task: String, subtask: String) -> Result<Option<crate::core::TaskView>, ClickUpFailure> {
    clickup_blocking(app, move |core| core.clickup_subtask_delete(&task, &subtask)).await
}

/// One change of a task's checklists.
#[tauri::command]
pub async fn clickup_check_change(app: AppHandle, task: String, change: crate::core::CheckChange) -> Result<Option<crate::core::TaskView>, ClickUpFailure> {
    clickup_blocking(app, move |core| core.clickup_check_change(&task, change)).await
}

/// A page of a task's comments.
#[tauri::command]
pub async fn clickup_talk(app: AppHandle, task: String, before: Option<crate::core::TalkFrom>) -> Result<crate::core::Talk, ClickUpFailure> {
    clickup_blocking(app, move |core| core.clickup_talk(&task, before)).await
}

/// A comment's replies.
#[tauri::command]
pub async fn clickup_replies(app: AppHandle, comment: String) -> Result<Vec<crate::core::Said>, ClickUpFailure> {
    clickup_blocking(app, move |core| core.clickup_replies(&comment)).await
}

/// A comment, or a reply to one.
#[tauri::command]
pub async fn clickup_say(app: AppHandle, task: String, under: Option<String>, text: String, named: Vec<crate::core::Person>) -> Result<(), ClickUpFailure> {
    clickup_blocking(app, move |core| core.clickup_say(&task, under.as_deref(), &text, &named)).await
}

/// The account's own comment written anew.
#[tauri::command]
pub async fn clickup_said_edit(app: AppHandle, comment: String, text: String, named: Vec<crate::core::Person>) -> Result<(), ClickUpFailure> {
    clickup_blocking(app, move |core| core.clickup_said_edit(&comment, &text, &named)).await
}

/// The account's own comment deleted.
#[tauri::command]
pub async fn clickup_said_delete(app: AppHandle, comment: String) -> Result<(), ClickUpFailure> {
    clickup_blocking(app, move |core| core.clickup_said_delete(&comment)).await
}

/// A comment given to someone, done or not.
#[tauri::command]
pub async fn clickup_said_resolve(app: AppHandle, comment: String, on: bool) -> Result<(), ClickUpFailure> {
    clickup_blocking(app, move |core| core.clickup_said_resolve(&comment, on)).await
}

/// Files picked in the system's dialog, sent to a task; none when nothing was picked.
#[tauri::command]
pub async fn clickup_files_pick(app: AppHandle, task: String) -> Result<Option<crate::core::TaskView>, ClickUpFailure> {
    let dialogs = app.clone();
    clickup_blocking(app, move |core| {
        let picked = dialogs.dialog().file().set_title(t!("core.dialog.clickupFiles")).blocking_pick_files().unwrap_or_default();
        let files: Vec<std::path::PathBuf> = picked.into_iter().filter_map(|file| file.into_path().ok()).collect();
        if files.is_empty() { Ok(None) } else { core.clickup_files_add(&task, &files) }
    })
    .await
}

/// A task's picture, for the window to draw.
#[tauri::command]
pub async fn clickup_file_show(app: AppHandle, url: String) -> Result<String, ClickUpFailure> {
    clickup_blocking(app, move |core| core.clickup_file_show(&url)).await
}

/// A task's file, in the browser.
#[tauri::command]
pub async fn clickup_file_open(app: AppHandle, url: String) -> Result<(), ClickUpFailure> {
    clickup_blocking(app, move |core| core.clickup_file_open(&url)).await
}

/// The card's words taken anew from its task.
#[tauri::command]
pub async fn clickup_words_take(app: AppHandle, card: String) -> Result<(), ClickUpFailure> {
    clickup_blocking(app, move |core| core.clickup_words_take(&card)).await
}

/// A comment drafted by the card's agent; never sent by itself.
#[tauri::command]
pub async fn clickup_draft(app: AppHandle, task: String, card: Option<String>, words: String) -> Result<String, ClickUpFailure> {
    clickup_blocking(app, move |core| core.clickup_draft(&task, card.as_deref(), &words)).await
}

#[tauri::command]
pub fn clickup_draft_cancel(state: State<'_, AppState>) {
    state.core.mail_agent_cancel();
}

/// "Kart kalsın": the card keeps its words, the task's being known.
#[tauri::command]
pub fn clickup_words_keep(state: State<'_, AppState>, card: String, print: String) {
    state.core.clickup_words_keep(&card, &print);
}

/// "Yeni yorumları haber ver".
#[tauri::command]
pub fn clickup_set_news(state: State<'_, AppState>, on: bool) {
    state.core.clickup_set_news(on);
}

/* ---------- notifications: quiet, what was missed, muted projects ---------- */

/// Quiet from now on: `hour` (for an hour), `morning` (until tomorrow morning) or `open` (until
/// it is switched off).
#[tauri::command]
pub fn quiet_start(state: State<'_, AppState>, span: String) -> Result<(), String> {
    let span = crate::core::QuietFor::parse(&span).ok_or_else(|| format!("unknown span: {span}"))?;
    state.core.quiet_start(span);
    Ok(())
}

#[tauri::command]
pub fn quiet_end(state: State<'_, AppState>) {
    state.core.quiet_end();
}

/// One of quiet's options: `questions` (questions and permissions still come through) or
/// `sounds` (the sounds are held too).
#[tauri::command]
pub fn quiet_option(state: State<'_, AppState>, option: String, on: bool) -> Result<(), String> {
    state.core.set_quiet_option(&option, on)
}

/// The quiet hours: on or off, and from when to when (`HH:MM`).
#[tauri::command]
pub fn quiet_hours(state: State<'_, AppState>, on: bool, from: String, to: String) -> Result<(), String> {
    state.core.set_quiet_hours(on, &from, &to)
}

/// Whether an event brings a notification: `claude`, `serverCrashed`, `command`, `longTurn`,
/// `deps` or `fuel`.
#[tauri::command]
pub fn notify_event(state: State<'_, AppState>, event: String, on: bool) -> Result<(), String> {
    state.core.set_notification(&event, on)
}

/// After how many minutes one turn is told of: 10, 20, 30 or 60.
#[tauri::command]
pub fn notify_long_turn(state: State<'_, AppState>, minutes: u32) -> Result<(), String> {
    state.core.set_long_turn_minutes(minutes)
}

#[tauri::command]
pub fn mute_project(state: State<'_, AppState>, path: String, muted: bool) {
    state.core.mute_project(&path, muted);
}

/// A line of the popover's list of what was missed: what a click on its notification would
/// bring up, and the line goes.
#[tauri::command]
pub fn missed_open(app: AppHandle, state: State<'_, AppState>, path: String, kind: crate::core::SignalKind, agent: Option<crate::agent::Agent>, detail: Option<String>) {
    // Claude's come up where they run; the rest in Pitwall's window, which hides the popover.
    if kind.is_claudes() {
        step_aside(&app);
    }
    // Whose line it is; none from an older page is Claude's.
    state.core.missed_open(&path, kind, agent.unwrap_or_default(), detail.as_deref());
}

#[tauri::command]
pub fn missed_clear(state: State<'_, AppState>) {
    state.core.missed_clear();
}

/* ---------- the team radio: Pitwall as Claude Code's MCP server ---------- */

/// The tools there are, for their rows in Settings: the core's own list, answered at once.
#[tauri::command]
pub fn radio_tools() -> Vec<crate::core::RadioTool> {
    crate::core::radio_tools()
}

/// The radio as Claude Code has it. It asks Claude Code's CLI, so it runs off the main thread.
#[tauri::command]
pub async fn radio_state(app: AppHandle) -> Result<crate::core::RadioState, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.radio_state(crate::agent::Agent::Claude)).await.map_err(|error| error.to_string())
}

/// Turns the radio on (Pitwall is added to Claude Code's MCP servers) or off (it is taken out).
#[tauri::command]
pub async fn radio_set(app: AppHandle, on: bool) -> Result<crate::core::RadioState, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.radio_set(on)).await.map_err(|error| error.to_string())?
}

/// One tool's switch.
#[tauri::command]
pub fn radio_tool(state: State<'_, AppState>, name: String, on: bool) -> Result<(), String> {
    state.core.radio_tool(&name, on)
}

/// Every tool's switch at once.
#[tauri::command]
pub fn radio_tools_all(state: State<'_, AppState>, on: bool) {
    state.core.radio_tools_all(on);
}

/// Today's calls of a session over the radio, the newest first.
#[tauri::command]
pub fn radio_calls(state: State<'_, AppState>, session: String) -> Vec<crate::core::RadioCall> {
    state.core.radio_calls(&session)
}

/* ---------- the output pane ---------- */

/// Opens the file an output line names (`file`, as it was printed) in the editor at `line`:
/// only a file of the project at `path` (`Core::open_reference`). False when there is none.
/// `own_folder`: the Files window's, a path from the project's own folder. It may look through
/// the project's folder, so it runs off the main thread.
#[tauri::command]
pub async fn open_reference(app: AppHandle, path: String, file: String, line: u32, column: Option<u32>, own_folder: bool) -> bool {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.open_reference(&path, &file, line, column, own_folder)).await.unwrap_or(false)
}

/* ---------- the Files window: a listed project's folders and files, read only (core/explorer.rs) ---------- */

/// The folder `dir` of the project at `path` (`""` its root), at most `limit` entries.
#[tauri::command]
pub async fn explorer_list(app: AppHandle, path: String, dir: String, limit: usize) -> Option<crate::core::Listing> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.explorer_list(&path, &dir, limit)).await.ok().flatten()
}

/// A file of the project, as the window shows it: its text, or why not.
#[tauri::command]
pub async fn explorer_read(app: AppHandle, path: String, file: String) -> Option<crate::core::FileView> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.explorer_read(&path, &file)).await.ok().flatten()
}

/// A picture a Markdown file names, for its preview: a data URL, or nothing (`core/explorer.rs`).
#[tauri::command]
pub async fn explorer_image(app: AppHandle, path: String, file: String) -> Option<String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.explorer_image(&path, &file)).await.ok().flatten()
}

/// The Git state of the project's paths; nothing when it isn't a Git work tree.
#[tauri::command]
pub async fn explorer_status(app: AppHandle, path: String) -> Option<Vec<crate::core::GitMark>> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.explorer_status(&path)).await.ok().flatten()
}

/// What changed in a file of the project since the last commit.
#[tauri::command]
pub async fn explorer_diff(app: AppHandle, path: String, file: String) -> Option<String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.explorer_diff(&path, &file)).await.ok().flatten()
}

/// The project's files for the window's search.
#[tauri::command]
pub async fn explorer_files(app: AppHandle, path: String) -> Option<crate::core::FileIndex> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.explorer_files(&path)).await.ok().flatten()
}

/// The lines of the project's files that hold what the window's search was given; `None` once
/// a newer search of the project replaced it.
#[tauri::command]
pub async fn explorer_grep(app: AppHandle, path: String, query: crate::core::TextQuery) -> Option<crate::core::Found> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.explorer_grep(&path, &query)).await.ok().flatten()
}

/// The history of the project's branch and its upstream, `limit` commits after `skip`.
#[tauri::command]
pub async fn explorer_log(app: AppHandle, path: String, skip: usize, limit: usize) -> Option<crate::core::History> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.explorer_log(&path, skip, limit)).await.ok().flatten()
}

/// The files a commit of the project changed.
#[tauri::command]
pub async fn explorer_commit(app: AppHandle, path: String, id: String) -> Option<Vec<crate::core::CommitFile>> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.explorer_commit(&path, &id)).await.ok().flatten()
}

/// What a commit of the project changed in one file (and, renamed, where it came from).
#[tauri::command]
pub async fn explorer_commit_diff(app: AppHandle, path: String, id: String, file: String, from: Option<String>) -> Option<String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.explorer_commit_diff(&path, &id, &file, from.as_deref())).await.ok().flatten()
}

/// Each open file's size and last change, as the Files window asks for them every few seconds
/// to see one changed on disk (`explorer_write::stamp_of`).
#[tauri::command]
pub async fn explorer_stamps(app: AppHandle, path: String, files: Vec<String>) -> Vec<Option<String>> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.explorer_stamps(&path, &files)).await.unwrap_or_default()
}

/// A file saved from the Files window's editor, only while it holds the version the window read
/// (`base`), unless the user said to write over it (`force`).
#[tauri::command]
pub async fn explorer_save(app: AppHandle, path: String, file: String, text: String, bom: bool, base: Option<String>, force: bool) -> crate::core::SaveResult {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.explorer_save(&path, &file, &text, bom, base.as_deref(), force))
        .await
        .unwrap_or(crate::core::SaveResult::Refused { reason: crate::core::Refusal::Failed })
}

/// "New File…" and "New Folder…" in the tree's menu: the new entry's path.
#[tauri::command]
pub async fn explorer_create(app: AppHandle, path: String, dir: String, name: String, folder: bool) -> Result<String, crate::core::Refusal> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.explorer_create(&path, &dir, &name, folder)).await.unwrap_or(Err(crate::core::Refusal::Failed))
}

/// "Rename" in the tree's menu: the entry's new path.
#[tauri::command]
pub async fn explorer_rename(app: AppHandle, path: String, file: String, name: String) -> Result<String, crate::core::Refusal> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.explorer_rename(&path, &file, &name)).await.unwrap_or(Err(crate::core::Refusal::Failed))
}

/// "Duplicate" in the tree's menu: the copy's path.
#[tauri::command]
pub async fn explorer_duplicate(app: AppHandle, path: String, file: String) -> Result<String, crate::core::Refusal> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.explorer_duplicate(&path, &file)).await.unwrap_or(Err(crate::core::Refusal::Failed))
}

/// "Move to Trash" in the tree's menu, once the user said yes.
#[tauri::command]
pub async fn explorer_trash(app: AppHandle, path: String, file: String) -> Result<(), crate::core::Refusal> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.explorer_trash(&path, &file)).await.unwrap_or(Err(crate::core::Refusal::Failed))
}

/// How many files the Files window holds changed and not saved: a quit asks about them first.
#[tauri::command]
pub fn files_unsaved(app: AppHandle, count: usize) {
    crate::unsaved::set_count(&app, count);
}

/// The unsaved files' dialog is up for the quit that was held.
#[tauri::command]
pub fn files_unsaved_shown() {
    crate::unsaved::shown();
}

/// The unsaved files' dialog answered: `go` once they were saved or let go, else Cancel.
#[tauri::command]
pub fn files_quit_answer(app: AppHandle, go: bool) {
    crate::unsaved::answer(&app, go);
}

/// A file or folder of the project shown in Finder (Explorer, the file manager).
#[tauri::command]
pub async fn explorer_reveal(app: AppHandle, path: String, file: String) -> bool {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    let Ok(Some(found)) = tauri::async_runtime::spawn_blocking(move || core.explorer_path(&path, &file)).await else {
        return false;
    };
    tauri_plugin_opener::reveal_item_in_dir(found).is_ok()
}

/// A folder of the terminal panel's project column shown in Finder (Explorer, the file manager):
/// a listed project's, the projects folder or one right inside it (`Core::folder_to_show`).
#[tauri::command]
pub async fn reveal_folder(app: AppHandle, path: String) -> bool {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    let Ok(Some(found)) = tauri::async_runtime::spawn_blocking(move || core.folder_to_show(&path)).await else {
        return false;
    };
    tauri_plugin_opener::reveal_item_in_dir(found).is_ok()
}

/* ---------- the chequered flag: what is still open (core/flag.rs, flag.rs) ---------- */

/// What is still open, and whether a quit waits on the dialog's answer. `fresh`: the projects'
/// Git state is read again first (as the dialog opens), so it runs off the main thread.
#[tauri::command]
pub async fn flag_state(app: AppHandle, fresh: bool) -> Result<crate::core::FlagState, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || {
        if fresh {
            core.flag_refresh(crate::flag::FRESH);
        }
        core.flag_state()
    })
    .await
    .map_err(|error| error.to_string())
}

/// Whether a quit from Pitwall's own menus shows what is still open first: Settings › General's
/// switch and the dialog's box.
#[tauri::command]
pub fn flag_set(state: State<'_, AppState>, on: bool) {
    state.core.set_flag_at_quit(on);
}

/// The dialog is up for the quit that was held.
#[tauri::command]
pub fn flag_shown() {
    crate::flag::shown();
}

/// "Cancel" on a held quit (Esc, a click outside, the dialog gone): Pitwall stays, and the next
/// quit asks again.
#[tauri::command]
pub fn flag_keep(state: State<'_, AppState>) {
    state.core.quit_dropped();
}

/// "Close everything": the quit that was held goes on, and every terminal tab's and chat's
/// session ends with it, whatever Settings says of quits the flag doesn't hold.
#[tauri::command]
pub fn flag_quit(app: AppHandle, state: State<'_, AppState>) {
    state.core.end_sessions_at_quit();
    app.exit(0);
}

/// "Keep the agents running and quit": the quit that was held goes on, and the terminal tabs and
/// chats run on in their holders.
#[tauri::command]
pub fn flag_quit_keep(app: AppHandle, state: State<'_, AppState>) {
    state.core.keep_sessions_at_quit();
    app.exit(0);
}

/// "Stop all" in the dialog: every server and every running command.
#[tauri::command]
pub fn flag_stop_all(state: State<'_, AppState>) {
    state.core.flag_stop_all();
}

/// A listed project shown in the window's list, for the new shell tab its terminal panel then
/// opens. Async, as every command that brings a window up.
#[tauri::command]
pub async fn flag_terminal(app: AppHandle, path: String) -> Result<(), String> {
    app.state::<AppState>().core.flag_terminal(&path)
}

/// The window's Board page. Async, as every command that brings a window up.
#[tauri::command]
pub async fn flag_board(app: AppHandle) {
    app.state::<AppState>().core.flag_board();
}

/* ---------- the mini tower (tower.rs) ---------- */

/// Shows or hides the mini tower. Async, as is every command that can make a window.
#[tauri::command]
pub async fn tower_show(app: AppHandle, on: bool) -> Result<(), String> {
    app.state::<AppState>().core.set_tower_option("on", on)?;
    crate::tower::sync(&app);
    Ok(())
}

/// One of the tower's other switches: `hideStopped` (projects that neither run nor have Claude
/// in them are left out), `allSpaces` (it shows on every desktop) or `shortcut` (its global
/// shortcut; an error when the keys can't be registered, and the switch stays off).
#[tauri::command]
pub fn tower_option(app: AppHandle, state: State<'_, AppState>, option: String, on: bool) -> Result<(), String> {
    match option.as_str() {
        "shortcut" => crate::shortcuts::apply(&app, crate::shortcuts::Which::Tower, on, &state.core.settings().tower.shortcut_keys)?,
        "hideStopped" | "allSpaces" => {}
        _ => return Err(format!("unknown option: {option}")),
    }

    state.core.set_tower_option(&option, on)?;
    crate::tower::sync(&app);
    Ok(())
}

/// How the tower is drawn: `list` (a row per project) or `strip` (one row of codes).
#[tauri::command]
pub fn tower_form(state: State<'_, AppState>, form: String) -> Result<(), String> {
    state.core.set_tower_form(&form)
}

/// New keys for the tower's shortcut, which is on from then. If they can't be registered
/// (another app holds them, or the quick switcher's shortcut does) the old ones come back.
/// Either way the quick switcher's, dropped while the keys were recorded, is registered again.
#[tauri::command]
pub fn tower_shortcut(app: AppHandle, state: State<'_, AppState>, keys: String) -> Result<(), String> {
    let taken = crate::shortcuts::take(&app, crate::shortcuts::Which::Tower, &keys, &state.core.settings());
    if taken.is_ok() {
        state.core.set_tower_shortcut_keys(keys);
    }
    crate::shortcuts::resume(&app, &state.core);
    taken
}

/// What a Linux desktop lets Pitwall do, for Settings (`desk.rs`); nothing to say elsewhere.
#[tauri::command]
pub fn desk_view() -> crate::desk::View {
    crate::desk::view()
}

/// The quick switcher's window as tall as its panel, on Linux (`desk::fit`); the page sizes it by
/// itself elsewhere. Only its own page may say so.
#[tauri::command]
pub fn switcher_fit(window: tauri::WebviewWindow, width: f64, height: f64) {
    #[cfg(target_os = "linux")]
    if window.label() == crate::SWITCHER {
        crate::desk::fit(&window, width.clamp(1.0, 2000.0), height.clamp(1.0, 2000.0));
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (window, width, height);
}

/// The tower's page has drawn: how large its content is. Its window takes that size and, when
/// it is to be shown and isn't yet, comes up. Only the tower's own page may say so.
#[tauri::command]
pub fn tower_fit(window: tauri::WebviewWindow, width: f64, height: f64) {
    if window.label() == crate::tower::LABEL {
        crate::tower::fit(&window, width, height);
    }
}

/* ---------- the command line: the `pitwall` command and `pitwall://` links (core/cli) ---------- */

/// Settings › Telefon: the door, its addresses, the pairing under way and the paired phones
/// (`core/phone/`). It reads the network's addresses, so it runs off the main thread.
#[tauri::command]
pub async fn phone_status(app: AppHandle) -> Result<crate::core::PhoneStatus, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.phone_status()).await.map_err(|error| error.to_string())
}

/// Settings › Telefon's switches: on, its paths, its port, shells, the grant's minutes.
#[tauri::command]
pub async fn phone_door_set(app: AppHandle, door: crate::settings::PhoneDoorSettings) -> Result<(), String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.phone_door_set(door)).await.map_err(|error| error.to_string())?
}

/// A new pairing: its QR, good for two minutes; the phone gets `level` and `terminal`.
#[tauri::command]
pub async fn phone_pair_start(app: AppHandle, level: String, terminal: String) -> Result<crate::core::PhoneStatus, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.phone_pair_start(&level, &terminal)).await.map_err(|error| error.to_string())?
}

/// The user's yes or no to the six digits both screens show.
#[tauri::command]
pub fn phone_pair_answer(app: AppHandle, yes: bool) {
    app.state::<AppState>().core.phone_pair_answer(yes);
}

#[tauri::command]
pub fn phone_pair_cancel(app: AppHandle) {
    app.state::<AppState>().core.phone_pair_cancel();
}

/// A paired phone's level, terminal right or name.
#[tauri::command]
pub fn phone_device_set(app: AppHandle, id: String, level: Option<String>, terminal: Option<String>, name: Option<String>) -> Result<(), String> {
    app.state::<AppState>().core.phone_device_set(&id, level.as_deref(), terminal.as_deref(), name.as_deref())
}

/// A paired phone's voice switch: whether its takes are written down by this Mac's whisper.
#[tauri::command]
pub fn phone_device_voice(app: AppHandle, id: String, on: bool) -> Result<(), String> {
    app.state::<AppState>().core.phone_device_voice(&id, on)
}

/// Settings › Telefon's "Kilit ekranında proje adı" for a paired phone.
#[tauri::command]
pub fn phone_device_names(app: AppHandle, id: String, on: bool) -> Result<(), String> {
    app.state::<AppState>().core.phone_device_names(&id, on)
}

/// Forgets a paired phone; it can come in no more.
#[tauri::command]
pub async fn phone_device_remove(app: AppHandle, id: String) -> Result<(), String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.phone_device_remove(&id)).await.map_err(|error| error.to_string())?
}

/// Telefonu çıkar: cuts the phone (every phone when none) off now.
#[tauri::command]
pub fn phone_cut(app: AppHandle, device: Option<String>) {
    app.state::<AppState>().core.phone_cut(device.as_deref());
}

/// A new key for the Mac: every phone pairs again.
#[tauri::command]
pub fn phone_rekey(app: AppHandle) -> Result<(), String> {
    app.state::<AppState>().core.phone_rekey()
}

/// Where the `pitwall` command is. It asks the shell for its PATH, so it runs off the main thread.
#[tauri::command]
pub async fn cli_state(app: AppHandle) -> Result<crate::core::CliState, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.cli_state()).await.map_err(|error| error.to_string())
}

/// Puts the command on the shell's PATH, as a link to this app, and says where it is.
#[tauri::command]
pub async fn cli_install(app: AppHandle) -> Result<crate::core::CliState, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.cli_install()).await.map_err(|error| error.to_string())?
}

/// Takes the command out again: only a link that leads to this app.
#[tauri::command]
pub async fn cli_remove(app: AppHandle) -> Result<crate::core::CliState, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.cli_remove()).await.map_err(|error| error.to_string())?
}

/// Whether `pitwall://` links are answered.
#[tauri::command]
pub async fn cli_links(app: AppHandle, on: bool) -> Result<(), String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.cli_links(on)).await.map_err(|error| error.to_string())?
}

/// Puts the link that does `action` (`start` | `stop` | `restart` | `show`) to the listed
/// project at `path` on the clipboard.
#[tauri::command]
pub fn cli_copy_link(app: AppHandle, state: State<'_, AppState>, path: String, action: String) -> Result<(), String> {
    let link = state.core.link_text(&path, &action).ok_or_else(|| format!("unknown link: {action}"))?;
    crate::copy_text(&app, link);
    Ok(())
}

/// The quick switcher's `+`: the listed project looked at last, which a new card is offered
/// for first; none when no listed project was ever looked at.
#[tauri::command]
pub async fn last_looked(app: AppHandle) -> Option<String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.last_looked()).await.ok().flatten()
}

/// The agent, the model and the mode the window chose for a session, as it names them. None is
/// used as it comes: `gated` keeps only the values of the fixed lists (`start.rs`, `agent.rs`);
/// no agent, or one not known, is Claude.
#[derive(serde::Deserialize)]
pub struct StartChoice {
    agent: Option<String>,
    model: Option<String>,
    mode: Option<String>,
    /// A chat's effort (`start::Effort`); a terminal's start has none.
    #[serde(default)]
    effort: Option<String>,
}

impl StartChoice {
    fn gated(&self) -> crate::start::Start {
        crate::start::Start::chosen(self.agent.as_deref(), self.model.as_deref(), self.mode.as_deref())
    }

    /// A Claude chat's start, each word of its list (`ChatStart::of`).
    fn chat(&self) -> crate::start::ChatStart {
        crate::start::ChatStart::of(self.model.as_deref(), self.mode.as_deref(), self.effort.as_deref())
    }

    /// A Codex chat's start, each word of its list (`CodexChatStart::of`).
    fn codex_chat(&self) -> crate::start::CodexChatStart {
        crate::start::CodexChatStart::of(self.model.as_deref(), self.mode.as_deref(), self.effort.as_deref())
    }

    /// An Antigravity chat's start: its model a slug (`agy models` checks it as the chat starts),
    /// its mode one of the four words, one it doesn't know the one that asks.
    fn antigravity_chat(&self) -> crate::agent::antigravity::AntigravityStart {
        use crate::agent::antigravity::{AntigravityMode, AntigravityStart, Slug};
        AntigravityStart { model: self.model.as_deref().and_then(Slug::parse), mode: self.mode.as_deref().map(|mode| AntigravityMode::parse(mode).unwrap_or(AntigravityMode::Asks)).unwrap_or_default() }
    }
}

/// Tells a card up next to wait until its agent's limits refill, as the last reading of them
/// says (Claude's 5-hour session; Codex's, `Fuel::refill_of`): the core gives it then, in its
/// turn among the cards that wait for that agent's refill too, with the agent, the model and in
/// the mode of `start` (without it, the project's own). The moment is the core's own reading,
/// never the window's.
#[tauri::command]
pub fn board_schedule(state: State<'_, AppState>, id: String, start: Option<StartChoice>) -> Result<(), String> {
    let start = match start {
        Some(start) => start.gated(),
        None => state.core.board_start(&id)?,
    };
    let at = state.fuel.refill_of(start.agent).ok_or_else(|| t!("core.start.noRefill"))?;
    state.core.board_schedule(&id, at, true, start)
}

/// The card waits no longer; it stays up next.
#[tauri::command]
pub fn board_unschedule(state: State<'_, AppState>, id: String) {
    state.core.board_unschedule(&id);
}

/// "Give now" on a card that waits: given at once with what was chosen for it, unless it waits
/// no longer (`None`). It starts a shell, so it runs off the main thread.
#[tauri::command]
pub async fn board_give_now(app: AppHandle, id: String, cols: Option<u16>, rows: Option<u16>) -> Result<Option<crate::core::TerminalView>, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.board_give_now(&id, cols.zip(rows))).await.map_err(|error| error.to_string())?
}

/* ---------- the night shift ---------- */

/// A card of the shift as the plan has it (`core/night.rs`): with the start it showed.
#[derive(serde::Deserialize)]
pub struct NightCard {
    card: String,
    start: StartChoice,
    second: bool,
}

#[tauri::command]
pub fn night_state(state: State<'_, AppState>) -> crate::core::NightState {
    state.core.night_state()
}

#[tauri::command]
pub fn night_estimates(state: State<'_, AppState>) -> Vec<crate::core::CardEstimate> {
    state.core.night_estimates()
}

/// Off the main thread, as what follows: a look may give a card, which starts a shell.
#[tauri::command]
pub async fn night_start(app: AppHandle, rules: crate::core::NightRules, cards: Vec<NightCard>) -> Result<(), String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    let cards = cards.into_iter().map(|card| crate::core::Planned { card: card.card, start: card.start.gated(), second: card.second }).collect();
    tauri::async_runtime::spawn_blocking(move || core.night_start(rules, cards)).await.map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn night_stopping(app: AppHandle, stopping: bool) -> Result<(), String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.night_stopping(stopping)).await.map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn night_end(app: AppHandle) -> Result<(), String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.night_end()).await.map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn night_drop(app: AppHandle, card: String) -> Result<(), String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.night_drop(&card)).await.map_err(|error| error.to_string())
}

#[tauri::command]
pub fn night_seen(state: State<'_, AppState>) {
    state.core.night_seen();
}

/* ---------- Codex ---------- */

/// Adds Pitwall's hook to Codex's `hooks.json` (Codex runs it once the user trusted it there).
#[tauri::command]
pub fn install_codex_hook(state: State<'_, AppState>) -> Result<(), String> {
    state.core.install_codex_hook()
}

#[tauri::command]
pub fn install_antigravity_hook(state: State<'_, AppState>) -> Result<(), String> {
    state.core.install_antigravity_hook()
}

#[tauri::command]
pub fn uninstall_antigravity_hook(state: State<'_, AppState>) -> Result<(), String> {
    state.core.uninstall_antigravity_hook()
}

/// The models of an agent that is asked for them (`Caps::asks_models`: id, name), as its own CLI
/// lists them for the account in use, held an hour; why there are none.
#[tauri::command]
pub async fn agent_models(state: State<'_, AppState>, agent: crate::agent::Agent) -> Result<Vec<(String, String)>, crate::core::ModelsProblem> {
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || core.agent_models(agent)).await.unwrap_or(Err(crate::core::ModelsProblem::Missing))
}

#[tauri::command]
pub fn uninstall_codex_hook(state: State<'_, AppState>) -> Result<(), String> {
    state.core.uninstall_codex_hook()
}

/// Asks Codex whether it trusts Pitwall's hook ("Check"): its app server runs for a moment, so
/// off the main thread.
#[tauri::command]
pub async fn check_codex_hook(app: AppHandle) -> Result<crate::codex_hooks::CodexTrust, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.check_codex_hook()).await.map_err(|error| error.to_string())?
}

/// The terminal's history of Codex: the project's sessions `codex resume` finds from its folder.
/// It goes through Codex's rollouts, so it runs off the main thread.
#[tauri::command]
pub async fn codex_past(app: AppHandle, path: String) -> Result<Vec<crate::core::PastSession>, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.codex_past(&path)).await.map_err(|error| error.to_string())
}

/// A Codex session of the terminal's history brought up where it runs, or opened again in a new
/// tab of the project's terminals (`codex resume`) once it has ended, as `resume_claude` is.
#[tauri::command]
pub async fn resume_codex(app: AppHandle, path: String, session: String) -> Result<crate::core::Resumed, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.resume_codex(&path, &session)).await.map_err(|error| error.to_string())
}

/// Turns an agent on or off at the user's word (Settings › Agents, the found notice, the first
/// run); a look finds it again for nothing after.
#[tauri::command]
pub fn agent_set_on(state: State<'_, AppState>, agent: crate::agent::Agent, on: bool) -> Result<(), String> {
    state.core.agent_set_on(agent, on)
}

/// Where an agent's fuel shows (Settings › Agents): in the menu bar, in the popover's foot, on the Overview.
#[tauri::command]
pub fn agent_set_fuel(state: State<'_, AppState>, agent: crate::agent::Agent, bar: Option<bool>, popover: Option<bool>, overview: Option<bool>) -> Result<(), String> {
    state.core.agent_set_fuel(agent, bar, popover, overview)
}

/// The user was told that an agent was found and turned on: the notice closes for good.
#[tauri::command]
pub fn agent_told(state: State<'_, AppState>, agent: crate::agent::Agent) {
    state.core.agent_told(agent);
}

/// Looks for the agents' home folders again (the window came back); true when that changed what
/// is found.
#[tauri::command]
pub fn look_for_agents(state: State<'_, AppState>) -> bool {
    state.core.look_for_agents()
}

/// Each agent's version and home folder for Settings › Agents. It asks their CLIs, so it runs off
/// the main thread.
#[tauri::command]
pub async fn agent_details(app: AppHandle) -> Result<Vec<crate::core::AgentDetail>, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.agent_details()).await.map_err(|error| error.to_string())
}

/// Codex's radio as Codex has it. It asks Codex's CLI, so it runs off the main thread.
#[tauri::command]
pub async fn codex_radio_state(app: AppHandle) -> Result<crate::core::RadioState, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.radio_state(crate::agent::Agent::Codex)).await.map_err(|error| error.to_string())
}

/// Turns Codex's radio on (Pitwall is added to Codex's MCP servers) or off (it is taken out).
#[tauri::command]
pub async fn codex_radio_set(app: AppHandle, on: bool) -> Result<crate::core::RadioState, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.codex_radio_set(on)).await.map_err(|error| error.to_string())?
}

/// A later agent's radio as its CLI has it (Antigravity's).
#[tauri::command]
pub async fn agent_radio_state(app: AppHandle, agent: crate::agent::Agent) -> Result<crate::core::RadioState, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.radio_state(agent)).await.map_err(|error| error.to_string())
}

/// A later agent's radio turned on or off (Antigravity's), as Codex's is.
#[tauri::command]
pub async fn agent_radio_set(app: AppHandle, agent: crate::agent::Agent, on: bool) -> Result<crate::core::RadioState, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.agent_radio_set(agent, on)).await.map_err(|error| error.to_string())?
}

/// An Antigravity conversation brought up in its tab, or opened again once it ended.
#[tauri::command]
pub async fn resume_antigravity(app: AppHandle, path: String, session: String) -> Result<crate::core::Resumed, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.resume_antigravity(&path, &session)).await.map_err(|error| error.to_string())
}

/* ---------- the laps (Turlar) ---------- */

#[tauri::command]
pub fn laps_state(state: State<'_, AppState>) -> crate::core::laps::LapsState {
    state.core.laps_state()
}

#[tauri::command]
pub fn lap_save(state: State<'_, AppState>, lap: crate::core::laps::Lap) -> Result<crate::core::laps::Lap, String> {
    state.core.lap_save(lap)
}

#[tauri::command]
pub fn lap_delete(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.core.lap_delete(&id)
}

#[tauri::command]
pub fn lap_switch(state: State<'_, AppState>, id: String, on: bool) -> Result<(), String> {
    state.core.lap_switch(&id, on)
}

#[tauri::command]
pub fn lap_pause(state: State<'_, AppState>, id: String, paused: bool) -> Result<(), String> {
    state.core.lap_pause(&id, paused)
}

/// Starts a script or an agent's tab, so it runs off the main thread.
#[tauri::command]
pub async fn lap_run_now(app: AppHandle, id: String) -> Result<(), String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.lap_run_now(&id)).await.map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn lap_skip_next(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.core.lap_skip_next(&id)
}

#[tauri::command]
pub async fn lap_stop(app: AppHandle, id: String) -> Result<(), String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.lap_stop(&id)).await.map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn lap_day_off(state: State<'_, AppState>, id: String, date: String, every: bool) -> Result<(), String> {
    state.core.lap_day_off(&id, &date, every)
}

#[tauri::command]
pub fn lap_day_on(state: State<'_, AppState>, id: String, date: String) -> Result<(), String> {
    state.core.lap_day_on(&id, &date)
}

#[tauri::command]
pub fn lap_preview(state: State<'_, AppState>, when: crate::core::laps::When, kind: crate::core::laps::LapKind, agent: Option<crate::agent::Agent>, account: Option<String>) -> Result<Vec<u64>, String> {
    state.core.lap_preview_for(&when, kind, agent.unwrap_or_default(), account)
}

/// Asks for the folder a job of no listed project runs in: the folder and how it shows (`~/…`),
/// None when the dialog was cancelled; one where no lap may run is refused (`lap_folder`).
#[tauri::command]
pub async fn lap_pick_folder(app: AppHandle) -> Result<Option<crate::core::laps::PickedFolder>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let mut dialog = app.dialog().file().set_title(t!("core.dialog.lapFolder"));
        if let Some(home) = dirs::home_dir() {
            dialog = dialog.set_directory(home);
        }
        let Some(picked) = dialog.blocking_pick_folder().and_then(|folder| folder.into_path().ok()) else {
            return Ok(None);
        };
        app.state::<AppState>().core.lap_folder(&picked.to_string_lossy()).map(Some)
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn lap_calendar(state: State<'_, AppState>, year: i32, month: u32) -> Vec<crate::core::laps::CalendarDay> {
    state.core.lap_calendar(year, month)
}

#[tauri::command]
pub fn lap_day(state: State<'_, AppState>, date: String) -> Vec<crate::core::laps::DayRow> {
    state.core.lap_day(&date)
}

#[tauri::command]
pub fn lap_runs(state: State<'_, AppState>, id: String) -> Vec<crate::core::laps::LapRun> {
    state.core.lap_runs(&id)
}

/// Reads the runs' sessions' logs, so it runs off the main thread.
#[tauri::command]
pub async fn lap_summaries(app: AppHandle, runs: Vec<String>) -> Result<std::collections::HashMap<String, String>, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.lap_summaries(&runs)).await.map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn lap_result(app: AppHandle, run: String) -> Result<crate::core::laps::LapResult, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.lap_result(&run)).await.map_err(|error| error.to_string())?
}

/// The terminal a run's dialog shows (`Core::lap_terminal`): it may read the process table and
/// open a tab, so it runs off the main thread.
#[tauri::command]
pub async fn lap_terminal(app: AppHandle, run: String, cols: Option<u16>, rows: Option<u16>) -> Result<crate::core::laps::LapTerminal, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.lap_terminal(&run, cols.zip(rows))).await.map_err(|error| error.to_string())?
}

/// A run's dialog let go of its terminal (`Core::lap_terminal_left`): it reads the process table,
/// so it runs off the main thread.
#[tauri::command]
pub async fn lap_terminal_left(app: AppHandle, id: u64) -> Result<(), String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.lap_terminal_left(id)).await.map_err(|error| error.to_string())
}

/// A run's result was opened: it is read from now on (the page's orange dot goes).
#[tauri::command]
pub fn lap_read(state: State<'_, AppState>, run: String) -> Result<(), String> {
    state.core.lap_read(&run)
}

/// The jobs in the order the tower was dragged into (`Core::lap_reorder`).
#[tauri::command]
pub fn lap_reorder(state: State<'_, AppState>, ids: Vec<String>) -> Result<(), String> {
    state.core.lap_reorder(&ids)
}

/// Çoğalt: a paused copy of the job right after it (`Core::lap_duplicate`).
#[tauri::command]
pub fn lap_duplicate(state: State<'_, AppState>, id: String) -> Result<crate::core::laps::Lap, String> {
    state.core.lap_duplicate(&id)
}

/// Sonuçları okundu say: every kept run of the job is read (`Core::lap_read_all`).
#[tauri::command]
pub fn lap_read_all(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.core.lap_read_all(&id)
}

/// The folder the job runs in, opened in Finder (Explorer, the file manager) as an account's is;
/// the page never names a path (`Core::lap_dir`).
#[tauri::command]
pub fn lap_reveal(app: AppHandle, state: State<'_, AppState>, id: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;

    let dir = state.core.lap_dir(&id)?;
    app.opener().open_path(dir.to_string_lossy(), None::<&str>).map_err(|error| error.to_string())
}

/* ---------- chats (core/chat.rs) ---------- */

/// A session a chat forks: its id, and the entry it is cut after.
#[derive(serde::Deserialize)]
pub struct ForkChoice {
    session: String,
    #[serde(default)]
    at: Option<String>,
}

/// A chat tab in the project at `path` (`Core::open_chat`): a new session, one going on
/// (`session`) or forked (`fork`), a new one standing as the chat of session `like` does; fails with `untrusted` before the project's first chat was
/// allowed and `elsewhere` while the session runs elsewhere. `exact`: `start`'s mode was picked
/// (the empty panel's chat box), so Normal isn't the settings' mode for a new chat. `agent`:
/// `codex` for a Codex chat (else `start`'s agent; Claude without either). It starts a process:
/// off the main thread.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn open_chat(
    app: AppHandle,
    path: String,
    agent: Option<String>,
    start: Option<StartChoice>,
    account: Option<String>,
    session: Option<String>,
    fork: Option<ForkChoice>,
    like: Option<String>,
    prompt: Option<crate::chat::wire::ChatOutgoing>,
    worktree: Option<bool>,
    exact: Option<bool>,
) -> Result<crate::core::TerminalOpened, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    let agent = agent.as_deref().or(start.as_ref().and_then(|start| start.agent.as_deref())).and_then(crate::agent::Agent::parse).unwrap_or_default();
    let open = crate::core::ChatOpen {
        agent,
        // Each agent's chat takes its own of the two (`ChatAgent::own`).
        start: start.as_ref().map(StartChoice::chat),
        codex: start.as_ref().map(StartChoice::codex_chat),
        antigravity: start.as_ref().map(StartChoice::antigravity_chat),
        account,
        session,
        fork: fork.map(|fork| (fork.session, fork.at)),
        like,
        prompt,
        worktree: worktree.unwrap_or(false),
        exact: exact.unwrap_or(false),
        pilot: false,
    };
    tauri::async_runtime::spawn_blocking(move || core.open_chat(&path, open).map(|view| crate::core::TerminalOpened::Tab { view })).await.map_err(|error| error.to_string())?
}

/* ---------- Delta, the assistant (`core/assistant.rs`) ---------- */

/// Delta's chat, opened when there is none; its tab's id. Off the main thread: a new chat starts
/// its process.
#[tauri::command]
pub async fn assistant_open(app: AppHandle) -> Result<u64, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.assistant_open()).await.map_err(|error| error.to_string())?
}

/// A message to Delta from the bar, its chat opened first when need be; the chat's id.
#[tauri::command]
pub async fn assistant_send(app: AppHandle, message: crate::chat::wire::ChatOutgoing) -> Result<u64, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.assistant_send(message)).await.map_err(|error| error.to_string())?
}

/// A new conversation with Delta.
#[tauri::command]
pub fn assistant_clear(state: State<'_, AppState>) {
    state.core.assistant_clear();
}

/// Settings › Asistan's form. Off the main thread: a radio's endpoint may open or close.
#[tauri::command]
pub async fn assistant_set(app: AppHandle, settings: crate::settings::AssistantSettings) -> Result<(), String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.assistant_set(settings)).await.map_err(|error| error.to_string())?
}

/// The user's answer to Delta's card `id`: the places of the acts they ticked (none turns it down),
/// and the words they corrected on it (checked by the core, applied to a ticked act alone).
#[tauri::command]
pub async fn assistant_answer(app: AppHandle, id: u64, picked: Vec<usize>, edits: Option<Vec<crate::core::CardEdit>>) -> Result<(), String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    let edits = edits.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || core.assistant_answer_with(id, picked, &edits)).await.map_err(|error| error.to_string())?
}

/// The bar taken (focused, ⌘J): Delta's chat opened in the background when there is none, nothing
/// sent; its id, none while Delta can't run. Off the main thread: a new chat starts its process.
#[tauri::command]
pub async fn assistant_warm(app: AppHandle) -> Result<Option<u64>, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.assistant_warm()).await.map_err(|error| error.to_string())?
}

/// A tab Delta follows, followed no more (the bar's × in its "Takipte" box).
#[tauri::command]
pub fn assistant_unwatch(state: State<'_, AppState>, tab: u64) {
    state.core.assistant_unwatch(tab);
}

/// What Delta's card `id` shows of the mails its acts name (`assistant_card_details`).
#[tauri::command]
pub fn assistant_card_details(state: State<'_, AppState>, id: u64) -> Vec<Option<String>> {
    state.core.assistant_card_details(id)
}

/// The bar's Undo under the answer of Delta's card `card`. Off the main thread: a tab may open.
#[tauri::command]
pub async fn assistant_undo(app: AppHandle, card: u64) -> Result<(), String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.assistant_undo(card)).await.map_err(|error| error.to_string())?
}

/// "… hep kendin yap" on Delta's card: the kind of act `group` goes from "ask" to "self".
#[tauri::command]
pub fn assistant_always(state: State<'_, AppState>, group: String) -> Result<(), String> {
    state.core.assistant_always(&group)
}

/// Delta's conversations for the bar's list: the one open and the earlier ones its agent and
/// account can go on with, each with its name and the time of its last message. It reads files, so
/// off the main thread.
#[tauri::command]
pub async fn assistant_past(app: AppHandle) -> Result<Vec<crate::core::AssistantPast>, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.assistant_past()).await.map_err(|error| error.to_string())
}

/// Delta goes on with its earlier conversation `session`, picked in the bar's list: its chat
/// closes, and the bar opens it again on that session. Off the main thread: a chat's process ends.
#[tauri::command]
pub async fn assistant_resume(app: AppHandle, session: String) -> Result<(), String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.assistant_resume(&session)).await.map_err(|error| error.to_string())?
}

/// The bar told Delta's notice.
#[tauri::command]
pub fn assistant_notice_seen(state: State<'_, AppState>) {
    state.core.assistant_notice_seen();
}

/// Delta's own tokens and cost, today's and the last seven days', for Settings › Asistan: read
/// from its sessions' logs, counts only, and held in memory a minute. It reads files, so off the
/// main thread.
#[tauri::command]
pub async fn assistant_cost(app: AppHandle) -> Result<crate::core::AssistantCost, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.assistant_cost()).await.map_err(|error| error.to_string())
}

/// What runs with an account (Delta, the laps' jobs), for the dialog that removes it.
#[tauri::command]
pub fn account_uses(state: State<'_, AppState>, id: String, agent: Option<String>) -> crate::core::AccountUses {
    let agent = agent.as_deref().and_then(crate::agent::Agent::parse).unwrap_or_default();
    state.core.account_uses(agent, &id)
}

#[tauri::command]
pub fn chat_send(state: State<'_, AppState>, id: u64, message: crate::chat::wire::ChatOutgoing) -> Result<String, String> {
    state.core.chat_send(id, message)
}

#[tauri::command]
pub fn chat_answer(state: State<'_, AppState>, id: u64, request_id: String, answer: crate::chat::control::ChatAnswer) -> Result<(), String> {
    state.core.chat_answer(id, &request_id, &answer)
}

/// Waits for the process's reply: off the main thread.
#[tauri::command]
pub async fn chat_interrupt(app: AppHandle, id: u64, cancel_queued: bool) -> Result<crate::core::ChatInterruptReceipt, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.chat_interrupt(id, cancel_queued)).await.map_err(|error| error.to_string())?
}

/// The CLI's reply to one of the window's controls, made fit for the window. Off the main thread.
#[tauri::command]
pub async fn chat_control(app: AppHandle, id: u64, control: crate::chat::control::ChatControl) -> Result<serde_json::Value, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.chat_control(id, &control)).await.map_err(|error| error.to_string())?
}

/// A chat's Plugins dialog (`core/plugins.rs`): Claude Code's own CLI, run as the chat's account
/// in its project, off the window's thread.
async fn plugins_call<T: Send + 'static>(app: AppHandle, call: impl FnOnce(&crate::core::Core) -> Result<T, String> + Send + 'static) -> Result<T, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || call(&core)).await.map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn plugins_installed(app: AppHandle, id: u64) -> Result<Vec<crate::plugins::Installed>, String> {
    plugins_call(app, move |core| core.plugins_installed(id)).await
}

#[tauri::command]
pub async fn plugins_find(app: AppHandle, id: u64, query: String, offset: usize) -> Result<crate::plugins::Page, String> {
    plugins_call(app, move |core| core.plugins_find(id, &query, offset)).await
}

#[tauri::command]
pub fn plugins_forget(state: State<'_, AppState>) {
    state.core.plugins_forget();
}

#[tauri::command]
pub async fn plugin_details(app: AppHandle, id: u64, plugin: String) -> Result<crate::plugins::Details, String> {
    plugins_call(app, move |core| core.plugin_details(id, &plugin)).await
}

#[tauri::command]
pub async fn plugin_act(app: AppHandle, id: u64, act: crate::plugins::PluginAct) -> Result<crate::plugins::Outcome, String> {
    plugins_call(app, move |core| core.plugin_act(id, &act)).await
}

#[tauri::command]
pub async fn plugin_options(app: AppHandle, id: u64, plugin: String) -> Result<Vec<crate::plugins::OptionField>, String> {
    plugins_call(app, move |core| core.plugin_options(id, &plugin)).await
}

#[tauri::command]
pub async fn plugin_save_options(app: AppHandle, id: u64, plugin: String, values: serde_json::Map<String, serde_json::Value>) -> Result<crate::plugins::Saved, String> {
    plugins_call(app, move |core| core.plugin_save_options(id, &plugin, &values)).await
}

#[tauri::command]
pub async fn marketplaces(app: AppHandle, id: u64) -> Result<Vec<crate::plugins::Marketplace>, String> {
    plugins_call(app, move |core| core.marketplaces(id)).await
}

#[tauri::command]
pub async fn marketplace_act(app: AppHandle, id: u64, act: crate::plugins::MarketAct) -> Result<crate::plugins::Outcome, String> {
    plugins_call(app, move |core| core.marketplace_act(id, &act)).await
}

#[tauri::command]
pub fn chat_buffer(state: State<'_, AppState>, id: u64, since: u64) -> Result<crate::core::ChatBuffer, String> {
    state.core.chat_buffer(id, since)
}

/// A page of a chat's earlier turns before `cursor`: read from the session's log, or asked of
/// Codex (one asleep woken for it), off the main thread.
#[tauri::command]
pub async fn chat_older(app: AppHandle, id: u64, cursor: serde_json::Value) -> Result<crate::core::ChatOlder, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.chat_older(id, &cursor)).await.map_err(|error| error.to_string())?
}

/// The pictures of a chat's messages the window drew without: held by the core, or read from the
/// session's log, off the main thread.
#[tauri::command]
pub async fn chat_pictures(app: AppHandle, id: u64, uuids: Vec<String>) -> Result<std::collections::HashMap<String, Vec<crate::chat::wire::OutImage>>, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.chat_pictures(id, &uuids)).await.map_err(|error| error.to_string())?
}

/// Ends the chat (up to its close ladder) and opens its session in the terminal: off the main
/// thread.
#[tauri::command]
pub async fn chat_to_terminal(app: AppHandle, id: u64) -> Result<crate::core::TerminalOpened, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.chat_to_terminal(id).map(|view| crate::core::TerminalOpened::Tab { view })).await.map_err(|error| error.to_string())?
}

/// Tab `id`'s Claude session goes on with Claude's account `account` (`main` for the main one):
/// a chat in its place (nothing comes back: its frames tell how it went), a Claude Code terminal by
/// the new tab that took its place. Off the main thread: a process is ended and another started.
#[tauri::command]
pub async fn tab_move_account(app: AppHandle, id: u64, account: String) -> Result<Option<crate::core::TerminalView>, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.tab_move(id, &account)).await.map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn chat_restart(app: AppHandle, id: u64) -> Result<(), String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.chat_restart(id)).await.map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn chat_shell(state: State<'_, AppState>, id: u64, line: String) -> Result<String, String> {
    state.core.chat_shell(id, &line)
}

#[tauri::command]
pub fn chat_shell_stop(state: State<'_, AppState>, id: u64, run: String) -> Result<(), String> {
    state.core.chat_shell_stop(id, &run)
}

/// The most text an export writes.
const CHAT_EXPORT_MAX: usize = 64 * 1024 * 1024;

/// An export's file name as the window offers it: a name alone, no folder, nothing hidden.
fn export_name(name: &str) -> String {
    let name: String = name.chars().filter(|c| !c.is_control() && !matches!(c, '/' | '\\' | ':')).collect();
    let name = name.trim().trim_start_matches('.').chars().take(120).collect::<String>();
    match name.is_empty() {
        true => "chat.txt".into(),
        false if std::path::Path::new(&name).extension().is_none() => format!("{name}.txt"),
        false => name,
    }
}

/// Asks where to save chat `id`'s export (`export_conversation`'s text, as the window has it) and
/// writes it there, once: nothing of it is kept. The file's path, or None when the dialog was
/// cancelled.
#[tauri::command]
pub async fn chat_export(app: AppHandle, id: u64, text: String, name: String) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        if !state.core.chat_exists(id) || text.len() > CHAT_EXPORT_MAX {
            return Err(t!("chatCore.error.refused"));
        }
        let mut dialog = app.dialog().file().set_title(t!("chatCore.dialog.export")).set_file_name(export_name(&name));
        if let Some(downloads) = dirs::download_dir().filter(|dir| dir.is_dir()) {
            dialog = dialog.set_directory(downloads);
        }
        let Some(file) = dialog.blocking_save_file().and_then(|file| file.into_path().ok()) else {
            return Ok(None);
        };
        std::fs::write(&file, text.as_bytes()).map_err(|error| t!("chatCore.error.write", error = error))?;
        Ok(Some(file.to_string_lossy().into_owned()))
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Asks for a folder Claude works in too (`/add-dir`) and hands it to chat `id`'s process: the
/// folder, or None when the dialog was cancelled.
#[tauri::command]
pub async fn chat_pick_dir(app: AppHandle, id: u64) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        if !state.core.chat_exists(id) {
            return Err(t!("chatCore.error.gone"));
        }
        let Some(folder) = app.dialog().file().set_title(t!("chatCore.dialog.addDir")).blocking_pick_folder().and_then(|folder| folder.into_path().ok()) else {
            return Ok(None);
        };
        state.core.chat_add_dir(id, &folder)?;
        Ok(Some(folder.to_string_lossy().into_owned()))
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub fn chat_trust(state: State<'_, AppState>, path: String) -> Result<(), String> {
    state.core.chat_trust(&path)
}

#[tauri::command]
pub fn chat_bookmarks(state: State<'_, AppState>, session: String) -> Vec<String> {
    state.core.chat_bookmarks(&session)
}

#[tauri::command]
pub fn chat_bookmark(state: State<'_, AppState>, session: String, message: String, on: bool) -> Result<(), String> {
    state.core.chat_bookmark(&session, &message, on)
}

#[tauri::command]
pub fn chat_terminal_text(state: State<'_, AppState>, id: u64) -> String {
    state.core.chat_terminal_text(id)
}

#[tauri::command]
pub fn set_chat_settings(state: State<'_, AppState>, patch: serde_json::Map<String, serde_json::Value>) -> Result<(), String> {
    state.core.set_chat_settings(&patch)
}

/// The empty chat's ready prompts, as the window left them.
#[tauri::command]
pub fn set_chat_examples(state: State<'_, AppState>, examples: Vec<String>) {
    state.core.set_chat_examples(examples);
}

// Voice messages (`src-tauri/src/voice`): a take is named by the window's id, the model and the
// language spoken come from the chat's settings, or Delta's for a take of its bar.

/// A take's id as the window makes it: a short word of letters, digits, `-` and `_`.
fn voice_id(id: &str) -> Result<(), String> {
    let fine = !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    fine.then_some(()).ok_or_else(|| "bad id".into())
}

fn voice_model(word: &str) -> Result<crate::voice::models::Model, String> {
    crate::voice::models::Model::parse(word).ok_or_else(|| "unknown model".into())
}

#[tauri::command]
pub fn voice_status(state: State<'_, AppState>) -> crate::voice::Status {
    state.voice.status()
}

#[tauri::command]
pub fn voice_download(app: AppHandle, state: State<'_, AppState>, model: String) -> Result<(), String> {
    state.voice.download(&app, voice_model(&model)?)
}

#[tauri::command]
pub fn voice_download_cancel(state: State<'_, AppState>) {
    state.voice.cancel_download();
}

#[tauri::command]
pub fn voice_delete(state: State<'_, AppState>, model: String) -> Result<(), String> {
    state.voice.delete(voice_model(&model)?)
}

/// `language` is the window's (used when the setting says `app`), `prompt` the chat's project's name;
/// `assistant` names a take of Delta's bar, written down as Settings › Asistan says.
#[tauri::command]
pub fn voice_start(app: AppHandle, state: State<'_, AppState>, id: String, language: String, prompt: String, assistant: Option<bool>) -> Result<(), String> {
    voice_id(&id)?;
    let settings = state.core.settings();
    let (model, spoken) = match assistant {
        Some(true) => (settings.assistant.voice_model, settings.assistant.voice_language),
        _ => (settings.chat.voice_model, settings.chat.voice_language),
    };
    let model = crate::voice::models::Model::parse(&model).unwrap_or(crate::voice::models::Model::Small);
    let language = crate::voice::language_of(&spoken, &language);
    state.voice.start(&app, id, model, language, prompt)
}

#[tauri::command]
pub fn voice_by_itself(state: State<'_, AppState>, id: String) {
    state.voice.by_itself(&id);
}

#[tauri::command]
pub fn voice_stop(state: State<'_, AppState>, id: String) {
    state.voice.stop(&id);
}

#[tauri::command]
pub fn voice_cancel(state: State<'_, AppState>, id: String) {
    state.voice.cancel(&id);
}

/// The system's own page for the microphone's permission (macOS, Windows).
#[tauri::command]
pub fn voice_privacy(app: AppHandle) -> Result<(), String> {
    let page = if cfg!(target_os = "macos") {
        "x-apple.systempreferences:com.apple.preference.security?Privacy_Microphone"
    } else if cfg!(windows) {
        "ms-settings:privacy-microphone"
    } else {
        return Err("no such page here".into());
    };
    app.opener().open_url(page, None::<&str>).map_err(|error| error.to_string())
}

/* ---------- the calendar (Settings › Integrations › Takvim, the Overview's meetings) ---------- */

/// Where the system stands on the calendars, and the calendars there are, asked of it now.
#[tauri::command]
pub async fn calendar_view(app: AppHandle) -> Result<crate::core::CalendarView, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.calendar_view()).await.map_err(|error| error.to_string())
}

/// The Takvim row's switch: on asks macOS first, and waits for the user's answer.
#[tauri::command]
pub async fn calendar_set_on(app: AppHandle, on: bool) -> Result<crate::core::CalendarView, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.calendar_set_on(on)).await.map_err(|error| error.to_string())
}

#[tauri::command]
pub fn calendar_pick(state: State<'_, AppState>, ids: Vec<String>) -> Result<(), String> {
    state.core.calendar_pick(ids)
}

/// `overview` or `quiet`.
#[tauri::command]
pub fn calendar_option(state: State<'_, AppState>, option: String, on: bool) -> Result<(), String> {
    state.core.calendar_option(&option, on)
}

/// "Katıl": the core opens the meeting's link in the browser; the window never holds it.
#[tauri::command]
pub fn calendar_join(state: State<'_, AppState>, id: String) -> Result<(), String> {
    state.core.calendar_join(&id)
}

/// macOS's own page for the calendars' permission.
#[tauri::command]
pub fn calendar_privacy(app: AppHandle) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Err("no such page here".into());
    }
    app.opener().open_url("x-apple.systempreferences:com.apple.preference.security?Privacy_Calendars", None::<&str>).map_err(|error| error.to_string())
}

#[tauri::command]
pub fn sessions_meta(state: State<'_, AppState>) -> crate::chat::meta::SessionsMeta {
    state.core.sessions_meta()
}

#[tauri::command]
pub fn set_sessions_meta(state: State<'_, AppState>, patch: crate::chat::meta::SessionsMetaPatch) -> Result<crate::chat::meta::SessionsMeta, String> {
    state.core.set_sessions_meta(patch)
}

/* ---------- the checkpoint: Bitbucket and GitHub (core/hosts.rs) ---------- */

/// Settings › Integrations › Bitbucket and GitHub: asks `gh` for its state, so off the main thread.
#[tauri::command]
pub async fn hosts_view(app: AppHandle) -> Result<crate::core::HostsView, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.hosts_view()).await.map_err(|error| error.to_string())
}

/// "Bağlan": the token is asked of Bitbucket before it is kept. A failure is a fixed reason's id.
#[tauri::command]
pub async fn bitbucket_connect(app: AppHandle, email: String, token: String) -> Result<crate::core::HostsView, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.bitbucket_connect(&email, &token)).await.map_err(|error| error.to_string())?
}

#[tauri::command]
pub async fn bitbucket_disconnect(app: AppHandle) -> Result<crate::core::HostsView, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.bitbucket_disconnect()).await.map_err(|error| error.to_string())?
}

/// One of a host's switches (`on`, `overview`, `reviews`, `notify.failed|green|review|done`).
#[tauri::command]
pub fn hosts_option(state: State<'_, AppState>, host: String, option: String, on: bool) -> Result<(), String> {
    state.core.hosts_option(&host, &option, on)
}

/// A listed project's own switch for its host.
#[tauri::command]
pub fn hosts_project(state: State<'_, AppState>, host: String, path: String, on: bool) -> Result<(), String> {
    state.core.hosts_project(&host, &path, on)
}

/// A red run hidden (`hidden`) or shown again: the Kontrol noktası page's right-click.
#[tauri::command]
pub fn hosts_hide(state: State<'_, AppState>, path: String, hidden: bool) -> Result<(), String> {
    state.core.hosts_hide(&path, hidden)
}

#[tauri::command]
pub fn hosts_refresh(state: State<'_, AppState>) {
    state.core.hosts_refresh();
}

/// The red step's log tail, read now for the run's details and kept nowhere.
#[tauri::command]
pub async fn hosts_log(app: AppHandle, path: String, seen: crate::core::SeenStep) -> Result<crate::core::RunLog, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.hosts_log(&path, &seen)).await.map_err(|error| error.to_string())?
}

/// A page of the host in the browser: `pr`, `run`, or `ask` with the pull request's `id`.
#[tauri::command]
pub fn hosts_open(state: State<'_, AppState>, path: String, what: String, id: Option<u64>) -> Result<(), String> {
    state.core.hosts_open(&path, &what, id)
}

/// A project's pull request's address on the clipboard.
#[tauri::command]
pub fn hosts_copy_pr(app: AppHandle, state: State<'_, AppState>, path: String) -> Result<(), String> {
    crate::copy_text(&app, state.core.hosts_pr_page(&path)?);
    Ok(())
}

/// "Claude'a ver": the run's card at the top of the project's "Up next"; the window gives it.
#[tauri::command]
pub async fn hosts_card(app: AppHandle, path: String) -> Result<crate::core::Card, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.hosts_card(&path)).await.map_err(|error| error.to_string())?
}

/* ---------- Posta (Settings › Integrations › Posta, the Posta page; `core/mail/`) ---------- */

use crate::core::{Core, MailDraft, MailView};
use crate::mail::Problem;

/// A Posta call that may wait on a server (or the user, in a dialog): off the main thread. Its
/// failure is a fixed reason, never a server's text.
async fn mail_off_thread<T: Send + 'static>(app: AppHandle, call: impl FnOnce(std::sync::Arc<Core>) -> Result<T, Problem> + Send + 'static) -> Result<T, Problem> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || call(core)).await.map_err(|_| Problem::Server)?
}

#[tauri::command]
pub fn mail_view(state: State<'_, AppState>) -> MailView {
    state.core.mail_view()
}

/// Posta's switch; off, what waited in the outbox goes into the Drafts first.
#[tauri::command]
pub async fn mail_set_on(app: AppHandle, on: bool) -> Result<MailView, Problem> {
    mail_off_thread(app, move |core| Ok(core.mail_set_on(on))).await
}

/// `overview`, `bar`, `remoteImages` (true or false) or `notify` (`mine`, `all`, `off`).
#[tauri::command]
pub fn mail_option(state: State<'_, AppState>, key: String, value: serde_json::Value) -> Result<MailView, Problem> {
    state.core.mail_option(&key, &value)
}

/// What the address's domain alone says of its servers; nothing is fetched.
#[tauri::command]
pub fn mail_preset(state: State<'_, AppState>, address: String) -> crate::core::MailPresetView {
    state.core.mail_preset(&address)
}

/// An account with a password: its IMAP and SMTP logins tried first, nothing kept when they fail.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn mail_account_add_imap(app: AppHandle, name: String, sender: String, address: String, user: String, password: String, imap: crate::mail::Server, smtp: crate::mail::Server) -> Result<crate::core::MailAccountView, Problem> {
    let form = crate::core::ImapForm { name, sender, address, user, password, imap, smtp };
    mail_off_thread(app, move |core| core.mail_account_add_imap(form)).await
}

/// An account signed in with Google or Microsoft in the browser (5 minutes at most).
#[tauri::command]
pub async fn mail_account_add_oauth(app: AppHandle, provider: crate::settings::MailProvider, name: String, sender: String) -> Result<crate::core::MailAccountView, Problem> {
    mail_off_thread(app, move |core| core.mail_account_add_oauth(provider, &name, &sender)).await
}

#[tauri::command]
pub fn mail_oauth_cancel(state: State<'_, AppState>) {
    state.core.mail_oauth_cancel();
}

/// An account's name, sender's name, signature, switch, servers or login name: given as `patch`, or each as an
/// argument of its own.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn mail_account_edit(
    app: AppHandle,
    id: String,
    patch: Option<crate::core::AccountPatch>,
    name: Option<String>,
    sender: Option<String>,
    signature: Option<String>,
    on: Option<bool>,
    imap: Option<crate::mail::Server>,
    smtp: Option<crate::mail::Server>,
    user: Option<String>,
) -> Result<crate::core::MailAccountView, Problem> {
    let given = patch.unwrap_or_default();
    let patch = crate::core::AccountPatch {
        name: name.or(given.name),
        sender: sender.or(given.sender),
        signature: signature.or(given.signature),
        on: on.or(given.on),
        imap: imap.or(given.imap),
        smtp: smtp.or(given.smtp),
        user: user.or(given.user),
    };
    mail_off_thread(app, move |core| core.mail_account_edit(&id, patch)).await
}

/// An `imap` account's new password, tried before it is kept.
#[tauri::command]
pub async fn mail_account_password(app: AppHandle, id: String, password: String) -> Result<crate::core::MailAccountView, Problem> {
    mail_off_thread(app, move |core| core.mail_account_password(&id, &password)).await
}

/// An OAuth account signed in again.
#[tauri::command]
pub async fn mail_account_renew(app: AppHandle, id: String) -> Result<crate::core::MailAccountView, Problem> {
    mail_off_thread(app, move |core| core.mail_account_renew(&id)).await
}

/// An account whose mailbox didn't open, tried again now.
#[tauri::command]
pub fn mail_account_retry(state: State<'_, AppState>, id: String) -> Result<crate::core::MailAccountView, Problem> {
    state.core.mail_account_retry(&id)
}

/// An account gone, its keyring item with it.
#[tauri::command]
pub async fn mail_account_remove(app: AppHandle, id: String) -> Result<MailView, Problem> {
    mail_off_thread(app, move |core| core.mail_account_remove(&id)).await
}

#[tauri::command]
pub fn mail_folders(state: State<'_, AppState>) -> Vec<crate::core::MailFolderView> {
    state.core.mail_folders()
}

#[tauri::command]
pub async fn mail_list(app: AppHandle, scope: crate::core::MailScope, query: Option<String>) -> Result<crate::core::MailList, Problem> {
    mail_off_thread(app, move |core| core.mail_list(scope, query.as_deref())).await
}

/// A list's next page, as the user came to its end: the messages below those held.
#[tauri::command]
pub async fn mail_list_more(app: AppHandle, scope: crate::core::MailScope) -> Result<crate::core::MailList, Problem> {
    mail_off_thread(app, move |core| core.mail_list_more(scope)).await
}

/// A message opened, and marked seen.
#[tauri::command]
pub async fn mail_open(app: AppHandle, id: String) -> Result<crate::core::MailBody, Problem> {
    mail_off_thread(app, move |core| core.mail_open(&id)).await
}

/// The remote pictures its HTML names, as `data:` URLs; any other address is refused.
#[tauri::command]
pub async fn mail_images(app: AppHandle, id: String, urls: Vec<String>) -> Result<std::collections::HashMap<String, String>, Problem> {
    mail_off_thread(app, move |core| core.mail_images(&id, &urls)).await
}

/// The links of the mail on screen (none as it is let go), which a click on one is told by on
/// macOS (`mail/links.rs`).
#[tauri::command]
pub fn mail_links(urls: Vec<String>) {
    crate::mail::links::show(&urls);
}

/// An attachment saved where the user picks in the system's dialog, under a name made safe: the
/// file's name, none when the dialog was cancelled. The page never names a path.
#[tauri::command]
pub async fn mail_attachment_save(app: AppHandle, id: String, index: usize) -> Result<Option<String>, Problem> {
    let dialogs = app.clone();
    mail_off_thread(app, move |core| {
        let name = core.mail_attachment_name(&id, index)?;
        let mut dialog = dialogs.dialog().file().set_title(t!("core.dialog.mailAttachmentSave")).set_file_name(&name);
        if let Some(downloads) = dirs::download_dir().filter(|dir| dir.is_dir()) {
            dialog = dialog.set_directory(downloads);
        }
        let Some(file) = dialog.blocking_save_file().and_then(|file| file.into_path().ok()) else {
            return Ok(None);
        };
        let bytes = core.mail_attachment_bytes(&id, index)?;
        std::fs::write(&file, bytes).map_err(|_| Problem::Refused)?;
        let shown = file.file_name().map(|name| name.to_string_lossy().into_owned());
        core.mail_saved(Some(file));
        Ok(shown)
    })
    .await
}

/// The attachment saved last, in Finder (Explorer, the file manager).
#[tauri::command]
pub fn mail_attachment_reveal(state: State<'_, AppState>) -> bool {
    state.core.mail_saved(None).filter(|file| file.is_file()).is_some_and(|file| tauri_plugin_opener::reveal_item_in_dir(file).is_ok())
}

/// Read or unread (`seen`), flagged or not (`flagged`).
#[tauri::command]
pub async fn mail_mark(app: AppHandle, ids: Vec<String>, what: String, on: bool) -> Result<(), Problem> {
    mail_off_thread(app, move |core| core.mail_mark(&ids, &what, on)).await
}

#[tauri::command]
pub async fn mail_archive(app: AppHandle, ids: Vec<String>) -> Result<crate::core::MoveDone, Problem> {
    mail_off_thread(app, move |core| core.mail_move_to(&ids, &crate::core::MoveTarget::Archive)).await
}

#[tauri::command]
pub async fn mail_trash(app: AppHandle, ids: Vec<String>) -> Result<crate::core::MoveDone, Problem> {
    mail_off_thread(app, move |core| core.mail_move_to(&ids, &crate::core::MoveTarget::Trash)).await
}

/// A move to a folder of the messages' own account, to the Spam folder or back to the Inbox.
#[tauri::command]
pub async fn mail_move(app: AppHandle, ids: Vec<String>, target: crate::core::MoveTarget) -> Result<crate::core::MoveDone, Problem> {
    mail_off_thread(app, move |core| core.mail_move_to(&ids, &target)).await
}

/// "Geri al" on the strip of a move: the messages back where they were.
#[tauri::command]
pub async fn mail_undo(app: AppHandle, token: String) -> Result<usize, Problem> {
    mail_off_thread(app, move |core| core.mail_undo(&token)).await
}

/// "Tümünü okundu işaretle": every unread mail of the folders, on their servers.
#[tauri::command]
pub async fn mail_mark_all(app: AppHandle, places: Vec<crate::core::MailPlace>) -> Result<usize, Problem> {
    mail_off_thread(app, move |core| core.mail_mark_all(&places)).await
}

/// "Abonelikten çık", once the user said yes in the window.
#[tauri::command]
pub async fn mail_unsubscribe(app: AppHandle, id: String) -> Result<crate::core::Unsubscribed, Problem> {
    mail_off_thread(app, move |core| core.mail_unsubscribe(&id)).await
}

/// "Hepsini kaydet": every attachment into the folder the user picks in the system's dialog,
/// none over a file there; none when the dialog was cancelled. The page never names a path.
#[tauri::command]
pub async fn mail_attachments_save_all(app: AppHandle, id: String) -> Result<Option<crate::core::SavedAll>, Problem> {
    let dialogs = app.clone();
    mail_off_thread(app, move |core| {
        let mut dialog = dialogs.dialog().file().set_title(t!("core.dialog.mailAttachmentsSaveAll"));
        if let Some(downloads) = dirs::download_dir().filter(|dir| dir.is_dir()) {
            dialog = dialog.set_directory(downloads);
        }
        let Some(dir) = dialog.blocking_pick_folder().and_then(|dir| dir.into_path().ok()) else {
            return Ok(None);
        };
        core.mail_save_all(&id, &dir).map(Some)
    })
    .await
}

/// The people of the mail held that a composer's address field offers.
#[tauri::command]
pub async fn mail_contacts(app: AppHandle, query: String) -> Result<Vec<crate::core::Contact>, Problem> {
    mail_off_thread(app, move |core| Ok(core.mail_contacts(&query))).await
}

/// "Özetle": the unread mail summed up by an agent, from their senders, subjects and snippets.
#[tauri::command]
pub async fn mail_agent_digest(app: AppHandle, ids: Vec<String>) -> Result<crate::core::Digest, Problem> {
    mail_off_thread(app, move |core| core.mail_agent_digest(&ids)).await
}

/// Files picked in the system's dialog to go with a message, held in memory (25 MB at most).
#[tauri::command]
pub async fn mail_attach_pick(app: AppHandle) -> Result<crate::core::AttachTaken, Problem> {
    let dialogs = app.clone();
    mail_off_thread(app, move |core| {
        let picked = dialogs.dialog().file().set_title(t!("core.dialog.mailAttach")).blocking_pick_files().unwrap_or_default();
        let files: Vec<std::path::PathBuf> = picked.into_iter().filter_map(|file| file.into_path().ok()).collect();
        Ok(core.mail_attach_take(files))
    })
    .await
}

/// A forward's composer opened: its attachments held, so that it goes though the mail moves on.
#[tauri::command]
pub async fn mail_forward_take(app: AppHandle, id: String) -> Result<(), Problem> {
    mail_off_thread(app, move |core| core.mail_forward_take(&id)).await
}

/// "Gönder": it waits 10 s (the undo strip), then goes.
#[tauri::command]
pub fn mail_send(state: State<'_, AppState>, draft: MailDraft) -> Result<crate::core::OutboxView, Problem> {
    state.core.mail_send(draft)
}

#[tauri::command]
pub fn mail_send_now(state: State<'_, AppState>, nonce: String) -> Result<crate::core::OutboxView, Problem> {
    state.core.mail_send_now(&nonce)
}

/// The files the open composers still hold: kept past the hour's sweep.
#[tauri::command]
pub fn mail_attach_keep(state: State<'_, AppState>, tokens: Vec<String>) {
    state.core.mail_attach_keep(&tokens);
}

/// Files taken off a message, or of a composer closed with its draft saved: let go at once.
#[tauri::command]
pub fn mail_attach_drop(state: State<'_, AppState>, tokens: Vec<String>) {
    state.core.mail_attach_drop(&tokens);
}

/// "Geri al": back to the composer, while it hasn't begun to go.
#[tauri::command]
pub fn mail_send_undo(state: State<'_, AppState>, nonce: String) -> Result<MailDraft, Problem> {
    state.core.mail_send_undo(&nonce)
}

#[tauri::command]
pub fn mail_outbox(state: State<'_, AppState>) -> Vec<crate::core::OutboxView> {
    state.core.mail_outbox()
}

/// A quit held for the outbox: every message that waits goes into its account's Drafts now, never
/// sent. Those that couldn't be parked come back (and stay in the outbox), for the page to ask.
#[tauri::command]
pub async fn mail_outbox_park(app: AppHandle) -> Result<Vec<crate::core::ParkFailure>, Problem> {
    mail_off_thread(app, |core| Ok(core.mail_outbox_park())).await
}

/// The user quits anyway: what still waits in the outbox is dropped, neither sent nor parked.
#[tauri::command]
pub fn mail_outbox_drop(state: State<'_, AppState>) {
    state.core.mail_outbox_drop();
}

/// The composer's text kept in the account's Drafts: the draft's new id.
#[tauri::command]
pub async fn mail_draft_save(app: AppHandle, draft: MailDraft) -> Result<String, Problem> {
    mail_off_thread(app, move |core| core.mail_draft_save(&draft)).await
}

#[tauri::command]
pub async fn mail_draft_open(app: AppHandle, id: String) -> Result<MailDraft, Problem> {
    mail_off_thread(app, move |core| core.mail_draft_open(&id)).await
}

#[tauri::command]
pub async fn mail_draft_discard(app: AppHandle, draft: MailDraft) -> Result<(), Problem> {
    mail_off_thread(app, move |core| core.mail_draft_discard(&draft)).await
}

/// "Projeye bağla ›": `thread`, `from` or `domain`.
#[tauri::command]
pub async fn mail_bind(app: AppHandle, id: String, scope: String, path: String) -> Result<crate::core::MailItem, Problem> {
    mail_off_thread(app, move |core| core.mail_bind(&id, &scope, &path)).await
}

#[tauri::command]
pub async fn mail_unbind(app: AppHandle, id: String) -> Result<crate::core::MailItem, Problem> {
    mail_off_thread(app, move |core| core.mail_unbind(&id)).await
}

#[tauri::command]
pub fn mail_rule_add(state: State<'_, AppState>, path: String, rule: crate::mail::rules::Rule) -> Result<MailView, Problem> {
    state.core.mail_rule_add(&path, &rule)
}

#[tauri::command]
pub fn mail_rule_remove(state: State<'_, AppState>, path: String, rule: crate::mail::rules::Rule) -> Result<MailView, Problem> {
    state.core.mail_rule_remove(&path, &rule)
}

/// "Hepsini unut": every conversation bond, and their file.
#[tauri::command]
pub fn mail_bonds_forget(state: State<'_, AppState>) -> MailView {
    state.core.mail_bonds_forget()
}

/// "Karta çevir": a card in the project's "Up next", the mail's text in its note when asked.
#[tauri::command]
pub async fn mail_card(app: AppHandle, id: String, path: String, with_text: bool) -> Result<crate::core::Card, Problem> {
    mail_off_thread(app, move |core| core.mail_card(&id, &path, with_text)).await
}

/// The mail a card was made of, looked for by its Message-ID: its id.
#[tauri::command]
pub async fn mail_card_open(app: AppHandle, card_id: String) -> Result<Option<String>, Problem> {
    mail_off_thread(app, move |core| core.mail_card_open(&card_id)).await
}

/// "Claude'a yazdır": a reply drafted by the project's agent (none: the first agent on, from the
/// mail alone), read-only, 3 minutes at most; `note` is what the user told it of the reply.
#[tauri::command]
pub async fn mail_agent_draft(app: AppHandle, id: String, path: Option<String>, note: Option<String>) -> Result<String, Problem> {
    mail_off_thread(app, move |core| core.mail_agent_draft(&id, path.as_deref(), note.as_deref().unwrap_or(""))).await
}

#[tauri::command]
pub fn mail_agent_cancel(state: State<'_, AppState>) {
    state.core.mail_agent_cancel();
}

/* ---------- the second eye (`core/second_eye/`) ---------- */

/// Every card's look and what it found, as the `second-eyes` event carries them.
#[tauri::command]
pub fn second_eyes(state: State<'_, AppState>) -> crate::core::EyesView {
    state.core.second_eyes()
}

/// "Okut": `reader` reads what the card changed (`scope`), `focus` being what the user wants it to
/// look at. It goes on in the background.
#[tauri::command]
pub fn second_eye_read(state: State<'_, AppState>, id: String, reader: crate::agent::Agent, scope: crate::core::Scope, focus: String) -> Result<(), crate::core::Why> {
    state.core.second_eye_read(&id, reader, scope, &focus)
}

#[tauri::command]
pub fn second_eye_stop(state: State<'_, AppState>, id: String) {
    state.core.second_eye_stop(&id);
}

/// The findings `ids` and the user's note go to the card's own session; `resume`: one that ended is
/// continued first.
#[tauri::command]
pub async fn second_eye_send(app: AppHandle, id: String, ids: Vec<u32>, note: String, resume: bool) -> Result<crate::core::Came, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || core.second_eye_send(&id, &ids, &note, resume)).await.map_err(|error| error.to_string())
}

/// Whether the card is read again once its session is done with what was sent.
#[tauri::command]
pub fn second_eye_again(state: State<'_, AppState>, id: String, on: bool) {
    state.core.second_eye_again(&id, on);
}

/// The user read that the change goes to the reader's provider.
#[tauri::command]
pub fn second_eye_told(state: State<'_, AppState>) {
    state.core.second_eye_told();
}

/* ---------- the canvases (`canvas.rs`, `core/canvas.rs`) ---------- */

/// Brings the canvases up, on canvas `id` when there is one, from a window they aren't in ("Open the
/// canvas" in the terminals' own window; on Windows the main one's too).
#[tauri::command]
pub fn canvas_window(app: AppHandle, id: Option<String>) {
    crate::canvas::open(&app, id.as_deref());
}

/// ⇧⌘L.
#[tauri::command]
pub fn canvas_toggle(app: AppHandle) {
    crate::canvas::toggle(&app);
}

/// The word the window the canvases stand in shows with every other command of its (`canvas::pass`).
#[tauri::command]
pub fn canvas_pass() -> Result<String, String> {
    crate::canvas::pass().ok_or_else(|| "not this window's".to_string())
}

async fn canvas_off_thread<T: Send + 'static>(app: AppHandle, act: impl FnOnce(std::sync::Arc<crate::core::Core>) -> T + Send + 'static) -> Result<T, String> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || act(core)).await.map_err(|error| error.to_string())
}

#[tauri::command]
pub async fn canvas_open(app: AppHandle, id: String) -> Result<Option<crate::core::Canvas>, String> {
    canvas_off_thread(app, move |core| core.canvas_open(&id)).await
}

/// When the file of each page open was last written; one that is gone gives 0.
#[tauri::command]
pub async fn canvas_stamps(app: AppHandle, pages: Vec<String>) -> Result<std::collections::HashMap<String, u64>, String> {
    canvas_off_thread(app, move |_| crate::canvas::stamps(&pages)).await
}

#[tauri::command]
pub fn canvas_page_close(page: String) {
    crate::canvas::close_page(&page);
}

/// The user's decision, to the session that asked. Where it stands then is in the snapshot.
#[tauri::command]
pub async fn canvas_send(app: AppHandle, id: String, decision: crate::core::Decision) -> Result<crate::core::Stand, String> {
    canvas_off_thread(app, move |core| core.canvas_send(&id, &decision)).await?
}

/// Takes a held answer back; false when it went meanwhile.
#[tauri::command]
pub fn canvas_let_go(state: State<'_, AppState>, id: String) -> bool {
    state.core.canvas_let_go(&id)
}

#[tauri::command]
pub async fn canvas_resume(app: AppHandle, id: String) -> Result<(), String> {
    canvas_off_thread(app, move |core| core.canvas_resume(&id)).await?
}

/// The answer's text on the clipboard; false when there is nothing to copy.
#[tauri::command]
pub fn canvas_copy(app: AppHandle, state: State<'_, AppState>, id: String, decision: crate::core::Decision) -> bool {
    let text = state.core.canvas_text(&id, &decision);
    let some = text.is_some();
    if let Some(text) = text {
        crate::copy_text(&app, text);
    }
    some
}

/// Its tab closed unanswered: it stays among the past ones.
#[tauri::command]
pub fn canvas_put_away(state: State<'_, AppState>, id: String) {
    state.core.canvas_put_away(&id);
}

/// The canvases whose file is no longer there, for the list.
#[tauri::command]
pub async fn canvas_gone(app: AppHandle) -> Result<Vec<String>, String> {
    canvas_off_thread(app, |core| core.canvas_gone()).await
}

#[tauri::command]
pub fn canvas_dismiss(state: State<'_, AppState>, id: String) {
    state.core.canvas_dismiss(&id);
}

/// A link of a canvas, in the browser: only at the user's click on Pitwall's own button.
#[tauri::command]
pub fn canvas_link(state: State<'_, AppState>, url: String) -> Result<(), String> {
    // The page names it, so only a web address: no file, no app's own scheme.
    if !tauri::Url::parse(&url).is_ok_and(|url| matches!(url.scheme(), "http" | "https")) {
        return Err(t!("canvas.error.link"));
    }
    state.core.open_url(&url)
}

/// The page itself in the browser: the file of a page open in the window, and no other.
#[tauri::command]
pub fn canvas_browser(app: AppHandle, page: String) -> Result<(), String> {
    use tauri_plugin_opener::OpenerExt;

    let file = crate::canvas::file_of(&page).and_then(|file| tauri::Url::from_file_path(file).ok()).ok_or_else(|| t!("canvas.error.gone"))?;
    app.opener().open_url(file.as_str(), None::<&str>).map_err(|error| error.to_string())
}

#[tauri::command]
pub fn canvas_hide(app: AppHandle) {
    crate::canvas::hide(&app);
}

/* ---------- Google Chat (Settings › Integrations › Google Chat, its page; `core/gchat/`) ---------- */

use crate::core::{GChatFound, GChatHeld, GChatTaken, GChatTalk, GChatUnsent, GChatView};
use crate::gchat::Problem as ChatProblem;

/// A Google Chat call that may wait on Google (or the user, in a dialog): off the main thread. Its
/// failure is a fixed reason, never Google's text.
async fn gchat_off_thread<T: Send + 'static>(app: AppHandle, call: impl FnOnce(std::sync::Arc<Core>) -> Result<T, ChatProblem> + Send + 'static) -> Result<T, ChatProblem> {
    let core = std::sync::Arc::clone(&app.state::<AppState>().core);
    tauri::async_runtime::spawn_blocking(move || call(core)).await.map_err(|_| ChatProblem::Server)?
}

/// Google Chat's switch; off, everything read goes and the sign-in stays.
#[tauri::command]
pub async fn gchat_set_on(app: AppHandle, on: bool) -> Result<GChatView, ChatProblem> {
    gchat_off_thread(app, move |core| Ok(core.gchat_set_on(on))).await
}

/// `notify` (`mentions`, `all`, `off`), `notifyText`, `overview` or `bar`.
#[tauri::command]
pub async fn gchat_option(app: AppHandle, key: String, value: serde_json::Value) -> Result<GChatView, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_option(&key, &value)).await
}

/// The user's own Google client, into the keyring; its secret never comes back.
#[tauri::command]
pub async fn gchat_client_set(app: AppHandle, id: String, secret: String) -> Result<GChatView, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_client_set(&id, &secret)).await
}

#[tauri::command]
pub async fn gchat_client_remove(app: AppHandle) -> Result<GChatView, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_client_remove()).await
}

/// The sign-in with Google in the browser (5 minutes at most).
#[tauri::command]
pub async fn gchat_sign_in(app: AppHandle) -> Result<GChatView, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_sign_in()).await
}

#[tauri::command]
pub async fn gchat_sign_out(app: AppHandle) -> Result<GChatView, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_sign_out()).await
}

/// A chat brought on screen, its messages read.
#[tauri::command]
pub async fn gchat_open(app: AppHandle, space: String) -> Result<GChatTalk, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_open(&space)).await
}

/// What is held of a chat on screen; nothing is asked of Google while it is held.
#[tauri::command]
pub async fn gchat_talk(app: AppHandle, space: String) -> Result<GChatTalk, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_talk(&space)).await
}

/// The messages before those held.
#[tauri::command]
pub async fn gchat_older(app: AppHandle, space: String) -> Result<GChatTalk, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_older(&space)).await
}

/// One thread whole.
#[tauri::command]
pub async fn gchat_thread(app: AppHandle, thread: String) -> Result<GChatTalk, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_thread(&thread)).await
}

/// A chat read, or unread from message `from` on.
#[tauri::command]
pub async fn gchat_read(app: AppHandle, space: String, from: Option<String>) -> Result<(), ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_read(&space, from.as_deref())).await
}

/// Every chat with something unread, read; the muted ones stay.
#[tauri::command]
pub async fn gchat_read_all(app: AppHandle) -> Result<(), ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_read_all()).await
}

#[tauri::command]
pub async fn gchat_read_thread(app: AppHandle, thread: String) -> Result<(), ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_read_thread(&thread)).await
}

/// Every chat's `mentions` or `unread`.
#[tauri::command]
pub async fn gchat_feed(app: AppHandle, which: String, token: Option<String>) -> Result<GChatFound, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_feed(&which, token.as_deref())).await
}

/// The user's own message, in other words.
#[tauri::command]
pub async fn gchat_edit(app: AppHandle, message: String, text: String) -> Result<(), ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_edit(&message, &text)).await
}

#[tauri::command]
pub async fn gchat_delete(app: AppHandle, message: String) -> Result<(), ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_delete(&message)).await
}

/// The user's reaction put on, or taken off when it is there.
#[tauri::command]
pub async fn gchat_react(app: AppHandle, message: String, emoji: String) -> Result<(), ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_react(&message, &emoji, false)).await
}

/// Who reacted, each with the emoji.
#[tauri::command]
pub async fn gchat_reactors(app: AppHandle, message: String) -> Result<Vec<(String, crate::core::GChatPerson)>, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_reactors(&message)).await
}

/// A message put on its way, once under its id.
#[tauri::command]
pub async fn gchat_send(app: AppHandle, compose: crate::core::GChatCompose) -> Result<(), ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_send(compose)).await
}

#[tauri::command]
pub async fn gchat_retry(app: AppHandle, id: String) -> Result<(), ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_retry(&id)).await
}

/// A message that didn't go let go of; its words and files come back.
#[tauri::command]
pub async fn gchat_discard(app: AppHandle, id: String) -> Result<GChatUnsent, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_discard(&id)).await
}

/// A file pasted or dropped, held in memory until the message goes.
#[tauri::command]
pub async fn gchat_attach_bytes(app: AppHandle, name: String, data: String) -> Result<GChatHeld, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_attach_bytes(&name, &data)).await
}

/// A message's picture, as a `data:` address.
#[tauri::command]
pub async fn gchat_media(app: AppHandle, message: String, index: usize) -> Result<String, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_media(&message, index)).await
}

#[tauri::command]
pub async fn gchat_gif(app: AppHandle, message: String, index: usize) -> Result<Option<String>, ChatProblem> {
    gchat_off_thread(app, move |core| Ok(core.gchat_gif(&message, index))).await
}

/// Someone's picture, from Google's own hosts alone.
#[tauri::command]
pub async fn gchat_photo(app: AppHandle, user: String) -> Result<Option<String>, ChatProblem> {
    gchat_off_thread(app, move |core| Ok(core.gchat_photo(&user))).await
}

/// A chat's details and its members.
#[tauri::command]
pub async fn gchat_info(app: AppHandle, space: String) -> Result<crate::core::GChatSpaceInfo, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_info(&space)).await
}

/// A space's `name`, `description`, `guidelines`, `emoji` or `history`.
#[tauri::command]
pub async fn gchat_space_edit(app: AppHandle, space: String, what: String, to: String) -> Result<crate::core::GChatSpaceInfo, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_space_edit(&space, &what, &to)).await
}

#[tauri::command]
pub async fn gchat_member_add(app: AppHandle, space: String, people: Vec<String>) -> Result<crate::core::GChatSpaceInfo, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_member_add(&space, &people)).await
}

#[tauri::command]
pub async fn gchat_member_role(app: AppHandle, member: String, role: String) -> Result<crate::core::GChatSpaceInfo, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_member_role(&member, &role)).await
}

#[tauri::command]
pub async fn gchat_member_remove(app: AppHandle, member: String) -> Result<crate::core::GChatSpaceInfo, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_member_remove(&member)).await
}

#[tauri::command]
pub async fn gchat_leave(app: AppHandle, space: String) -> Result<(), ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_leave(&space)).await
}

/// How a chat tells of itself, at Google.
#[tauri::command]
pub async fn gchat_space_tell(app: AppHandle, space: String, setting: Option<String>, muted: Option<bool>) -> Result<(), ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_space_tell(&space, setting.as_deref(), muted)).await
}

#[tauri::command]
pub async fn gchat_pins(app: AppHandle, space: String) -> Result<Vec<crate::core::GChatMsg>, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_pins(&space)).await
}

#[tauri::command]
pub async fn gchat_pin(app: AppHandle, message: String, on: bool) -> Result<(), ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_pin(&message, on)).await
}

/// The messages of a chat with files, or with links.
#[tauri::command]
pub async fn gchat_shared(app: AppHandle, space: String, links: bool, token: Option<String>) -> Result<GChatFound, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_shared(&space, links, token.as_deref())).await
}

#[tauri::command]
pub async fn gchat_space_new(app: AppHandle, form: crate::core::GChatNewSpace) -> Result<String, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_space_new(&form)).await
}

/// A direct message or a group chat with these people, the one there is when there is one.
#[tauri::command]
pub async fn gchat_talk_with(app: AppHandle, people: Vec<String>, id: String) -> Result<String, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_talk_with(&people, &id)).await
}

#[tauri::command]
pub async fn gchat_people(app: AppHandle, query: String) -> Result<Vec<crate::core::GChatPerson>, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_people(&query)).await
}

/// Whom a message there may name.
#[tauri::command]
pub async fn gchat_names_in(app: AppHandle, space: String) -> Result<Vec<crate::core::GChatPerson>, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_names_in(&space)).await
}

/// A section of the list made, renamed, moved, deleted, or a chat put into it.
#[tauri::command]
pub async fn gchat_section(app: AppHandle, what: String, section: String, name: String, order: Option<i64>, space: Option<String>) -> Result<(), ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_section(&what, &section, &name, order, space.as_deref())).await
}

/// The user's own status.
#[tauri::command]
pub async fn gchat_status(app: AppHandle, change: crate::core::GChatStatusChange) -> Result<(), ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_status(&change)).await
}

/// The company's own emojis.
#[tauri::command]
pub async fn gchat_emojis(app: AppHandle) -> Result<Vec<serde_json::Value>, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_emojis()).await
}

#[tauri::command]
pub async fn gchat_emoji_new(app: AppHandle, name: String, token: String) -> Result<(), ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_emoji_new(&name, &token)).await
}

#[tauri::command]
pub async fn gchat_emoji_remove(app: AppHandle, name: String) -> Result<(), ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_emoji_remove(&name)).await
}

/// A new Meet meeting's link.
#[tauri::command]
pub async fn gchat_meet(app: AppHandle, access: String) -> Result<String, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_meet(&access)).await
}

/// Files picked in Google's own picker, in the browser.
#[tauri::command]
pub async fn gchat_drive(app: AppHandle) -> Result<Vec<crate::core::GChatDrive>, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_drive()).await
}

/// A chat bound to a project, with what its agents may do there.
#[tauri::command]
pub async fn gchat_bind(app: AppHandle, space: String, path: String, agents: crate::settings::ChatRight) -> Result<GChatView, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_bind(&space, &path, agents)).await
}

#[tauri::command]
pub async fn gchat_unbind(app: AppHandle, space: String, path: String) -> Result<GChatView, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_unbind(&space, &path)).await
}

/// The user's word on a message an agent wants to send.
#[tauri::command]
pub async fn gchat_answer(app: AppHandle, id: String, answer: crate::core::GChatAnswered) -> Result<(), ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_answer(&id, &answer)).await
}

/// A reply written by an agent, for the box; never sent by itself.
#[tauri::command]
pub async fn gchat_draft(app: AppHandle, space: String, thread: Option<String>, path: Option<String>, note: String) -> Result<String, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_draft(&space, thread.as_deref(), path.as_deref(), &note)).await
}

#[tauri::command]
pub fn gchat_view(state: State<'_, AppState>) -> GChatView {
    state.core.gchat_view()
}

/// The list beside the chats: every chat, the sections, the user's own status.
#[tauri::command]
pub fn gchat_side(state: State<'_, AppState>) -> serde_json::Value {
    state.core.gchat_side()
}

/// Which chat is on screen, and whether Pitwall's window is in front.
#[tauri::command]
pub fn gchat_watch(state: State<'_, AppState>, space: Option<String>, front: bool) {
    state.core.gchat_watch(space.as_deref(), front);
}

#[tauri::command]
pub fn gchat_sign_in_cancel(state: State<'_, AppState>) {
    state.core.gchat_sign_in_cancel();
}

#[tauri::command]
pub fn gchat_outbox(state: State<'_, AppState>) -> Vec<crate::core::GChatOut> {
    state.core.gchat_outbox()
}

/// The files a box still holds.
#[tauri::command]
pub fn gchat_attach_keep(state: State<'_, AppState>, tokens: Vec<String>) {
    state.core.gchat_attach_keep(&tokens);
}

#[tauri::command]
pub fn gchat_attach_drop(state: State<'_, AppState>, token: String) {
    state.core.gchat_attach_drop(&token);
}

#[tauri::command]
pub fn gchat_attach_picture(state: State<'_, AppState>, token: String) -> Option<String> {
    state.core.gchat_attach_picture(&token)
}

/// A chat's or a message's address in Google Chat.
#[tauri::command]
pub fn gchat_page(state: State<'_, AppState>, name: String) -> Result<String, ChatProblem> {
    state.core.gchat_page(&name)
}

/// The messages of agents that wait on the user.
#[tauri::command]
pub fn gchat_asks(state: State<'_, AppState>) -> Vec<crate::core::GChatAsk> {
    state.core.gchat_asks()
}

#[tauri::command]
pub fn gchat_ask_picture(state: State<'_, AppState>, id: String, index: usize) -> Option<String> {
    state.core.gchat_ask_picture(&id, index)
}

#[tauri::command]
pub fn gchat_draft_cancel(state: State<'_, AppState>) {
    state.core.gchat_draft_cancel();
}

/// Words looked for in every chat, or in one: `from` a user, `has` a `file` or a `link`, between
/// two moments.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn gchat_search(app: AppHandle, query: String, space: Option<String>, from: Option<String>, has: Option<String>, since: Option<u64>, until: Option<u64>, token: Option<String>) -> Result<GChatFound, ChatProblem> {
    gchat_off_thread(app, move |core| core.gchat_search(&query, space.as_deref(), from.as_deref(), has.as_deref(), since, until, token.as_deref())).await
}

/// Files the user picks in the system's dialog, held in memory until the message goes.
#[tauri::command]
pub async fn gchat_attach_pick(app: AppHandle) -> Result<GChatTaken, ChatProblem> {
    let dialogs = app.clone();
    gchat_off_thread(app, move |core| {
        let picked = dialogs.dialog().file().set_title(t!("core.dialog.gchatAttach")).blocking_pick_files().unwrap_or_default();
        Ok(core.gchat_attach(picked.into_iter().filter_map(|file| file.into_path().ok()).collect()))
    })
    .await
}

/// An attachment saved where the user picks in the system's dialog, under a name made safe: the
/// file's name, none when the dialog was cancelled. The page never names a path.
#[tauri::command]
pub async fn gchat_file_save(app: AppHandle, message: String, index: usize) -> Result<Option<String>, ChatProblem> {
    let dialogs = app.clone();
    gchat_off_thread(app, move |core| {
        let name = core.gchat_file_name(&message, index)?;
        let mut dialog = dialogs.dialog().file().set_title(t!("core.dialog.gchatSave")).set_file_name(&name);
        if let Some(downloads) = dirs::download_dir().filter(|dir| dir.is_dir()) {
            dialog = dialog.set_directory(downloads);
        }
        let Some(file) = dialog.blocking_save_file().and_then(|file| file.into_path().ok()) else {
            return Ok(None);
        };
        core.gchat_file_save(&message, index, &file)?;
        Ok(file.file_name().map(|name| name.to_string_lossy().into_owned()))
    })
    .await
}

/// The attachment saved last, in Finder (Explorer, the file manager).
#[tauri::command]
pub fn gchat_file_reveal(state: State<'_, AppState>) -> bool {
    state.core.gchat_saved().filter(|file| file.is_file()).is_some_and(|file| tauri_plugin_opener::reveal_item_in_dir(file).is_ok())
}
