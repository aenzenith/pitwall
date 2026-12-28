//! The main window and the quick switcher are made the first time they are wanted, not at launch,
//! so a Pitwall started at login keeps only the popover's page. Their settings stay in
//! `tauri.conf.json` (`"create": false`) and are built from there, exactly as at launch.
//!
//! A window made on first use comes up once its page says it is ready (`window_ready`), so the
//! first opening is a painted page whose listeners are in place, not a blank window.

use std::sync::Mutex;
use std::thread;
use std::time::Duration;

use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Emitter, Listener, Manager, Runtime, WebviewWindow, WebviewWindowBuilder};

use crate::{tray, CANVAS, MAIN, SWITCHER, TERMINALS};

/// Should a page never say it is ready, its window comes up after this anyway.
const FALLBACK: Duration = Duration::from_secs(3);

/// Events the switcher, the popover and the mini tower (or the core: a notification, a Claude
/// session in one of Pitwall's terminals) send the main window just before opening it. If the
/// window's page isn't listening yet they would be lost, so the last one waits here and is sent
/// again once it is.
const FOR_MAIN: [&str; 13] = [
    "reveal-project",
    "reveal-files",
    "reveal-output",
    "reveal-fuel",
    "reveal-terminal",
    "focus-terminal",
    "reveal-page",
    "reveal-mail",
    "reveal-gchat",
    "reveal-task",
    "delta-asked",
    "reveal-waiting",
    "show-canvas",
];

/// The most events kept for another window's page (`wait_for`): past it, the oldest go.
const MAX_KEPT: usize = 32;

