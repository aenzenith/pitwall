//! A quit with files changed in the Files window and not saved: the window comes up and asks
//! (Save all, Don't save, Cancel) before anything else, the chequered flag's dialog too.
//!
//! The changed files live in the main window's page alone (`src/lib/fileEdit.ts`), which tells
//! how many there are (`set_count`) and never what they hold. A quit that finds some is held
//! while the page asks: Pitwall's own (`flag::request_quit`, whatever Settings says of the flag)
//! and, on macOS, AppKit's own `terminate:` too (the Dock's Quit, the system logging out,
//! restarting or shutting down), which is turned down and asked about in the window, so that the
//! user quits again from there; the system's logout then stops, as it does for an editor with
//! unsaved work. A restart for an update asks in the page before it starts (`UpdateDialog.vue`).
//! A hand-over to another Pitwall starting (`handover.rs`) asks as a quit does, and the one that
//! asked is told the answer.
//!
//! A held quit never traps the app: without the main window there is nothing unsaved, and a
//! page that didn't say it heard the ask within `SHOW_WITHIN` (gone, or hung) lets the quit go
//! on. Once it heard, the quit waits for its answer, however long the user takes.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{mpsc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::{tray, AppState, MAIN};

/// The main window's page hears this when a quit waits on its unsaved files.
const ASK: &str = "files-unsaved-ask";
/// A held quit whose ask the page hasn't heard after this long goes on: the page can't ask.
const SHOW_WITHIN: Duration = Duration::from_secs(6);
/// An answer to go on is good for the quit it answered alone, taken up at once.
const CLEARED_FOR: Duration = Duration::from_secs(5);

/// How many files the page holds changed and not saved.
static COUNT: AtomicUsize = AtomicUsize::new(0);
/// The asks so far, and the last of them the page heard.
static ASKED: AtomicU64 = AtomicU64::new(0);
static SHOWN: AtomicU64 = AtomicU64::new(0);
/// The quit being asked about, while its dialog is up or on its way.
static WAITING: Mutex<Option<Waiting>> = Mutex::new(None);
/// When the user last said to go on with a quit of Pitwall's own.
static CLEARED: Mutex<Option<Instant>> = Mutex::new(None);

