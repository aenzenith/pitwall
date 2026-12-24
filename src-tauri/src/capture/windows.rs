//! The view on Windows: a WebView2 of its own, apart from the one Tauri makes, with its own
//! browser processes and its own folder. A page is taken in a window far off every screen, through
//! the engine's DevTools protocol, which draws it whatever the window shows; the user signs in at
//! the same view in a window of its own. A project's sign-in is a folder of its own, and any
//! other view is a private one, whose cookies end with it.

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::sync::mpsc::Sender;

use base64::Engine;
use webview2_com::Microsoft::Web::WebView2::Win32::*;
use webview2_com::{
    take_pwstr, AddScriptToExecuteOnDocumentCreatedCompletedHandler, CallDevToolsProtocolMethodCompletedHandler, CoreWebView2EnvironmentOptions, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, DownloadStartingEventHandler, ExecuteScriptCompletedHandler, NavigationCompletedEventHandler, NavigationStartingEventHandler, NewWindowRequestedEventHandler,
    PermissionRequestedEventHandler, ProcessFailedEventHandler, ServerCertificateErrorDetectedEventHandler,
};
use windows::core::{w, Interface, Result, BOOL, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::{E_POINTER, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GetClientRect, RegisterClassW, SetForegroundWindow, ShowWindow, CW_USEDEFAULT, SW_RESTORE, SW_SHOW, SW_SHOWNOACTIVATE, WM_CLOSE, WM_SIZE, WNDCLASSW,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW, WS_POPUP,
};

use super::{may_go, tell, View, Word, STILL};

/// Far off every screen.
const AWAY: i32 = -32000;
/// Drawn whether or not it is seen, with no motion, and with nothing asked of Microsoft about the
/// addresses it opens.
const ARGUMENTS: &str = "--disable-features=CalculateNativeWinOcclusion,msSmartScreenProtection,msWebOOUI,msPdfOOUI --disable-backgrounding-occluded-windows --disable-renderer-backgrounding --force-prefers-reduced-motion";

struct Held {
    window: HWND,
    controller: ICoreWebView2Controller,
    view: ICoreWebView2,
    words: Sender<Word>,
}

thread_local! {
    /// The view pictures are taken of, and the window the user signs in at.
    static TAKEN: RefCell<Option<Held>> = const { RefCell::new(None) };
    static SHOWN: RefCell<Option<Held>> = const { RefCell::new(None) };
    /// Counts the closes: a view that comes up after its own is let go at once.
    static CLOSES: Cell<u64> = const { Cell::new(0) };
}

pub fn supported() -> bool {
    true
}

pub fn signs_in() -> bool {
    true
}

/// Closes the window, unless the view took it over.
struct Window(HWND);

impl Drop for Window {
    fn drop(&mut self) {
        // SAFETY: a window made here, on this thread.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

pub fn open(asked: View, words: Sender<Word>) {
    if begin(asked, words.clone()).is_err() {
        tell(&words, Word::Failed);
    }
}

fn begin(asked: View, words: Sender<Word>) -> Result<()> {
    let window = Window(window(&asked)?);
    let folder = match &asked.sign_in {
        Some(sign_in) => sign_in.folder.join("view"),
        // A private view writes no page's data into it.
        None => std::env::temp_dir().join("pitwall-capture"),
    };
    let _ = std::fs::create_dir_all(&folder);
    let closes = CLOSES.get();
    environment(&folder, words.clone(), move |made| {
        let private = asked.sign_in.is_none();
        let failed = words.clone();
        controller(&made, window.0, private, failed, move |controller| {
            if CLOSES.get() != closes {
                // SAFETY: a controller made here, on this thread.
                return unsafe { controller.Close() };
            }
            // SAFETY: as above.
            let view = unsafe { controller.CoreWebView2() }?;
            set_up(&controller, &view, &asked, &words)?;
            let window = std::mem::ManuallyDrop::new(window).0;
            let shown = asked.shown.is_some();
            let place = if shown { &SHOWN } else { &TAKEN };
            place.with_borrow_mut(|kept| *kept = Some(Held { window, controller, view, words: words.clone() }));
            if shown {
                fit();
                front();
                tell(&words, Word::Ready);
                return Ok(());
            }
            // The page's own scripts wait for this one: ready once it is in.
            let ready = AddScriptToExecuteOnDocumentCreatedCompletedHandler::create(Box::new(move |done, _| {
                tell(&words, if done.is_ok() { Word::Ready } else { Word::Failed });
                Ok(())
            }));
            // SAFETY: as above.
            TAKEN.with_borrow(|held| held.as_ref().map_or(Ok(()), |held| unsafe { held.view.AddScriptToExecuteOnDocumentCreated(&HSTRING::from(STILL), &ready) }))
        })
    })
}

/// The browser processes for `folder`, handed to `next`; a failure is told.
fn environment(folder: &Path, words: Sender<Word>, next: impl FnOnce(ICoreWebView2Environment) -> Result<()> + 'static) -> Result<()> {
    let options = CoreWebView2EnvironmentOptions::default();
    // SAFETY: the options aren't shared yet; the call copies what it is given.
    unsafe {
        options.set_additional_browser_arguments(ARGUMENTS.to_string());
        CreateCoreWebView2EnvironmentWithOptions(
            PCWSTR::null(),
            &HSTRING::from(folder.as_os_str()),
            &ICoreWebView2EnvironmentOptions::from(options),
            &CreateCoreWebView2EnvironmentCompletedHandler::create(Box::new(move |done, made| {
                let made = done.and_then(|()| made.ok_or_else(|| E_POINTER.into())).and_then(next);
                if made.is_err() {
                    tell(&words, Word::Failed);
                }
                Ok(())
            })),
        )
    }
}

fn controller(environment: &ICoreWebView2Environment, window: HWND, private: bool, words: Sender<Word>, next: impl FnOnce(ICoreWebView2Controller) -> Result<()> + 'static) -> Result<()> {
    let handler = CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |done, made| {
        let made = done.and_then(|()| made.ok_or_else(|| E_POINTER.into())).and_then(next);
        if made.is_err() {
            tell(&words, Word::Failed);
        }
        Ok(())
    }));
    // SAFETY: COM calls on the thread the environment was made on.
    unsafe {
        let environment: ICoreWebView2Environment10 = environment.cast()?;
        let options = environment.CreateCoreWebView2ControllerOptions()?;
        options.SetIsInPrivateModeEnabled(private)?;
        environment.CreateCoreWebView2ControllerWithOptions(window, &options, &handler)
    }
}

/// Holds the view to its origin, and tells how a page comes along.
fn set_up(controller: &ICoreWebView2Controller, view: &ICoreWebView2, asked: &View, words: &Sender<Word>) -> Result<()> {
    let text = |read: &dyn Fn(*mut PWSTR) -> Result<()>| -> String {
        let mut said = PWSTR::null();
        read(&mut said).map(|()| take_pwstr(said)).unwrap_or_default()
    };
    let mut token = 0;
    // SAFETY: COM calls on the thread the view was made on; each event's arguments live for its call.
    unsafe {
        controller.SetBounds(RECT { left: 0, top: 0, right: asked.width as i32, bottom: asked.height as i32 })?;
        controller.SetIsVisible(true)?;
        let settings = view.Settings()?;
        settings.SetIsWebMessageEnabled(false)?;
        settings.SetAreHostObjectsAllowed(false)?;
        settings.SetAreDevToolsEnabled(false)?;
        settings.SetIsStatusBarEnabled(false)?;
        // An alert of the page's would stand on the user's screen.
        settings.SetAreDefaultScriptDialogsEnabled(asked.shown.is_some())?;

        for main_frame in [true, false] {
            let (origin, words) = (asked.origin.clone(), words.clone());
            let gate = NavigationStartingEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                let url = text(&|said| args.Uri(said));
                if !may_go(&origin, &url, main_frame) {
                    args.SetCancel(true)?;
                    if main_frame {
                        tell(&words, Word::Away(url));
                    }
                }
                Ok(())
            }));
            if main_frame {
                view.add_NavigationStarting(&gate, &mut token)?;
            } else {
                view.add_FrameNavigationStarting(&gate, &mut token)?;
            }
        }

        let (loaded, any) = (words.clone(), asked.any_certificate);
        view.add_NavigationCompleted(
            &NavigationCompletedEventHandler::create(Box::new(move |_, args| {
                let Some(args) = args else {
                    return Ok(());
                };
                // An error the server answered with counts as a failure here, and is told by its code.
                let mut status = 0;
                if let Ok(args) = args.cast::<ICoreWebView2NavigationCompletedEventArgs2>() {
                    args.HttpStatusCode(&mut status)?;
                }
                let mut well = BOOL::default();
                args.IsSuccess(&mut well)?;
                if status > 0 || well.as_bool() {
                    tell(&loaded, Word::Status(status.clamp(0, 999) as u16));
                    tell(&loaded, Word::Loaded);
                    return Ok(());
                }
                let mut error = COREWEBVIEW2_WEB_ERROR_STATUS::default();
                args.WebErrorStatus(&mut error)?;
                match error {
                    // One another navigation took the place of, or the gate turned down.
                    COREWEBVIEW2_WEB_ERROR_STATUS_OPERATION_CANCELED => {}
                    COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_COMMON_NAME_IS_INCORRECT | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_EXPIRED | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_IS_INVALID | COREWEBVIEW2_WEB_ERROR_STATUS_CERTIFICATE_REVOKED if !any => {
                        tell(&loaded, Word::Certificate);
                    }
                    COREWEBVIEW2_WEB_ERROR_STATUS_CANNOT_CONNECT | COREWEBVIEW2_WEB_ERROR_STATUS_SERVER_UNREACHABLE | COREWEBVIEW2_WEB_ERROR_STATUS_HOST_NAME_NOT_RESOLVED => tell(&loaded, Word::Closed),
                    _ => tell(&loaded, Word::Failed),
                }
                Ok(())
            })),
            &mut token,
        )?;
        let died = words.clone();
        view.add_ProcessFailed(
            &ProcessFailedEventHandler::create(Box::new(move |_, _| {
                tell(&died, Word::Failed);
                Ok(())
            })),
            &mut token,
        )?;
        // Handled, with no window given: none opens.
        view.add_NewWindowRequested(&NewWindowRequestedEventHandler::create(Box::new(|_, args| args.map_or(Ok(()), |args| args.SetHandled(true)))), &mut token)?;
        view.add_PermissionRequested(
            &PermissionRequestedEventHandler::create(Box::new(|_, args| args.map_or(Ok(()), |args| args.SetState(COREWEBVIEW2_PERMISSION_STATE_DENY)))),
            &mut token,
        )?;
        view.cast::<ICoreWebView2_4>()?.add_DownloadStarting(
            &DownloadStartingEventHandler::create(Box::new(|_, args| {
                args.map_or(Ok(()), |args| {
                    args.SetHandled(true)?;
                    args.SetCancel(true)
                })
            })),
            &mut token,
        )?;
        // A dev server's own certificate is taken as it is, for the project's own host alone and
        // only while that is this computer (`any_certificate`); any other that isn't valid is
        // turned down, with no page to go on from. A WebView2 from before the event refuses such a
        // page, as a browser does.
        if let Ok(view) = view.cast::<ICoreWebView2_14>() {
            let (origin, any, words) = (asked.origin.clone(), asked.any_certificate, words.clone());
            view.add_ServerCertificateErrorDetected(
                &ServerCertificateErrorDetectedEventHandler::create(Box::new(move |_, args| {
                    let Some(args) = args else {
                        return Ok(());
                    };
                    let url = text(&|said| args.RequestUri(said));
                    let own = tauri::Url::parse(&url).is_ok_and(|url| url.host() == origin.host());
                    if own && any {
                        return args.SetAction(COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_ALWAYS_ALLOW);
                    }
                    if own {
                        tell(&words, Word::Certificate);
                    }
                    args.SetAction(COREWEBVIEW2_SERVER_CERTIFICATE_ERROR_ACTION_CANCEL)
                })),
                &mut token,
            )?;
        }
    }
    Ok(())
}