struct Pages {
    /// Windows whose page is up and listening.
    ready: Vec<String>,
    /// Windows to bring up as soon as their page is.
    waiting: Vec<String>,
    /// One of `FOR_MAIN` with its payload, sent before the main window's page was listening.
    held: Option<(&'static str, String)>,
    /// Events for another window's page (the terminals' window's), with their payloads as JSON,
    /// in the order they came, kept until that page listens (`wait_for`).
    kept: Vec<(String, &'static str, String)>,
}

static PAGES: Mutex<Pages> = Mutex::new(Pages { ready: Vec::new(), waiting: Vec::new(), held: None, kept: Vec::new() });

fn pages() -> std::sync::MutexGuard<'static, Pages> {
    PAGES.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn is_ready(pages: &Pages, label: &str) -> bool {
    pages.ready.iter().any(|l| l == label)
}

/// Keeps what the switcher sends the main window while that window's page isn't there yet.
pub fn setup<R: Runtime>(app: &AppHandle<R>) {
    for event in FOR_MAIN {
        app.listen_any(event, move |sent| {
            let mut pages = pages();
            if !is_ready(&pages, MAIN) {
                pages.held = Some((event, sent.payload().to_string()));
            }
        });
    }
}

/// Whether a window may go to `url`: only to Pitwall's own pages. Nothing a window shows (a
/// project's Markdown in the Files window, say) takes it to another site or file; a web address
/// opens in the browser through `open_url`, never in a window. The window the canvases
/// stand in alone (`canvases`) has frames that go to a canvas's own address (`canvas.rs`).
fn own_page(url: &tauri::Url, dev: Option<&tauri::Url>, canvases: bool) -> bool {
    if crate::canvas::is_canvas(url) {
        return canvases;
    }
    match url.scheme() {
        "tauri" => true,
        // Windows and Android serve the app from here; a dev build's pages come from its dev
        // server (`devUrl`), that one and no other.
        "http" | "https" => url.host_str() == Some("tauri.localhost") || (cfg!(debug_assertions) && dev.is_some_and(|dev| dev.origin() == url.origin())),
        // `about:srcdoc` is a frame the page filled itself (a mail's body, `src/lib/mailHtml.ts`).
        "about" => matches!(url.as_str(), "about:blank" | "about:srcdoc"),
        _ => false,
    }
}

/// A mail's link, clicked: opened in the browser (or the mail app) through `open_url`.
fn open_outside<R: Runtime>(app: &AppHandle<R>, url: &tauri::Url) {
    if matches!(url.scheme(), "http" | "https" | "mailto") {
        if let Some(state) = app.try_state::<crate::AppState>() {
            let _ = state.core.open_url(url.as_str());
        }
    }
}

/// The window `label`, made now from its `tauri.conf.json` entry if it doesn't exist yet. Only
/// for showing it: code that merely hides or looks at a window uses `get_webview_window`.
pub fn get_or_create<R: Runtime>(app: &AppHandle<R>, label: &str) -> Option<WebviewWindow<R>> {
    if let Some(window) = app.get_webview_window(label) {
        return Some(window);
    }

    let config = app.config().app.windows.iter().find(|config| config.label == label)?.clone();
    // Linux composites a see-through window only on some desktops (black corners elsewhere). The
    // switcher's page is told whether this one does (`desk::glass`, and again when that changes)
    // and paints the whole window where it doesn't; every other window is opaque.
    #[cfg(target_os = "linux")]
    let config = tauri::utils::config::WindowConfig { transparent: config.transparent && label == SWITCHER, ..config };
    // Windows: the main window, the terminals' window and the canvases' draw their own title bar (window/TitleBar),
    // the system's is off. Their edges, shadow, corners and resizing stay the system's (the shadow
    // is on by default).
    #[cfg(windows)]
    let config = if label == MAIN || label == TERMINALS || label == CANVAS { tauri::utils::config::WindowConfig { decorations: false, ..config } } else { config };
    // No window opens the Web Inspector, a dev build's neither: no "Inspect Element" in the
    // browser menu of a text field or selectable text, no F12 or Ctrl+Shift+I on Windows, nothing
    // for Safari's Develop menu. Tauri's own ⌥⌘I goes through `internal_toggle_devtools`, which
    // the capability denies (`capabilities/default.json`).
    let config = tauri::utils::config::WindowConfig { devtools: Some(false), ..config };
    // A new page, should an earlier window of this label have gone: not listening yet.
    pages().ready.retain(|l| l != label);
    // macOS: the main window's page draws at the screen's own rate (`full_rate`).
    #[cfg(target_os = "macos")]
    let frames = if label == MAIN { full_rate::configuration(app) } else { None };
    let dev = app.config().build.dev_url.clone();
    let build = || {
        let dev = dev.clone();
        let opener = app.clone();
        let clicked = app.clone();
        let main = label == MAIN;
        let canvases = label == crate::canvas::HOST;
        WebviewWindowBuilder::from_config(app, &config).and_then(|builder| {
            #[cfg(target_os = "macos")]
            let builder = match frames {
                Some(frames) => builder.with_webview_configuration(frames),
                None => builder,
            };
            // A canvas may make frames of its own, where what its page's script takes out is back
            // (canvas/inject.js): every frame of that window starts with what
            // closes the ways to the network that no policy does.
            let builder = if canvases { builder.initialization_script_for_all_frames(crate::canvas::IN_FRAMES) } else { builder };
            #[cfg(target_os = "linux")]
            let builder = if label == SWITCHER { builder.initialization_script(format!("window.__PITWALL_GLASS__ = {};", crate::desk::glass())) } else { builder };
            builder
                .on_navigation(move |url| {
                    if own_page(url, dev.as_ref(), canvases) {
                        return true;
                    }
                    // macOS asks this before it asks for a link's new window (below), and a no
                    // here ends the click: a link of the mail being read is opened from here.
                    if cfg!(target_os = "macos") && main && crate::mail::links::is_shown(url.as_str()) {
                        open_outside(&clicked, url);
                    }
                    false
                })
                // No page makes a window. A link in a mail's body asks for one (its frame runs no
                // script, so only a click on it does): the main window's goes to the browser
                // through `open_url`, as any web address does.
                .on_new_window(move |url, _| {
                    if main {
                        open_outside(&opener, &url);
                    }
                    tauri::webview::NewWindowResponse::Deny
                })
                // A reload (or a crashed page coming back) is not listening until it says so again.
                .on_page_load(|window, load| {
                    if load.event() == PageLoadEvent::Started {
                        pages().ready.retain(|l| l != window.label());
                        if window.label() == crate::canvas::HOST {
                            crate::canvas::page_started();
                        }
                        // What the page before it held unsaved went with it.
                        if window.label() == MAIN {
                            crate::unsaved::set_count(window.app_handle(), 0);
                        }
                    }
                })
                .build()
        })
    };
    // The popover and the switcher are panels over the app you are in: Pitwall stays behind it
    // while they are made, too.
    #[cfg(target_os = "macos")]
    let panel = label == SWITCHER || label == crate::POPOVER;
    // The mini tower is one too, of its own kind: it never takes the keyboard, and which
    // desktops it shows on is Settings' to say (`tower.rs`).
    #[cfg(target_os = "macos")]
    let quiet = label == crate::tower::LABEL;
    #[cfg(target_os = "macos")]
    let built = if panel || quiet { tray::without_activating(build) } else { build() };
    #[cfg(not(target_os = "macos"))]
    let built = build();

    let window = match built {
        Ok(window) => window,
        Err(_error) => {
            #[cfg(debug_assertions)]
            eprintln!("[pitwall] create {label}: {_error}");
            // Made meanwhile by another caller.
            return app.get_webview_window(label);
        }
    };

    #[cfg(windows)]
    if label == CANVAS {
        crate::canvas::seal(&window);
    }
    #[cfg(target_os = "macos")]
    if panel {
        tray::make_panel(&window);
        tray::float_over_spaces(&window);
    }
    #[cfg(target_os = "macos")]
    if quiet {
        tray::make_panel(&window);
    }

    Some(window)
}

/// The main window's page at the screen's own rate on macOS: 120 frames a second on a ProMotion
/// screen, for the road it stands on, instead of the 60 WebKit holds a page to by default. That is
/// a preference of WebKit's own (`PreferPageRenderingUpdatesNear60FPSEnabled`), reached only
/// through its private list of features, and read once, as the web process makes the page: so it
/// is turned off on the configuration the window's web view is made with, not on the web view
/// after. It is looked up by its key and every method is checked before it is called; a macOS
/// where any of it is missing or shaped otherwise makes the window as before, at 60 frames.
#[cfg(target_os = "macos")]
mod full_rate {
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, Method, Sel};
    use objc2::{msg_send, sel, MainThreadMarker};
    use objc2_foundation::{NSArray, NSString};
    use objc2_web_kit::WKWebViewConfiguration;
    use tauri::{AppHandle, Runtime};

    /// The key of WebKit's feature that holds a page near 60 frames a second.
    const KEY: &str = "PreferPageRenderingUpdatesNear60FPSEnabled";

    /// A configuration with that feature off, or none when it can't be turned off. WebKit's
    /// objects are made on the main thread: at once when this is it, else there, waited for (as
    /// the window's own building waits for it).
    pub fn configuration<R: Runtime>(app: &AppHandle<R>) -> Option<Retained<WKWebViewConfiguration>> {
        if let Some(mtm) = MainThreadMarker::new() {
            return made(mtm);
        }
        struct Made(Option<Retained<WKWebViewConfiguration>>);
        // SAFETY: the configuration is only carried here and into the window's builder, which
        // takes it back to the main thread to make the web view with; Tauri's own attributes carry
        // it across threads the same way. Nothing is called on it off the main thread.
        unsafe impl Send for Made {}
        let (made_tx, made_rx) = std::sync::mpsc::sync_channel(1);
        app.run_on_main_thread(move || {
            let _ = made_tx.send(Made(MainThreadMarker::new().and_then(made)));
        })
        .ok()?;
        // The main thread dropping it unrun (the app on its way out) ends the wait too.
        made_rx.recv().ok()?.0
    }

    fn made(mtm: MainThreadMarker) -> Option<Retained<WKWebViewConfiguration>> {
        let class = AnyClass::get(c"WKPreferences")?;
        // `+[WKPreferences _features]`, an array of `_WKFeature`s.
        method(class.metaclass(), sel!(_features)).filter(|m| shaped(m, b"@", &[]))?;
        let features: Option<Retained<NSArray<AnyObject>>> = unsafe { msg_send![class, _features] };
        let feature = features?.iter().find(|feature| key(feature).is_some_and(|key| key.to_string() == KEY))?;
        // `-[WKPreferences _setEnabled:forFeature:]`: a `BOOL` (`B` on Apple silicon, `c` on Intel)
        // and the feature.
        let set = sel!(_setEnabled:forFeature:);
        method(class, set).filter(|m| shaped(m, b"v", &[&[b"B", b"c"], &[b"@"]]))?;
        let config = unsafe { WKWebViewConfiguration::new(mtm) };
        let preferences = unsafe { config.preferences() };
        let _: () = unsafe { msg_send![&*preferences, _setEnabled: false, forFeature: &*feature] };
        Some(config)
    }

    /// A feature's key (`-[_WKFeature key]`), when it has one.
    fn key(feature: &AnyObject) -> Option<Retained<NSString>> {
        method(feature.class(), sel!(key)).filter(|m| shaped(m, b"@", &[]))?;
        let key: Option<Retained<AnyObject>> = unsafe { msg_send![feature, key] };
        key?.downcast::<NSString>().ok()
    }

    /// The method instances of `class` answer `sel` with, if they respond to it.
    fn method(class: &AnyClass, sel: Sel) -> Option<&Method> {
        if class.responds_to(sel) {
            class.instance_method(sel)
        } else {
            None
        }
    }

    /// Whether `method` returns `returns` and takes, after its receiver and selector, one argument
    /// of one of the encodings given for each place.
    fn shaped(method: &Method, returns: &[u8], takes: &[&[&[u8]]]) -> bool {
        method.return_type().to_bytes() == returns
            && method.arguments_count() == 2 + takes.len()
            && takes.iter().enumerate().all(|(at, encodings)| method.argument_type(2 + at).is_some_and(|encoding| encodings.contains(&encoding.to_bytes())))
    }
}

/// Brings `label` up: made if need be, and shown (`present`) once its page is ready.
pub fn open<R: Runtime>(app: &AppHandle<R>, label: &str) {
    if get_or_create(app, label).is_none() {
        return;
    }

    {
        let mut pages = pages();
        if !is_ready(&pages, label) {
            if !pages.waiting.iter().any(|l| l == label) {
                pages.waiting.push(label.to_string());
            }
            drop(pages);

            let (app, label) = (app.clone(), label.to_string());
            thread::spawn(move || {
                thread::sleep(FALLBACK);
                if take_waiting(&label) {
                    present(&app, &label);
                }
            });
            return;
        }
    }

    present(app, label);
}

fn take_waiting(label: &str) -> bool {
    let mut pages = pages();
    let before = pages.waiting.len();
    pages.waiting.retain(|l| l != label);
    pages.waiting.len() != before
}

/// Keeps `event` for the page of the window `label` while that page isn't listening yet, and
/// sends it once it is (`ready`), after those kept before it. Whether it was kept: a page that
/// listens already is the caller's to send it to. `payload` is JSON.
pub fn wait_for(label: &str, event: &'static str, payload: &str) -> bool {
    let mut pages = pages();
    if is_ready(&pages, label) {
        return false;
    }
    if pages.kept.iter().filter(|(to, _, _)| to == label).count() >= MAX_KEPT {
        if let Some(oldest) = pages.kept.iter().position(|(to, _, _)| to == label) {
            pages.kept.remove(oldest);
        }
    }
    pages.kept.push((label.to_string(), event, payload.to_string()));
    true
}

/// The window `label` is gone, or no longer wanted: its page listens no more, and nothing waits
/// for it.
pub fn forget(label: &str) {
    let mut pages = pages();
    pages.ready.retain(|l| l != label);
    pages.waiting.retain(|l| l != label);
    pages.kept.retain(|(to, _, _)| to != label);
}

/// A page is up and listening: what it missed is sent again, and its window comes up if it was
/// asked for meanwhile.
pub fn ready<R: Runtime>(app: &AppHandle<R>, label: &str) {
    let (held, kept) = {
        let mut pages = pages();
        if !is_ready(&pages, label) {
            pages.ready.push(label.to_string());
        }
        let held = if label == MAIN { pages.held.take() } else { None };
        let (kept, others): (Vec<_>, Vec<_>) = std::mem::take(&mut pages.kept).into_iter().partition(|(to, _, _)| to == label);
        pages.kept = others;
        (held, kept)
    };

    if let Some((event, payload)) = held {
        let _ = app.emit_str_to(MAIN, event, payload);
    }
    for (_, event, payload) in kept {
        let _ = app.emit_str_to(label, event, payload);
    }
    if take_waiting(label) {
        present(app, label);
    }
}

fn present<R: Runtime>(app: &AppHandle<R>, label: &str) {
    match label {
        MAIN => tray::present_main(app),
        SWITCHER => tray::present_switcher(app),
        TERMINALS => crate::terminals::present(app),
        CANVAS => crate::canvas::present(app),
        _ => {}
    }
}

#[derive(Clone, serde::Serialize)]
struct Visibility {
    visible: bool,
    /// Out of sight because it was minimised, not put away: what it holds is still open.
    minimized: bool,
}

/// Tells a window's page whether Pitwall has it on screen, so it can pause animations and timers
/// while hidden.
pub fn tell<R: Runtime>(app: &AppHandle<R>, label: &str, visible: bool) {
    let _ = app.emit_to(label, "visibility", Visibility { visible, minimized: false });
}

/// Tells the main window's page when the window was minimised or brought back, on Windows, where
/// its page isn't told of it: wry passes over WebView2's `SIZE_MINIMIZED`, so the page would go on
/// drawing what nothing shows. Asked at the window's own events (it moves, is resized or takes the
/// keyboard), and told only when that changed, never while its edge is dragged.
#[cfg(windows)]
pub fn main_minimized<R: Runtime>(window: &tauri::Window<R>) {
    use std::sync::atomic::{AtomicBool, Ordering};

    static MINIMIZED: AtomicBool = AtomicBool::new(false);
    let Ok(minimized) = window.is_minimized() else {
        return;
    };
    if MINIMIZED.swap(minimized, Ordering::Relaxed) == minimized {
        return;
    }
    // Unanswered, it is taken as shown: better a clock that ticks unseen than one that stands still.
    let visible = !minimized && window.is_visible().unwrap_or(true);
    let _ = window.app_handle().emit_to(MAIN, "visibility", Visibility { visible, minimized });
}

/// Shows a window and tells its page.
pub fn show<R: Runtime>(window: &WebviewWindow<R>) -> tauri::Result<()> {
    tell(window.app_handle(), window.label(), true);
    window.show()
}

/// Hides a window and tells its page.
pub fn hide<R: Runtime>(window: &WebviewWindow<R>) -> tauri::Result<()> {
    let hidden = window.hide();
    tell(window.app_handle(), window.label(), false);
    hidden
}

#[cfg(test)]
mod tests {
    use super::own_page;

