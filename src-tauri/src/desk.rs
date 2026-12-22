//! What a Linux desktop is and lets Pitwall do: which display its windows are on (X11 or Wayland),
//! whether windows are composited (the quick switcher's see-through corners), where an X11
//! desktop's panels stand (the mini tower keeps off them) and, through `shortcuts::portal`, whose
//! global shortcuts are. Settings shows what holds here (`view`); elsewhere there is nothing to say.

use serde::Serialize;

/// What Settings shows by: each `false` or `None` but on Linux.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    /// A window can be kept on every workspace (X11 alone).
    pub workspaces: bool,
    /// How the global shortcuts go under Wayland; none on X11.
    pub shortcuts: Option<Shortcuts>,
}

/// The global shortcuts under Wayland, where the desktop gives the keys.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Shortcuts {
    /// The desktop's portal has them. Without it they go through XWayland, whose keys come only
    /// while an X11 window is in front.
    pub portal: bool,
    /// The desktop asks the user about them right now.
    pub asking: bool,
    /// The keys the desktop gave each, as it writes them; empty when it gave none.
    pub keys: std::collections::BTreeMap<&'static str, String>,
}

#[cfg(not(target_os = "linux"))]
pub fn view() -> View {
    View::default()
}

#[cfg(target_os = "linux")]
pub use linux::*;

#[cfg(target_os = "linux")]
mod linux {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;
    use std::time::Duration;

