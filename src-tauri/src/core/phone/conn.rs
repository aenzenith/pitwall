//! One phone's connection: its handshake (a pairing, or a paired phone coming back), then the
//! encrypted stream of requests, replies and events (`docs/PROTOCOL.md` of the phone app). The
//! reader runs on the connection's own thread, the writer on another, fed by a queue; what a tab
//! sends a phone that doesn't keep up is dropped past 1 MiB, and the phone is told to read the tab
//! again. Nothing that passes is written down or logged.

use std::collections::{HashMap, HashSet, VecDeque};
use std::io::BufReader;
use std::net::{IpAddr, Shutdown, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::thread;
use std::time::{Duration, Instant};

use pitwall_link::noise::{self, Hand, MODE_DAILY, MODE_NEWS, MODE_PAIR};
use pitwall_link::rights::{self, Need};
use pitwall_link::view::PhoneView;
use pitwall_link::wire::Sender;
use serde_json::{json, Value};

use super::{mac_name, now_ms, Pairing, Stage};
use crate::core::send::KeysFor;
use crate::core::Core;

/// What may wait for a phone of one tab's output before it is dropped.
const TAB_QUEUE_MAX: usize = 1 << 20;
/// Chat frames held for a chat while its opening reply goes, at most.
const CHAT_PENDING_MAX: usize = 4096;
/// All that may wait for one phone.
const QUEUE_MAX: usize = 8 << 20;
const PING_EVERY: Duration = Duration::from_secs(20);
/// A phone heard from for this long is gone.
const SILENCE: Duration = Duration::from_secs(60);
const HANDSHAKE: Duration = Duration::from_secs(10);

/// Reads that end at `until`, however slowly the bytes come: each waits on the socket only for
/// what is left of the time, so a byte now and then keeps no connection's place past it (Codex's
/// final review, M3). What the buffer holds already is read at once.
pub(super) struct Until<'a> {
    pub input: &'a mut BufReader<TcpStream>,
    pub until: Instant,
}

impl std::io::Read for Until<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if !self.input.buffer().is_empty() {
            return self.input.read(buf);
        }
        let left = self.until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
        self.input.get_ref().set_read_timeout(Some(left))?;
        self.input.read(buf)
    }
}
/// How long the Mac waits for the user's answer to a pairing's six digits.
const CONFIRM_WAIT: Duration = Duration::from_secs(120);

enum Item {
    Msg(Vec<u8>),
    Tab { tab: u64, bytes: Vec<u8> },
}

#[derive(Default)]
struct Queue {
    items: VecDeque<Item>,
    tab_bytes: HashMap<u64, usize>,
    /// Everything waiting, in bytes: a phone that reads no more is let go past `QUEUE_MAX`.
    bytes: usize,
}

/// A tab or a chat a phone watches: what comes before its first reply was read is held, then
/// whatever came after the reply's `seq` goes.
struct Watch<T> {
    floor: Option<u64>,
    ready: Option<u64>,
    pending: Vec<(u64, T)>,
    size: Option<(u16, u16)>,
    /// An agent's tab a phone that may see no shell watches (`Guard`).
    guard: Option<Guard>,
    /// The `seq` of what was held as shown already (`hold_shown`): a chunk of before it is in there.
    shown: Option<u64>,
}

/// How a phone that may see no shell follows an agent's tab (`Core::phone_agent_guard`): its shell
/// and its agent's process group, found holding the terminal's foreground. Once anything else
/// holds it (the shell again, a command the shell runs) the agent ended, and its output stops at
/// once, not at the view's next look (Codex's final review, H4). A tab whose agent isn't up yet
/// (a session resting, one just opened) has no group until the view's look finds it (`pin_guard`),
/// and waits for it until `until` at most; none for a rest, whose keys wake its agent and never
/// reach the shell. What such a tab says meanwhile is held, and goes only once its agent is found:
/// one that never came up leaves the tab to its shell. Windows has no foreground group: there `group` is the process the shell started
/// for the agent and waits for (`super::started_agent`), and the agent holds the terminal while
/// that very process, which began at `began`, runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Guard {
    pub(super) shell: u32,
    pub(super) group: Option<u32>,
    /// When `group`'s process began (ms), on Windows, which hands pids out again quickly.
    pub(super) began: Option<u64>,
    pub(super) until: Option<Instant>,
}

impl Guard {
    /// The agent found no longer holds its terminal: what comes now is its shell's.
    pub(super) fn lost(&self) -> bool {
        self.group.is_some_and(|group| !agent_holds(self.shell, group, self.began))
    }

    /// Its agent isn't found yet.
    pub(super) fn waits(&self) -> bool {
        self.group.is_none()
    }
}

impl<T> Watch<T> {
    fn new() -> Self {
        Watch { floor: None, ready: None, pending: Vec::new(), size: None, guard: None, shown: None }
    }
}

/// Whether the agent of a guarded tab still holds its terminal (`Watch::guard`): the foreground
/// is still its process group; on Windows, the process its shell waits for still runs. The shell
/// says nothing before that process ended, so output looked at after it was read is never the
/// shell's. Can't be told: not.
fn agent_holds(shell: u32, group: u32, began: Option<u64>) -> bool {
    #[cfg(unix)]
    {
        let _ = began;
        crate::process::terminal_group(shell) == Some(group)
    }
    #[cfg(not(unix))]
    {
        let _ = shell;
        began.is_some_and(|began| crate::process::runs_since(group, began))
    }
}

/// The grant, when it is tab `id`'s: taken under the lock its watch ends under, so a grant
/// another tab got meanwhile never goes with it (Codex's fifth review).
fn take_grant_of(state: &mut State, id: u64) -> Option<Grant> {
    if state.grant.as_ref().is_some_and(|grant| grant.tab == id) {
        state.grant.take()
    } else {
        None
    }
}

/// The write grant (`tab.write`): one tab, this connection.
pub(super) struct Grant {
    pub tab: u64,
    opened: Instant,
    last: Instant,
    /// When the tab was last judged able to take keys, and what came of it.
    judged: Option<(Instant, Option<KeysFor>)>,
}

fn grant_ran_out(grant: &Grant, idle: Option<u32>, max: Option<u32>) -> Option<&'static str> {
    let minutes = |minutes: u32| Duration::from_secs(u64::from(minutes) * 60);
    if max.is_some_and(|max| grant.opened.elapsed() >= minutes(max)) {
        return Some("max");
    }
    if idle.is_some_and(|idle| grant.last.elapsed() >= minutes(idle)) {
        return Some("idle");
    }
    None
}

#[derive(Default)]
struct Rate {
    second: Option<Instant>,
    frames: u32,
    bytes: usize,
    opens: VecDeque<Instant>,
}

#[derive(Default)]
struct State {
    last_id: u64,
    view: bool,
    last_view: Option<String>,
    view_seq: u64,
    tabs: HashMap<u64, Watch<String>>,
    chats: HashMap<u64, Watch<Vec<Value>>>,
    outputs: HashSet<(String, Option<String>)>,
    grant: Option<Grant>,
    rate: Rate,
    /// The sessions' handles this connection was given, to their agent and id.
    handles: HashMap<String, (crate::agent::Agent, String)>,
    /// Counts the sessions' changes (`forget_judged`): a judgment begun before one is not kept.
    judge_epoch: u64,
    /// The voice take under way, in memory only (`voice.rs`).
    voice: Option<super::voice::Slot>,
    /// The canvases' pages this phone has open, in memory only (`canvas.rs`).
    pages: super::canvas::Pages,
}