    /// The gate: a window goes to Pitwall's own pages and nowhere else, whatever a page links to.
    #[test]
    fn a_window_goes_to_pitwall_s_own_pages_only() {
        let url = |text: &str| tauri::Url::parse(text).unwrap();
        let dev = url("http://localhost:1420/");
        for own in ["tauri://localhost/", "tauri://localhost/window.html", "http://tauri.localhost/", "https://tauri.localhost/index.html", "about:blank", "about:srcdoc"] {
            assert!(own_page(&url(own), None, false), "{own} is Pitwall's");
            assert!(own_page(&url(own), Some(&dev), false), "{own} is Pitwall's");
        }
        for away in [
            "https://evil.test/",
            "http://evil.test/tauri.localhost",
            "https://tauri.localhost.evil.test/",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/html,<script>1</script>",
            "blob:https://evil.test/x",
            "about:srcdoc#x",
            "about:config",
            "ftp://localhost/",
            "http://localhost:9999/",
            "http://127.0.0.1:1420/",
            "https://localhost:1420/",
        ] {
            assert!(!own_page(&url(away), Some(&dev), false), "{away} must not be opened in a window");
        }
        // The dev server, in a dev build only, and only when there is one.
        assert_eq!(own_page(&url("http://localhost:1420/window.html"), Some(&dev), false), cfg!(debug_assertions));
        assert!(!own_page(&url("http://localhost:1420/"), None, false));
        // A canvas's page, in the canvases' window alone.
        assert!(own_page(&url("pitwall-canvas://localhost/ab12/"), None, true));
        assert!(!own_page(&url("pitwall-canvas://localhost/ab12/"), None, false));
    }
}
