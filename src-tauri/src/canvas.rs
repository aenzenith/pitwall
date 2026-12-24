//! The canvases ("Tuvaller"): a page an agent wrote (`canvas_show`) in a frame on the left, the
//! decisions asked with it on the right. They float inside Pitwall's own window, as a Files window
//! does (`src/canvas/CanvasWin.vue`; the user's word, 2026-12-23); on Windows, where Tauri's key is
//! in every frame, they keep a window of their own (`CANVAS`), whose page may call almost nothing.
//! `HOST` names the one or the other. This file has what of it isn't the core's (`core/canvas.rs`
//! keeps the canvases and takes the answers to their sessions): how they are brought up, the address
//! their frames load from, and the gate the host's commands go through.
//!
//! A canvas is a page with scripts nobody read, so nothing it holds is trusted:
//! - it is drawn in a frame with no origin (`sandbox="allow-scripts"`, and the same said by the
//!   answer's own policy), from an address of its own (`SCHEME`) under a random id;
//! - its policy lets it fetch nothing, send no form, hold no frame and go nowhere; scripts and
//!   styles come from the file and the two libraries' hosts canvases use, fonts from Google's too;
//! - what no policy holds back is taken from it before its scripts run: WebRTC, and the links that
//!   have a name looked up or a connection opened (`canvas/frames.js`, `without_hints`). The last is
//!   made rare, not impossible: a page set on it could still have a name of its choosing looked up;
//! - what of the app a page could reach is taken out of it before its first script runs
//!   (`canvas/inject.js`);
//! - each of the host's commands runs only with the word its page was given before it had a frame
//!   (`pass`), which no frame can come by. On macOS and Linux Tauri's key is in no frame either;
//! - on Windows Tauri's scripts run in frames too, its invoke key among them, so the key proves
//!   nothing there: the window's page may call the commands in `COMMANDS` and no other (`lets`), so
//!   that a frame that broke out would find no terminal, no file and no project's command behind it.
//!   The web's messages to the app are off in that window besides (`seal`), and what a frame asks
//!   over the web's own requests comes from the origin `null`, which Tauri turns down.
//!
//! Inside Pitwall's window a canvas shares its page's thread: one whose script never ends holds
//! the whole window up, where on Windows it holds up its own alone.
//!
//! The file is read when the frame asks for it and held by nothing here.

use std::collections::HashMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

use tauri::http::Response;
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::i18n::t;
use crate::{terminals, tray, windows, AppState, CANVAS, MAIN};

/// The window the canvases are shown in: Pitwall's own, but on Windows one of theirs.
pub const HOST: &str = if cfg!(windows) { CANVAS } else { MAIN };
/// Tells the main window's page to bring a canvas up in it.
const SHOW: &str = "show-canvas";
/// Tells the page the canvases stand in of one an agent put up, which opens by itself.
const UP: &str = "canvas-up";

/// The address the frames load from. Told apart from the app's own (`tauri:`).
pub const SCHEME: &str = "pitwall-canvas";
/// The largest file shown.
pub const PAGE_MAX: u64 = 25 << 20;
/// The largest picture, script or video beside it.
pub const ASSET_MAX: u64 = 60 << 20;
/// The pages open at once: past it the oldest goes.
const PAGES_MAX: usize = 64;
/// Run in every frame of `HOST` before anything else: what goes out past the policy, and the menu.
pub const IN_FRAMES: &str = include_str!("canvas/frames.js");
/// What runs in the frame before the canvas does.
const INJECT: &str = include_str!("canvas/inject.js");
/// Where a canvas's libraries come from.
const LIBRARIES: &str = "https://unpkg.com https://cdn.jsdelivr.net";

/// The header the host's page shows its word in (`pass`), and the command that gives it.
pub const PASS_HEADER: &str = "pitwall-pass";
const PASS_COMMAND: &str = "canvas_pass";