pub(super) struct Conn {
    pub peer: IpAddr,
    pub device: String,
    pub name: String,
    /// The handshake's hash: what each act's signature is bound to.
    pub hash: [u8; 32],
    /// The phone's act key (SubjectPublicKeyInfo DER).
    pub act: Vec<u8>,
    /// The phone's own salt for the sessions' handles (`handle_salt`).
    salt: [u8; 32],
    queue: Mutex<Queue>,
    wake: Condvar,
    closed: AtomicBool,
    stream: TcpStream,
    state: Mutex<State>,
}

fn event(name: &str, data: Value) -> Vec<u8> {
    serde_json::to_vec(&json!({ "ev": name, "data": data })).unwrap_or_default()
}

impl Conn {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn queue(&self) -> MutexGuard<'_, Queue> {
        self.queue.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn push(&self, item: Item) {
        if self.is_closed() {
            return;
        }
        let mut queue = self.queue();
        if let Item::Tab { tab, bytes } = &item {
            let held = queue.tab_bytes.entry(*tab).or_default();
            *held += bytes.len();
            if *held > TAB_QUEUE_MAX {
                // The phone fell behind on this tab or chat: what waited of it is dropped (and no
                // longer counted), and it is told to take the whole of it again.
                let tab = *tab;
                let mut dropped = 0;
                queue.items.retain(|item| match item {
                    Item::Tab { tab: of, bytes } if *of == tab => {
                        dropped += bytes.len();
                        false
                    }
                    _ => true,
                });
                queue.bytes = queue.bytes.saturating_sub(dropped);
                queue.tab_bytes.remove(&tab);
                queue.items.push_back(Item::Msg(event("tab-reset", json!({ "tab": tab }))));
                drop(queue);
                let mut state = self.state();
                state.tabs.remove(&tab);
                state.chats.remove(&tab);
                let grant = take_grant_of(&mut state, tab);
                drop(state);
                self.grant_gone(grant);
                self.wake.notify_all();
                return;
            }
        }
        queue.bytes += match &item {
            Item::Msg(bytes) | Item::Tab { bytes, .. } => bytes.len(),
        };
        if queue.bytes > QUEUE_MAX {
            drop(queue);
            self.close();
            return;
        }
        queue.items.push_back(item);
        drop(queue);
        self.wake.notify_all();
    }

    pub fn send_event(&self, name: &str, data: Value) {
        self.push(Item::Msg(event(name, data)));
    }

    pub(super) fn reply(&self, id: u64, result: Result<Value, (&'static str, String)>) {
        let message = match result {
            Ok(data) => json!({ "id": id, "ok": true, "data": data }),
            Err((code, text)) => json!({ "id": id, "ok": false, "err": code, "msg": text }),
        };
        self.push(Item::Msg(serde_json::to_vec(&message).unwrap_or_default()));
    }

    /// Output of tab `id`, for a phone that watches it. Whether its watch ended here (its agent
    /// ended under a guard), so the Mac's marks follow.
    pub fn tab_output(&self, id: u64, seq: u64, data: &str) -> bool {
        let mut state = self.state();
        let Some(watch) = state.tabs.get_mut(&id) else {
            return false;
        };
        if watch.guard.is_some_and(|guard| guard.lost()) {
            // Its agent ended: what its shell says now is not this phone's to see.
            drop(state);
            self.tab_exit(id);
            return true;
        }
        if watch.shown.is_some_and(|shown| seq <= shown) {
            return false;
        }
        match watch.floor.filter(|_| !watch.guard.is_some_and(|guard| guard.waits())) {
            None => {
                watch.pending.push((seq, data.to_string()));
                if watch.pending.iter().map(|(_, data)| data.len()).sum::<usize>() > TAB_QUEUE_MAX {
                    state.tabs.remove(&id);
                    // Its watch ends, and its grant with it, under the same lock: writing waits for
                    // the phone to come back to the tab.
                    let grant = take_grant_of(&mut state, id);
                    drop(state);
                    self.grant_gone(grant);
                    self.send_event("tab-reset", json!({ "tab": id }));
                }
            }
            Some(floor) if seq > floor => {
                let bytes = event("tab", json!({ "tab": id, "seq": seq, "data": data }));
                drop(state);
                self.push(Item::Tab { tab: id, bytes });
            }
            Some(_) => {}
        }
        false
    }

    pub fn tab_exit(&self, id: u64) {
        let (watched, grant) = {
            let mut state = self.state();
            let watched = state.tabs.remove(&id).is_some();
            (watched, take_grant_of(&mut state, id))
        };
        // What of it still waits to go is dropped: the watch is over.
        self.drop_queued(id);
        self.grant_gone(grant);
        if watched {
            self.send_event("tab-exit", json!({ "tab": id }));
        }
    }

    pub fn chat_frames(&self, id: u64, seq: u64, frames: &[Value]) {
        let mut state = self.state();
        let Some(watch) = state.chats.get_mut(&id) else {
            return;
        };
        let light: Vec<Value>;
        let frames = if frames.iter().any(|frame| has_pictures(frame) || has_output(frame)) {
            light = frames.iter().cloned().map(|frame| without_output(without_pictures(frame))).collect();
            &light[..]
        } else {
            frames
        };
        match watch.floor {
            None => {
                watch.pending.push((seq, frames.to_vec()));
                // Held while its opening reply goes: as a tab's, never without end.
                if watch.pending.iter().map(|(_, frames)| frames.len()).sum::<usize>() > CHAT_PENDING_MAX {
                    state.chats.remove(&id);
                    // Its grant ends with its watch, under the same lock, as a tab's does.
                    let grant = take_grant_of(&mut state, id);
                    drop(state);
                    self.grant_gone(grant);
                    self.send_event("tab-reset", json!({ "tab": id }));
                }
            }
            Some(floor) if seq > floor => {
                // Only the frames past what the phone holds: a batch's `seq` is its last frame's.
                let first = seq + 1 - frames.len() as u64;
                let skip = floor.saturating_add(1).saturating_sub(first) as usize;
                let fresh: Vec<Value> = frames.iter().skip(skip).cloned().collect();
                let bytes = event("chat", json!({ "tab": id, "seq": seq, "frames": fresh }));
                drop(state);
                self.push(Item::Tab { tab: id, bytes });
            }
            Some(_) => {}
        }
    }

    pub fn chat_exit(&self, id: u64) {
        let watched = self.state().chats.remove(&id).is_some();
        if watched {
            self.send_event("chat-exit", json!({ "tab": id }));
        }
    }

    pub fn output(&self, path: &str, job: Option<&str>, lines: &[String], launch: &[String]) {
        let wanted = self.state().outputs.contains(&(path.to_string(), job.map(str::to_string)));
        if wanted {
            let shown = super::verbs::phone_lines(lines, launch);
            if !shown.is_empty() {
                self.send_event("output", json!({ "project": super::project_key(path), "job": job, "lines": shown }));
            }
        }
    }

    /// The grant ran out: its idle minutes with no key, or its minutes in all.
    pub fn grant_over(&self, idle: Option<u32>, max: Option<u32>) -> Option<&'static str> {
        let state = self.state();
        grant_ran_out(state.grant.as_ref()?, idle, max)
    }

