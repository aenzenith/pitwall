//! A paired phone's wake (UnifiedPush). The phone gives, over its line (`push.set`), the address its
//! distributor made for it and the events it wants to be woken for, in the words of the phone
//! channel's boxes (`relay::BOXES`). When such an event is told (`Core::signal`, as the channel
//! is: never for a muted project, held by quiet as the channel is), the Mac sends that address one
//! empty `POST`: no project, no event, no time but the request's own. The phone counts its wakes
//! and says how many came; what they were it asks over its own line, or, with names on, over the
//! news line (`notice.rs`).
//!
//! A phone's wakes this close together are one (`WINDOW`), one request at a time; a request is
//! never tried again, and its answer is read for its status alone. An address that answers it is
//! gone (404, 410) is dropped, unless the phone gave another meanwhile. The address is kept with the
//! phone in `phone-devices.json`, never shown, logged or sent anywhere but to itself; nothing is
//! sent while the door is closed.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use super::Shared;
use crate::core::relay;
use crate::core::signals::Signal;
use crate::core::Core;

/// Wakes of one phone within this time are one: the first goes at once, the rest as one more
/// after it.
const WINDOW: Duration = Duration::from_secs(8);
/// A request has this long, all of it.
const TIMEOUT: Duration = Duration::from_secs(10);
/// How long a distributor may hold a wake for a phone it can't reach, in seconds.
const TTL: &str = "3600";

/// The phones' wakes under way, in memory only.
pub(super) struct Wakes {
    /// A phone a sender runs for, and whether another wake waits for its window to end.
    phones: Mutex<HashMap<String, bool>>,
    window: Mutex<Duration>,
}

impl Wakes {
    pub fn new() -> Wakes {
        Wakes { phones: Mutex::new(HashMap::new()), window: Mutex::new(WINDOW) }
    }

