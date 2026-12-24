//! The view on Linux: a `WebKitWebView` in GTK's offscreen window. The one the user signs in at is
//! the same view in a window of its own. A project's sign-in is a data folder of its own, and any
//! other view's cookies are only in memory. It is painted without the graphics card, whose
//! pictures an offscreen window can't be read from on every desktop.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc::Sender;

use gtk::cairo::{Format, ImageSurface};
use gtk::prelude::*;
use gtk::{gio, glib};
use webkit2gtk::{
    CookieManagerExt, CookiePersistentStorage, DownloadExt, HardwareAccelerationPolicy, LoadEvent, NavigationPolicyDecision, NavigationPolicyDecisionExt, PermissionRequestExt, PolicyDecisionExt,
    PolicyDecisionType, ResponsePolicyDecision, ResponsePolicyDecisionExt, SettingsExt, SnapshotOptions, SnapshotRegion, URIRequestExt, URIResponseExt, UserContentInjectedFrames, UserContentManager,
    UserContentManagerExt, UserScript, UserScriptInjectionTime, WebContext, WebContextExt, WebResourceExt, WebView, WebViewExt, WebsiteDataManager, WebsiteDataManagerExt,
};

use super::{may_go, tell, View, Word, STILL};

struct Held {
    window: gtk::Window,
    view: WebView,
}

thread_local! {
    /// The view pictures are taken of, and the window the user signs in at.
    static TAKEN: RefCell<Option<Held>> = const { RefCell::new(None) };
    static SHOWN: RefCell<Option<Held>> = const { RefCell::new(None) };
}

pub fn supported() -> bool {
    true
}

pub fn signs_in() -> bool {
    true
}

pub fn open(asked: View, words: Sender<Word>) {
    let shown = asked.shown.is_some();
    match make(asked, words.clone()) {
        Some(held) => {
            let place = if shown { &SHOWN } else { &TAKEN };
            place.with_borrow_mut(|kept| *kept = Some(held));
            tell(&words, Word::Ready);
        }
        None => tell(&words, Word::Failed),
    }
}

fn make(asked: View, words: Sender<Word>) -> Option<Held> {
    let context = match &asked.sign_in {
        None => WebContext::new_ephemeral(),
        Some(sign_in) => {
            let folder = sign_in.folder.join("view");
            std::fs::create_dir_all(&folder).ok()?;
            let folder = folder.to_str()?;
            let manager = WebsiteDataManager::builder().base_data_directory(folder).base_cache_directory(folder).build();
            manager.cookie_manager()?.set_persistent_storage(&format!("{folder}/cookies.sqlite"), CookiePersistentStorage::Sqlite);
            WebContext::with_website_data_manager(&manager)
        }
    };
    context.connect_download_started(|_, download| download.cancel());

    let scripts = UserContentManager::new();
    if asked.shown.is_none() {
        scripts.add_script(&UserScript::new(STILL, UserContentInjectedFrames::AllFrames, UserScriptInjectionTime::Start, &[], &[]));
    }
    let view = WebView::builder().web_context(&context).user_content_manager(&scripts).build();
    if let Some(settings) = WebViewExt::settings(&view) {
        settings.set_hardware_acceleration_policy(HardwareAccelerationPolicy::Never);
        settings.set_javascript_can_open_windows_automatically(false);
    }
    follow(&view, &asked, &words);

    let (width, height) = (asked.width as i32, asked.height as i32);
    let window: gtk::Window = match &asked.shown {
        None => {
            view.set_size_request(width, height);
            gtk::OffscreenWindow::new().upcast()
        }
        Some(title) => {
            let window = gtk::Window::new(gtk::WindowType::Toplevel);
            window.set_title(title);
            window.set_default_size(width, height);
            window.set_position(gtk::WindowPosition::Center);
            window.connect_destroy(move |_| {
                tell(&words, Word::Shut);
                SHOWN.with(|kept| kept.try_borrow_mut().map(|mut kept| kept.take()).ok());
            });
            window
        }
    };
    window.add(&view);
    window.show_all();
    Some(Held { window, view })
}