    pub fn end_grant(&self, why: &str) {
        let ended = self.state().grant.take();
        if let Some(grant) = ended {
            self.send_event("grant-end", json!({ "tab": grant.tab, "why": why }));
        }
    }

    /// A grant `take_grant_of` took as its watch ended: the phone hears it is gone.
    fn grant_gone(&self, grant: Option<Grant>) {
        if let Some(grant) = grant {
            self.send_event("grant-end", json!({ "tab": grant.tab, "why": "gone" }));
        }
    }

    pub fn grant_tab(&self) -> Option<u64> {
        self.state().grant.as_ref().map(|grant| grant.tab)
    }

    /// Opens the grant on `tab`, only while this phone watches it: the watch is looked at under
    /// the same lock the grant goes in, so a watch that ended meanwhile (an overflow) leaves none.
    pub(super) fn open_grant(&self, tab: u64) -> bool {
        let now = Instant::now();
        let old = {
            let mut state = self.state();
            if !state.tabs.contains_key(&tab) && !state.chats.contains_key(&tab) {
                return false;
            }
            state.grant.replace(Grant { tab, opened: now, last: now, judged: None })
        };
        if let Some(old) = old.filter(|old| old.tab != tab) {
            self.send_event("grant-end", json!({ "tab": old.tab, "why": "off" }));
        }
        true
    }