/// The commands the canvases' own window's page may call. Every other is refused before it runs.
const COMMANDS: [&str; 16] = [
    PASS_COMMAND,
    "get_state",
    "window_ready",
    "canvas_open",
    "canvas_stamps",
    "canvas_page_close",
    "canvas_send",
    "canvas_let_go",
    "canvas_resume",
    "canvas_copy",
    "canvas_put_away",
    "canvas_gone",
    "canvas_dismiss",
    "canvas_link",
    "canvas_browser",
    "canvas_hide",
];

/// Whether the canvases' window is there on this system: where the frame is known to hold (the
/// probe of `docs/KARAR-PENCERESI.md`).
pub const fn supported() -> bool {
    cfg!(any(target_os = "macos", target_os = "linux", windows))
}

/// Whether the page of window `label` may call `command`: the canvases' window its own few, every
/// other window what it always could.
pub fn lets(label: &str, command: &str) -> bool {
    label != CANVAS || COMMANDS.contains(&command)
}

/// The word the host's page shows with its commands, and whether a page of a canvas was opened
/// since: from then on a stranger's script may run behind the same window, and it is given no more.
struct Pass {
    word: Option<String>,
    spent: bool,
}

static PASS: Mutex<Pass> = Mutex::new(Pass { word: None, spent: false });

fn pass_held() -> std::sync::MutexGuard<'static, Pass> {
    PASS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The window's word, while no canvas was opened in the page that asks: only that page can be asking.
pub fn pass() -> Option<String> {
    let mut held = pass_held();
    if held.spent {
        return None;
    }
    if held.word.is_none() {
        held.word = random_id();
    }
    held.word.clone()
}

/// Whether `shown` is the word `command` needs from the window the canvases stand in.
pub fn proven(label: &str, command: &str, shown: Option<&str>) -> bool {
    label != HOST || command == PASS_COMMAND || (shown.is_some() && pass_held().word.as_deref() == shown)
}

/// The window loads its page anew (a reload, a crashed page back): the canvases' frames went with
/// the last one, and the new one is given a word of its own.
pub fn page_started() {
    let mut held = pass_held();
    if held.spent {
        *held = Pass { word: None, spent: false };
        pages().clear();
    }
}

/// Why a file isn't shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Refusal {
    Gone,
    NotHtml,
    TooBig,
    /// The window couldn't be closed to it (`seal`).
    Unguarded,
}

/// A page open in the window: the id its frame is loaded by, its address, and when its file was
/// last written.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct Page {
    pub id: String,
    pub url: String,
    pub stamp: u64,
}

/// The files the window's pages show, by the random id each is loaded by, oldest first.
static PAGES: Mutex<Vec<(String, PathBuf)>> = Mutex::new(Vec::new());

fn pages() -> std::sync::MutexGuard<'static, Vec<(String, PathBuf)>> {
    PAGES.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// 128 random bits, as hex.
pub fn random_id() -> Option<String> {
    let mut raw = [0u8; 16];
    getrandom::fill(&mut raw).ok()?;
    Some(raw.iter().map(|byte| format!("{byte:02x}")).collect())
}

fn is_html(path: &Path) -> bool {
    path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| ext.eq_ignore_ascii_case("html") || ext.eq_ignore_ascii_case("htm"))
}

/// `path` as the file it leads to, links followed, when it may be shown: a regular `.html` or
/// `.htm` file of at most `PAGE_MAX`.
pub fn allowed(path: &Path) -> Result<PathBuf, Refusal> {
    let real = fs::canonicalize(path).map_err(|_| Refusal::Gone)?;
    let meta = fs::metadata(&real).map_err(|_| Refusal::Gone)?;
    if !meta.is_file() || !is_html(&real) {
        return Err(Refusal::NotHtml);
    }
    if meta.len() > PAGE_MAX {
        return Err(Refusal::TooBig);
    }
    Ok(real)
}

/// When `path` was last written, in ms; 0 when it is gone.
pub fn stamp(path: &Path) -> u64 {
    let at = fs::metadata(path).and_then(|meta| meta.modified()).ok().and_then(|at| at.duration_since(UNIX_EPOCH).ok());
    at.map_or(0, |at| at.as_millis() as u64)
}