/// Holds the view to its origin, and tells how a page comes along.
fn follow(view: &WebView, asked: &View, words: &Sender<Word>) {
    // What was turned down last: WebKitGTK says only afterwards that it was the page itself.
    let turned_down: Rc<RefCell<Option<String>>> = Rc::default();
    // A page that failed is "finished" too.
    let failed = Rc::new(Cell::new(false));

    let origin = asked.origin.clone();
    let refused = Rc::clone(&turned_down);
    view.connect_decide_policy(move |_, decision, kind| {
        match kind {
            PolicyDecisionType::NavigationAction => {
                let url = decision.downcast_ref::<NavigationPolicyDecision>().and_then(|decision| decision.navigation_action()).and_then(|action| action.request()).and_then(|request| request.uri());
                let url = url.map(|url| url.to_string()).unwrap_or_default();
                // Whose frame it is isn't told: the empty page of one is let through for all.
                if may_go(&origin, &url, false) {
                    decision.use_();
                } else {
                    *refused.borrow_mut() = Some(url);
                    decision.ignore();
                }
            }
            PolicyDecisionType::Response if decision.downcast_ref::<ResponsePolicyDecision>().is_some_and(|response| response.is_mime_type_supported()) => decision.use_(),
            // A new window, or a file it would download.
            _ => decision.ignore(),
        }
        true
    });
    view.connect_create(|_, _| None);
    view.connect_permission_request(|_, request| {
        request.deny();
        true
    });
    if asked.shown.is_none() {
        // An alert of the page's would stand on the user's screen.
        view.connect_script_dialog(|_, _| true);
    }

    let own = asked.origin.host_str().map(|host| host.trim_matches(['[', ']']).to_string()).unwrap_or_default();
    // A dev server's own certificate is taken as it is, for the project's own host alone and only
    // while that is this computer (`any_certificate`); any other has to be valid.
    let any = asked.any_certificate;
    let taken = Cell::new(false);
    let (tls_failed, tls_words) = (Rc::clone(&failed), words.clone());
    view.connect_load_failed_with_tls_errors(move |view, url, certificate, _| {
        let host = tauri::Url::parse(url).ok().and_then(|url| url.host_str().map(|host| host.trim_matches(['[', ']']).to_string()));
        tls_failed.set(true);
        if any && host.as_deref() == Some(own.as_str()) && !taken.replace(true) {
            if let Some(context) = view.context_of_web() {
                context.allow_tls_certificate_for_host(certificate, &own);
                view.load_uri(url);
                return true;
            }
        }
        tell(&tls_words, if any { Word::Failed } else { Word::Certificate });
        true
    });

    let (load_failed, load_words) = (Rc::clone(&failed), words.clone());
    view.connect_load_failed(move |_, _, _, error| {
        load_failed.set(true);
        if let Some(url) = turned_down.borrow_mut().take() {
            tell(&load_words, Word::Away(url));
        } else if error.matches(webkit2gtk::NetworkError::Cancelled) {
            // Another navigation took its place.
        } else {
            let closed = matches!(error.kind::<gio::IOErrorEnum>(), Some(gio::IOErrorEnum::ConnectionRefused | gio::IOErrorEnum::HostNotFound | gio::IOErrorEnum::HostUnreachable));
            tell(&load_words, if closed { Word::Closed } else { Word::Failed });
        }
        // Handled: no error page.
        true
    });
    let loaded_words = words.clone();
    view.connect_load_changed(move |view, event| match event {
        LoadEvent::Started => failed.set(false),
        LoadEvent::Finished if !failed.get() => {
            let status = view.main_resource().and_then(|page| page.response()).map(|response| response.status_code()).unwrap_or(0);
            tell(&loaded_words, Word::Status(status.min(999) as u16));
            tell(&loaded_words, Word::Loaded);
        }
        _ => {}
    });
    let died = words.clone();
    view.connect_web_process_terminated(move |_, _| tell(&died, Word::Failed));
}

/// `WebViewExt::context` and GTK's widget one share a name.
trait OfWeb {
    fn context_of_web(&self) -> Option<WebContext>;
}

impl OfWeb for WebView {
    fn context_of_web(&self) -> Option<WebContext> {
        WebViewExt::web_context(self)
    }
}

