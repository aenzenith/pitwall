//! Whether the user is at the machine: is the screen locked, and how long since the last key
//! or pointer move. Asked of the system the moment something may go to the phone
//! (`core/relay.rs`), never kept and never polled. What a system can't tell is `None`, and
//! Settings offers no choice that would rest on it (`tells`).
//!
//! macOS and Windows always tell both. On Linux it is the desktop's to tell: whether it can is
//! asked at the start and as Settings shows the phone's channel (`learn`), and `now` and `learn`
//! wait for its answer over D-Bus, a few seconds at most.

use std::time::Duration;

/// What this system can tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tells {
    /// A locked screen.
    pub locked: bool,
    /// The time since the last input.
    pub idle: bool,
}

/// What this system can tell; none on Linux until the desktop was asked (`learn`).
pub fn tells() -> Option<Tells> {
    system::tells()
}

/// Asks a Linux desktop what it can tell. Never on the window's thread, nor under a lock.
pub fn learn() {
    #[cfg(target_os = "linux")]
    system::learn();
}

/// The user's presence as the system tells it right now.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Presence {
    /// The screen is locked.
    pub locked: Option<bool>,
    /// The time since the last input.
    pub idle: Option<Duration>,
}

pub fn now() -> Presence {
    Presence { locked: system::locked(), idle: system::idle() }
}

#[cfg(target_os = "macos")]
mod system {
    use std::time::Duration;

    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::AnyObject;
    use objc2_foundation::NSString;

    /// `kCGEventSourceStateHIDSystemState`: what the keyboard and the pointer sent, not what a
    /// program posted.
    const HARDWARE: i32 = 1;
    /// `kCGAnyInputEventType`.
    const ANY_INPUT: u32 = u32::MAX;

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        /// The login session's state, a CFDictionary the caller owns; null without a session
        /// on the screen.
        fn CGSessionCopyCurrentDictionary() -> *mut AnyObject;
        fn CGEventSourceSecondsSinceLastEventType(state: i32, event: u32) -> f64;
    }

    pub fn tells() -> Option<super::Tells> {
        Some(super::Tells { locked: true, idle: true })
    }

    pub fn locked() -> Option<bool> {
        // SAFETY: a CFDictionary is an NSDictionary, and "Copy" hands over one retain, which
        // `Retained` gives back when it goes.
        let session: Retained<AnyObject> = unsafe { Retained::from_raw(CGSessionCopyCurrentDictionary()) }?;
        // SAFETY: NSDictionary's own message, with an NSString for its key; what comes back is
        // null or an object the dictionary keeps alive.
        let value: *mut AnyObject = unsafe { msg_send![&*session, objectForKey: &*NSString::from_str("CGSSessionScreenIsLocked")] };
        // The key is there only while the screen is locked.
        // SAFETY: the value under that key is a CFBoolean, an NSNumber.
        Some(!value.is_null() && unsafe { msg_send![value, boolValue] })
    }

    pub fn idle() -> Option<Duration> {
        // SAFETY: takes two numbers, gives one.
        let seconds = unsafe { CGEventSourceSecondsSinceLastEventType(HARDWARE, ANY_INPUT) };
        (seconds.is_finite() && seconds >= 0.0).then(|| Duration::from_secs_f64(seconds))
    }
}

#[cfg(windows)]
mod system {
    use std::time::Duration;

    use windows_sys::Win32::System::RemoteDesktop::{WTSFreeMemory, WTSQuerySessionInformationW, WTSSessionInfoEx, WTSINFOEXW, WTS_CURRENT_SESSION};

    /// `WTS_SESSIONSTATE_LOCK` and `WTS_SESSIONSTATE_UNLOCK`, of a session's `SessionFlags`; any
    /// other value is Windows not knowing.
    const LOCKED: i32 = 0;
    const UNLOCKED: i32 = 1;

    /// `LASTINPUTINFO`.
    #[repr(C)]
    struct LastInput {
        size: u32,
        /// The tick count at the last input.
        tick: u32,
    }

    #[link(name = "user32")]
    extern "system" {
        fn GetLastInputInfo(info: *mut LastInput) -> i32;
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GetTickCount() -> u32;
    }

    pub fn tells() -> Option<super::Tells> {
        Some(super::Tells { locked: true, idle: true })
    }

