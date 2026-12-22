//! What Pitwall asks of a Linux desktop over D-Bus (`presence.rs`, `awake.rs`, `unsaved.rs`), with
//! a time limit on all of it: a desktop that doesn't answer is one that can't tell, never a wait.
//! Every call here blocks for up to its limit, so none is made on the window's thread or under a
//! lock of the core's.

use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use zbus::blocking::connection::Builder;
use zbus::blocking::Connection;

/// One answer has this long.
const CALL: Duration = Duration::from_millis(800);
/// A question has this long, connecting to the bus and all its calls together.
const WHOLE: Duration = Duration::from_secs(2);

pub const LOGIND: &str = "org.freedesktop.login1";

/// The user's own bus.
pub fn session() -> Option<Connection> {
    Builder::session().ok()?.method_timeout(CALL).build().ok()
}

/// The system's bus.
pub fn system() -> Option<Connection> {
    Builder::system().ok()?.method_timeout(CALL).build().ok()
}

/// `ask`'s answer, or none once `WHOLE` is up: connecting has no limit of its own, so it is waited
/// for from another thread. An answer that comes later is dropped there, and what it holds with it.
pub fn within<T: Send + 'static>(ask: impl FnOnce() -> Option<T> + Send + 'static) -> Option<T> {
    let (tell, heard) = mpsc::sync_channel(1);
    thread::Builder::new()
        .name("desktop-bus".into())
        .spawn(move || {
            let _ = tell.send(ask());
        })
        .ok()?;
    heard.recv_timeout(WHOLE).ok().flatten()
}

/// Whether the desktop is one of `names`, as it calls itself (`XDG_CURRENT_DESKTOP`, a list like
/// `ubuntu:GNOME`).
pub fn is_desktop(names: &[&str]) -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").is_ok_and(|list| list.split(':').any(|name| names.iter().any(|known| name.eq_ignore_ascii_case(known))))
}

/// The session is a Wayland one.
pub fn is_wayland() -> bool {
    std::env::var("XDG_SESSION_TYPE").is_ok_and(|kind| kind == "wayland") || std::env::var_os("WAYLAND_DISPLAY").is_some()
}

/// What `hold_session` asks the desktop not to do by itself: the bits GNOME's session manager and
/// the desktops' portal share.
pub const LOGOUT: u32 = 1;
pub const SUSPEND: u32 = 4;

/// The desktop holding something back at Pitwall's word, for as long as this lives: it belongs to
/// the connection it was asked over, so a Pitwall that ends or crashes holds nothing.
pub struct Hold {
    bus: Option<Connection>,
}

impl Drop for Hold {
    fn drop(&mut self) {
        // The last word goes over the bus: not on the thread that lets go.
        if let Some(bus) = self.bus.take() {
            thread::spawn(move || {
                let _ = bus.close();
            });
        }
    }
}

/// Asks the desktop not to do `what` (`LOGOUT`, `SUSPEND`) by itself, `reason` being what its own
/// dialog says of it. GNOME's session manager first (Cinnamon's and MATE's go by its name too),
/// else the desktop's portal (KDE's). None where neither takes it. Only inside `within`.
pub fn hold_session(what: u32, reason: &str) -> Option<Hold> {
    let bus = session()?;
    let manager = "org.gnome.SessionManager";
    let asked = bus.call_method(Some(manager), "/org/gnome/SessionManager", Some(manager), "Inhibit", &("Pitwall", 0u32, reason, what)).is_ok() || {
        let options = std::collections::HashMap::from([("reason", zbus::zvariant::Value::from(reason))]);
        bus.call_method(Some("org.freedesktop.portal.Desktop"), "/org/freedesktop/portal/desktop", Some("org.freedesktop.portal.Inhibit"), "Inhibit", &("", what, options)).is_ok()
    };
    asked.then_some(Hold { bus: Some(bus) })
}
