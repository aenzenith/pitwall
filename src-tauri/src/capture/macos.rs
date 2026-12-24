//! The view on macOS: a `WKWebView` in a window that is never ordered in. The one the user signs
//! in at is the same view in a window that is. A project's sign-in is a WebKit data store of its
//! own (macOS 14 on), and any other view's cookies end with it.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::mpsc::Sender;

use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, NSObject, NSObjectProtocol, ProtocolObject};
use objc2::{define_class, msg_send, sel, DefinedClass, Encoding, MainThreadMarker, MainThreadOnly, RefEncode};
use objc2_app_kit::{NSApplication, NSBackingStoreType, NSBitmapImageFileType, NSBitmapImageRep, NSImage, NSWindow, NSWindowDelegate, NSWindowOcclusionState, NSWindowStyleMask};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::CGImage;
use objc2_foundation::{
    NSDictionary, NSError, NSHTTPURLResponse, NSNotification, NSNumber, NSString, NSURL, NSURLAuthenticationChallenge, NSURLAuthenticationMethodServerTrust, NSURLCredential, NSURLRequest,
    NSURLSessionAuthChallengeDisposition, NSUUID,
};
use objc2_web_kit::{
    WKFrameInfo, WKMediaCaptureType, WKNavigation, WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate, WKNavigationResponse, WKNavigationResponsePolicy, WKPermissionDecision, WKSecurityOrigin,
    WKSnapshotConfiguration, WKUIDelegate, WKUserScript, WKUserScriptInjectionTime, WKWebView, WKWebViewConfiguration, WKWebsiteDataStore, WKWindowFeatures,
};

use super::{may_go, tell, SignIn, View, Word, STILL};

/// `NSURLErrorDomain`'s "could not connect to the host".
const CANNOT_CONNECT: isize = -1004;
/// Its server certificates that can't be trusted: out of date, untrusted, of an unknown root, not
/// yet valid.
const BAD_CERTIFICATE: std::ops::RangeInclusive<isize> = -1204..=-1201;

struct Held {
    window: Retained<NSWindow>,
    view: Retained<WKWebView>,
    /// Kept here: the view and the window hold it weakly.
    _delegate: Retained<Delegate>,
}

thread_local! {
    /// The sign-ins' stores used since Pitwall started, let go as they are deleted. Let go with its
    /// view, a store takes the cookies of a session along, and one opened a moment later doesn't have
    /// the cookies WebKit has yet to write down.
    static STORES: RefCell<HashMap<String, Retained<WKWebsiteDataStore>>> = RefCell::new(HashMap::new());
    /// The view pictures are taken of, and the window the user signs in at.
    static TAKEN: RefCell<Option<Held>> = const { RefCell::new(None) };
    static SHOWN: RefCell<Option<Held>> = const { RefCell::new(None) };
}

struct Ivars {
    origin: tauri::Url,
    any_certificate: bool,
    words: Sender<Word>,
}

/// Security's `SecTrustRef`, only handed from the challenge to its credential.
#[repr(C)]
struct SecTrust([u8; 0]);