    fn phones(&self) -> MutexGuard<'_, HashMap<String, bool>> {
        self.phones.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn window(&self) -> Duration {
        *self.window.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    #[cfg(all(test, unix))]
    pub fn set_window(&self, window: Duration) {
        *self.window.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = window;
    }
}

impl Core {
    /// `signal` was told and the phone's channel asked (`signals.rs`): each paired phone that asked
    /// to be woken for its box is woken, and what the lock screen may name of it is noted for the
    /// news line. Nothing while the door is closed. Never called with a lock of the core's held.
    pub(in crate::core) fn phone_wake(&self, signal: &Signal) {
        let Some((word, event)) = relay::box_of(signal) else {
            return;
        };
        if !self.lock().settings.phone_door.on {
            return;
        }
        let shared = &self.door.shared;
        let name = relay::sent_name(signal, self.relay_named(signal));
        let phones: Vec<String> = {
            let store = shared.store();
            let phones = store.devices().iter().filter(|device| device.push.is_some() && device.push_events.iter().any(|ticked| ticked == word)).map(|device| device.id.clone()).collect();
            // Noted before the wake goes, so the phone it wakes finds it; only while a phone may
            // ask, looked at and noted under the store's lock, which the last phone's names going
            // off takes to forget them (`phone_notices_kept`): a note never comes after that.
            if store.devices().iter().any(|device| device.names && device.news.is_some()) {
                shared.notices.note(name, event, word);
            }
            phones
        };
        for device in phones {
            wake(shared, &device);
        }
    }
}

/// Wakes phone `device`: at once when no wake of it is under way, else once more when its window
/// ends.
fn wake(shared: &Arc<Shared>, device: &str) {
    {
        let mut phones = shared.wakes.phones();
        if let Some(waiting) = phones.get_mut(device) {
            *waiting = true;
            return;
        }
        phones.insert(device.to_string(), false);
    }
    let spawned = thread::Builder::new().name("phone-wake".into()).spawn({
        let shared = Arc::clone(shared);
        let device = device.to_string();
        move || run(&shared, &device)
    });
    if spawned.is_err() {
        shared.wakes.phones().remove(device);
    }
}

/// One phone's sender: a wake, its window, and one more while another waited. The window counts
/// from the request's start, so a slow distributor doesn't put the next wake further off.
fn run(shared: &Shared, device: &str) {
    loop {
        let started = std::time::Instant::now();
        send(shared, device);
        thread::sleep(shared.wakes.window().saturating_sub(started.elapsed()));
        let mut phones = shared.wakes.phones();
        match phones.get_mut(device) {
            Some(waiting) if *waiting => *waiting = false,
            _ => {
                phones.remove(device);
                return;
            }
        }
    }
}

/// The wake itself, to the address the phone holds now, while the door listens.
fn send(shared: &Shared, device: &str) {
    if shared.listening.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).is_none() {
        return;
    }
    let Some(endpoint) = shared.store().device(device).and_then(|found| found.push.clone()) else {
        return;
    };
    if post(&endpoint) == Answer::Gone && shared.store().drop_push(device, &endpoint).is_ok() {
        shared.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Answer {
    Taken,
    /// 404 or 410: the distributor knows the address no more.
    Gone,
    Failed,
}

/// Whether a wake may go to `endpoint`: `https` alone (a test's listener on the loopback too).
fn sendable(endpoint: &str) -> bool {
    endpoint.starts_with("https://") || (cfg!(test) && endpoint.starts_with("http://127.0.0.1:"))
}

/// A distributor's address as a phone may give it (`push.set`): `https`, no user, no host of this
/// machine or its network by name or by number. A name is looked up only as a wake goes (`post`),
/// and refused there when any of its addresses is such a one.
pub(super) fn address_ok(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else {
        return false;
    };
    if url.len() > 1024 || url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    if authority.is_empty() || authority.contains(['@', '\\']) {
        return false;
    }
    let host = match authority.strip_prefix('[') {
        Some(v6) => v6.split_once(']').map(|(host, _)| host).unwrap_or(""),
        None => authority.rsplit_once(':').map(|(host, _)| host).unwrap_or(authority),
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() || host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local") {
        return false;
    }
    host.parse::<std::net::IpAddr>().map_or(true, |ip| !crate::mail::images::private(ip))
}

/// One empty `POST`, at high urgency (Android's Doze holds a normal one back). The answer's body is
/// never read.
fn post(endpoint: &str) -> Answer {
    use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

    if !sendable(endpoint) {
        return Answer::Failed;
    }
    // The system's TLS and trust store, as the phone's channel's (`relay.rs`). A redirect isn't
    // followed: the wake goes to the address the phone gave or nowhere.
    let tls = TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build();
    let config = ureq::Agent::config_builder()
        .tls_config(tls)
        .timeout_global(Some(TIMEOUT))
        .http_status_as_error(false)
        .max_redirects(0)
        .max_redirects_will_error(false)
        .user_agent("Pitwall");
    let agent: ureq::Agent = if cfg!(test) && endpoint.starts_with("http://127.0.0.1:") {
        config.build().into()
    } else {
        // Its host's addresses, every one outside this machine and its network, as the mail's
        // pictures are fetched (`mail::images::checked`), and the connection made to those alone:
        // no proxy, no second answer of the name's.
        if !address_ok(endpoint) {
            return Answer::Failed;
        }
        // One deadline for the name's answer and the request both, so a slow resolver doesn't
        // give the wake twice its time (Codex's fifth review, H5).
        let deadline = std::time::Instant::now() + TIMEOUT;
        let Ok(crate::mail::images::Checked { host, port, addresses, .. }) = crate::mail::images::checked(endpoint, deadline) else {
            return Answer::Failed;
        };
        let left = deadline.saturating_duration_since(std::time::Instant::now());
        if left.is_zero() {
            return Answer::Failed;
        }
        ureq::Agent::with_parts(config.timeout_global(Some(left)).proxy(None).build(), ureq::unversioned::transport::DefaultConnector::new(), crate::mail::images::Pinned { host, port, addresses })
    };
    match agent.post(endpoint).header("Urgency", "high").header("TTL", TTL).send_empty() {
        Ok(answer) if answer.status().is_success() => Answer::Taken,
        Ok(answer) if matches!(answer.status().as_u16(), 404 | 410) => Answer::Gone,
        _ => Answer::Failed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_leaves_outside_a_test() {
        assert!(sendable("https://ntfy.sh/upAbc?up=1"));
        assert!(!sendable("http://ntfy.sh/upAbc"));
        assert!(!sendable("ftp://example.com"));
        assert_eq!(post("http://example.com/up"), Answer::Failed);
    }

    /// The Mac knocks on no door of its own network for a phone (Codex's final review, H5): a
    /// distributor's address on the loopback, a private network or a name that leads there is
    /// never connected to, nor taken.
    #[test]
    fn a_wake_never_reaches_this_machine_or_its_network() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        assert_eq!(post(&format!("https://127.0.0.1:{port}/up")), Answer::Failed);
        assert_eq!(post(&format!("https://localhost:{port}/up")), Answer::Failed);
        assert!(listener.accept().is_err(), "the wake connected to the loopback");
        for refused in ["https://127.0.0.1/up", "https://10.0.0.5/up", "https://192.168.1.20:8443/up", "https://100.101.102.103/up", "https://[::1]/up", "https://169.254.169.254/latest", "https://localhost/up", "https://ntfy.local/up", "https://user:pw@ntfy.sh/up", "http://ntfy.sh/up"] {
            assert!(!address_ok(refused), "{refused} was taken");
        }
        assert!(address_ok("https://ntfy.sh/upAbc?up=1"));
        assert!(address_ok("https://push.example.com:8443/wake/abc"));
    }
}