fn window(asked: &View) -> Result<HWND> {
    const CLASS: PCWSTR = w!("PitwallCapture");
    // SAFETY: a class with a procedure of this module's, registered once (again, it is refused and
    // the first stands), and a window of it on this thread.
    unsafe {
        let module = GetModuleHandleW(None)?.into();
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: module, lpszClassName: CLASS, ..Default::default() });
        let (width, height) = (asked.width as i32, asked.height as i32);
        match &asked.shown {
            Some(title) => CreateWindowExW(Default::default(), CLASS, &HSTRING::from(title.as_str()), WS_OVERLAPPEDWINDOW, CW_USEDEFAULT, CW_USEDEFAULT, width, height, None, None, Some(module), None),
            None => {
                let window = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, CLASS, w!(""), WS_POPUP, AWAY, AWAY, width, height, None, None, Some(module), None)?;
                let _ = ShowWindow(window, SW_SHOWNOACTIVATE);
                Ok(window)
            }
        }
    }
}

extern "system" fn procedure(window: HWND, message: u32, wide: WPARAM, long: LPARAM) -> LRESULT {
    match message {
        WM_SIZE => fit(),
        WM_CLOSE => {
            let ours = SHOWN.with(|held| held.try_borrow().is_ok_and(|held| held.as_ref().is_some_and(|held| held.window == window)));
            if ours {
                close_shown();
                return LRESULT(0);
            }
        }
        _ => {}
    }
    // SAFETY: the message as it came.
    unsafe { DefWindowProcW(window, message, wide, long) }
}