// SAFETY: the encoding the two methods are declared with.
unsafe impl RefEncode for SecTrust {
    const ENCODING_REF: Encoding = Encoding::Pointer(&Encoding::Struct("__SecTrust", &[]));
}

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and the class has no Drop.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Ivars]
    #[name = "PitwallCaptureDelegate"]
    struct Delegate;

    unsafe impl NSObjectProtocol for Delegate {}

    unsafe impl WKNavigationDelegate for Delegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn action(&self, _view: &WKWebView, action: &WKNavigationAction, handler: &block2::DynBlock<dyn Fn(WKNavigationActionPolicy)>) {
            // SAFETY: plain getters of the action WebKit hands over.
            let (url, target, download) = unsafe { (action.request().URL(), action.targetFrame(), action.shouldPerformDownload()) };
            let url = url.and_then(|url| url.absoluteString()).map(|url| url.to_string()).unwrap_or_default();
            // No frame: a new window, which `createWebView` turns down.
            let main_frame = target.is_none_or(|frame| unsafe { frame.isMainFrame() });
            let goes = !download && may_go(&self.ivars().origin, &url, main_frame);
            if !goes && main_frame {
                tell(&self.ivars().words, Word::Away(url));
            }
            handler.call((if goes { WKNavigationActionPolicy::Allow } else { WKNavigationActionPolicy::Cancel },));
        }

        #[unsafe(method(webView:decidePolicyForNavigationResponse:decisionHandler:))]
        fn response(&self, _view: &WKWebView, response: &WKNavigationResponse, handler: &block2::DynBlock<dyn Fn(WKNavigationResponsePolicy)>) {
            // SAFETY: plain getters of the response WebKit hands over.
            let (main_frame, shows, answer) = unsafe { (response.isForMainFrame(), response.canShowMIMEType(), response.response()) };
            if main_frame {
                if let Some(http) = answer.downcast_ref::<NSHTTPURLResponse>() {
                    tell(&self.ivars().words, Word::Status(http.statusCode().clamp(0, 999) as u16));
                }
            }
            // One it can't show would be a download.
            if main_frame && !shows {
                tell(&self.ivars().words, Word::Failed);
            }
            handler.call((if shows { WKNavigationResponsePolicy::Allow } else { WKNavigationResponsePolicy::Cancel },));
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn finished(&self, _view: &WKWebView, _navigation: Option<&WKNavigation>) {
            tell(&self.ivars().words, Word::Loaded);
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn failed_early(&self, _view: &WKWebView, _navigation: Option<&WKNavigation>, error: &NSError) {
            self.failed_with(error);
        }

        #[unsafe(method(webView:didFailNavigation:withError:))]
        fn failed(&self, _view: &WKWebView, _navigation: Option<&WKNavigation>, error: &NSError) {
            self.failed_with(error);
        }

        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn died(&self, _view: &WKWebView) {
            tell(&self.ivars().words, Word::Failed);
        }

        /// A dev server's own certificate is taken as it is, for the project's own host alone and
        /// only while that is this computer (`any_certificate`); any other has to be valid.
        #[unsafe(method(webView:didReceiveAuthenticationChallenge:completionHandler:))]
        fn challenged(&self, _view: &WKWebView, challenge: &NSURLAuthenticationChallenge, handler: &block2::DynBlock<dyn Fn(NSURLSessionAuthChallengeDisposition, *mut NSURLCredential)>) {
            let space = challenge.protectionSpace();
            let own = self.ivars().any_certificate && self.ivars().origin.host_str().is_some_and(|host| host.trim_matches(['[', ']']).eq_ignore_ascii_case(&space.host().to_string()));
            // SAFETY: a constant of Foundation's.
            let is_trust = space.authenticationMethod().isEqualToString(unsafe { NSURLAuthenticationMethodServerTrust });
            if own && is_trust {
                // SAFETY: a server trust challenge has a trust, which the credential retains.
                let credential: Option<Retained<NSURLCredential>> = unsafe {
                    let trust: *mut SecTrust = msg_send![&*space, serverTrust];
                    if trust.is_null() { None } else { msg_send![objc2::class!(NSURLCredential), credentialForTrust: trust] }
                };
                if let Some(credential) = credential {
                    handler.call((NSURLSessionAuthChallengeDisposition::UseCredential, Retained::as_ptr(&credential).cast_mut()));
                    return;
                }
            }
            handler.call((NSURLSessionAuthChallengeDisposition::PerformDefaultHandling, std::ptr::null_mut()));
        }
    }

    unsafe impl WKUIDelegate for Delegate {
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn new_window(&self, _view: &WKWebView, _configuration: &WKWebViewConfiguration, _action: &WKNavigationAction, _features: &WKWindowFeatures) -> Option<Retained<WKWebView>> {
            None
        }

        #[unsafe(method(webView:requestMediaCapturePermissionForOrigin:initiatedByFrame:type:decisionHandler:))]
        fn media(&self, _view: &WKWebView, _origin: &WKSecurityOrigin, _frame: &WKFrameInfo, _kind: WKMediaCaptureType, handler: &block2::DynBlock<dyn Fn(WKPermissionDecision)>) {
            handler.call((WKPermissionDecision::Deny,));
        }
    }

    unsafe impl NSWindowDelegate for Delegate {
        #[unsafe(method(windowWillClose:))]
        fn closing(&self, _notification: &NSNotification) {
            tell(&self.ivars().words, Word::Shut);
            // Not under AppKit, which still uses the window here.
            dispatch_later(close_shown);
        }
    }
);