/// Opens `path` as a page of the window, under an id of its own.
pub fn open_page(path: &Path) -> Result<Page, Refusal> {
    let real = allowed(path)?;
    if cfg!(windows) && !SEALED.load(Ordering::SeqCst) {
        return Err(Refusal::Unguarded);
    }
    let id = random_id().ok_or(Refusal::Gone)?;
    pass_held().spent = true;
    let page = Page { url: format!("{}/{id}/", base()), stamp: stamp(&real), id: id.clone() };
    let mut pages = pages();
    pages.push((id, real));
    let over = pages.len().saturating_sub(PAGES_MAX);
    pages.drain(..over);
    Ok(page)
}

pub fn close_page(id: &str) {
    pages().retain(|(known, _)| known != id);
}

/// The file page `id` shows.
pub fn file_of(id: &str) -> Option<PathBuf> {
    pages().iter().find(|(known, _)| known == id).map(|(_, path)| path.clone())
}

/// When the file of each page asked for was last written.
pub fn stamps(ids: &[String]) -> HashMap<String, u64> {
    let files: Vec<(String, PathBuf)> = pages().iter().filter(|(id, _)| ids.contains(id)).cloned().collect();
    files.into_iter().map(|(id, path)| (id, stamp(&path))).collect()
}

/// `SCHEME` as the webview writes it: WebView2 has no scheme of an app's own.
const fn base() -> &'static str {
    if cfg!(windows) {
        "http://pitwall-canvas.localhost"
    } else {
        "pitwall-canvas://localhost"
    }
}

/// Whether `url` is a canvas's: the frames' address, and no window's but this one's to go to.
pub fn is_canvas(url: &tauri::Url) -> bool {
    url.scheme() == SCHEME || (cfg!(windows) && url.scheme() == "http" && url.host_str() == Some("pitwall-canvas.localhost"))
}

/// What a canvas may do, said with every answer.
fn policy() -> String {
    let own = if cfg!(windows) { base() } else { "pitwall-canvas:" };
    format!(
        "sandbox allow-scripts; default-src 'none'; \
         script-src 'unsafe-inline' 'unsafe-eval' data: blob: {own} {LIBRARIES}; \
         style-src 'unsafe-inline' {own} https://fonts.googleapis.com {LIBRARIES}; \
         font-src data: {own} https://fonts.gstatic.com {LIBRARIES}; \
         img-src data: blob: {own}; media-src data: blob: {own}; worker-src blob:; \
         connect-src 'none'; frame-src 'none'; object-src 'none'; form-action 'none'; base-uri 'none'"
    )
}

/// The canvas's file with the `rel` of its `preconnect` and `dns-prefetch` links spoilt: no policy
/// holds those back, and the parser acts on them before any script could (`canvas/frames.js`).
pub fn without_hints(mut page: Vec<u8>) -> Vec<u8> {
    let mut at = 0;
    while at + 5 <= page.len() {
        if !page[at..at + 5].eq_ignore_ascii_case(b"<link") {
            at += 1;
            continue;
        }
        let end = page[at..].iter().position(|byte| *byte == b'>').map_or(page.len(), |to| at + to);
        for hint in [&b"preconnect"[..], b"dns-prefetch"] {
            for from in at..end.saturating_sub(hint.len() - 1) {
                if page[from..from + hint.len()].eq_ignore_ascii_case(hint) {
                    page[from] = b'x';
                }
            }
        }
        at = end.max(at + 5);
    }
    page
}

