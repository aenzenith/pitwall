//! A quit with files changed in the Files window and not saved: the window comes up and asks
//! (Save all, Don't save, Cancel) before anything else, the chequered flag's dialog too.
//!
//! The changed files live in the main window's page alone (`src/lib/fileEdit.ts`), which tells
//! how many there are (`set_count`) and never what they hold. A quit that finds some is held
//! while the page asks: Pitwall's own (`flag::request_quit`, whatever Settings says of the flag)
//! and, on macOS, AppKit's own `terminate:` too (the Dock's Quit, the system logging out,
//! restarting or shutting down), which is turned down and asked about in the window, so that the
//! user quits again from there; the system's logout then stops, as it does for an editor with
//! unsaved work. On Windows, Windows signing out, restarting or shutting down is held the same way
//! (`windows_end`); on Linux the desktop is told not to end the session meanwhile, and says so in
//! its own dialog (`linux_end`). Both only while something is unsaved. A restart for an update asks in the page before it starts (`UpdateDialog.vue`).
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
    /// The same quit past the flag, with nothing left to ask but the mail that still waits to go:
    /// the page puts it into the Drafts, and Pitwall quits. A quit called off at the flag's dialog
    /// leaves that mail to go.
    Last,
    /// AppKit's `terminate:`, or Windows ending the session: on a yes Pitwall quits, as that quit
    /// always did.
    #[cfg_attr(target_os = "linux", allow(dead_code))]
    System,
    /// Another Pitwall asked for the sessions (`handover.rs`): on a yes they are handed over.
    #[cfg_attr(not(unix), allow(dead_code))]
    HandOver(mpsc::Sender<bool>),
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