define_class!(
    // SAFETY: NSWindow may be subclassed on the main thread; the class has no Drop.
    /// The window a page is taken in. It is never ordered in, but says it is seen: WebKit draws no
    /// frame, and so runs no animation and loads no lazy picture, for a page nobody can see.
    #[unsafe(super(NSWindow))]
    #[thread_kind = MainThreadOnly]
    #[name = "PitwallCaptureWindow"]
    struct Unseen;

    impl Unseen {
        #[unsafe(method(isVisible))]
        fn is_visible(&self) -> bool {
            true
        }

        #[unsafe(method(occlusionState))]
        fn occlusion(&self) -> NSWindowOcclusionState {
            NSWindowOcclusionState::Visible
        }
    }
);

impl Delegate {
    fn new(mtm: MainThreadMarker, ivars: Ivars) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(ivars);
        // SAFETY: NSObject's init.
        unsafe { msg_send![super(this), init] }
    }

    fn failed_with(&self, error: &NSError) {
        let foundation = error.domain().to_string() == "NSURLErrorDomain";
        // One another navigation took the place of, which tells how it ends itself, or one that was
        // not let go on (WebKit's own "interrupted by policy"), told where it was stopped.
        if (foundation && error.code() == -999) || (!foundation && error.code() == 102) {
            return;
        }
        let word = match error.code() {
            CANNOT_CONNECT if foundation => Word::Closed,
            code if foundation && !self.ivars().any_certificate && BAD_CERTIFICATE.contains(&code) => Word::Certificate,
            _ => Word::Failed,
        };
        tell(&self.ivars().words, word);
    }
}

/// Runs `step` on the main queue once what runs now is over.
fn dispatch_later(step: fn()) {
    extern "C" fn run(context: *mut std::ffi::c_void) {
        // SAFETY: `context` is the function pointer handed over below.
        let step: fn() = unsafe { std::mem::transmute(context) };
        step();
    }
    #[repr(C)]
    struct Queue([u8; 0]);
    extern "C" {
        static _dispatch_main_q: Queue;
        fn dispatch_async_f(queue: *const Queue, context: *mut std::ffi::c_void, work: extern "C" fn(*mut std::ffi::c_void));
    }
    // SAFETY: libdispatch's main queue, and a context that is a function pointer.
    unsafe { dispatch_async_f(&raw const _dispatch_main_q, step as *mut std::ffi::c_void, run) }
}

pub fn supported() -> bool {
    true
}

/// A data store of its own came with macOS 14.
pub fn signs_in() -> bool {
    AnyClass::get(c"WKWebsiteDataStore").is_some_and(|class| class.metaclass().responds_to(sel!(dataStoreForIdentifier:)) || class.class_method(sel!(dataStoreForIdentifier:)).is_some())
}

fn uuid(id: &str) -> Option<Retained<NSUUID>> {
    let dashed = format!("{}-{}-{}-{}-{}", id.get(..8)?, id.get(8..12)?, id.get(12..16)?, id.get(16..20)?, id.get(20..32)?);
    NSUUID::initWithUUIDString(<NSUUID as objc2::AllocAnyThread>::alloc(), &NSString::from_str(&dashed))
}