    /// The grant on `tab`, while it lasts: one that ran out ends here, whatever the view's loop
    /// has seen of it yet.
    pub(super) fn live_grant(&self, tab: u64, idle: Option<u32>, max: Option<u32>) -> Result<Instant, &'static str> {
        let over = {
            let state = self.state();
            let grant = state.grant.as_ref().filter(|grant| grant.tab == tab).ok_or("grant")?;
            match grant_ran_out(grant, idle, max) {
                None => return Ok(grant.opened),
                Some(why) => why,
            }
        };
        self.end_grant(over);
        Err("grant")
    }

    /// A chat's message under the grant: the grant must hold, and the message counts as a key.
    pub(super) fn grant_holds(&self, tab: u64, idle: Option<u32>, max: Option<u32>) -> Result<(), &'static str> {
        let opened = self.live_grant(tab, idle, max)?;
        let mut state = self.state();
        let grant = state.grant.as_mut().filter(|grant| grant.tab == tab && grant.opened == opened).ok_or("grant")?;
        grant.last = Instant::now();
        Ok(())
    }

    /// Whether the grant's tab may take keys now (`judge`). A refusal is kept a quarter second; a
    /// yes as long, but any change of the sessions' state forgets it (`forget_judged`), so a
    /// dialog that opened is never typed into on an older yes. Only a key let through counts
    /// against the grant's idle minutes.
    pub(super) fn keys_ok(&self, tab: u64, idle: Option<u32>, max: Option<u32>, judge: impl Fn() -> Option<KeysFor>) -> Result<KeysFor, &'static str> {
        let opened = self.live_grant(tab, idle, max)?;
        // A change of the sessions while it is judged (a dialog opening) makes that judgment
        // stale: it is judged again, twice at most, and a yes from before the change never lets
        // keys through nor stays for the next ones.
        let mut tries = 0;
        let keys = loop {
            let (cached, epoch) = {
                let state = self.state();
                let grant = state.grant.as_ref().filter(|grant| grant.tab == tab && grant.opened == opened).ok_or("grant")?;
                (grant.judged.clone().filter(|(at, _)| at.elapsed() < Duration::from_millis(250)).map(|(_, keys)| keys), state.judge_epoch)
            };
            let fresh_look = cached.is_none();
            let keys = match cached {
                Some(keys) => keys,
                None => judge(),
            };
            // The grant may have ended while it was judged: the keys go nowhere then.
            let mut state = self.state();
            let fresh = state.judge_epoch == epoch;
            let grant = state.grant.as_mut().filter(|grant| grant.tab == tab && grant.opened == opened).ok_or("grant")?;
            if fresh {
                if fresh_look {
                    grant.judged = Some((Instant::now(), keys.clone()));
                }
                break keys;
            }
            grant.judged = None;
            tries += 1;
            if tries == 2 {
                return Err("refused");
            }
        };
        let mut state = self.state();
        let grant = state.grant.as_mut().filter(|grant| grant.tab == tab && grant.opened == opened).ok_or("grant")?;
        let keys = keys.ok_or("refused")?;
        grant.last = Instant::now();
        Ok(keys)
    }

    /// The sessions' state changed: no judgment of before stands.
    pub fn forget_judged(&self) {
        let mut state = self.state();
        state.judge_epoch += 1;
        if let Some(grant) = state.grant.as_mut() {
            grant.judged = None;
        }
    }

    /// Keys of `bytes` within the rates (64 frames and 16 KiB a second).
    pub(super) fn rate_keys(&self, bytes: usize) -> bool {
        let mut state = self.state();
        let rate = &mut state.rate;
        if rate.second.is_none_or(|at| at.elapsed() >= Duration::from_secs(1)) {
            rate.second = Some(Instant::now());
            rate.frames = 0;
            rate.bytes = 0;
        }
        rate.frames += 1;
        rate.bytes += bytes;
        rate.frames <= 64 && rate.bytes <= 16 * 1024
    }

    /// A tab opened: four a minute at most.
    pub(super) fn rate_open(&self) -> bool {
        let mut state = self.state();
        let opens = &mut state.rate.opens;
        while opens.front().is_some_and(|at| at.elapsed() >= Duration::from_secs(60)) {
            opens.pop_front();
        }
        if opens.len() >= 4 {
            return false;
        }
        opens.push_back(Instant::now());
        true
    }

    /// The connection's voice take, under its state's lock.
    pub(super) fn voice_slot<R>(&self, f: impl FnOnce(&mut Option<super::voice::Slot>) -> R) -> R {
        f(&mut self.state().voice)
    }

    pub(super) fn pages<R>(&self, f: impl FnOnce(&mut super::canvas::Pages) -> R) -> R {
        f(&mut self.state().pages)
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    pub fn close(&self) {
        if !self.closed.swap(true, Ordering::SeqCst) {
            let _ = self.stream.shutdown(Shutdown::Both);
            self.wake.notify_all();
        }
    }

    pub fn wants_view(&self) -> bool {
        self.state().view
    }

    pub(super) fn subscribe_view(&self) {
        self.state().view = true;
    }

    /// The view, when it changed since the last one sent.
    pub fn send_view(&self, mut view: PhoneView) {
        let mut state = self.state();
        view.seq = 0;
        let text = serde_json::to_string(&view).unwrap_or_default();
        if state.last_view.as_deref() == Some(&text) {
            return;
        }
        state.last_view = Some(text);
        state.view_seq += 1;
        view.seq = state.view_seq;
        drop(state);
        self.send_event("view", serde_json::to_value(&view).unwrap_or_default());
    }

    /// The place of a view about to be built for a reply: taken before the core is read, so a view
    /// the loop sends meanwhile is the newer one by its `seq` too.
    pub(super) fn view_turn(&self) -> u64 {
        let mut state = self.state();
        state.view_seq += 1;
        state.view_seq
    }

    /// The view as a reply's data (`view.sub`) in its place `turn`, noted as sent. When the loop
    /// sent one meanwhile, nothing counts as sent: the next look sends the view again, for a phone
    /// that takes the reply over it.
    pub(super) fn view_reply(&self, mut view: PhoneView, turn: u64) -> Value {
        let mut state = self.state();
        view.seq = 0;
        state.last_view = if state.view_seq == turn { serde_json::to_string(&view).ok() } else { None };
        view.seq = turn;
        serde_json::to_value(&view).unwrap_or_default()
    }

    pub fn watched_tabs(&self) -> Vec<u64> {
        let state = self.state();
        state.tabs.keys().chain(state.chats.keys()).copied().collect()
    }

    pub(super) fn watches(&self, tab: u64) -> bool {
        let state = self.state();
        state.tabs.contains_key(&tab) || state.chats.contains_key(&tab)
    }

    /// Starts watching a tab: what comes meanwhile is held until `settle` once its reply went.
    /// `guard`, an agent's tab for a phone that may see no shell (`Guard`).
    pub(super) fn watch_tab(&self, tab: u64, guard: Option<Guard>) {
        let mut watch = Watch::new();
        watch.guard = guard;
        self.state().tabs.insert(tab, watch);
    }

    /// Whether a key may go into tab `tab` right now: this phone still watches it under its grant,
    /// and, where a guard stands, the agent found holds it at this very moment. `busy` while that
    /// agent isn't found yet, `refused` for anything else, a watch or a grant that ended meanwhile
    /// too.
    pub(super) fn agent_reads(&self, tab: u64) -> Result<(), &'static str> {
        // A line cut on the Mac (a path turned off, the phone let go) keeps nothing it was granted.
        if self.is_closed() {
            return Err("refused");
        }
        let state = self.state();
        let watch = state.tabs.get(&tab).filter(|_| state.grant.as_ref().is_some_and(|grant| grant.tab == tab)).ok_or("refused")?;
        match watch.guard {
            Some(guard) if guard.waits() => Err("busy"),
            Some(guard) if guard.lost() => Err("refused"),
            _ => Ok(()),
        }
    }

    /// What a tab whose agent isn't found yet showed before it was watched: held with what comes
    /// after it, and sent first once the agent is there (`pin_guard`). False when that agent was
    /// found meanwhile, so it may be shown at once; none when the watch ended.
    pub(super) fn hold_shown(&self, tab: u64, seq: u64, data: &str) -> Option<bool> {
        let mut state = self.state();
        let watch = state.tabs.get_mut(&tab)?;
        if !watch.guard?.waits() {
            return Some(false);
        }
        watch.shown = Some(seq);
        watch.pending.retain(|(at, _)| *at > seq);
        watch.pending.insert(0, (seq, data.to_string()));
        Some(true)
    }

    /// The watched tabs whose agent wasn't found yet (`Guard::group`), for the view's look.
    pub(super) fn waiting_guards(&self) -> Vec<u64> {
        self.state().tabs.iter().filter(|(_, watch)| watch.guard.is_some_and(|guard| guard.waits())).map(|(tab, _)| *tab).collect()
    }

    /// The agent found holding tab `tab`: what was held goes, and its output goes on only while
    /// that group holds it. A watch that ended or was found meanwhile is left as it is, and so is
    /// one whose agent just ended: the next look sees that.
    pub(super) fn pin_guard(&self, tab: u64, guard: Guard) {
        let mut state = self.state();
        let Some(watch) = state.tabs.get_mut(&tab).filter(|watch| watch.guard.is_some_and(|old| old.waits())) else {
            return;
        };
        // Looked at with what is held already in hand: none of it is what the shell said after.
        if guard.lost() {
            return;
        }
        watch.guard = Some(guard);
        // Its opening reply still goes: `settle` sends what is held after it.
        let Some(floor) = watch.floor else {
            return;
        };
        let held = watch.pending.drain(..).filter(|(seq, _)| *seq > floor).map(|(seq, data)| (tab, event("tab", json!({ "tab": tab, "seq": seq, "data": data })))).collect();
        self.push_held(&state, held);
    }

    /// What a watch held goes, queued before the state's lock does, so nothing newer gets ahead of
    /// it, and here rather than by `push`, which takes that lock when a phone falls behind. What is
    /// held is bounded as it comes; a phone that all of it is too much for is let go.
    fn push_held(&self, _state: &MutexGuard<'_, State>, held: Vec<(u64, Vec<u8>)>) {
        let mut queue = self.queue();
        for (tab, bytes) in held {
            queue.bytes += bytes.len();
            *queue.tab_bytes.entry(tab).or_default() += bytes.len();
            queue.items.push_back(Item::Tab { tab, bytes });
        }
        let over = queue.bytes > QUEUE_MAX;
        drop(queue);
        if over {
            self.close();
        }
        self.wake.notify_all();
    }

    /// Drops what of tab or chat `tab` waits in the queue.
    fn drop_queued(&self, tab: u64) {
        let mut queue = self.queue();
        let mut dropped = 0;
        queue.items.retain(|item| match item {
            Item::Tab { tab: of, bytes } if *of == tab => {
                dropped += bytes.len();
                false
            }
            _ => true,
        });
        queue.bytes = queue.bytes.saturating_sub(dropped);
        queue.tab_bytes.remove(&tab);
    }

    pub(super) fn tab_ready(&self, tab: u64, seq: u64, size: (u16, u16)) {
        if let Some(watch) = self.state().tabs.get_mut(&tab) {
            watch.ready = Some(seq);
            watch.size = Some(size);
        }
    }

    pub(super) fn unwatch_tab(&self, tab: u64) {
        let mut state = self.state();
        state.tabs.remove(&tab);
        state.chats.remove(&tab);
    }

    pub(super) fn watch_chat(&self, tab: u64) {
        self.state().chats.insert(tab, Watch::new());
    }

    pub(super) fn chat_ready(&self, tab: u64, seq: u64) {
        if let Some(watch) = self.state().chats.get_mut(&tab) {
            watch.ready = Some(seq);
        }
    }

    /// After a reply went: the watches it began take what came meanwhile past their `seq`.
    fn settle(&self) {
        let mut state = self.state();
        let mut out = Vec::new();
        for (tab, watch) in state.tabs.iter_mut() {
            if let (None, Some(ready)) = (watch.floor, watch.ready) {
                watch.floor = Some(ready);
                if watch.guard.is_some_and(|guard| guard.waits()) {
                    continue;
                }
                for (seq, data) in watch.pending.drain(..).filter(|(seq, _)| *seq > ready) {
                    out.push((*tab, event("tab", json!({ "tab": tab, "seq": seq, "data": data }))));
                }
            }
        }
        for (tab, watch) in state.chats.iter_mut() {
            if let (None, Some(ready)) = (watch.floor, watch.ready) {
                watch.floor = Some(ready);
                for (seq, frames) in watch.pending.drain(..).filter(|(seq, _)| *seq > ready) {
                    let first = seq + 1 - frames.len() as u64;
                    let skip = ready.saturating_add(1).saturating_sub(first) as usize;
                    let fresh: Vec<Value> = frames.into_iter().skip(skip).collect();
                    out.push((*tab, event("chat", json!({ "tab": tab, "seq": seq, "frames": fresh }))));
                }
            }
        }
        self.push_held(&state, out);
    }

    /// The sizes of the watched tabs, told when the Mac changed one.
    pub(super) fn check_sizes(&self, size_of: impl Fn(u64) -> Option<(u16, u16)>) {
        let changed: Vec<(u64, (u16, u16))> = {
            let mut state = self.state();
            let mut changed = Vec::new();
            for (tab, watch) in state.tabs.iter_mut().filter(|(_, watch)| watch.floor.is_some()) {
                if let Some(size) = size_of(*tab).filter(|size| Some(*size) != watch.size) {
                    watch.size = Some(size);
                    changed.push((*tab, size));
                }
            }
            changed
        };
        for (tab, (cols, rows)) in changed {
            self.send_event("tab-size", json!({ "tab": tab, "cols": cols, "rows": rows }));
        }
    }

    /// Whether it is as asked: a seventeenth output is not taken, and the phone hears so.
    pub(super) fn subscribe_output(&self, path: String, job: Option<String>, on: bool) -> bool {
        let mut state = self.state();
        let output = (path, job);
        if !on {
            state.outputs.remove(&output);
            return true;
        }
        if state.outputs.len() >= 16 && !state.outputs.contains(&output) {
            return false;
        }
        state.outputs.insert(output);
        true
    }

    /// The handle a session goes by for this phone, the same on its next connection.
    pub(super) fn handle_of(&self, agent: crate::agent::Agent, session: &str) -> String {
        use sha2::{Digest, Sha256};
        let mut hasher = Sha256::new();
        hasher.update(self.salt);
        hasher.update(agent.id());
        hasher.update(b"\0");
        hasher.update(session.as_bytes());
        let handle = pitwall_link::hex(&hasher.finalize()[..6]);
        let mut state = self.state();
        if state.handles.len() > 4096 {
            state.handles.clear();
        }
        state.handles.insert(handle.clone(), (agent, session.to_string()));
        handle
    }

    pub(super) fn session_of(&self, handle: &str) -> Option<(crate::agent::Agent, String)> {
        self.state().handles.get(handle).cloned()
    }
}

