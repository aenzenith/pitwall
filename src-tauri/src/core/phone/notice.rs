//! The news line: what the phone's lock screen may name of a wake, and nothing else (the user's
//! word, 19 Dec 2026: names show only once both ends turned them on). The phone keeps a second
//! Noise key for it, behind no biometric prompt, whose public half it gave with `news.set`; Settings
//! › Telefon turns names on for that phone. A connection with that key (`MODE_NEWS`, a handshake
//! under the news line's own prologue) may ask `ping` and `notice.recent` alone, a few times in a
//! short while; it watches nothing and is listed nowhere. Every request is answered only while the
//! door is open to the phone's path, the key is still the phone's and names are still on for it.
//!
//! `notice.recent` hands the events of the last hour the phone asked to be woken for: of each, the
//! project's name as the phone channel would send it (`relay::sent_name`), the event as the channel
//! names it and when. Never a path, a command, a tool, a card's title, a session's name or anything
//! an agent or the user wrote. They are held in memory alone, the last 20, and only while some phone
//! may ask for them.

use std::collections::{HashMap, VecDeque};
use std::io::BufReader;
use std::net::{IpAddr, Shutdown, TcpStream};
use std::sync::atomic::Ordering;
use std::sync::{Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

use pitwall_link::noise::Hand;
use pitwall_link::rights::NEWS_VERBS;
use serde_json::{json, Value};

use super::conn::Until;
use super::{now_ms, store::Device};
use crate::core::Core;

/// Events held, at most.
const HELD: usize = 20;
/// An event is held this long.
const HOLD_MS: u64 = 60 * 60 * 1000;
/// A phone's news connections in a minute, at most.
const PER_MINUTE: usize = 10;
/// Requests a news connection may make.
const REQUESTS: usize = 4;
/// How long a news connection lasts, at most.
const LINE: Duration = Duration::from_secs(15);

#[derive(Clone, Debug, PartialEq)]
struct Notice {
    /// The project's name as the channel sends it; none for none (the fuel, a lap's own folder).
    project: Option<String>,
    /// The event as the channel names it (`claude-permission`, `codex-asking`, `ci-failed`).
    event: String,
    /// Its box (`relay::BOXES`), which the phone's `push.set` ticked or didn't.
    word: &'static str,
    at: u64,
}

pub(super) struct Notices {
    held: Mutex<VecDeque<Notice>>,
    /// Each phone's news connections in the last minute.
    rate: Mutex<HashMap<String, VecDeque<Instant>>>,
}

impl Notices {
    pub fn new() -> Notices {
        Notices { held: Mutex::new(VecDeque::new()), rate: Mutex::new(HashMap::new()) }
    }

    fn held(&self) -> MutexGuard<'_, VecDeque<Notice>> {
        self.held.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// An event a phone may be woken for, as the lock screen may name it.
    pub fn note(&self, project: Option<String>, event: String, word: &'static str) {
        let at = now_ms();
        let mut held = self.held();
        held.retain(|notice| at.saturating_sub(notice.at) < HOLD_MS);
        held.push_back(Notice { project, event, word, at });
        while held.len() > HELD {
            held.pop_front();
        }
    }

    /// The events after `since` of the boxes `words` ticks, oldest first.
    pub(super) fn recent(&self, words: &[String], since: u64, now: u64) -> Vec<Value> {
        let mut held = self.held();
        held.retain(|notice| now.saturating_sub(notice.at) < HOLD_MS);
        held.iter()
            .filter(|notice| notice.at > since && words.iter().any(|word| word == notice.word))
            .map(|notice| json!({ "project": notice.project, "event": notice.event, "at": notice.at }))
            .collect()
    }

    /// Forgets every event: no phone may ask for them any more.
    pub fn forget(&self) {
        self.held().clear();
    }

    /// Whether phone `device` may open one more news connection now.
    fn allow(&self, device: &str) -> bool {
        let mut rate = self.rate.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        rate.retain(|_, times| {
            times.retain(|at| at.elapsed() < Duration::from_secs(60));
            !times.is_empty()
        });
        let times = rate.entry(device.to_string()).or_default();
        if times.len() >= PER_MINUTE {
            return false;
        }
        times.push_back(Instant::now());
        true
    }
}

/// A news connection, from its handshake to its end. A key that isn't a phone's news key, or one
/// whose names are off, is given no answer at all.
pub(super) fn serve(core: Weak<Core>, mut input: BufReader<TcpStream>, mut output: TcpStream, peer: IpAddr, generation: u64) {
    let Some(strong) = core.upgrade() else {
        return;
    };
    let key = strong.door.shared.store().key().clone();
    drop(strong);
    let Ok(mut hand) = Hand::news_responder(&key) else {
        return;
    };
    // The whole line, its handshake too, ends at `until`, however slowly its bytes come.
    let until = Instant::now() + LINE;
    if hand.read(&mut Until { input: &mut input, until }).is_err() {
        return;
    }
    let Some(remote) = hand.remote() else {
        return;
    };
    // The phone whose news key it is, while the door lets it in and names are on for it.
    let open = || -> Option<Device> {
        let core = core.upgrade()?;
        let shared = &core.door.shared;
        let (on, lan, tailscale) = {
            let settings = &core.lock().settings.phone_door;
            (settings.on, settings.lan, settings.tailscale)
        };
        if !on || !super::let_in(peer, lan, tailscale) || shared.generation.load(Ordering::SeqCst) != generation {
            return None;
        }
        let device = shared.store().by_news(&remote).filter(|device| device.names).cloned();
        device
    };
    let Some(device) = open() else {
        return;
    };
    if !core.upgrade().is_some_and(|core| core.door.shared.notices.allow(&device.id)) {
        return;
    }
    if hand.write(&mut output, b"{}").is_err() {
        return;
    }
    let Ok((mut sender, mut receiver, _)) = hand.finish() else {
        return;
    };
    let mut last_id = 0;
    for _ in 0..REQUESTS {
        let Ok(bytes) = receiver.recv(&mut Until { input: &mut input, until }) else {
            break;
        };
        if Instant::now() > until {
            break;
        }
        let Some(request) = serde_json::from_slice::<Value>(&bytes).ok() else {
            break;
        };
        let Some(id) = request.get("id").and_then(Value::as_u64).filter(|id| *id > last_id) else {
            break;
        };
        last_id = id;
        let verb = request.get("verb").and_then(Value::as_str).unwrap_or("");
        // Looked at again for each: names turned off, the key forgotten or given to another
        // phone, the phone removed or the door closed meanwhile ends it.
        let Some(device) = open().filter(|now| now.id == device.id) else {
            break;
        };
        let reply = if !NEWS_VERBS.contains(&verb) {
            json!({ "id": id, "ok": false, "err": "level", "msg": "" })
        } else if verb == "notice.recent" {
            let since = request.get("args").and_then(|args| args.get("since")).and_then(Value::as_u64).unwrap_or(0);
            let now = now_ms();
            let notices = core.upgrade().map(|core| core.door.shared.notices.recent(&device.push_events, since, now)).unwrap_or_default();
            json!({ "id": id, "ok": true, "data": { "notices": notices, "now": now } })
        } else {
            json!({ "id": id, "ok": true, "data": {} })
        };
        let refused = reply.get("ok") == Some(&Value::Bool(false));
        if sender.send(&mut output, &serde_json::to_vec(&reply).unwrap_or_default()).is_err() || refused {
            break;
        }
    }
    let _ = output.shutdown(Shutdown::Both);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn holds_twenty_of_the_hour_and_hands_the_ticked_after_since() {
        let notices = Notices::new();
        for at in 0..25 {
            notices.note(Some(format!("p{at}")), "claude-asking".into(), "asked");
        }
        notices.note(None, "fuel-high".into(), "fuel");
        let all = notices.recent(&["asked".into(), "fuel".into()], 0, now_ms());
        assert_eq!(all.len(), HELD);
        assert_eq!(all.last().unwrap()["event"], "fuel-high");
        assert_eq!(all.last().unwrap()["project"], Value::Null);
        // A box the phone didn't tick is never handed.
        assert!(notices.recent(&["crashed".into()], 0, now_ms()).is_empty());
        // Past the hour, nothing is held.
        assert!(notices.recent(&["asked".into(), "fuel".into()], 0, now_ms() + HOLD_MS).is_empty());
    }

    #[test]
    fn ten_a_minute() {
        let notices = Notices::new();
        for _ in 0..PER_MINUTE {
            assert!(notices.allow("d1"));
        }
        assert!(!notices.allow("d1"));
        assert!(notices.allow("d2"));
    }
}