/// The page's count of changed files. The system's end of the session is held back from the first
/// of them until the last is saved or let go, and never otherwise.
pub fn set_count<R: Runtime>(app: &AppHandle<R>, count: usize) {
    let before = COUNT.swap(count, Ordering::SeqCst);
    if (before == 0) == (count == 0) {
        return;
    }
    #[cfg(windows)]
    windows_end::follow(app);
    #[cfg(target_os = "linux")]
    linux_end::follow();
    #[cfg(not(windows))]
    let _ = app;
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

/// Whether that quit, past the flag, waits for the page to put the mail still waiting away.
pub fn holds_last<R: Runtime>(app: &AppHandle<R>) -> bool {
    ask(app, Waiting::Last)
}

/// Asks the page, unless nothing is unsaved: whether the quit waits for its answer.
fn ask<R: Runtime>(app: &AppHandle<R>, waiting: Waiting) -> bool {
    let stage;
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
        stage = match waiting {
            Waiting::Own => "first",
            Waiting::Last => "last",
            Waiting::System | Waiting::HandOver(_) => "all",
        };
        *current = Some(waiting);
        ASKED.fetch_add(1, Ordering::SeqCst) + 1
    };
    tray::show_main(app);
    let _ = app.emit_to(MAIN, ASK, stage);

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
        match waiting {
            // Windows asks its user itself whether to end the session all the same, so nothing is
            // trapped by staying: a page too slow to hear over Windows' own screen loses nothing.
            #[cfg(windows)]
            Some(Waiting::System) => {}
            Some(waiting) => go_on(&app, waiting),
            None => {}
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
        Waiting::Last | Waiting::System => app.exit(0),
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

/// Windows signing the user out, restarting or shutting down while something is unsaved. A window
/// of its own, never shown, stands only that long: Windows asks every window whether the session
/// may end (`WM_QUERYENDSESSION`), and this one says no with a reason, which Windows shows with its
/// "anyway" button, while Pitwall's window asks what to do with the changes. With nothing unsaved
/// there is no such window, so nothing of Pitwall's answers and nothing is held up. A session that
/// must end (`ENDSESSION_CRITICAL`) isn't held.
#[cfg(windows)]
mod windows_end {
    use std::ptr;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use std::sync::OnceLock;
    use std::thread;

    use tauri::{AppHandle, Runtime};
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::System::Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, RegisterClassW, SetWindowPos, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, WM_QUERYENDSESSION, WNDCLASSW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
    };

    use super::{ask, Waiting, COUNT};

    /// `ENDSESSION_CRITICAL`, of the message's `lParam`: the session ends whatever is answered.
    const CRITICAL: u32 = 0x4000_0000;

    /// The window, while there is one; touched on the main thread alone.
    static WINDOW: AtomicIsize = AtomicIsize::new(0);
    /// Asks in Pitwall's window; the message names no app.
    static ASK: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(Some(0)).collect()
    }

    /// Puts the window up or takes it away, as the count then stands: on the main thread, whose
    /// loop hands it its messages.
    pub fn follow<R: Runtime>(app: &AppHandle<R>) {
        let handle = app.clone();
        let _ = ASK.set(Box::new(move || {
            ask(&handle, Waiting::System);
        }));
        let _ = app.run_on_main_thread(|| {
            let held = WINDOW.load(Ordering::SeqCst) as HWND;
            if COUNT.load(Ordering::SeqCst) > 0 {
                if held.is_null() {
                    WINDOW.store(put_up() as isize, Ordering::SeqCst);
                }
            } else if !held.is_null() {
                WINDOW.store(0, Ordering::SeqCst);
                // SAFETY: a window of ours, made on this thread and destroyed once.
                unsafe {
                    ShutdownBlockReasonDestroy(held);
                    DestroyWindow(held);
                }
            }
        });
    }

    /// Windows ends an app with no visible window whatever it answers, and Pitwall's own may be
    /// closed to the tray: so this one counts as visible, of no size and in no taskbar.
    /// The window with its reason; null when Windows made none, and then nothing is held.
    fn put_up() -> HWND {
        let class = wide("PitwallUnsaved");
        let title = wide("Pitwall");
        let reason = wide(&crate::i18n::t!("core.unsaved.hold"));
        // SAFETY: every string outlives the calls and ends in a null. A class registered before
        // is refused and stays as it was, the same one.
        unsafe {
            let module = GetModuleHandleW(ptr::null());
            let class_made = WNDCLASSW { lpfnWndProc: Some(answer), hInstance: module, lpszClassName: class.as_ptr(), ..Default::default() };
            RegisterClassW(&class_made);
            let window = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, class.as_ptr(), title.as_ptr(), WS_POPUP, 0, 0, 0, 0, ptr::null_mut(), ptr::null_mut(), module, ptr::null());
            if !window.is_null() {
                // Shown by a call that activates nothing: the keyboard stays where the user types.
                SetWindowPos(window, ptr::null_mut(), 0, 0, 0, 0, SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER);
                ShutdownBlockReasonCreate(window, reason.as_ptr());
            }
            window
        }
    }

    unsafe extern "system" fn answer(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if message == WM_QUERYENDSESSION && lparam as u32 & CRITICAL == 0 && COUNT.load(Ordering::SeqCst) > 0 {
            // Windows waits for this answer: the question goes up from another thread.
            thread::spawn(|| {
                if let Some(ask) = ASK.get() {
                    ask();
                }
            });
            return 0;
        }
        // SAFETY: the message as it came.
        unsafe { DefWindowProcW(window, message, wparam, lparam) }
    }
}

/// A Linux desktop ending the session while something is unsaved: it is asked not to, with a
/// reason its own dialog shows beside its "anyway". Held only that long, by a connection of ours
/// to the user's bus, so a Pitwall that ends or crashes holds nothing. A desktop that has no such
/// call ends the session as it always did. Nothing listens for the user's asking, so the question
/// isn't put up by itself: the changes wait in Pitwall's window. Not logind's: that would hold the
/// whole machine, for every user.
#[cfg(target_os = "linux")]
mod linux_end {
    use std::sync::atomic::Ordering;
    use std::sync::Mutex;
    use std::thread;

    use super::{lock, COUNT};
    use crate::desktop_bus::{hold_session, within, Hold, LOGOUT};

    static HELD: Mutex<Option<Hold>> = Mutex::new(None);

    /// Takes the hold or lets it go, as the count then stands: each turn on a thread of its own,
    /// one after the other, the last one seeing the last count.
    pub fn follow() {
        thread::spawn(|| {
            let mut held = lock(&HELD);
            if COUNT.load(Ordering::SeqCst) == 0 {
                *held = None;
            } else if held.is_none() {
                let reason = crate::i18n::t!("core.unsaved.hold");
                *held = within(move || hold_session(LOGOUT, &reason));
            }
        });
    }
}