/// The salt of phone `device`'s session handles: its own, told to no one, and the same each time it
/// comes back, so a page it left open still names its session.
fn handle_salt(private: &[u8; 32], device: &str) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(b"pitwall-phone-handles\0");
    hasher.update(private);
    hasher.update(device.as_bytes());
    hasher.finalize().into()
}

/// The writer: the queue in order, a ping when nothing went for a while.
fn write_loop(conn: Arc<Conn>, mut sender: Sender, mut out: TcpStream) {
    let mut last = Instant::now();
    loop {
        let items: Vec<Item> = {
            let mut queue = conn.queue();
            while queue.items.is_empty() && !conn.is_closed() {
                let wait = PING_EVERY.saturating_sub(last.elapsed());
                if wait.is_zero() {
                    break;
                }
                queue = conn.wake.wait_timeout(queue, wait).unwrap_or_else(|poisoned| poisoned.into_inner()).0;
            }
            queue.tab_bytes.clear();
            queue.bytes = 0;
            queue.items.drain(..).collect()
        };
        if conn.is_closed() {
            return;
        }
        let items = if items.is_empty() { vec![Item::Msg(event("ping", Value::Null))] } else { items };
        for item in items {
            let bytes = match item {
                Item::Msg(bytes) | Item::Tab { bytes, .. } => bytes,
            };
            if sender.send(&mut out, &bytes).is_err() {
                conn.close();
                return;
            }
        }
        last = Instant::now();
    }
}

/// A connection, from its first byte to its end.
pub(super) fn serve(core: Weak<Core>, stream: TcpStream, peer: IpAddr, generation: u64) {
    // macOS hands an accepted socket the listener's non-blocking mode.
    if stream.set_nonblocking(false).is_err() {
        return;
    }
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(HANDSHAKE));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(20)));
    #[cfg(windows)]
    keep_to_ourselves(&stream);
    let (Ok(reader), Ok(writer), Ok(line)) = (stream.try_clone(), stream.try_clone(), stream.try_clone()) else {
        return;
    };
    let mut input = BufReader::new(reader);
    let mode = noise::read_mode(&mut Until { input: &mut input, until: Instant::now() + HANDSHAKE });
    match mode {
        Ok(MODE_PAIR) => pair(core, input, writer, peer, generation),
        Ok(MODE_DAILY) => daily(core, input, writer, stream, peer, generation),
        Ok(MODE_NEWS) => super::notice::serve(core, input, writer, peer, generation),
        _ => {}
    }
    // However it ended, a handshake that never came whole too: said to the other end, not left to
    // the last handle's close.
    let _ = line.shutdown(Shutdown::Both);
}

/// Windows hands an accepted socket on to every process started meanwhile (a dev server, a tab's
/// shell), and std leaves it so: the phone's line would stay open for as long as that one runs.
#[cfg(windows)]
fn keep_to_ourselves(stream: &TcpStream) {
    use std::os::windows::io::AsRawSocket;
    use windows_sys::Win32::Foundation::{SetHandleInformation, HANDLE_FLAG_INHERIT};
    // SAFETY: the socket is open for as long as the stream is borrowed.
    unsafe { SetHandleInformation(stream.as_raw_socket() as _, HANDLE_FLAG_INHERIT, 0) };
}