fn store_of(sign_in: Option<&SignIn>, mtm: MainThreadMarker) -> Option<Retained<WKWebsiteDataStore>> {
    // SAFETY: on the main thread; the identified store only where it exists.
    unsafe {
        match sign_in {
            None => Some(WKWebsiteDataStore::nonPersistentDataStore(mtm)),
            Some(sign_in) if signs_in() => {
                let store = WKWebsiteDataStore::dataStoreForIdentifier(&*uuid(&sign_in.id)?, mtm);
                STORES.with_borrow_mut(|held| held.insert(sign_in.id.clone(), store.clone()));
                Some(store)
            }
            Some(_) => None,
        }
    }
}

pub fn open(view: View, words: Sender<Word>) {
    let shown = view.shown.is_some();
    match make(view, words.clone()) {
        Some(held) => {
            let place = if shown { &SHOWN } else { &TAKEN };
            place.with_borrow_mut(|kept| *kept = Some(held));
            if shown {
                front();
            }
            tell(&words, Word::Ready);
        }
        None => tell(&words, Word::Failed),
    }
}

fn make(asked: View, words: Sender<Word>) -> Option<Held> {
    let mtm = MainThreadMarker::new()?;
    let frame = CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(f64::from(asked.width), f64::from(asked.height)));
    // SAFETY: plain AppKit and WebKit calls on the main thread, with objects made here.
    unsafe {
        let store = store_of(asked.sign_in.as_ref(), mtm)?;
        let configuration = WKWebViewConfiguration::new(mtm);
        configuration.setWebsiteDataStore(&store);
        configuration.preferences().setJavaScriptCanOpenWindowsAutomatically(false);
        if asked.shown.is_none() {
            let script = WKUserScript::initWithSource_injectionTime_forMainFrameOnly(WKUserScript::alloc(mtm), &NSString::from_str(STILL), WKUserScriptInjectionTime::AtDocumentStart, false);
            configuration.userContentController().addUserScript(&script);
        }
        let delegate = Delegate::new(mtm, Ivars { origin: asked.origin, any_certificate: asked.any_certificate, words });
        let view = WKWebView::initWithFrame_configuration(WKWebView::alloc(mtm), frame, &configuration);
        view.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
        view.setUIDelegate(Some(ProtocolObject::from_ref(&*delegate)));

        let window = if asked.shown.is_some() {
            let style = NSWindowStyleMask::Titled | NSWindowStyleMask::Closable | NSWindowStyleMask::Resizable;
            NSWindow::initWithContentRect_styleMask_backing_defer(NSWindow::alloc(mtm), frame, style, NSBackingStoreType::Buffered, false)
        } else {
            let unseen: Retained<Unseen> = msg_send![Unseen::alloc(mtm), initWithContentRect: frame, styleMask: NSWindowStyleMask::Borderless, backing: NSBackingStoreType::Buffered, defer: false];
            unseen.into_super()
        };
        window.setReleasedWhenClosed(false);
        window.setContentView(Some(&view));
        if let Some(title) = &asked.shown {
            window.setTitle(&NSString::from_str(title));
            window.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
            window.center();
        }
        Some(Held { window, view, _delegate: delegate })
    }
}

fn load_in(held: &Held, url: &str) {
    // SAFETY: on the main thread, an address made by the caller.
    unsafe {
        if let Some(url) = NSURL::URLWithString(&NSString::from_str(url)) {
            held.view.loadRequest(&NSURLRequest::requestWithURL(&url));
        }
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
        let done = block2::RcBlock::new(move |value: *mut AnyObject, _error: *mut NSError| {
            // SAFETY: nil or an object WebKit keeps for the call.
            let text = unsafe { value.as_ref() }.and_then(|value| value.downcast_ref::<NSString>()).map(|text| text.to_string());
            tell(&answer, text);
        });
        // SAFETY: on the main thread; WebKit copies the block.
        unsafe { held.view.evaluateJavaScript_completionHandler(&NSString::from_str(script), Some(&done)) };
    });
}