    use gtk::gdk;
    use gtk::prelude::*;
    use tauri::{AppHandle, Emitter, Runtime, WebviewWindow};
    use x11rb::connection::{Connection as _, RequestConnection as _};
    use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, MapState};

    use super::View;
    use crate::tower::Rect;
    use crate::SWITCHER;

    /// The windows are on an X server of the session's own.
    static X11: AtomicBool = AtomicBool::new(false);
    /// The desktop composites windows now.
    static GLASS: AtomicBool = AtomicBool::new(false);

    /// Asks GTK what it opened, on the main thread once GTK is up, and follows whether windows are
    /// composited.
    pub fn start<R: Runtime>(app: &AppHandle<R>) {
        let on_x = gdk::Display::default().is_some_and(|display| display.type_().name() == "GdkX11Display");
        X11.store(on_x && !wayland() && !xwayland().unwrap_or(false), Ordering::Relaxed);

        let Some(screen) = gdk::Screen::default() else {
            return;
        };
        GLASS.store(screen.is_composited(), Ordering::Relaxed);
        let app = app.clone();
        screen.connect_composited_changed(move |screen| {
            GLASS.store(screen.is_composited(), Ordering::Relaxed);
            let _ = app.emit_to(SWITCHER, "glass", screen.is_composited());
        });
    }

    /// An X11 session: not XWayland, whose X server is a Wayland desktop's guest.
    pub fn x11() -> bool {
        X11.load(Ordering::Relaxed)
    }

    /// A Wayland session, whichever display the windows are on.
    pub fn wayland() -> bool {
        std::env::var_os("WAYLAND_DISPLAY").is_some_and(|display| !display.is_empty())
    }

    /// Whether what is see-through in a window shows what is behind it, not black.
    pub fn glass() -> bool {
        GLASS.load(Ordering::Relaxed)
    }

    /// The word the desktop gave with a shortcut pressed: whoever shows it may take the keyboard
    /// (Wayland gives it to no window that asks by itself). For the next window brought up alone.
    static TOKEN: Mutex<Option<String>> = Mutex::new(None);

    pub fn activated(token: Option<&str>) {
        *TOKEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = token.map(str::to_string);
    }

    /// Hands that word to `window`, right before it asks for the keyboard.
    pub fn hand_over<R: Runtime>(window: &WebviewWindow<R>) {
        let Some(token) = TOKEN.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take() else {
            return;
        };
        let to = window.clone();
        let _ = window.run_on_main_thread(move || {
            if let Ok(window) = to.gtk_window() {
                window.set_startup_id(&token);
            }
        });
    }

    /// How long a window takes to have its new size, and its page to be laid out in it.
    const FITTED: Duration = Duration::from_millis(300);

    thread_local! {
        /// The latest fitting of each window, by its label: an earlier one leaves the rest to it.
        static FITTING: RefCell<HashMap<String, u32>> = RefCell::default();
    }

    /// Makes a window the user can't resize `width` by `height`, in GTK's own units. GTK never
    /// resizes such a window (Tauri's `set_size` does nothing), nor lets it get smaller than its
    /// page, which is as large as the window: it is one the user could resize for that moment.
    pub fn fit<R: Runtime>(window: &WebviewWindow<R>, width: f64, height: f64) {
        let of = window.clone();
        let _ = window.run_on_main_thread(move || {
            let Ok(window) = of.gtk_window() else {
                return;
            };
            let (width, height) = (width.round() as i32, height.round() as i32);
            let label = of.label().to_string();
            let mine = FITTING.with_borrow_mut(|fitting| {
                let latest = fitting.entry(label.clone()).or_default();
                *latest = latest.wrapping_add(1);
                *latest
            });
            // A page asks for no size of its own, and GTK takes 200 for that.
            if let Some(page) = window.child() {
                page.set_size_request(1, 1);
            }
            window.set_default_size(width, height);
            window.set_resizable(true);
            window.resize(width, height);
            gtk::glib::timeout_add_local_once(FITTED, move || {
                if FITTING.with_borrow(|fitting| fitting.get(&label) == Some(&mine)) {
                    window.set_resizable(false);
                }
            });
        });
    }

    pub fn view() -> View {
        View { workspaces: x11(), shortcuts: wayland().then(crate::shortcuts::portal::view) }
    }

    /// Whether the X server is XWayland, which says so itself.
    fn xwayland() -> Option<bool> {
        let (connection, _) = x11rb::connect(None).ok()?;
        connection.extension_information("XWAYLAND").ok().map(|found| found.is_some())
    }

    /// Where the desktop's panels and docks stand, in the X server's pixels: every window of the
    /// type `_NET_WM_WINDOW_TYPE_DOCK` that shows. Asked at that moment, never followed or kept;
    /// none under Wayland (GNOME's own dock is no window either), or when the server doesn't answer.
    pub fn panels() -> Option<Vec<Rect>> {
        if !x11() {
            return None;
        }
        let (connection, screen) = x11rb::connect(None).ok()?;
        let root = connection.setup().roots.get(screen)?.root;
        let atom = |name: &[u8]| Some(connection.intern_atom(false, name).ok()?.reply().ok()?.atom);
        let (clients, kind, dock) = (atom(b"_NET_CLIENT_LIST")?, atom(b"_NET_WM_WINDOW_TYPE")?, atom(b"_NET_WM_WINDOW_TYPE_DOCK")?);

        let clients = connection.get_property(false, root, clients, AtomEnum::WINDOW, 0, 4096).ok()?.reply().ok()?;
        let clients: Vec<u32> = clients.value32()?.collect();
        // A window may go while it is asked about: only what answers whole counts.
        let panel = |window: u32| {
            let kinds = connection.get_property(false, window, kind, AtomEnum::ATOM, 0, 16).ok()?.reply().ok()?;
            if !kinds.value32()?.any(|kind| kind == dock) {
                return None;
            }
            if connection.get_window_attributes(window).ok()?.reply().ok()?.map_state != MapState::VIEWABLE {
                return None;
            }
            let size = connection.get_geometry(window).ok()?.reply().ok()?;
            let at = connection.translate_coordinates(window, root, 0, 0).ok()?.reply().ok()?;
            Some(Rect { x: f64::from(at.dst_x), y: f64::from(at.dst_y), w: f64::from(size.width), h: f64::from(size.height) })
        };
        Some(clients.into_iter().filter_map(panel).collect())
    }
}