/// A phone pairing: it shows the QR's secret, the user compares six digits and says yes.
fn pair(core: Weak<Core>, mut input: BufReader<TcpStream>, mut output: TcpStream, peer: IpAddr, generation: u64) {
    let Some(core) = core.upgrade() else {
        return;
    };
    let shared = Arc::clone(&core.door.shared);
    let (psk, pair_id, key, level, terminal) = {
        let pairing = shared.pairing();
        let Some(found) = pairing.as_ref().filter(|found| found.stage == Stage::Waiting && !found.claimed && now_ms() <= found.until) else {
            return;
        };
        (found.psk, found.id.clone(), shared.store().key().clone(), found.level, found.terminal)
    };
    let Ok(mut hand) = Hand::responder(Some(&psk), &key) else {
        return;
    };
    let Ok(payload) = hand.read(&mut Until { input: &mut input, until: Instant::now() + HANDSHAKE }) else {
        return;
    };
    let Ok(hello) = serde_json::from_slice::<Value>(&payload) else {
        return;
    };
    let name = hello.get("name").and_then(Value::as_str).unwrap_or("").to_string();
    let act = hello.get("act").and_then(Value::as_str).and_then(pitwall_link::unb64);
    let locked = hello.get("lock").and_then(Value::as_bool) == Some(true);
    let ours = hello.get("kind").and_then(Value::as_str) == Some("pair") && hello.get("pair").and_then(Value::as_str) == Some(pair_id.as_str());
    let Some(act) = act.filter(|act| ours && locked && pitwall_link::act::key_ok(act)) else {
        return;
    };
    // One phone at a time for a QR.
    {
        let mut pairing = shared.pairing();
        match pairing.as_mut() {
            Some(found) if found.id == pair_id && found.stage == Stage::Waiting && !found.claimed => found.claimed = true,
            _ => return,
        }
    }
    let unclaim = || {
        if let Some(found) = shared.pairing().as_mut().filter(|found| found.id == pair_id) {
            found.claimed = false;
        }
    };
    let remote = hand.remote();
    let mac = json!({ "mac": mac_name() });
    if hand.write(&mut output, &serde_json::to_vec(&mac).unwrap_or_default()).is_err() {
        unclaim();
        return;
    }
    let Ok((mut sender, mut receiver, hash)) = hand.finish() else {
        unclaim();
        return;
    };
    // Only a phone that had the secret can write this.
    let ready = receiver.recv(&mut Until { input: &mut input, until: Instant::now() + Duration::from_secs(30) }).ok().and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
    let (Some(remote), true) = (remote, ready.as_ref().and_then(|ready| ready.get("t")).and_then(Value::as_str) == Some("pair-ready")) else {
        unclaim();
        return;
    };
    let sas = noise::sas(&hash);
    {
        let mut pairing = shared.pairing();
        match pairing.as_mut() {
            // The QR's two minutes hold to here: a phone that came late is not asked about.
            Some(found) if found.id == pair_id && now_ms() <= found.until => found.stage = Stage::Confirm { sas: sas.clone(), name: name.clone(), answer: None },
            Some(found) if found.id == pair_id => {
                found.stage = Stage::Done { paired: false, why: Some("expired") };
                drop(pairing);
                core.notify();
                return;
            }
            _ => return,
        }
    }
    core.notify();
    // The user's yes or no, two minutes at most.
    let asked = Instant::now();
    let yes = {
        let mut pairing = shared.pairing();
        loop {
            match pairing.as_ref() {
                Some(Pairing { id, stage: Stage::Confirm { answer: Some(answer), .. }, .. }) if *id == pair_id => break *answer,
                Some(Pairing { id, stage: Stage::Confirm { .. }, .. }) if *id == pair_id => {}
                _ => break false,
            }
            if asked.elapsed() >= CONFIRM_WAIT {
                break false;
            }
            pairing = shared.answered.wait_timeout(pairing, Duration::from_secs(1)).unwrap_or_else(|poisoned| poisoned.into_inner()).0;
        }
    };
    // A door turned off while the user was asked pairs no phone.
    // Paired only through the door as it stands: on, this path let in, the same listener. The look
    // and the write are made under the listener's lock, which the door takes to close
    // (`phone_door_follow`): it closes before the look or after the phone is written, never
    // between, so nothing has to be taken back out (Codex's final review, M1).
    let added = if yes {
        let _door = shared.listening.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let (on, lan, tailscale) = {
            let settings = &core.lock().settings.phone_door;
            (settings.on, settings.lan, settings.tailscale)
        };
        let open = on && super::let_in(peer, lan, tailscale) && shared.generation.load(Ordering::SeqCst) == generation;
        if open {
            shared.store().add(&name, &remote, &act, level, terminal).ok()
        } else {
            None
        }
    } else {
        None
    };
    // The same phone paired again takes its old place, its news key and names with it.
    if added.is_some() {
        core.phone_notices_kept();
    }
    let message = match &added {
        Some(device) => json!({ "ev": "paired", "device": device.id, "level": device.level, "terminal": device.terminal }),
        None => json!({ "ev": "refused" }),
    };
    let _ = sender.send(&mut output, &serde_json::to_vec(&message).unwrap_or_default());
    {
        let mut pairing = shared.pairing();
        if let Some(found) = pairing.as_mut().filter(|found| found.id == pair_id) {
            let timed_out = !yes && asked.elapsed() >= CONFIRM_WAIT;
            found.stage = Stage::Done { paired: added.is_some(), why: if added.is_some() { None } else if timed_out { Some("expired") } else if yes { Some("full") } else { Some("refused") } };
        }
    }
    core.notify();
    thread::sleep(Duration::from_millis(300));
    let _ = output.shutdown(Shutdown::Both);
}

/// A paired phone coming back: a key the door knows, or nothing written back at all.
fn daily(core: Weak<Core>, mut input: BufReader<TcpStream>, mut output: TcpStream, stream: TcpStream, peer: IpAddr, generation: u64) {
    let Some(strong) = core.upgrade() else {
        return;
    };
    let shared = Arc::clone(&strong.door.shared);
    let key = shared.store().key().clone();
    let Ok(mut hand) = Hand::responder(None, &key) else {
        return;
    };
    let Ok(payload) = hand.read(&mut Until { input: &mut input, until: Instant::now() + HANDSHAKE }) else {
        return;
    };
    let Some(remote) = hand.remote() else {
        return;
    };
    let Some(device) = shared.store().by_noise(&remote).cloned() else {
        // Not a phone of ours: no answer.
        return;
    };
    let said = serde_json::from_slice::<Value>(&payload).ok();
    if said.as_ref().and_then(|said| said.get("device")).and_then(Value::as_str).is_some_and(|id| id != device.id) {
        return;
    }
    let mac = json!({ "mac": mac_name() });
    if hand.write(&mut output, &serde_json::to_vec(&mac).unwrap_or_default()).is_err() {
        return;
    }
    let Ok((sender, mut receiver, hash)) = hand.finish() else {
        return;
    };
    let conn = Arc::new(Conn {
        peer,
        device: device.id.clone(),
        name: device.name.clone(),
        hash,
        act: pitwall_link::unb64(&device.act).unwrap_or_default(),
        salt: handle_salt(&key.private, &device.id),
        queue: Mutex::new(Queue::default()),
        wake: Condvar::new(),
        closed: AtomicBool::new(false),
        stream,
        state: Mutex::new(State::default()),
    });
    // The door as it stands now, not as it stood when the phone knocked: one turned off, or the
    // phone's path, meanwhile lets nothing in. Looked at again once the connection is listed, so
    // a door closing meanwhile either finds it there or is seen here.
    let door_open = || {
        let (on, lan, tailscale) = {
            let settings = &strong.lock().settings.phone_door;
            (settings.on, settings.lan, settings.tailscale)
        };
        on && super::let_in(peer, lan, tailscale) && shared.generation.load(Ordering::SeqCst) == generation
    };
    if !door_open() {
        return;
    }
    // One connection a phone: an older one of it goes, its grant with it.
    let older: Vec<Arc<Conn>> = {
        let mut conns = shared.conns();
        let older = conns.iter().filter(|other| other.device == device.id).cloned().collect();
        conns.retain(|other| other.device != device.id);
        conns.push(Arc::clone(&conn));
        older
    };
    let replaced = !older.is_empty();
    for other in older {
        other.end_grant("off");
        other.close();
    }
    shared.live.store(true, Ordering::Relaxed);
    if replaced {
        // What the older one watched and fitted is let go now: the loop, which counts the
        // connections, sees as many as before.
        strong.phone_let_go();
    }
    if !door_open() {
        conn.close();
        return;
    }
    shared.store().seen(&device.id);
    drop(strong);
    {
        let conn = Arc::clone(&conn);
        let _ = thread::Builder::new().name("phone-write".into()).spawn(move || write_loop(conn, sender, output));
    }
    let _ = input.get_ref().set_read_timeout(Some(SILENCE));
    while !conn.is_closed() {
        let Ok(bytes) = receiver.recv(&mut input) else {
            break;
        };
        let Some(core) = core.upgrade() else {
            break;
        };
        handle(&core, &conn, &bytes);
        conn.settle();
    }
    conn.close();
    // Its voice take goes with it (one being written down finishes unheard).
    conn.voice_slot(|slot| *slot = None);
    if let Some(core) = core.upgrade() {
        core.door.shared.dirty.store(true, Ordering::Relaxed);
    }
}