/// `%41` as `A`; what isn't an escape stays.
fn unescaped(text: &str) -> String {
    let bytes = text.as_bytes();
    let hex = |at: usize| bytes.get(at).and_then(|byte| (*byte as char).to_digit(16));
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        match (bytes[at], hex(at + 1), hex(at + 2)) {
            (b'%', Some(high), Some(low)) => {
                out.push((high * 16 + low) as u8);
                at += 3;
            }
            (byte, ..) => {
                out.push(byte);
                at += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The kinds of file a canvas may use from its folder, by extension: pictures, styles, scripts,
/// fonts and video. A page (`.html`) or data (`.json`, `.txt`, `.env`) is none.
fn kind_of(path: &Path) -> Option<&'static str> {
    Some(match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "avif" => "image/avif",
        "svg" => "image/svg+xml",
        "css" => "text/css",
        "js" | "mjs" => "text/javascript",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "ttf" => "font/ttf",
        "otf" => "font/otf",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ => return None,
    })
}

/// The file `rest` names in the folder of the canvas `file`: links and `..` followed, it must end
/// inside that folder, under no hidden name, and be of a kind a page uses.
pub fn beside(file: &Path, rest: &str) -> Option<(PathBuf, &'static str)> {
    let folder = file.parent()?;
    let rest = unescaped(rest);
    // Before the disk is asked: on Windows `//host/share/a.png` alone would have the system sign in
    // to that host, and `a:b` names a stream or another drive.
    let plain = |part: Component| matches!(part, Component::Normal(name) if !(cfg!(windows) && name.to_string_lossy().contains(':')));
    if !Path::new(&rest).components().all(plain) {
        return None;
    }
    let real = fs::canonicalize(folder.join(&rest)).ok()?;
    let inside = real.strip_prefix(folder).ok()?;
    if inside.components().any(|part| part.as_os_str().to_string_lossy().starts_with('.')) {
        return None;
    }
    let kind = kind_of(&real)?;
    Some((real, kind))
}

/// What the frame of window `label` is given for `path` (`/<id>/` the canvas, `/<id>/<file>` a file
/// beside it). Nothing for another window, an id there is none of, or a file outside the folder.
pub fn serve(label: &str, path: &str) -> Response<Vec<u8>> {
    let answer = |status: u16, kind: &str, body: Vec<u8>| {
        Response::builder()
            .status(status)
            .header("Content-Type", kind)
            .header("Content-Security-Policy", policy())
            .header("X-Content-Type-Options", "nosniff")
            .header("Referrer-Policy", "no-referrer")
            .header("Cache-Control", "no-store")
            // A name looked up ahead of a click goes out past `connect-src`.
            .header("X-DNS-Prefetch-Control", "off")
            // The frame has no origin: a font or a module of the folder is another's to it.
            .header("Access-Control-Allow-Origin", "*")
            .body(body)
            .unwrap_or_default()
    };
    let none = || answer(404, "text/plain", Vec::new());
    if label != HOST {
        return none();
    }
    let (id, rest) = path.trim_start_matches('/').split_once('/').unwrap_or((path.trim_start_matches('/'), ""));
    let Some(file) = file_of(id) else {
        return none();
    };
    if rest.is_empty() {
        // Looked at again: it may have been swapped for something else since it was opened.
        let Some(body) = allowed(&file).ok().filter(|real| *real == file).and_then(|real| crate::files::read_regular(&real, PAGE_MAX)) else {
            return none();
        };
        let mut page = format!("<!doctype html><script>{INJECT}</script>").into_bytes();
        page.extend(without_hints(body));
        return answer(200, "text/html; charset=utf-8", page);
    }
    let Some((file, kind)) = beside(&file, rest) else {
        return none();
    };
    crate::files::read_regular(&file, ASSET_MAX).map_or_else(none, |body| answer(200, kind, body))
}

/* ---------- the window ---------- */

/// Windows: the web's messages to the app are off in the window (`seal`). No canvas opens before.
static SEALED: AtomicBool = AtomicBool::new(false);

/// Windows: turns `chrome.webview.postMessage` off in the window's web view, for its page and every
/// frame under it (`IsWebMessageEnabled`). It is the one way to the app that doesn't say which frame
/// speaks: Tauri's own commands go over a request, which says its origin. The setting holds from
/// the next page on, so the window's page is loaded again after it.
#[cfg(windows)]
pub fn seal<R: Runtime>(window: &tauri::WebviewWindow<R>) {
    SEALED.store(false, Ordering::SeqCst);
    let _ = window.with_webview(|view| {
        // SAFETY: the web view's own objects, on the thread that made them (`with_webview`).
        let off = unsafe {
            view.controller().CoreWebView2().and_then(|page| page.Settings()).and_then(|settings| {
                settings.SetIsWebMessageEnabled(false)?;
                let mut on = Default::default();
                settings.IsWebMessageEnabled(&mut on)?;
                Ok(!on.as_bool())
            })
        };
        SEALED.store(off.unwrap_or(false), Ordering::SeqCst);
    });
    let own = window.app_handle().config().build.dev_url.clone().filter(|_| tauri::is_dev());
    let _ = own.or_else(|| "http://tauri.localhost/".parse().ok()).map(|url| window.navigate(url));
}

/// Its place, watched as the terminals' window's is.
static STILL: terminals::Still = terminals::Still::new();

/// Brings the canvases up with the keyboard, on canvas `id` when there is one: Pitwall's window with
/// them in it, or their own. Only ever at the user's click or key; what comes by itself is `come_up`.
pub fn open<R: Runtime>(app: &AppHandle<R>, id: Option<&str>) {
    if !supported() {
        return;
    }
    if HOST == MAIN {
        tray::show_main(app);
        // Held for a page that isn't listening yet (`windows::FOR_MAIN`).
        let _ = app.emit(SHOW, serde_json::json!({ "id": id }));
        return;
    }
    if ready(app) {
        if let Some(id) = id {
            say(app, CANVAS, "reveal-canvas", id);
        }
        UNASKED.store(false, Ordering::SeqCst);
        tray::set_dock_visible(app, true);
        windows::open(app, CANVAS);
    }
}

/// A canvas an agent just put up, opened by itself: in Pitwall's window as it stands, never brought
/// up or in front for it, or in a window of their own that takes no keyboard. The page adds it
/// behind the canvas the user looks at (`desk.ts`, `show`).
pub fn come_up<R: Runtime>(app: &AppHandle<R>, id: &str) {
    if !supported() {
        return;
    }
    if HOST == MAIN {
        say(app, MAIN, UP, id);
        return;
    }
    let shown = app.get_webview_window(CANVAS).is_some_and(|window| window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(false));
    if !ready(app) {
        return;
    }
    say(app, CANVAS, if shown { UP } else { "reveal-canvas" }, id);
    if !shown {
        UNASKED.store(true, Ordering::SeqCst);
        tray::set_dock_visible(app, true);
        windows::open(app, CANVAS);
    }
}

/// Tells the page of the window `label` of canvas `id`, now or once it listens.
fn say<R: Runtime>(app: &AppHandle<R>, label: &str, event: &'static str, id: &str) {
    let payload = serde_json::json!({ "id": id });
    if !windows::wait_for(label, event, &payload.to_string()) {
        let _ = app.emit_to(label, event, payload);
    }
}

/// The canvases' own window is there, made where it was left when it wasn't.
fn ready<R: Runtime>(app: &AppHandle<R>) -> bool {
    let made = app.get_webview_window(CANVAS).is_none();
    let Some(window) = windows::get_or_create(app, CANVAS) else {
        return false;
    };
    let _ = window.set_title(&t!("core.window.canvas"));
    if made {
        let left = app.try_state::<AppState>().and_then(|state| state.core.settings().canvas_frame);
        terminals::place(&window, None, left, true, None);
    }
    true
}

/// Their own window comes up next for a canvas nobody asked for: without the keyboard.
static UNASKED: AtomicBool = AtomicBool::new(false);

/// Shows the window without the keyboard: over Pitwall's own windows, or right behind the window
/// of another app the user works in. Shown through Tauri, which would else hold it for hidden and
/// hide it at the next change of its size; that takes the keyboard, so the window that had it has
/// it back, and this one goes over it again.
#[cfg(windows)]
fn show_quietly<R: Runtime>(window: &tauri::WebviewWindow<R>) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, SetWindowPos, HWND_TOP, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE};

    let quiet = window.clone();
    let _ = window.run_on_main_thread(move || {
        // SAFETY: only asks which window is in front.
        let front = unsafe { GetForegroundWindow() };
        let ours = quiet.app_handle().webview_windows().into_values().find(|each| each.is_focused().unwrap_or(false));
        if quiet.is_minimized().unwrap_or(false) {
            let _ = quiet.unminimize();
        }
        let _ = windows::show(&quiet);
        if let Some(ours) = &ours {
            let _ = ours.set_focus();
        }
        let after = if ours.is_some() || front.is_null() { HWND_TOP } else { front };
        if let Ok(hwnd) = quiet.hwnd() {
            // SAFETY: this window's own handle, on the thread that made it; the other is only named.
            unsafe { SetWindowPos(hwnd.0, after, 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE) };
        }
    });
}