/// Lays the sign-in view over its window.
fn fit() {
    SHOWN.with(|held| {
        if let Some(held) = held.try_borrow().ok().as_ref().and_then(|held| held.as_ref()) {
            let mut area = RECT::default();
            // SAFETY: a window and a controller made here, on this thread.
            unsafe {
                if GetClientRect(held.window, &mut area).is_ok() {
                    let _ = held.controller.SetBounds(area);
                }
            }
        }
    });
}

fn load_in(held: &Held, url: &str) {
    // SAFETY: a view made here, on this thread.
    if unsafe { held.view.Navigate(&HSTRING::from(url)) }.is_err() {
        tell(&held.words, Word::Failed);
    }
}

pub fn load(url: &str) {
    TAKEN.with_borrow(|held| held.iter().for_each(|held| load_in(held, url)));
}

pub fn load_shown(url: &str) {
    SHOWN.with_borrow(|held| held.iter().for_each(|held| load_in(held, url)));
}

pub fn eval(script: &str, answer: Sender<Option<String>>) {
    TAKEN.with_borrow(|held| {
        let Some(held) = held else {
            return tell(&answer, None);
        };
        let done = ExecuteScriptCompletedHandler::create(Box::new(move |done, said| {
            // The value comes as JSON.
            tell(&answer, done.ok().and_then(|()| serde_json::from_str::<String>(&said).ok()));
            Ok(())
        }));
        // SAFETY: a view made here, on this thread. One that is refused drops the answer's sender,
        // which its waiter hears.
        let _ = unsafe { held.view.ExecuteScript(&HSTRING::from(script), &done) };
    });
}