/// One request: its id, its right, its signature, then the verb.
fn handle(core: &Arc<Core>, conn: &Arc<Conn>, bytes: &[u8]) {
    // Only a connection the door still lists is heard: one cut or replaced meanwhile is closed.
    if conn.is_closed() || !core.door.shared.conns().iter().any(|listed| Arc::ptr_eq(listed, conn)) {
        conn.close();
        return;
    }
    let Ok(request) = serde_json::from_slice::<Value>(bytes) else {
        conn.close();
        return;
    };
    let Some(id) = request.get("id").and_then(Value::as_u64) else {
        conn.close();
        return;
    };
    {
        let mut state = conn.state();
        if id <= state.last_id {
            drop(state);
            conn.close();
            return;
        }
        state.last_id = id;
    }
    let verb_name = request.get("verb").and_then(Value::as_str).unwrap_or("");
    let args = request.get("args").cloned().unwrap_or_else(|| json!({}));
    let Some(verb) = rights::find(verb_name) else {
        conn.reply(id, Err(("bad", "unknown verb".into())));
        return;
    };
    let Some((level, terminal)) = core.phone_rights(&conn.device) else {
        conn.send_event("revoked", Value::Null);
        conn.close();
        return;
    };
    if !rights::allowed(verb, level, terminal) {
        conn.reply(id, Err(("level", String::new())));
        return;
    }
    let signed = verb.signed && !(verb.name == "tab.write" && args.get("on").and_then(Value::as_bool) == Some(false));
    if signed {
        let good = request.get("sig").and_then(Value::as_str).and_then(pitwall_link::unb64).is_some_and(|signature| {
            let bytes = pitwall_link::act::act_bytes(&conn.device, &conn.hash, id, verb.name, &args);
            pitwall_link::act::verify(&conn.act, &bytes, &signature)
        });
        if !good {
            conn.reply(id, Err(("sig", String::new())));
            return;
        }
    }
    if verb.need == Need::Grant {
        let tab = args.get("tab").and_then(Value::as_u64);
        if tab.is_none() || tab != conn.grant_tab() {
            conn.reply(id, Err(("grant", String::new())));
            return;
        }
    }
    // A voice take is written down off this thread: its reply comes when whisper is done.
    if verb.name == "voice.end" {
        super::voice::end(core, conn, id, &args);
        return;
    }
    let result = super::verbs::run(core, conn, verb.name, &args, level, terminal);
    if signed && result.is_ok() {
        core.phone_acted(conn, verb.name, &args);
    }
    conn.reply(id, result);
}

/// Whether `frame` holds pictures' or documents' data: a message's echo with its images, or a
/// message's blocks, a tool's result (a picture Codex drew, a file Claude read) among them.
fn has_pictures(frame: &Value) -> bool {
    fn media(content: &Value) -> bool {
        content.as_array().into_iter().flatten().any(|block| match block.get("type").and_then(Value::as_str) {
            Some("image" | "document") => block.pointer("/source/data").is_some_and(|data| !data.is_null()),
            Some("tool_result") => block.get("content").is_some_and(media),
            _ => false,
        })
    }
    let sent = frame.get("kind").and_then(Value::as_str) == Some("sent") && frame.pointer("/message/images").and_then(Value::as_array).is_some_and(|images| !images.is_empty());
    sent || frame.pointer("/message/content").is_some_and(media)
}

/// Such a frame as a phone gets it: how many pictures it had, never their data, which would fill
/// the phone's queue (`QUEUE_MAX`) and cut its line, and stays on this Mac.
pub(super) fn without_pictures(mut frame: Value) -> Value {
    if has_pictures(&frame) {
        for image in frame.pointer_mut("/message/images").and_then(Value::as_array_mut).into_iter().flatten() {
            *image = json!({ "mediaType": image.get("mediaType"), "data": null, "omitted": true });
        }
        if let Some(content) = frame.pointer_mut("/message/content") {
            crate::chat::wire::drop_media(content);
        }
        // A Read's own account of its call holds the picture again.
        if let Some(frame) = frame.as_object_mut() {
            frame.remove("tool_use_result");
        }
    }
    frame
}

/// Whether `frame` is a piece of a running command's output (`output_key` in `core/chat.rs`).
fn has_output(frame: &Value) -> bool {
    frame.get("type").and_then(Value::as_str) == Some("tool_progress") && frame.get("output").is_some_and(Value::is_string)
}