pub fn load(url: &str) {
    TAKEN.with_borrow(|held| held.iter().for_each(|held| held.view.load_uri(url)));
}

pub fn load_shown(url: &str) {
    SHOWN.with_borrow(|held| held.iter().for_each(|held| held.view.load_uri(url)));
}

pub fn eval(script: &str, answer: Sender<Option<String>>) {
    TAKEN.with_borrow(|held| match held {
        None => tell(&answer, None),
        // The one call every WebKitGTK that Pitwall runs on has.
        #[allow(deprecated)]
        Some(held) => held.view.run_javascript(script, None::<&gio::Cancellable>, move |said| {
            tell(&answer, said.ok().and_then(|said| said.js_value()).map(|value| value.to_string()));
        }),
    });
}

pub fn size(width: u32, height: u32, density: u32) {
    TAKEN.with_borrow(|held| {
        if let Some(held) = held {
            // Zoomed by as much, the page still counts `width` pixels.
            held.view.set_zoom_level(f64::from(density));
            held.view.set_size_request((width * density) as i32, (height * density) as i32);
            held.window.resize((width * density) as i32, (height * density) as i32);
        }
    });
}

pub fn snap(width: u32, height: u32, density: u32, answer: Sender<Option<Raw>>) {
    TAKEN.with_borrow(|held| match held {
        None => tell(&answer, None),
        Some(held) => held.view.snapshot(SnapshotRegion::Visible, SnapshotOptions::NONE, None::<&gio::Cancellable>, move |taken| {
            let raw = taken.ok().and_then(|surface| Raw::from(&surface, (width * density) as i32, (height * density) as i32));
            tell(&answer, raw);
        }),
    });
}

/// A picture's pixels, not packed yet.
pub struct Raw {
    width: u32,
    height: u32,
    rgb: Vec<u8>,
}

impl Raw {
    /// Copied into a picture of the size asked for: a high density screen may give another.
    fn from(surface: &gtk::cairo::Surface, width: i32, height: i32) -> Option<Self> {
        let given = ImageSurface::try_from(surface.clone()).ok()?;
        if given.width() <= 0 || given.height() <= 0 {
            return None;
        }
        let mut drawn = ImageSurface::create(Format::Rgb24, width, height).ok()?;
        {
            let pen = gtk::cairo::Context::new(&drawn).ok()?;
            pen.set_source_rgb(1.0, 1.0, 1.0);
            pen.paint().ok()?;
            pen.scale(f64::from(width) / f64::from(given.width()), f64::from(height) / f64::from(given.height()));
            pen.set_source_surface(&given, 0.0, 0.0).ok()?;
            pen.paint().ok()?;
        }
        drawn.flush();
        let stride = drawn.stride() as usize;
        let bytes = drawn.data().ok()?;
        let rgb = bytes
            .chunks_exact(stride)
            .flat_map(|row| row[..width as usize * 4].as_chunks::<4>().0)
            .flat_map(|pixel| {
                let whole = u32::from_ne_bytes(*pixel);
                [(whole >> 16) as u8, (whole >> 8) as u8, whole as u8]
            })
            .collect();
        Some(Self { width: width as u32, height: height as u32, rgb })
    }

    pub fn png(self) -> Option<Vec<u8>> {
        let mut packed = Vec::new();
        let mut encoder = png::Encoder::new(&mut packed, self.width, self.height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.write_header().ok()?.write_image_data(&self.rgb).ok()?;
        Some(packed)
    }
}

fn shut(place: &'static std::thread::LocalKey<RefCell<Option<Held>>>) {
    // Out of the cell first: the window's end is told to its own handler.
    let held = place.with_borrow_mut(Option::take);
    if let Some(held) = held {
        held.view.stop_loading();
        // SAFETY: nothing else keeps the window; its handlers have let go of the cell.
        unsafe { held.window.destroy() };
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
    SHOWN.with_borrow(|held| held.iter().for_each(|held| held.window.present()));
}

/// The sign-in is all in its folder, which the caller deletes.
pub fn forget(_id: &str, done: Sender<bool>) {
    glib::idle_add_local_once(move || tell(&done, true));
}