/// Calls the engine's DevTools protocol: the answer's JSON, none when it was refused.
fn protocol(method: PCWSTR, parameters: serde_json::Value, then: impl FnOnce(Option<String>) + 'static) {
    TAKEN.with_borrow(|held| {
        let Some(held) = held else {
            return;
        };
        let done = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(move |done, said| {
            then(done.ok().map(|()| said));
            Ok(())
        }));
        // SAFETY: as `eval`'s.
        let _ = unsafe { held.view.CallDevToolsProtocolMethod(method, &HSTRING::from(parameters.to_string()), &done) };
    });
}

pub fn size(width: u32, height: u32, density: u32) {
    protocol(w!("Emulation.setDeviceMetricsOverride"), serde_json::json!({ "width": width, "height": height, "deviceScaleFactor": density, "mobile": false }), |_| {});
}

pub fn snap(width: u32, height: u32, _density: u32, answer: Sender<Option<Raw>>) {
    let clip = serde_json::json!({ "x": 0, "y": 0, "width": width, "height": height, "scale": 1 });
    protocol(w!("Page.captureScreenshot"), serde_json::json!({ "format": "png", "captureBeyondViewport": true, "clip": clip }), move |said| tell(&answer, said.map(Raw)));
}

/// The engine's answer, the PNG in base64 in it.
pub struct Raw(String);

impl Raw {
    pub fn png(self) -> Option<Vec<u8>> {
        let answer: serde_json::Value = serde_json::from_str(&self.0).ok()?;
        base64::engine::general_purpose::STANDARD.decode(answer["data"].as_str()?).ok()
    }
}

fn shut(place: &'static std::thread::LocalKey<RefCell<Option<Held>>>) {
    // Out of the cell first: closing the window calls its procedure.
    let held = place.with_borrow_mut(Option::take);
    if let Some(held) = held {
        // SAFETY: a controller and a window made here, on this thread.
        unsafe {
            let _ = held.controller.Close();
            let _ = DestroyWindow(held.window);
        }
        tell(&held.words, Word::Shut);
    }
}

pub fn close() {
    CLOSES.set(CLOSES.get() + 1);
    shut(&TAKEN);
}

pub fn close_shown() {
    shut(&SHOWN);
}

/// Brings the window the user signs in at forward.
pub fn front() {
    // The window is out of the cell before it is shown: showing it calls its procedure.
    let window = SHOWN.with_borrow(|held| held.as_ref().map(|held| held.window));
    if let Some(window) = window {
        // SAFETY: a window made here, on this thread.
        unsafe {
            let _ = ShowWindow(window, SW_SHOW);
            let _ = ShowWindow(window, SW_RESTORE);
            let _ = SetForegroundWindow(window);
        }
    }
}

/// The sign-in is all in its folder, which the caller deletes.
pub fn forget(_id: &str, done: Sender<bool>) {
    tell(&done, true);
}