    /// The state of the session Pitwall runs in, as Windows keeps it.
    pub fn locked() -> Option<bool> {
        let mut info = std::ptr::null_mut();
        let mut size = 0;
        // SAFETY: a null server is this machine; both answers are written to variables of our own.
        let asked = unsafe { WTSQuerySessionInformationW(std::ptr::null_mut(), WTS_CURRENT_SESSION, WTSSessionInfoEx, &mut info, &mut size) };
        if asked == 0 || info.is_null() {
            return None;
        }
        let whole = size as usize >= std::mem::size_of::<WTSINFOEXW>();
        // SAFETY: Windows wrote a `WTSINFOEXW` of that size there, and `Level` 1 says which of the
        // union it is. Read as it lies: nothing says how the memory is aligned.
        let flags = whole.then(|| unsafe { std::ptr::read_unaligned(info.cast::<WTSINFOEXW>()) }).filter(|info| info.Level == 1).map(|info| unsafe { info.Data.WTSInfoExLevel1.SessionFlags });
        // SAFETY: the memory the call above handed over, let go once.
        unsafe { WTSFreeMemory(info.cast()) };
        match flags? {
            LOCKED => Some(true),
            UNLOCKED => Some(false),
            _ => None,
        }
    }

    pub fn idle() -> Option<Duration> {
        let mut last = LastInput { size: std::mem::size_of::<LastInput>() as u32, tick: 0 };
        // SAFETY: a `LASTINPUTINFO` of our own, its size set.
        if unsafe { GetLastInputInfo(&mut last) } == 0 {
            return None;
        }
        // Both count the milliseconds since the system started, and wrap together.
        // SAFETY: takes nothing, gives a number.
        let now = unsafe { GetTickCount() };
        Some(Duration::from_millis(u64::from(now.wrapping_sub(last.tick))))
    }
}

/// Linux: logind keeps whether the session is locked, where the desktop writes it there; the time
/// since the last input is Mutter's to tell (GNOME) or, in an X11 session, the X server's. Nothing
/// is told of a Wayland desktop with neither: its protocol only reports idleness to who listens
/// all along, and nothing here does. logind's own idle hint isn't used: it is set only once the
/// desktop's own idle time is up.
#[cfg(target_os = "linux")]
mod system {
    use std::sync::Mutex;
    use std::time::Duration;

    use x11rb::connection::Connection as _;
    use x11rb::protocol::screensaver::ConnectionExt as _;
    use zbus::blocking::Proxy;
    use zbus::zvariant::OwnedObjectPath;

    use super::Tells;
    use crate::desktop_bus::{is_desktop, is_wayland, session, system, within, LOGIND};

    /// The desktops seen to write the lock into logind (`LockedHint`). Another may leave it at
    /// "not locked" for ever, which is no answer.
    const WRITE_THE_LOCK: &[&str] = &["GNOME", "KDE"];
    /// The desktops whose Mutter tells the time since the last input.
    const MUTTER: &[&str] = &["GNOME"];

    static TELLS: Mutex<Option<Tells>> = Mutex::new(None);

    pub fn tells() -> Option<Tells> {
        *TELLS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// By which desktop it is where that settles it, never by whether it answered just now: at a
    /// start it may not yet, and a moment held for one that can't tell goes early (`When::held`).
    /// An answer that doesn't come later is `None`, and nothing goes. What was told once stays told.
    pub fn learn() {
        let (locked, idle) = (is_desktop(WRITE_THE_LOCK), is_desktop(MUTTER) || idle().is_some());
        let mut tells = TELLS.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        *tells = Some(Tells { locked: locked || tells.is_some_and(|told| told.locked), idle: idle || tells.is_some_and(|told| told.idle) });
    }

    pub fn locked() -> Option<bool> {
        if !is_desktop(WRITE_THE_LOCK) {
            return None;
        }
        within(|| {
            let bus = system()?;
            // The user's session on the screen, whatever Pitwall itself was started from.
            let user = Proxy::new(&bus, LOGIND, "/org/freedesktop/login1/user/self", "org.freedesktop.login1.User").ok()?;
            let (_, path): (String, OwnedObjectPath) = user.get_property("Display").ok()?;
            let own = Proxy::new(&bus, LOGIND, path, "org.freedesktop.login1.Session").ok()?;
            own.get_property("LockedHint").ok()
        })
    }

    pub fn idle() -> Option<Duration> {
        within(|| mutter().or_else(x11))
    }

    fn mutter() -> Option<Duration> {
        if !is_desktop(MUTTER) {
            return None;
        }
        let bus = session()?;
        let answer = bus.call_method(Some("org.gnome.Mutter.IdleMonitor"), "/org/gnome/Mutter/IdleMonitor/Core", Some("org.gnome.Mutter.IdleMonitor"), "GetIdletime", &()).ok()?;
        answer.body().deserialize::<u64>().ok().map(Duration::from_millis)
    }

    /// Never in a Wayland session: the X server there hears only what X11 programs are sent.
    fn x11() -> Option<Duration> {
        if is_wayland() {
            return None;
        }
        let (server, screen) = x11rb::connect(None).ok()?;
        let root = server.setup().roots.get(screen)?.root;
        let info = server.screensaver_query_info(root).ok()?.reply().ok()?;
        Some(Duration::from_millis(u64::from(info.ms_since_user_input)))
    }
}