enum Waiting {
    /// One of Pitwall's own menus or buttons: on a yes the quit goes on to the chequered flag.
    Own,
    /// AppKit's `terminate:`: on a yes Pitwall quits, as that quit always did.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    System,
    /// Another Pitwall asked for the sessions (`handover.rs`): on a yes they are handed over.
    #[cfg_attr(not(unix), allow(dead_code))]
    HandOver(mpsc::Sender<bool>),
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The page's count of changed files.
pub fn set_count(count: usize) {
    COUNT.store(count, Ordering::SeqCst);
}

/// Whether a quit of Pitwall's own is held for the unsaved files: true once the window is on its
/// way up with the dialog, or while it is up already.
pub fn holds<R: Runtime>(app: &AppHandle<R>) -> bool {
    if lock(&CLEARED).take().is_some_and(|at| at.elapsed() < CLEARED_FOR) {
        return false;
    }
    // The chequered flag's dialog is up: this quit was asked about on its way there.
    if app.try_state::<AppState>().is_some_and(|state| state.core.quit_waits()) {
        return false;
    }
    ask(app, Waiting::Own)
}

/// Asks the page, unless nothing is unsaved: whether the quit waits for its answer.
fn ask<R: Runtime>(app: &AppHandle<R>, waiting: Waiting) -> bool {
    let ask = {
        let mut current = lock(&WAITING);
        // A competing hand-over must hear a refusal, rather than wait on another quit's answer.
        if current.is_some() {
            if let Waiting::HandOver(asked) = waiting {
                let _ = asked.send(false);
            }
            return true;
        }
        if COUNT.load(Ordering::SeqCst) == 0 {
            return false;
        }
        // Without the main window there is no page, and nothing of it to lose.
        if app.get_webview_window(MAIN).is_none() {
            return false;
        }
        *current = Some(waiting);
        ASKED.fetch_add(1, Ordering::SeqCst) + 1
    };
    tray::show_main(app);
    let _ = app.emit_to(MAIN, ASK, ());

    let app = app.clone();
    thread::spawn(move || {
        thread::sleep(SHOW_WITHIN);
        // Checked and taken under one lock, which every new ask counts itself under: what is taken
        // is this ask's own quit, never one asked after it was answered or let go.
        let waiting = {
            let mut current = lock(&WAITING);
            if ASKED.load(Ordering::SeqCst) == ask && SHOWN.load(Ordering::SeqCst) != ask {
                current.take()
            } else {
                None
            }
        };
        if let Some(waiting) = waiting {
            go_on(&app, waiting);
        }
    });
    true
}

/// The page heard the last ask: its question is up, or waits behind another one.
pub fn shown() {
    SHOWN.store(ASKED.load(Ordering::SeqCst), Ordering::SeqCst);
}

/// The page's answer: `go` once its files were saved or the user let them go, else Cancel.
pub fn answer<R: Runtime>(app: &AppHandle<R>, go: bool) {
    let Some(waiting) = lock(&WAITING).take() else {
        return;
    };
    if go {
        go_on(app, waiting);
    } else if let Waiting::HandOver(asked) = waiting {
        let _ = asked.send(false);
    }
}

fn go_on<R: Runtime>(app: &AppHandle<R>, waiting: Waiting) {
    match waiting {
        Waiting::Own => {
            *lock(&CLEARED) = Some(Instant::now());
            crate::flag::request_quit(app);
        }
        Waiting::System => app.exit(0),
        Waiting::HandOver(asked) => {
            // The listener alone commits the hand-over after the asker confirms it is waiting.
            let _ = asked.send(true);
        }
    }
}

/// Another Pitwall asks for the sessions (`handover.rs`): with nothing unsaved, or no page to
/// ask, true, and the caller hands them over; else the page asks, `asked` hears the answer and a
/// yes lets the caller request confirmation. A competing quit refuses the hand-over at once.
#[cfg_attr(not(unix), allow(dead_code))]
pub fn hand_over<R: Runtime>(app: &AppHandle<R>, asked: mpsc::Sender<bool>) -> bool {
    !ask(app, Waiting::HandOver(asked))
}

/// On macOS, AppKit's `terminate:` asks the app's delegate first
/// (`applicationShouldTerminate:`), which tao's doesn't answer. Pitwall's answer is added to it:
/// with unsaved files the quit is turned down and asked about in the window. Should the method
/// not go in, AppKit's quit goes on as it always did.
#[cfg(target_os = "macos")]
pub fn hold_terminate(app: &AppHandle) {
    use std::sync::OnceLock;

    use objc2::runtime::{AnyObject, Imp, Sel};
    use objc2::{sel, MainThreadMarker};
    use objc2_app_kit::{NSApplication, NSApplicationTerminateReply};

    static APP: OnceLock<AppHandle> = OnceLock::new();

    unsafe extern "C-unwind" fn should_terminate(_this: &AnyObject, _cmd: Sel, _sender: *mut AnyObject) -> NSApplicationTerminateReply {
        match APP.get() {
            Some(app) if ask(app, Waiting::System) => NSApplicationTerminateReply::TerminateCancel,
            _ => NSApplicationTerminateReply::TerminateNow,
        }
    }
    type ShouldTerminate = unsafe extern "C-unwind" fn(&AnyObject, Sel, *mut AnyObject) -> NSApplicationTerminateReply;

    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let Some(delegate) = NSApplication::sharedApplication(mtm).delegate() else {
        return;
    };
    let _ = APP.set(app.clone());
    let object: &AnyObject = delegate.as_ref();
    let class = object.class();
    // SAFETY: the method has the signature AppKit calls it with (the app, the sender; an
    // `NSApplicationTerminateReply`, an NSUInteger, back), named by its type encoding; it is
    // added only where the class has none of its own (`class_addMethod` adds nothing then).
    let added = unsafe {
        objc2::ffi::class_addMethod(
            class as *const _ as *mut _,
            sel!(applicationShouldTerminate:),
            std::mem::transmute::<ShouldTerminate, Imp>(should_terminate),
            c"Q@:@".as_ptr(),
        )
    };
    if !added.as_bool() {
        #[cfg(debug_assertions)]
        eprintln!("[pitwall] unsaved: the app's delegate answers applicationShouldTerminate: already");
    }
}