pub fn size(width: u32, height: u32, _density: u32) {
    TAKEN.with_borrow(|held| {
        if let Some(held) = held {
            held.window.setContentSize(CGSize::new(f64::from(width), f64::from(height)));
        }
    });
}

pub fn snap(width: u32, height: u32, density: u32, answer: Sender<Option<Raw>>) {
    let Some(mtm) = MainThreadMarker::new() else {
        return tell(&answer, None);
    };
    TAKEN.with_borrow(|held| {
        let Some(held) = held else {
            return tell(&answer, None);
        };
        let done = block2::RcBlock::new(move |image: *mut NSImage, _error: *mut NSError| {
            // SAFETY: nil or an image WebKit keeps for the call; the bitmap in it is retained.
            let bitmap = unsafe { image.as_ref().and_then(|image| image.CGImageForProposedRect_context_hints(std::ptr::null_mut(), None, None)) };
            tell(&answer, bitmap.map(Raw));
        });
        // SAFETY: plain calls on the main thread; WebKit copies the block.
        unsafe {
            let how = WKSnapshotConfiguration::new(mtm);
            how.setRect(CGRect::new(CGPoint::new(0.0, 0.0), CGSize::new(f64::from(width), f64::from(height))));
            // In points, of which the screen gives several pixels each: the same picture whatever
            // screen the Mac has.
            let points = f64::from(width * density) / held.window.backingScaleFactor().max(1.0);
            how.setSnapshotWidth(Some(&NSNumber::new_f64(points)));
            held.view.takeSnapshotWithConfiguration_completionHandler(Some(&how), &done);
        }
    });
}

/// A picture as the system gave it, not packed yet.
pub struct Raw(Retained<CGImage>);

// SAFETY: a CGImage never changes and may be used from any thread.
unsafe impl Send for Raw {}

impl Raw {
    pub fn png(self) -> Option<Vec<u8>> {
        let bitmap = NSBitmapImageRep::initWithCGImage(<NSBitmapImageRep as objc2::AllocAnyThread>::alloc(), &self.0);
        // SAFETY: no properties are given.
        let data = unsafe { bitmap.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }?;
        Some(data.to_vec())
    }
}

fn shut(place: &'static std::thread::LocalKey<RefCell<Option<Held>>>) {
    // Out of the cell first: closing the window calls its delegate.
    let held = place.with_borrow_mut(Option::take);
    if let Some(held) = held {
        // SAFETY: on the main thread.
        unsafe {
            held.view.stopLoading();
            held.view.setNavigationDelegate(None);
            held.view.setUIDelegate(None);
        }
        held.window.close();
        held.window.setDelegate(None);
        held.window.setContentView(None);
    }
}

pub fn close() {
    shut(&TAKEN);
}

pub fn close_shown() {
    shut(&SHOWN);
}

/// Brings the window the user signs in at forward.
pub fn front() {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    SHOWN.with_borrow(|held| {
        if let Some(held) = held {
            #[allow(deprecated)]
            NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
            held.window.makeKeyAndOrderFront(None);
        }
    });
}

/// Deletes the store `id`, once no view holds it: whether WebKit says it is gone.
pub fn forget(id: &str, done: Sender<bool>) {
    STORES.with_borrow_mut(|held| held.remove(id));
    let (Some(mtm), Some(id)) = (MainThreadMarker::new(), uuid(id)) else {
        return tell(&done, false);
    };
    // Nothing was ever kept.
    if !signs_in() {
        return tell(&done, true);
    }
    let over = block2::RcBlock::new(move |error: *mut NSError| tell(&done, error.is_null()));
    // SAFETY: on the main thread; WebKit copies the block.
    unsafe { WKWebsiteDataStore::removeDataStoreForIdentifier_completionHandler(&id, &over, mtm) };
}