pub fn present<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(CANVAS) {
        let quiet = UNASKED.swap(false, Ordering::SeqCst);
        #[cfg(windows)]
        if quiet {
            show_quietly(&window);
            return;
        }
        // Only Windows has this window.
        let _ = quiet;
        let _ = windows::show(&window);
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// ⇧⌘L from a window the canvases aren't in: up, or their own window away while it is in front.
pub fn toggle<R: Runtime>(app: &AppHandle<R>) {
    let front = app.get_webview_window(CANVAS).is_some_and(|window| window.is_visible().unwrap_or(false) && window.is_focused().unwrap_or(false));
    if front {
        hide(app);
    } else {
        open(app, None);
    }
}

/// Puts the window away; its page stays, with the picks not sent yet. The Dock icon goes with
/// Pitwall's last window.
pub fn hide<R: Runtime>(app: &AppHandle<R>) {
    if let Some(window) = app.get_webview_window(CANVAS) {
        let _ = windows::hide(&window);
    }
    let main = app.get_webview_window(MAIN).is_some_and(|main| main.is_visible().unwrap_or(false) || main.is_minimized().unwrap_or(false));
    if !main && !terminals::up(app) {
        tray::set_dock_visible(app, false);
    }
}

/// The window is up, shown or minimised (hidden, it doesn't count): the Dock icon stays.
pub fn up<R: Runtime>(app: &AppHandle<R>) -> bool {
    app.get_webview_window(CANVAS).is_some_and(|window| window.is_visible().unwrap_or(false) || window.is_minimized().unwrap_or(false))
}

pub fn frame_changed<R: Runtime>(app: &AppHandle<R>) {
    terminals::follow_frame(app, CANVAS, &STILL, crate::core::Core::set_canvas_frame);
}

pub fn flush(core: &crate::core::Core) {
    if let Some(frame) = STILL.take() {
        core.set_canvas_frame(frame);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The window's word and its pages are the whole app's: one test at a time.
    static ALONE: Mutex<()> = Mutex::new(());

    /// The gate behind the frame: a canvas that broke out of it, or a page of the window gone
    /// wrong, would type into a terminal or read a file through any command let past, and nobody
    /// would see it.
    #[test]
    fn the_canvas_window_reaches_its_own_commands_alone() {
        let lib = include_str!("lib.rs");
        let handled: Vec<&str> = lib.lines().filter_map(|line| line.trim().strip_prefix("commands::")?.strip_suffix(',')).collect();
        assert!(handled.len() > 200, "the handler's list is read");
        for command in &handled {
            let own = command.starts_with("canvas_") && !matches!(*command, "canvas_window" | "canvas_toggle") || matches!(*command, "get_state" | "window_ready");
            assert_eq!(lets(CANVAS, command), own, "{command} from the canvases' window");
            assert!(lets(MAIN, command), "{command} from the main window");
        }
        for command in COMMANDS {
            assert!(handled.contains(&command), "{command} is there");
        }
        // And none of them without the word its page had before any canvas was open: a frame that
        // knows Tauri's key, as each does on Windows, asks for that word too late.
        let _alone = ALONE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        page_started();
        let word = pass().unwrap();
        assert_eq!(pass().as_ref(), Some(&word), "asked twice before a canvas is open");
        assert!(proven(HOST, "canvas_send", Some(&word)) && proven("terminals", "terminal_write", None));
        assert!(!proven(HOST, "canvas_send", None) && !proven(HOST, "canvas_send", Some("")) && !proven(HOST, "get_state", Some("0123")));
        pass_held().spent = true;
        assert_eq!(pass(), None, "a canvas may be the one asking");
        assert!(proven(HOST, "canvas_send", Some(&word)));
        page_started();
        assert!(!proven(HOST, "canvas_send", Some(&word)), "the last page's word");
        assert_ne!(pass(), Some(word));

        // Pitwall's own page with a canvas in it is held to the same word for whatever it asks.
        assert!(!proven(HOST, "terminal_write", None));

        assert!(!lets(CANVAS, "terminal_write") && !lets(CANVAS, "explorer_read") && !lets(CANVAS, "plugin:shell|open"));
    }

    /// Whatever a canvas's page asks for, no file outside its folder comes back, nor one that is
    /// no picture, style, script, font or video, nor a hidden one; and no other window is served.
    #[test]
    fn nothing_outside_the_canvas_s_folder_is_served() {
        let _alone = ALONE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        SEALED.store(true, Ordering::SeqCst);
        let tmp = tempfile::tempdir().unwrap();
        let folder = tmp.path().join("canvas");
        fs::create_dir_all(folder.join("img")).unwrap();
        fs::create_dir_all(folder.join(".git")).unwrap();
        for (file, text) in [
            ("canvas/page.html", "<p>board</p>"),
            ("canvas/img/a.png", "PICTURE"),
            ("canvas/.git/b.png", "SECRET"),
            ("canvas/notes.txt", "SECRET"),
            ("canvas/data.json", "SECRET"),
            ("canvas/other.html", "SECRET"),
            ("out.png", "SECRET"),
        ] {
            fs::write(tmp.path().join(file), text).unwrap();
        }
        let page = open_page(&folder.join("page.html")).unwrap();
        let body = |label: &str, path: &str| {
            let answer = serve(label, path);
            (answer.status().as_u16(), String::from_utf8_lossy(answer.body()).into_owned())
        };

        let (status, html) = body(HOST, &format!("/{}/", page.id));
        assert!(status == 200 && html.ends_with("<p>board</p>") && html.starts_with("<!doctype html><script>"));
        assert_eq!(body(HOST, &format!("/{}/img/a.png", page.id)), (200, "PICTURE".into()));

        let outside = tmp.path().join("out.png").to_string_lossy().into_owned();
        #[cfg(unix)]
        std::os::unix::fs::symlink(tmp.path().join("out.png"), folder.join("link.png")).unwrap();
        let hints = br#"<LINK rel="stylesheet" href="preconnect.css"><link href=x rel=PreConnect><p>preconnect<link rel='dns-prefetch"#.to_vec();
        let spoilt = br#"<LINK rel="stylesheet" href="xreconnect.css"><link href=x rel=xreConnect><p>preconnect<link rel='xns-prefetch"#.to_vec();
        assert_eq!(without_hints(hints), spoilt, "a link that connects by itself reaches the frame");
        for rest in ["//127.0.0.1/share/a.png", "%5c%5c127.0.0.1%5cshare%5ca.png", "C:/out.png", "img/a.png:b.png", "../out.png", "%2e%2e/out.png", "img/../../out.png", "%2e%2e%2fout.png", &outside, &format!("/{outside}"), "link.png", ".git/b.png", "notes.txt", "data.json", "other.html", "img", "gone.png"] {
            let (status, text) = body(HOST, &format!("/{}/{rest}", page.id));
            assert!(status == 404 && text.is_empty(), "{rest} came back");
        }
        for label in [if HOST == MAIN { CANVAS } else { MAIN }, "terminals", "popover"] {
            assert_eq!(body(label, &format!("/{}/", page.id)).0, 404, "{label} was served");
        }
        assert_eq!(body(HOST, "/0123/").0, 404);

        for name in ["canvas/notes.txt", "canvas", "canvas/gone.html"] {
            assert!(open_page(&tmp.path().join(name)).is_err(), "{name} was opened");
        }
        // A link that calls itself a page leads to what it isn't.
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(folder.join("notes.txt"), folder.join("trick.html")).unwrap();
            assert_eq!(open_page(&folder.join("trick.html")), Err(Refusal::NotHtml));
        }
        close_page(&page.id);
        assert_eq!(body(HOST, &format!("/{}/", page.id)).0, 404);
    }
}