/// Such a frame as a phone gets it: without the output, which a command that never stops talking
/// would fill the phone's queue with (`QUEUE_MAX`). Its result holds it.
fn without_output(mut frame: Value) -> Value {
    if has_output(&frame) {
        frame["output"] = Value::Null;
    }
    frame
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::cell::Cell;
    use std::net::TcpListener;

    fn conn() -> (Conn, TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (other, _) = listener.accept().unwrap();
        let conn = Conn {
            peer: "127.0.0.1".parse().unwrap(),
            device: "d1".into(),
            name: "Phone".into(),
            hash: [0; 32],
            act: Vec::new(),
            salt: [0; 32],
            queue: Mutex::new(Queue::default()),
            wake: Condvar::new(),
            closed: AtomicBool::new(false),
            stream,
            state: Mutex::new(State::default()),
        };
        (conn, other)
    }

    /// A phone back on a new connection still means the same session by the handle it holds; another
    /// phone's handles, or another Mac key's, are never the same.
    #[test]
    fn a_phones_handles_outlive_its_connection_and_are_its_own() {
        let handle = |key: u8, device: &str| {
            let (mut conn, _other) = conn();
            conn.salt = handle_salt(&[key; 32], device);
            conn.handle_of(crate::agent::Agent::Claude, "s1")
        };
        assert_eq!(handle(1, "d1"), handle(1, "d1"));
        assert_ne!(handle(1, "d1"), handle(1, "d2"));
        assert_ne!(handle(1, "d1"), handle(2, "d1"));
    }

    #[test]
    fn a_watch_ends_with_its_agent_and_an_overflow_takes_the_grant() {
        let (conn, _other) = conn();
        // A guarded tab whose agent's group no longer holds the terminal: its output goes nowhere,
        // its watch and its grant end, and the caller hears so for the Mac's marks.
        conn.watch_tab(5, Some(Guard { shell: std::process::id(), group: Some(999_999), began: Some(1), until: None }));
        assert!(conn.open_grant(5));
        assert_eq!(conn.agent_reads(5), Err("refused"), "its keys would reach the shell");
        assert!(conn.tab_output(5, 1, "$ "));
        assert!(!conn.watches(5));
        assert_eq!(conn.grant_tab(), None);
        assert_eq!(conn.agent_reads(5), Err("refused"), "a watch that ended let its keys through");
        // A chat whose pending frames overflow before its reply settled: its grant goes with it.
        conn.watch_chat(7);
        assert!(conn.open_grant(7));
        conn.chat_frames(7, 5000, &vec![json!({}); CHAT_PENDING_MAX + 1]);
        assert!(!conn.watches(7));
        assert_eq!(conn.grant_tab(), None);
    }

    /// A tab whose agent isn't found yet says nothing to the phone and takes no key of it; what was
    /// held goes, in order, once the agent is there.
    #[test]
    fn a_tab_that_waits_for_its_agent_is_neither_shown_nor_typed_into() {
        let queued = |conn: &Conn| conn.queue().items.iter().filter(|item| matches!(item, Item::Tab { .. })).count();
        let (conn, _other) = conn();
        let waits = Guard { shell: std::process::id(), group: None, began: None, until: None };
        conn.watch_tab(5, Some(waits));
        conn.tab_output(5, 3, "in the buffer already");
        assert_eq!(conn.hold_shown(5, 3, "C:\\> "), Some(true));
        // A chunk of before, told late: it is in what was held already.
        conn.tab_output(5, 2, "late");
        conn.tab_ready(5, 0, (80, 24));
        conn.settle();
        assert!(conn.open_grant(5));
        conn.tab_output(5, 4, "said while it waits");
        assert_eq!(queued(&conn), 0, "a shell was shown");
        assert_eq!(conn.agent_reads(5), Err("busy"));
        // An agent that ended before it was pinned sends nothing.
        conn.pin_guard(5, Guard { group: Some(999_999), began: Some(1), ..waits });
        assert_eq!(queued(&conn), 0);
        // No guard at all, for a phone that sees shells: its output goes as it comes.
        conn.watch_tab(6, None);
        conn.tab_ready(6, 0, (80, 24));
        conn.settle();
        conn.tab_output(6, 1, "x");
        assert_eq!(queued(&conn), 1);
        assert_eq!(conn.hold_shown(7, 1, "x"), None);
        #[cfg(windows)]
        {
            let me = std::process::id();
            conn.pin_guard(5, Guard { shell: me, group: Some(me), began: crate::process::started_at(me), until: None });
            assert_eq!(queued(&conn), 3, "what was held never went");
            assert_eq!(conn.agent_reads(5), Ok(()));
        }
    }

    /// What a watch held while it waited, before and after `found` is pinned to it, and whether a
    /// key may go in then: for a test that has a real agent in a real terminal.
    #[cfg(unix)]
    pub(in crate::core::phone) fn held_until_pinned(found: Guard) -> (usize, usize, bool) {
        let queued = |conn: &Conn| conn.queue().items.len();
        let (conn, _other) = conn();
        conn.watch_tab(5, Some(Guard { group: None, ..found }));
        assert_eq!(conn.hold_shown(5, 3, "before"), Some(true));
        conn.tab_output(5, 2, "late");
        conn.tab_ready(5, 0, (80, 24));
        conn.settle();
        conn.tab_output(5, 4, "while it waits");
        assert!(conn.open_grant(5));
        let before = queued(&conn);
        conn.pin_guard(5, found);
        (before, queued(&conn), conn.agent_reads(5).is_ok())
    }

    /// An overflow ends its own tab's grant, never the one another tab holds since (Codex's fifth
    /// review): a chat's overflow, a tab's and a tab's exit alike.
    #[test]
    fn an_overflow_leaves_another_tabs_grant() {
        let (conn, _other) = conn();
        conn.watch_chat(7);
        conn.watch_tab(8, None);
        assert!(conn.open_grant(8));
        conn.chat_frames(7, 5000, &vec![json!({}); CHAT_PENDING_MAX + 1]);
        assert_eq!(conn.grant_tab(), Some(8));
        conn.watch_tab(9, None);
        conn.tab_output(9, 1, &"x".repeat(TAB_QUEUE_MAX + 1));
        assert_eq!(conn.grant_tab(), Some(8));
        conn.tab_exit(9);
        assert_eq!(conn.grant_tab(), Some(8));
    }

    #[test]
    fn keys_ride_on_no_old_yes_and_no_lapsed_grant() {
        let (conn, _other) = conn();
        conn.watch_tab(5, None);
        assert!(!conn.open_grant(6), "no grant on a tab it doesn't watch");
        assert!(conn.open_grant(5));
        let judged = Cell::new(0);
        let yes = || {
            judged.set(judged.get() + 1);
            Some(KeysFor::Tab)
        };
        assert_eq!(conn.keys_ok(5, None, None, yes), Ok(KeysFor::Tab));
        assert_eq!(conn.keys_ok(5, None, None, yes), Ok(KeysFor::Tab));
        assert_eq!(judged.get(), 1, "a yes stands a quarter second");
        // The sessions' state changed (a dialog may have opened): judged again.
        conn.forget_judged();
        assert_eq!(conn.keys_ok(5, None, None, || None), Err("refused"));
        // A yes judged while the sessions changed (a dialog opening as it was read) lets nothing
        // through and stays for no later keys.
        conn.forget_judged();
        let racing = Cell::new(0);
        assert_eq!(
            conn.keys_ok(5, None, None, || {
                racing.set(racing.get() + 1);
                conn.forget_judged();
                Some(KeysFor::Tab)
            }),
            Err("refused")
        );
        assert_eq!(racing.get(), 2, "judged twice at most");
        assert!(conn.state().grant.as_ref().unwrap().judged.is_none());
        // A chat's message under the grant judges nothing and leaves no yes for keys behind it.
        conn.forget_judged();
        assert_eq!(conn.grant_holds(5, None, None), Ok(()));
        assert_eq!(conn.keys_ok(5, None, None, || None), Err("refused"));
        // Refused keys don't keep the grant awake: idle for 6 minutes of a 5-minute grant, it is
        // over at the next key, whatever the view's loop has seen.
        conn.state().grant.as_mut().unwrap().last = Instant::now() - Duration::from_secs(6 * 60);
        assert_eq!(conn.keys_ok(5, Some(5), None, yes), Err("grant"));
        assert_eq!(conn.grant_tab(), None);
        // Its minutes in all, too.
        assert!(conn.open_grant(5));
        conn.state().grant.as_mut().unwrap().opened = Instant::now() - Duration::from_secs(31 * 60);
        assert_eq!(conn.grant_holds(5, None, Some(30)), Err("grant"));
        assert_eq!(conn.grant_tab(), None);
        // Another tab's keys never ride on this grant.
        assert!(conn.open_grant(5));
        assert_eq!(conn.keys_ok(6, None, None, yes), Err("grant"));
    }

    /// The echo of a message with pictures reaches a phone without their data, which would fill
    /// its queue and cut its line.
    #[test]
    fn a_phone_is_never_sent_a_messages_pictures() {
        let sent = json!({ "type": "pitwall", "kind": "sent", "message": { "text": "look", "images": [{ "mediaType": "image/jpeg", "data": "AAAA" }] } });
        assert!(has_pictures(&sent));
        let light = without_pictures(sent);
        assert_eq!(light["message"], json!({ "text": "look", "images": [{ "mediaType": "image/jpeg", "data": null, "omitted": true }] }));
        // Nor a picture the agent drew or read, in a tool's result.
        let drawn = json!({ "type": "user", "message": { "role": "user", "content": [{ "type": "tool_result", "tool_use_id": "i", "content": [{ "type": "text", "text": "/tmp/a.png" }, { "type": "image", "source": { "type": "base64", "media_type": "image/png", "data": "BBBB" } }] }] } });
        let light = without_pictures(drawn).to_string();
        assert!(!light.contains("BBBB") && light.contains("/tmp/a.png"));
    }
}
