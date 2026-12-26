//! The holder's server: the endpoint, the handshake, the one controller, the ledger, the child's
//! output and input, the chat's log and the timers (CONTRACT.md §3–§11). The same code runs in the
//! `pitwall-hold` process and on threads inside Pitwall (`Host::InProcess`).

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine;
use serde_json::{json, Value};

use crate::auth::{self, Transcript};
use crate::child::{self, PtyControl, Spawn, Tree};
use crate::diag::Trace;
use crate::ledger::{self, Answer, Ledger, Seen};
use crate::link::{Link, Listener, Wire};
use crate::meta::{self, Meta};
use crate::proto::{self, Bad, Ctl, ExitInfo, Intent, Kind, Owner, State};
use crate::screen::Model;
use crate::status::{self, Piece, Status};
use crate::wire::{self, Dir, Line, Msg};

/// Output queued for a controller past which it is dropped for a snapshot.
const OUT_CAP: usize = 4 << 20;
/// A chat's log after its checkpoint, past which the oldest entries go.
const LOG_CAP: usize = 64 << 20;
/// The most of the log handed to the writer at once.
const LOG_BATCH: usize = 4 << 20;
const GRACE_END: Duration = Duration::from_secs(10 * 60);
const KEEP_EXITED: Duration = Duration::from_secs(24 * 60 * 60);
const START_WAIT: Duration = Duration::from_secs(30);
const HELLO_WAIT: Duration = Duration::from_secs(2);
/// In the app's own process, how long what an ended child left in its session has after the
/// hang-up before it is ended (`finish`).
const SWEEP_WAIT: Duration = Duration::from_secs(1);
/// A handshake's deadline: still running, attached (or given up) in time, or past it.
const HELLO_PENDING: u8 = 0;
const HELLO_DONE: u8 = 1;
const HELLO_EXPIRED: u8 = 2;
const HANDSHAKES: usize = 4;
const AUTH_DELAY: Duration = Duration::from_millis(200);
const DRAIN_WAIT: Duration = Duration::from_secs(1);
const CLOSE_WAIT: Duration = Duration::from_secs(5);
const KILL_GRACE: Duration = Duration::from_secs(2);
const KILL_GRACE_MAX: Duration = Duration::from_secs(10);
const READ_CHUNK: usize = 64 * 1024;
/// Control frames queued for a controller past which it is let go: it doesn't read them.
const CTL_CAP: usize = 64 << 20;
/// How long the output is quiet before the model gives back what it keeps for scrolling.
const QUIET_TRIM: Duration = Duration::from_secs(2);
/// How often, at most, the foreground group is looked at while output comes.
const FG_EVERY: Duration = Duration::from_millis(20);

/// A controller's writer's buffer as it starts, and past what room it is made anew.
const BUF_START: usize = 256 * 1024;
const BUF_KEPT: usize = 1 << 20;

/// How many evicted controllers' epochs are kept fenced (`Inner::fenced`): an input of one
/// still queued after that many takeovers more never happens.
const FENCED_KEPT: usize = 64;

/// Input waiting for the child past which more is turned down (`full`).
const INPUT_CAP: usize = 16 << 20;
/// A terminal's input is written in steps of this, its controller checked before each.
const INPUT_STEP: usize = 4096;
/// An input with an owner (`Owner`) goes in steps of this, its owner looked at before each, so that
/// a write that waits for a program that reads nothing holds little; and how long each look waits
/// for room.
const OWNED_STEP: usize = 256;
const ROOM_WAIT: Duration = Duration::from_millis(10);
/// The most a handshake's message holds.
const HELLO_CAP: usize = 64 << 10;
const HISTORY_MAX: usize = 10_000;
#[cfg(target_os = "linux")]
const LOGIND_EVERY: Duration = Duration::from_secs(5 * 60);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Host {
    /// The `pitwall-hold` process: its end is the process's.
    Detached,
    /// Threads inside Pitwall: its end stops them.
    InProcess,
}

/// What a holder is started with: the boot, less what the launch kept.
pub struct Config {
    pub id: String,
    /// `<config>/hold`, made and checked already.
    pub dir: PathBuf,
    pub token: Vec<u8>,
    pub kind: Kind,
    pub spawn: Spawn,
    pub intent: Intent,
    pub tab: Value,
    pub endpoint: String,
    pub build: String,
    pub bin: String,
    pub tied: bool,
    /// Whether to keep a terminal model: off where a panic aborts (Pitwall's release build).
    pub model: bool,
    pub host: Host,
}

enum Item {
    Output { seq: u64, bytes: Vec<u8> },
    /// A control frame; `after` is the log's end when it was queued, which the writer sends first.
    Ctl { json: Vec<u8>, after: Option<u64> },
    /// The writer starts handing on the log from this seq.
    StartLog(u64),
    Close,
}

#[derive(Default)]
struct OutQ {
    items: VecDeque<Item>,
    out_bytes: usize,
    ctl_bytes: usize,
    poked: bool,
    /// Its `Close` is queued: nothing more goes.
    closed: bool,
}

/// A controller's queue, which its writer thread empties into the connection.
struct Outbox {
    q: Mutex<OutQ>,
    cond: Condvar,
    high: AtomicUsize,
    wire: Arc<dyn Wire>,
}

impl Outbox {
    fn new(wire: Arc<dyn Wire>) -> Arc<Outbox> {
        Arc::new(Outbox { q: Mutex::new(OutQ::default()), cond: Condvar::new(), high: AtomicUsize::new(0), wire })
    }

    fn lock(&self) -> MutexGuard<'_, OutQ> {
        self.q.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Queues output, joined to the last output queued when it follows it. Past `OUT_CAP` the
    /// queued output is dropped and the seq it started at is returned, for a `Gap`.
    fn output(&self, seq: u64, bytes: &[u8]) -> Result<(), u64> {
        let mut q = self.lock();
        if q.closed {
            return Ok(());
        }
        if q.out_bytes + bytes.len() > OUT_CAP {
            let mut from = seq;
            q.items.retain(|item| match item {
                Item::Output { seq, .. } => {
                    from = from.min(*seq);
                    false
                }
                _ => true,
            });
            q.out_bytes = 0;
            return Err(from);
        }
        q.out_bytes += bytes.len();
        self.high.fetch_max(q.out_bytes, Ordering::Relaxed);
        if let Some(Item::Output { seq: last, bytes: queued }) = q.items.back_mut() {
            if *last + queued.len() as u64 == seq {
                queued.extend_from_slice(bytes);
                self.cond.notify_one();
                return Ok(());
            }
        }
        q.items.push_back(Item::Output { seq, bytes: bytes.to_vec() });
        self.cond.notify_one();
        Ok(())
    }

    /// Queues a control frame. Past `CTL_CAP` queued the controller is let go: what it was sent
    /// goes unread, and its connection is ended at once.
    fn ctl(&self, ctl: &Ctl, after: Option<u64>) {
        let json = ctl.to_json();
        let mut q = self.lock();
        if q.closed {
            return;
        }
        if q.ctl_bytes + json.len() > CTL_CAP {
            q.items.clear();
            q.items.push_back(Item::Close);
            q.closed = true;
            drop(q);
            self.cond.notify_one();
            self.wire.close();
            return;
        }
        q.ctl_bytes += json.len();
        q.items.push_back(Item::Ctl { json, after });
        self.cond.notify_one();
    }

    fn push(&self, item: Item) {
        let mut q = self.lock();
        if q.closed {
            return;
        }
        q.closed = matches!(item, Item::Close);
        q.items.push_back(item);
        drop(q);
        self.cond.notify_one();
    }

    /// New log entries are there.
    fn poke(&self) {
        self.lock().poked = true;
        self.cond.notify_one();
    }

    /// Writes what is queued, then ends the connection.
    fn close(&self) {
        self.push(Item::Close);
    }

    fn take(&self) -> Vec<Item> {
        let mut q = self.lock();
        while q.items.is_empty() && !q.poked {
            q = self.cond.wait(q).unwrap_or_else(|p| p.into_inner());
        }
        q.poked = false;
        q.out_bytes = 0;
        q.items.drain(..).collect()
    }
}

struct Ctrl {
    epoch: u64,
    out: Arc<Outbox>,
    wire: Arc<dyn Wire>,
}

impl Ctrl {
    /// Tells the controller it lost the holder and ends its connection (`close`).
    fn evict(self) {
        self.out.ctl(&Ctl::Evicted, None);
        self.close();
    }

    /// Ends the connection once what is queued went, by force after `DRAIN_WAIT` when its writer
    /// is stuck on a peer that doesn't read.
    fn close(self) {
        self.out.close();
        let wire = self.wire;
        if thread::Builder::new()
            .name("hold-close".into())
            .spawn({
                let wire = Arc::clone(&wire);
                move || {
                    thread::sleep(DRAIN_WAIT);
                    wire.close();
                }
            })
            .is_err()
        {
            wire.close();
        }
    }
}

#[derive(Default)]
struct Log {
    entries: VecDeque<Line>,
    bytes: usize,
    /// The next entry's seq; the first is 1.
    next: u64,
    checkpoint: Option<(u32, u64, String)>,
    /// Entries up to this seq were dropped unread.
    lost: Option<u64>,
    /// A line being written to the child, held back until its count is known.
    writing: Option<u64>,
}

impl Log {
    fn size(line: &Line) -> usize {
        line.bytes.len() + line.note.as_ref().map_or(0, Vec::len) + 32
    }

    fn get_mut(&mut self, seq: u64) -> Option<&mut Line> {
        let first = self.entries.front()?.seq;
        self.entries.get_mut(seq.checked_sub(first)? as usize)
    }

    fn last(&self) -> u64 {
        self.next.saturating_sub(1)
    }
}

#[derive(Default)]
struct Stats {
    bytes_in: u64,
    bytes_out: u64,
    lines: u64,
}

/// One of the child's outputs.
type Source = Box<dyn Read + Send>;
type Task = Box<dyn FnOnce() + Send>;

enum Job {
    /// A client's input, written once its epoch still holds. A terminal's `note` is its `Owner`.
    Data { epoch: u64, cid: u64, op: u64, bytes: Vec<u8>, note: Option<Vec<u8>> },
    /// The holder's own answer to a query.
    Raw(Vec<u8>),
    Close { epoch: u64, cid: u64, op: u64 },
}

struct Inner {
    state: State,
    spawn: Option<Spawn>,
    pid: Option<u32>,
    tree: Option<Arc<Tree>>,
    pty: Option<Arc<dyn PtyControl>>,
    input: Option<mpsc::Sender<Job>>,
    exit: Option<ExitInfo>,
    exited_at: Option<Instant>,
    exited_seq: u64,
    open_readers: usize,
    /// Bytes waiting in `input` for the child.
    queued_in: usize,
    /// When the child's output came last, and whether the model was trimmed since (`trim`).
    out_at: Option<Instant>,
    trimmed: bool,
    /// The first output after a trim: the supervisor is told, so that it trims again later.
    trim_wake: bool,
    /// When the foreground group was last looked at (`pty_output`).
    fg_at: Option<Instant>,
    intent: Intent,
    tab: Value,
    epoch: u64,
    /// The epochs of the controllers a takeover evicted, the latest `FENCED_KEPT`: their queued
    /// inputs never reach the child. One that detached, or whose connection went, is no takeover's,
    /// and what it queued still goes.
    fenced: VecDeque<u64>,
    ctl: Option<Ctrl>,
    lost_at: Option<Instant>,
    ready_at: Instant,
    ledger: Ledger,
    model: Option<Model>,
    degraded: bool,
    cols: u16,
    rows: u16,
    seq: u64,
    fg: Option<i32>,
    /// What the program in the terminal last said of itself (OSC 7501, `status.rs`), until it takes
    /// it back, ends or gives the terminal back to the shell: told to every controller that
    /// attaches, since it changes while none is.
    program: Option<Status>,
    log: Log,
    finishing: Option<Instant>,
    killing: bool,
    kill_waiters: Vec<(u64, u64, u64)>,
    trace: Trace,
    stats: Stats,
}

struct Shared {
    cfg: Config,
    started: Instant,
    stamp: String,
    inner: Mutex<Inner>,
    wake: Condvar,
    handshakes: AtomicUsize,
    stopping: AtomicBool,
    /// The socket's inode as it was bound: removed at the end only while the path is still it.
    #[cfg(unix)]
    socket: Option<u64>,
    #[cfg(target_os = "linux")]
    logind: Option<String>,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|p| p.into_inner())
    }
}

/// A running holder.
pub struct Handle {
    shared: Arc<Shared>,
}

impl Handle {
    /// Waits until the holder ends (in-process; a detached holder's end is its process's).
    pub fn wait(&self) {
        let mut inner = self.shared.lock();
        while !self.shared.stopping.load(Ordering::SeqCst) {
            inner = self.shared.wake.wait(inner).unwrap_or_else(|p| p.into_inner());
        }
    }

    /// In-process cleanup needs no working connection, including a lost Start answer. A future
    /// detached host must reconnect and reconcile Start before replacing a session.
    pub fn end(&self, grace: Duration) {
        let kill = {
            let mut inner = self.shared.lock();
            if self.ended() {
                return;
            }
            inner.spawn = None;
            if let Some(ctl) = inner.ctl.take() {
                ctl.wire.close();
                ctl.out.close();
            }
            let kill = !inner.killing;
            inner.killing = true;
            kill
        };
        if kill {
            end_tree(&self.shared, grace.min(KILL_GRACE_MAX));
            self.shared.lock().finishing = Some(Instant::now());
        }
        self.shared.wake.notify_all();
        self.wait();
    }

    /// Releases an exited (or never started) local holder without depending on its connection.
    pub fn release(&self) {
        let mut inner = self.shared.lock();
        if inner.state == State::Running || self.ended() {
            return;
        }
        inner.spawn = None;
        if let Some(ctl) = inner.ctl.take() {
            ctl.wire.close();
            ctl.out.close();
        }
        inner.finishing = Some(Instant::now());
        self.shared.wake.notify_all();
    }

    pub fn ended(&self) -> bool {
        self.shared.stopping.load(Ordering::SeqCst)
    }
}

/// Writes the pending meta and starts serving; the caller then says ready (CONTRACT.md §3).
pub fn start(cfg: Config, listener: Listener) -> io::Result<Handle> {
    let shared = new_shared(cfg)?;
    let accept = Arc::clone(&shared);
    thread::Builder::new().name("hold-accept".into()).spawn(move || accept_loop(accept, listener))?;
    let supervisor = Arc::clone(&shared);
    thread::Builder::new().name("hold-supervise".into()).spawn(move || supervise(supervisor))?;
    Ok(Handle { shared })
}

fn new_shared(cfg: Config) -> io::Result<Arc<Shared>> {
    let started = Instant::now();
    let stamp = meta::stamp(std::process::id())?.ok_or_else(|| io::Error::other("no stamp"))?;
    let (cols, rows) = (cfg.spawn.cols, cfg.spawn.rows);
    if !proto::size_ok(cols, rows) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "size"));
    }
    let model = (cfg.kind == Kind::Pty && cfg.model).then(|| Model::new(cols, rows));
    let inner = Inner {
        state: State::Pending,
        spawn: Some(cfg.spawn.clone()),
        pid: None,
        tree: None,
        pty: None,
        input: None,
        exit: None,
        exited_at: None,
        exited_seq: 0,
        open_readers: 0,
        queued_in: 0,
        out_at: None,
        trimmed: true,
        trim_wake: false,
        fg_at: None,
        intent: cfg.intent,
        tab: cfg.tab.clone(),
        epoch: 0,
        fenced: VecDeque::new(),
        ctl: None,
        lost_at: None,
        ready_at: started,
        ledger: Ledger::default(),
        degraded: cfg.kind == Kind::Pty && model.is_none(),
        model,
        cols,
        rows,
        seq: 0,
        fg: None,
        program: None,
        log: Log { next: 1, ..Log::default() },
        finishing: None,
        killing: false,
        kill_waiters: Vec::new(),
        trace: Trace::new(started),
        stats: Stats::default(),
    };
    #[cfg(unix)]
    let socket = {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(&cfg.endpoint).ok().map(|meta| meta.ino())
    };
    let shared = Arc::new(Shared {
        #[cfg(target_os = "linux")]
        logind: std::env::var("XDG_SESSION_ID")
            .ok()
            .filter(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_alphanumeric()))
            .filter(|id| std::path::Path::new(&format!("/run/systemd/sessions/{id}")).exists()),
        cfg,
        started,
        stamp,
        inner: Mutex::new(inner),
        wake: Condvar::new(),
        handshakes: AtomicUsize::new(0),
        stopping: AtomicBool::new(false),
        #[cfg(unix)]
        socket,
    });
    {
        let inner = shared.lock();
        save_meta(&shared, &inner)?;
    }
    Ok(shared)
}

fn save_meta(shared: &Shared, inner: &Inner) -> io::Result<()> {
    let cfg = &shared.cfg;
    meta::write(
        &cfg.dir,
        &Meta {
            schema: proto::SCHEMA,
            id: cfg.id.clone(),
            proto: [proto::PROTO_MIN, proto::PROTO_MAX],
            build: cfg.build.clone(),
            pid: std::process::id(),
            stamp: shared.stamp.clone(),
            state: inner.state,
            child: inner.pid,
            endpoint: cfg.endpoint.clone(),
            token: auth::hex(&cfg.token),
            kind: cfg.kind,
            intent: inner.intent,
            tied: cfg.tied,
            bin: cfg.bin.clone(),
            tab: inner.tab.clone(),
        },
    )
}

fn save(shared: &Shared, inner: &mut Inner) {
    if let Err(error) = save_meta(shared, inner) {
        inner.trace.error("meta", 0, &error);
    }
}

fn accept_loop(shared: Arc<Shared>, listener: Listener) {
    loop {
        let link = listener.accept();
        if shared.stopping.load(Ordering::SeqCst) {
            break;
        }
        match link {
            Ok(link) => {
                let shared = Arc::clone(&shared);
                if thread::Builder::new().name("hold-conn".into()).spawn(move || connection(shared, link)).is_err() {
                    continue;
                }
            }
            Err(error) => {
                shared.lock().trace.error("accept", 0, &error);
                thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

fn intent_name(intent: Intent) -> &'static str {
    match intent {
        Intent::End => "end",
        Intent::Keep => "keep",
        Intent::Handover => "handover",
    }
}

/// The client's proof (CONTRACT.md §6).
pub fn client_mac(token: &[u8], id: &str, server_nonce: &str, hello: &ClientProof<'_>) -> [u8; 32] {
    Transcript::new("client")
        .field(id.as_bytes())
        .field(server_nonce.as_bytes())
        .field(hello.nonce.as_bytes())
        .num(hello.proto as u64)
        .num(hello.cid)
        .num(hello.take as u64)
        .field(intent_name(hello.intent).as_bytes())
        .mac(token)
}

/// The holder's proof.
pub fn server_mac(token: &[u8], id: &str, client_nonce: &str, server_nonce: &str, proto: u32, epoch: u64, features: &[String]) -> [u8; 32] {
    Transcript::new("server")
        .field(id.as_bytes())
        .field(client_nonce.as_bytes())
        .field(server_nonce.as_bytes())
        .num(proto as u64)
        .num(epoch)
        .field(features.join(",").as_bytes())
        .mac(token)
}

pub struct ClientProof<'a> {
    pub nonce: &'a str,
    pub proto: u32,
    pub cid: u64,
    pub take: bool,
    pub intent: Intent,
}

fn send_now(write: &mut dyn Write, ctl: &Ctl) -> io::Result<()> {
    let mut buf = Vec::new();
    wire::put_control(&mut buf, &ctl.to_json());
    write.write_all(&buf)?;
    write.flush()
}

struct Attached {
    epoch: u64,
    cid: u64,
    out: Arc<Outbox>,
}

fn connection(shared: Arc<Shared>, link: Link) {
    if shared.handshakes.fetch_add(1, Ordering::SeqCst) >= HANDSHAKES {
        shared.handshakes.fetch_sub(1, Ordering::SeqCst);
        link.wire.close();
        return;
    }
    let Link { read, mut write, wire } = link;
    let mut reader = wire::Reader::new(read);
    reader.limit(HELLO_CAP);
    // The whole handshake within `HELLO_WAIT`, however its bytes trickle in: the timer and the
    // handshake's attach each settle `deadline` once, and only the first one counts.
    let deadline = Arc::new(AtomicU8::new(HELLO_PENDING));
    let timer = {
        let (deadline, wire) = (Arc::clone(&deadline), Arc::clone(&wire));
        thread::Builder::new().name("hold-hello".into()).spawn(move || {
            thread::sleep(HELLO_WAIT);
            if deadline.compare_exchange(HELLO_PENDING, HELLO_EXPIRED, Ordering::SeqCst, Ordering::SeqCst).is_ok() {
                wire.close();
            }
        })
    };
    let attached = match timer {
        Ok(_) => handshake(&shared, &mut reader, &mut write, &wire, &deadline),
        Err(_) => None,
    };
    let _ = deadline.compare_exchange(HELLO_PENDING, HELLO_DONE, Ordering::SeqCst, Ordering::SeqCst);
    reader.limit(wire::JOIN_CAP);
    shared.handshakes.fetch_sub(1, Ordering::SeqCst);
    let Some(attached) = attached else {
        wire.close();
        return;
    };
    let writer_shared = Arc::clone(&shared);
    let out = Arc::clone(&attached.out);
    let writer_wire = Arc::clone(&wire);
    if thread::Builder::new()
        .name("hold-write".into())
        .spawn(move || writer(writer_shared, out, write, writer_wire))
        .is_err()
    {
        wire.close();
    } else {
        let _ = wire.set_read_timeout(None);
        read_loop(&shared, &mut reader, &attached);
    }
    let mut inner = shared.lock();
    if inner.ctl.as_ref().is_some_and(|ctl| ctl.epoch == attached.epoch) {
        inner.ctl = None;
        inner.lost_at = Some(Instant::now());
        inner.trace.note("lost", attached.epoch);
    }
    attached.out.close();
    shared.wake.notify_all();
}

fn handshake(
    shared: &Shared,
    reader: &mut wire::Reader<Box<dyn Read + Send>>,
    write: &mut Box<dyn Write + Send>,
    wire: &Arc<dyn Wire>,
    deadline: &AtomicU8,
) -> Option<Attached> {
    let cfg = &shared.cfg;
    wire.set_read_timeout(Some(HELLO_WAIT)).ok()?;
    let nonce = auth::hex(&auth::random(16));
    send_now(
        write,
        &Ctl::ServerHello {
            magic: proto::MAGIC.into(),
            proto: [proto::PROTO_MIN, proto::PROTO_MAX],
            id: cfg.id.clone(),
            build: cfg.build.clone(),
            nonce: nonce.clone(),
        },
    )
    .ok()?;
    let Ok(Some(Msg::Control(json))) = reader.message() else {
        return None;
    };
    let heard = Instant::now();
    let Ok(Ctl::ClientHello { proto: version, cid, nonce: client_nonce, take, intent, mac }) = proto::parse(&json) else {
        return None;
    };
    let refuse = |write: &mut Box<dyn Write + Send>, reason: &str| {
        let _ = send_now(write, &Ctl::Refused { reason: reason.into() });
        None
    };
    let proof = ClientProof { nonce: &client_nonce, proto: version, cid, take, intent };
    let expected = client_mac(&cfg.token, &cfg.id, &nonce, &proof);
    let given = auth::unhex(&mac).unwrap_or_default();
    if !auth::same(&expected, &given) || client_nonce.len() < 32 {
        thread::sleep(AUTH_DELAY.saturating_sub(heard.elapsed()));
        shared.lock().trace.note("auth", 0);
        return refuse(write, "auth");
    }
    if !(proto::PROTO_MIN..=proto::PROTO_MAX).contains(&version) {
        return refuse(write, "proto");
    }
    let features: Vec<String> = proto::FEATURES.iter().map(|f| (*f).to_string()).collect();
    let mut inner = shared.lock();
    if inner.finishing.is_some() || shared.stopping.load(Ordering::SeqCst) {
        drop(inner);
        return refuse(write, "ending");
    }
    // A client turned away takes no room in the ledger: only one that attaches is admitted.
    if inner.ctl.is_some() && !take {
        drop(inner);
        return refuse(write, "busy");
    }
    // Past its time the handshake takes nothing: the controller it would evict stays.
    if deadline.compare_exchange(HELLO_PENDING, HELLO_DONE, Ordering::SeqCst, Ordering::SeqCst).is_err() {
        return None;
    }
    if !inner.ledger.admit(cid) {
        drop(inner);
        return refuse(write, "stale");
    }
    if let Some(old) = inner.ctl.take() {
        // The old controller is fenced: told, closed, and its queued inputs never reach the child.
        inner.trace.note("evicted", old.epoch);
        if inner.fenced.len() == FENCED_KEPT {
            inner.fenced.pop_front();
        }
        inner.fenced.push_back(old.epoch);
        old.evict();
    }
    inner.epoch += 1;
    let epoch = inner.epoch;
    inner.lost_at = None;
    // The new controller hears the foreground group at the first read after it.
    inner.fg = None;
    inner.fg_at = None;
    if inner.intent != intent {
        inner.intent = intent;
        save(shared, &mut inner);
    }
    let out = Outbox::new(Arc::clone(wire));
    let welcome = Ctl::Welcome {
        proto: version,
        epoch,
        kind: cfg.kind,
        state: inner.state,
        child: inner.pid,
        cols: inner.cols,
        rows: inner.rows,
        exited: inner.exit.filter(|_| inner.state == State::Exited),
        tied: cfg.tied,
        mac: auth::hex(&server_mac(&cfg.token, &cfg.id, &client_nonce, &nonce, version, epoch, &features)),
        features,
    };
    out.ctl(&welcome, None);
    if cfg.kind == Kind::Pty {
        // What the program said while no controller heard it (CONTRACT.md §10).
        program_left(&mut inner);
        if let Some(program) = inner.program.as_ref() {
            out.ctl(&program_ctl(Some(program)), None);
        }
    }
    if cfg.kind == Kind::Pipe {
        // The checkpoint, then every entry after it (CONTRACT.md §11).
        let log = &inner.log;
        if let Some(through) = log.lost {
            out.ctl(&Ctl::LogLost { through }, None);
        }
        let mut from = log.entries.front().map_or(log.next, |line| line.seq);
        if let Some((schema, covers, blob)) = &log.checkpoint {
            out.ctl(&Ctl::Checkpoint { op: None, schema: *schema, covers: *covers, blob: blob.clone() }, None);
            from = from.max(covers + 1);
        }
        out.push(Item::StartLog(from));
    }
    if inner.state == State::Exited {
        // The end, told again after what came before it, with the seq it was told at.
        let exit = inner.exit.unwrap_or_default();
        let after = (cfg.kind == Kind::Pipe).then_some(inner.log.next);
        out.ctl(&Ctl::Exited { code: exit.code, signal: exit.signal, seq: inner.exited_seq }, after);
    }
    inner.ctl = Some(Ctrl { epoch, out: Arc::clone(&out), wire: Arc::clone(wire) });
    inner.trace.note("attach", epoch);
    shared.wake.notify_all();
    Some(Attached { epoch, cid, out })
}

/// Empties a controller's queue into its connection, the chat's log beside it.
fn writer(shared: Arc<Shared>, out: Arc<Outbox>, mut write: Box<dyn Write + Send>, wire: Arc<dyn Wire>) {
    let mut cursor: Option<u64> = None;
    let mut buf = Vec::with_capacity(BUF_START);
    // What waits behind a control whose log lines aren't all written yet (`log.writing`): the
    // line's end pokes the queue.
    let mut waiting: VecDeque<Item> = VecDeque::new();
    loop {
        let mut items = std::mem::take(&mut waiting);
        items.extend(out.take());
        // One large write (a burst of output, a history, a log batch) doesn't keep its room for
        // the whole connection.
        if buf.capacity() > BUF_KEPT {
            buf = Vec::with_capacity(BUF_START);
        }
        buf.clear();
        let mut close = false;
        let mut sent_ctl = 0;
        let mut joined: Option<(u64, Vec<u8>)> = None;
        while let Some(item) = items.pop_front() {
            match item {
                Item::Output { seq, bytes } => match joined.as_mut() {
                    Some((at, queued)) if *at + queued.len() as u64 == seq => queued.extend_from_slice(&bytes),
                    _ => {
                        if let Some((at, queued)) = joined.take() {
                            wire::put_output(&mut buf, at, &queued);
                        }
                        joined = Some((seq, bytes));
                    }
                },
                Item::Ctl { json, after } => {
                    if let Some((at, queued)) = joined.take() {
                        wire::put_output(&mut buf, at, &queued);
                    }
                    if let (Some(at), Some(after)) = (cursor.as_mut(), after) {
                        log_lines(&shared, at, Some(after), usize::MAX, &mut buf);
                        if *at < after {
                            // A line before it is still being written: it never overtakes the
                            // line, and what came after it waits too. A connection that is to
                            // close closes now; the next one has it all again, in order.
                            if items.iter().any(|item| matches!(item, Item::Close)) {
                                close = true;
                                break;
                            }
                            waiting.push_back(Item::Ctl { json, after: Some(after) });
                            waiting.append(&mut items);
                            break;
                        }
                    }
                    wire::put_control(&mut buf, &json);
                    sent_ctl += json.len();
                }
                Item::StartLog(from) => cursor = Some(from),
                Item::Close => {
                    close = true;
                    break;
                }
            }
        }
        if let Some((at, queued)) = joined.take() {
            wire::put_output(&mut buf, at, &queued);
        }
        if let (Some(at), false) = (cursor.as_mut(), close) {
            if log_lines(&shared, at, None, LOG_BATCH, &mut buf) {
                out.poke();
            }
        }
        if !buf.is_empty() && (write.write_all(&buf).is_err() || write.flush().is_err()) {
            close = true;
        }
        if close {
            wire.close();
            break;
        }
        // Includes controls parked in `waiting` and a write blocked on the connection.
        out.lock().ctl_bytes -= sent_ctl;
    }
}

/// Encodes the log's entries from `cursor` up to `until` (or its end), at most about `budget`
/// bytes of them, and moves the cursor; whether more are there.
fn log_lines(shared: &Shared, cursor: &mut u64, until: Option<u64>, budget: usize, buf: &mut Vec<u8>) -> bool {
    let inner = shared.lock();
    let log = &inner.log;
    let Some(first) = log.entries.front().map(|line| line.seq) else {
        *cursor = (*cursor).max(log.next);
        return false;
    };
    *cursor = (*cursor).max(first);
    let mut end = until.unwrap_or(log.next).min(log.next);
    if let Some(writing) = log.writing {
        end = end.min(writing);
    }
    let mut spent = 0;
    while *cursor < end {
        if spent >= budget {
            return true;
        }
        let Some(line) = log.entries.get((*cursor - first) as usize) else {
            break;
        };
        spent += Log::size(line);
        wire::put_line(buf, line);
        *cursor += 1;
    }
    false
}

fn read_loop(shared: &Arc<Shared>, reader: &mut wire::Reader<Box<dyn Read + Send>>, me: &Attached) {
    loop {
        let msg = match reader.message() {
            Ok(Some(msg)) => msg,
            _ => return,
        };
        if !shared.lock().ctl.as_ref().is_some_and(|ctl| ctl.epoch == me.epoch) {
            return;
        }
        match msg {
            Msg::Input { op, bytes, note } => input(shared, me, op, bytes, note),
            Msg::Control(json) => match proto::parse(&json) {
                Ok(ctl) => control(shared, me, ctl),
                Err(Bad::Unknown { op: Some(op) }) => me.out.ctl(&Ctl::Failed { op, code: "unsupported".into() }, None),
                Err(Bad::Malformed { op: Some(op) }) => me.out.ctl(&Ctl::Failed { op, code: "malformed".into() }, None),
                Err(_) => {}
            },
            Msg::Output { .. } => me.out.ctl(&Ctl::Unsupported { kind: wire::OUTPUT }, None),
            Msg::Line(_) => me.out.ctl(&Ctl::Unsupported { kind: wire::LINE }, None),
            Msg::Unknown { kind } => me.out.ctl(&Ctl::Unsupported { kind }, None),
        }
    }
}

/// Settles an op and tells its controller, when that one still holds the holder.
fn answer(shared: &Shared, inner: &mut Inner, epoch: u64, cid: u64, op: u64, result: Result<Value, String>) {
    let (record, ctl) = match result {
        Ok(value) => (Answer::Done(value.clone()), Ctl::Done { op, result: value }),
        Err(code) => (Answer::Failed(code.clone()), Ctl::Failed { op, code }),
    };
    if matches!(&record, Answer::Failed(code) if code == "full") {
        inner.ledger.refuse(cid, op);
    } else {
        inner.ledger.settle(cid, op, record);
    }
    let after = (shared.cfg.kind == Kind::Pipe).then_some(inner.log.next);
    if let Some(controller) = inner.ctl.as_ref().filter(|c| c.epoch == epoch) {
        controller.out.ctl(&ctl, after);
    }
}

/// Looks an op up in the ledger: `true` when it is new and is to be done now.
fn begin(shared: &Shared, inner: &mut Inner, me: &Attached, op: u64, hash: [u8; 32], urgent: bool) -> bool {
    let after = (shared.cfg.kind == Kind::Pipe).then_some(inner.log.next);
    let ctl = match inner.ledger.begin(me.cid, op, hash, urgent) {
        Seen::New => return true,
        Seen::Again(Answer::Pending) => return false,
        Seen::Again(Answer::Done(result)) => Ctl::Done { op, result },
        Seen::Again(Answer::Failed(code)) => Ctl::Failed { op, code },
        Seen::Conflict => Ctl::Failed { op, code: "conflict".into() },
        Seen::Settled => Ctl::Failed { op, code: "settled".into() },
        Seen::Full => Ctl::Failed { op, code: "full".into() },
    };
    me.out.ctl(&ctl, after);
    false
}

/// Whether `me` still holds the holder: checked under the lock each op begins under, so that a
/// takeover between the read of an op and its start fences it.
fn owns(inner: &Inner, me: &Attached) -> bool {
    inner.ctl.as_ref().is_some_and(|ctl| ctl.epoch == me.epoch)
}

fn input(shared: &Arc<Shared>, me: &Attached, op: u64, bytes: Vec<u8>, note: Option<Vec<u8>>) {
    let mut inner = shared.lock();
    if !owns(&inner, me) {
        return;
    }
    let pipe = shared.cfg.kind == Kind::Pipe;
    let hash = ledger::hash(&[b"input", &bytes, &[note.is_some() as u8], note.as_deref().unwrap_or_default()]);
    if !begin(shared, &mut inner, me, op, hash, false) {
        return;
    }
    if pipe && bytes.len() > wire::LINE_CAP {
        return answer(shared, &mut inner, me.epoch, me.cid, op, Err("too-large".into()));
    }
    if note.as_ref().is_some_and(|note| note.len() > wire::NOTE_CAP) {
        return answer(shared, &mut inner, me.epoch, me.cid, op, Err("too-large".into()));
    }
    if !pipe && note.as_ref().is_some_and(|note| serde_json::from_slice::<Owner>(note).is_err()) {
        return answer(shared, &mut inner, me.epoch, me.cid, op, Err("malformed".into()));
    }
    if pipe && bytes.contains(&b'\n') {
        return answer(shared, &mut inner, me.epoch, me.cid, op, Err("malformed".into()));
    }
    // One input larger than the bound is taken alone, never refused for good.
    let size = bytes.len() + note.as_ref().map_or(0, Vec::len);
    if inner.queued_in > 0 && inner.queued_in + size > INPUT_CAP {
        return answer(shared, &mut inner, me.epoch, me.cid, op, Err("full".into()));
    }
    let job = Job::Data { epoch: me.epoch, cid: me.cid, op, bytes, note };
    let sent = inner.input.as_ref().is_some_and(|input| input.send(job).is_ok());
    if sent {
        inner.queued_in += size;
    } else {
        answer(shared, &mut inner, me.epoch, me.cid, op, Err("closed".into()));
    }
}

fn control(shared: &Arc<Shared>, me: &Attached, ctl: Ctl) {
    let mut inner = shared.lock();
    if !owns(&inner, me) {
        return;
    }
    let pty = shared.cfg.kind == Kind::Pty;
    // Requests without side effects are answered again, never recorded.
    match &ctl {
        Ctl::Snapshot { op } => {
            let result = if !pty {
                Err("unsupported".to_string())
            } else {
                snapshot(&mut inner).ok_or_else(|| "degraded".to_string()).map(|screen| json!(screen))
            };
            let op = *op;
            let reply = match result {
                Ok(result) => Ctl::Done { op, result },
                Err(code) => Ctl::Failed { op, code },
            };
            me.out.ctl(&reply, None);
            return;
        }
        Ctl::History { op, before, max_lines } => {
            let op = *op;
            let (before, max_lines) = (*before, (*max_lines as usize).min(HISTORY_MAX));
            let read = match inner.model.as_mut() {
                Some(model) if pty => Some(catch_unwind(AssertUnwindSafe(|| model.history(before, max_lines)))),
                _ => None,
            };
            let reply = match read {
                // The lines moved into the reply, not copied (a history is up to megabytes).
                Some(Ok((first, lines))) => {
                    let mut result = serde_json::Map::new();
                    result.insert("first".into(), Value::from(first));
                    result.insert("lines".into(), Value::Array(lines.into_iter().map(Value::String).collect()));
                    Ctl::Done { op, result: Value::Object(result) }
                }
                // A model that failed is let go, as a snapshot's is.
                Some(Err(_)) => {
                    degrade(&mut inner);
                    Ctl::Failed { op, code: "degraded".into() }
                }
                None => Ctl::Failed { op, code: if pty { "degraded" } else { "unsupported" }.into() },
            };
            me.out.ctl(&reply, None);
            return;
        }
        Ctl::Status { op } => {
            let result = status(shared, &inner);
            me.out.ctl(&Ctl::Done { op: *op, result }, None);
            return;
        }
        Ctl::Trace { op } => {
            let result = json!({ "events": inner.trace.events() });
            me.out.ctl(&Ctl::Done { op: *op, result }, None);
            return;
        }
        _ => {}
    }
    let Some(op) = ctl.op() else {
        return;
    };
    let hash = ledger::hash(&[b"control", &ctl.to_json()]);
    let urgent = matches!(ctl, Ctl::Kill { .. } | Ctl::Release { .. } | Ctl::Detach { .. });
    if !begin(shared, &mut inner, me, op, hash, urgent) {
        return;
    }
    let (epoch, cid) = (me.epoch, me.cid);
    let result: Result<Value, String> = match ctl {
        Ctl::Start { .. } => start_child(shared, &mut inner),
        Ctl::Feed { data, .. } if pty => {
            match base64::engine::general_purpose::STANDARD.decode(data) {
                Err(_) => Err("malformed".into()),
                Ok(bytes) if inner.queued_in > 0 && inner.queued_in + bytes.len() > INPUT_CAP => Err("full".into()),
                Ok(bytes) => {
                    inner.queued_in += bytes.len();
                    pty_output(&mut inner, &bytes);
                    if std::mem::take(&mut inner.trim_wake) {
                        shared.wake.notify_all();
                    }
                    inner.queued_in -= bytes.len();
                    Ok(json!({ "seq": inner.seq }))
                }
            }
        }
        Ctl::Resize { cols, rows, .. } if pty => {
            if proto::size_ok(cols, rows) {
                resize(&mut inner, cols, rows)
            } else {
                Err("malformed".into())
            }
        }
        Ctl::Checkpoint { schema, covers, blob, .. } if !pty => checkpoint(&mut inner, schema, covers, blob),
        Ctl::SetIntent { intent, .. } => {
            inner.intent = intent;
            save(shared, &mut inner);
            Ok(json!({}))
        }
        Ctl::SetMeta { tab, .. } => {
            inner.tab = tab;
            save(shared, &mut inner);
            Ok(json!({}))
        }
        // Windows: a console's Ctrl+C is typed into it, as a terminal's key would be; ConPTY
        // makes it the console's control event.
        // It is the controller's input: fenced and bounded as typed input is, answered once
        // written.
        #[cfg(windows)]
        Ctl::Signal { signal, .. } if pty && signal == "INT" => {
            if inner.exit.is_some() {
                Err("exited".into())
            } else if inner.queued_in > 0 && inner.queued_in + 1 > INPUT_CAP {
                Err("full".into())
            } else {
                let job = Job::Data { epoch, cid, op, bytes: vec![0x03], note: None };
                if inner.input.as_ref().is_some_and(|input| input.send(job).is_ok()) {
                    inner.queued_in += 1;
                    return;
                }
                Err("exited".into())
            }
        }
        Ctl::Signal { signal, .. } => match inner.tree.clone() {
            Some(tree) if inner.exit.is_none() => {
                let group = inner.pty.as_ref().and_then(|pty| pty.foreground());
                tree.signal(&signal, group).map(|()| json!({})).map_err(|error| {
                    if error.kind() == io::ErrorKind::Unsupported { "unsupported" } else { "signal" }.to_string()
                })
            }
            _ => Err("exited".into()),
        },
        Ctl::Kill { grace_ms, .. } => {
            inner.kill_waiters.push((epoch, cid, op));
            if !inner.killing {
                inner.killing = true;
                let grace = if grace_ms == 0 { KILL_GRACE } else { Duration::from_millis(grace_ms).min(KILL_GRACE_MAX) };
                let killer = Arc::clone(shared);
                let spawned = thread::Builder::new().name("hold-kill".into()).spawn(move || {
                    let stragglers = end_tree(&killer, grace);
                    let mut inner = killer.lock();
                    for (epoch, cid, op) in std::mem::take(&mut inner.kill_waiters) {
                        answer(&killer, &mut inner, epoch, cid, op, Ok(json!({ "stragglers": stragglers })));
                    }
                    inner.finishing = Some(Instant::now());
                    killer.wake.notify_all();
                });
                if spawned.is_err() {
                    inner.killing = false;
                    inner.kill_waiters.retain(|w| w.2 != op);
                    Err("thread".to_string())
                } else {
                    return;
                }
            } else {
                return;
            }
        }
        Ctl::CloseInput { .. } if !pty => {
            let sent = inner.input.as_ref().is_some_and(|input| input.send(Job::Close { epoch, cid, op }).is_ok());
            if sent {
                return;
            }
            Err("closed".into())
        }
        Ctl::Release { .. } => {
            if inner.state == State::Running {
                Err("running".into())
            } else {
                inner.finishing = Some(Instant::now());
                shared.wake.notify_all();
                Ok(json!({}))
            }
        }
        Ctl::Detach { intent, .. } => {
            inner.intent = intent;
            save(shared, &mut inner);
            answer(shared, &mut inner, epoch, cid, op, Ok(json!({})));
            match inner.ctl.take() {
                Some(ctl) if ctl.epoch == epoch => {
                    inner.lost_at = Some(Instant::now());
                    ctl.close();
                }
                other => inner.ctl = other,
            }
            me.out.close();
            inner.trace.note("detach", epoch);
            shared.wake.notify_all();
            return;
        }
        _ => Err("unsupported".into()),
    };
    answer(shared, &mut inner, epoch, cid, op, result);
}

fn snapshot(inner: &mut Inner) -> Option<crate::proto::Screen> {
    let model = inner.model.as_mut()?;
    match catch_unwind(AssertUnwindSafe(|| model.snapshot())) {
        Ok(screen) => Some(screen),
        Err(_) => {
            degrade(inner);
            None
        }
    }
}

fn degrade(inner: &mut Inner) {
    inner.model = None;
    inner.degraded = true;
    inner.trace.note("degraded", inner.seq);
    if let Some(ctl) = inner.ctl.as_ref() {
        ctl.out.ctl(&Ctl::Degraded { what: "model".into() }, None);
    }
}

fn resize(inner: &mut Inner, cols: u16, rows: u16) -> Result<Value, String> {
    if let Some(model) = inner.model.as_mut() {
        if catch_unwind(AssertUnwindSafe(|| model.resize(cols, rows))).is_err() {
            degrade(inner);
        }
    }
    if let Some(pty) = inner.pty.as_ref() {
        if let Err(error) = pty.resize(cols, rows) {
            inner.trace.error("resize", 0, &error);
            return Err("resize".into());
        }
    }
    inner.cols = cols;
    inner.rows = rows;
    Ok(json!({ "seq": inner.seq }))
}

fn checkpoint(inner: &mut Inner, schema: u32, covers: u64, blob: String) -> Result<Value, String> {
    let log = &mut inner.log;
    let previous = log.checkpoint.as_ref().map_or(0, |c| c.1);
    if covers < previous || covers > log.last() {
        return Err("stale".into());
    }
    while log.entries.front().is_some_and(|line| line.seq <= covers) {
        if let Some(line) = log.entries.pop_front() {
            log.bytes -= Log::size(&line);
        }
    }
    // Lines lost before what the checkpoint covers are no gap any more.
    if log.lost.is_some_and(|through| through <= covers) {
        log.lost = None;
    }
    log.checkpoint = Some((schema, covers, blob));
    Ok(json!({ "covers": covers }))
}

fn status(shared: &Shared, inner: &Inner) -> Value {
    let cfg = &shared.cfg;
    let high = inner.ctl.as_ref().map_or(0, |ctl| ctl.out.high.load(Ordering::Relaxed));
    json!({
        "proto": [proto::PROTO_MIN, proto::PROTO_MAX],
        "build": cfg.build,
        "epoch": inner.epoch,
        "intent": inner.intent,
        "tied": cfg.tied,
        "state": inner.state,
        "degraded": inner.degraded,
        "uptimeMs": shared.started.elapsed().as_millis() as u64,
        "bytesIn": inner.stats.bytes_in,
        "bytesOut": inner.stats.bytes_out,
        "lines": inner.stats.lines,
        "seq": if cfg.kind == Kind::Pty { inner.seq } else { inner.log.last() },
        "logBytes": inner.log.bytes,
        "queueHigh": high,
        "memory": memory(),
    })
}

/// The holder's peak resident memory, in bytes.
fn memory() -> u64 {
    #[cfg(unix)]
    {
        // SAFETY: getrusage fills a plain struct.
        let mut usage: libc::rusage = unsafe { std::mem::zeroed() };
        // SAFETY: as above.
        if unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut usage) } == 0 {
            let max = usage.ru_maxrss.max(0) as u64;
            // macOS counts bytes, Linux kilobytes.
            return if cfg!(target_os = "macos") { max } else { max * 1024 };
        }
        0
    }
    #[cfg(not(unix))]
    {
        0
    }
}

/// What a started child hands the holder.
struct Started {
    pid: u32,
    tree: Arc<Tree>,
    sink: Box<dyn Write + Send>,
    readers: Vec<(Source, Option<Dir>)>,
    pty: Option<Box<dyn PtyControl>>,
}

fn spawn_child(kind: Kind, spawn: &Spawn) -> io::Result<Started> {
    Ok(match kind {
        Kind::Pty => {
            let child = child::spawn_pty(spawn)?;
            Started {
                pid: child.pid,
                tree: Arc::new(child.tree),
                sink: child.writer,
                readers: vec![(child.reader, None)],
                pty: Some(child.control),
            }
        }
        Kind::Pipe => {
            let child = child::spawn_pipe(spawn)?;
            Started {
                pid: child.pid,
                tree: Arc::new(child.tree),
                sink: child.stdin,
                readers: vec![(child.stdout, Some(Dir::Stdout)), (child.stderr, Some(Dir::Stderr))],
                pty: None,
            }
        }
    })
}

fn start_child(shared: &Arc<Shared>, inner: &mut Inner) -> Result<Value, String> {
    // A holder on its way out (a `Release` before any `Start`) starts nothing it would leave.
    if inner.killing || inner.finishing.is_some() || shared.stopping.load(Ordering::SeqCst) {
        return Err("ending".into());
    }
    if inner.state != State::Pending {
        return Ok(json!({ "child": inner.pid }));
    }
    let Some(spawn) = inner.spawn.take() else {
        return Err("spawn".into());
    };
    // The child is started by the thread that then waits for it, which lives as long as it does:
    // on Linux a child's parent-death signal follows the thread that started it, not the process.
    let (told, heard) = mpsc::sync_channel::<io::Result<Started>>(1);
    let (kind, waiter_shared) = (shared.cfg.kind, Arc::clone(shared));
    let spawned = thread::Builder::new().name("hold-wait".into()).spawn(move || {
        let started = spawn_child(kind, &spawn);
        drop(spawn);
        let tree = started.as_ref().ok().map(|started| Arc::clone(&started.tree));
        let _ = told.send(started);
        if let Some(tree) = tree {
            waiter(waiter_shared, tree);
        }
    });
    if let Err(error) = spawned {
        inner.trace.error("thread", 0, &error);
        return Err("thread".into());
    }
    let started = match heard.recv() {
        Ok(Ok(started)) => started,
        Ok(Err(error)) => {
            inner.trace.error("spawn", 0, &error);
            return Err("spawn".into());
        }
        Err(_) => return Err("spawn".into()),
    };
    let Started { pid, tree, sink, readers, pty } = started;
    let (tx, rx) = mpsc::channel::<Job>();
    inner.pty = pty.map(Arc::from);
    inner.pid = Some(pid);
    inner.tree = Some(Arc::clone(&tree));
    inner.input = Some(tx);
    inner.state = State::Running;
    inner.open_readers = readers.len();
    save(shared, inner);
    let mut threads: Vec<(&str, Task)> = Vec::new();
    for (read, dir) in readers {
        let shared = Arc::clone(shared);
        match dir {
            None => threads.push(("hold-pty", Box::new(move || pty_reader(shared, read)))),
            Some(dir) => threads.push(("hold-pipe", Box::new(move || pipe_reader(shared, read, dir)))),
        }
    }
    let input_shared = Arc::clone(shared);
    threads.push(("hold-input", Box::new(move || input_thread(input_shared, rx, sink))));
    for (name, run) in threads {
        if let Err(error) = thread::Builder::new().name(name.into()).spawn(run) {
            // Without its threads the child can't be held: it is ended at once.
            inner.trace.error("thread", 0, &error);
            tree.kill();
            return Err("thread".into());
        }
    }
    inner.trace.note("started", pid as u64);
    Ok(json!({ "child": pid }))
}

fn pty_reader(shared: Arc<Shared>, mut read: Box<dyn Read + Send>) {
    let mut buf = vec![0u8; READ_CHUNK];
    // OSC 7501 is cut out before the model sees the output (CONTRACT.md §10, "Program status"),
    // on Unix alone: on Windows the terminal stays as it was.
    let mut scanner = cfg!(unix).then(status::Scanner::default);
    loop {
        let n = match read.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        let bytes = &buf[..n];
        let mut inner = shared.lock();
        match scanner.as_mut() {
            Some(scanner) => scanned_output(&mut inner, scanner, bytes),
            None => pty_output(&mut inner, bytes),
        }
        if std::mem::take(&mut inner.trim_wake) {
            shared.wake.notify_all();
        }
    }
    let mut inner = shared.lock();
    if let Some(rest) = scanner.as_mut().map(status::Scanner::flush).filter(|rest| !rest.is_empty()) {
        pty_output(&mut inner, rest);
    }
    inner.open_readers = inner.open_readers.saturating_sub(1);
    shared.wake.notify_all();
}

/// A read of the PTY less its OSC 7501 sequences: the question answered where it was asked, before
/// the model answers anything after it (Claude Code takes the terminal for one that speaks it only
/// when this answer comes before its device query's), and a report kept and told.
fn scanned_output(inner: &mut Inner, scanner: &mut status::Scanner, bytes: &[u8]) {
    let mut pieces = Vec::new();
    scanner.scan(bytes, &mut pieces);
    for piece in pieces {
        match piece {
            Piece::Out(bytes) => pty_output(inner, bytes),
            Piece::Asked => answer_program(inner),
            Piece::Report(status) => {
                let said = (status.state != status::State::Clear).then_some(status);
                set_program(inner, said);
            }
        }
    }
    program_left(inner);
}

/// The answer to OSC 7501's question, queued for the child as the model's answers are.
fn answer_program(inner: &mut Inner) {
    let size = status::ANSWER.len();
    if inner.queued_in + size > INPUT_CAP {
        return;
    }
    if let Some(input) = inner.input.as_ref() {
        if input.send(Job::Raw(status::ANSWER.to_vec())).is_ok() {
            inner.queued_in += size;
        }
    }
}

/// What the program says of itself now; the controller is told of a change.
fn set_program(inner: &mut Inner, program: Option<Status>) {
    if inner.program == program {
        return;
    }
    inner.program = program;
    if let Some(ctl) = inner.ctl.as_ref() {
        ctl.out.ctl(&program_ctl(inner.program.as_ref()), None);
    }
}

/// What the program said goes once the shell holds the terminal again: a program that ended
/// without taking it back (Codex says nothing as it ends) said it of itself alone.
fn program_left(inner: &mut Inner) {
    if inner.program.is_none() {
        return;
    }
    let (Some(pty), Some(shell)) = (inner.pty.as_ref(), inner.pid.and_then(|pid| i32::try_from(pid).ok())) else {
        return;
    };
    if pty.foreground() == Some(shell) {
        set_program(inner, None);
    }
}

fn program_ctl(program: Option<&Status>) -> Ctl {
    match program {
        Some(status) => Ctl::Program {
            state: status.state.word().into(),
            kind: status.wait.map(|wait| wait.word().into()),
            app: status.app.clone(),
        },
        None => Ctl::Program { state: status::State::Clear.word().into(), kind: None, app: None },
    }
}

/// PTY and synthetic output share one stream, model and history, under the same lock.
fn pty_output(inner: &mut Inner, bytes: &[u8]) {
    inner.stats.bytes_out += bytes.len() as u64;
    let from = inner.seq;
    let mut fed = None;
    match inner.model.as_mut().map(|model| catch_unwind(AssertUnwindSafe(|| model.feed(bytes)))) {
        Some(Ok(result)) => fed = Some(result),
        Some(Err(_)) => degrade(inner),
        None => {}
    }
    inner.seq += bytes.len() as u64;
    let now = Instant::now();
    inner.out_at = Some(now);
    if inner.trimmed {
        inner.trimmed = false;
        inner.trim_wake = true;
    }
    // Looked at for a controller alone, at most every `FG_EVERY`: a read is often under a
    // kilobyte, and the look is a system call.
    if inner.ctl.is_some() && inner.fg_at.is_none_or(|at| now.duration_since(at) >= FG_EVERY) {
        if let Some(pty) = inner.pty.as_ref() {
            inner.fg_at = Some(now);
            let fg = pty.foreground();
            if fg != inner.fg {
                inner.fg = fg;
                if let (Some(pgid), Some(ctl)) = (fg, inner.ctl.as_ref()) {
                    ctl.out.ctl(&Ctl::Fg { pgid }, None);
                }
            }
        }
    }
    let resync = fed.as_ref().is_some_and(|fed| fed.resync);
    if let Some(out) = inner.ctl.as_ref().map(|ctl| Arc::clone(&ctl.out)) {
        let to = inner.seq;
        if let Err(dropped) = out.output(from, bytes) {
            inner.trace.note("gap", to - dropped);
            let screen = snapshot(inner);
            out.ctl(&Ctl::Gap { from: dropped, to, screen }, None);
        } else if resync {
            let screen = snapshot(inner);
            out.ctl(&Ctl::Gap { from: to, to, screen }, None);
        }
    }
    // A child that reads none of the answers it asks for gets no more past `INPUT_CAP`.
    let replies = fed.map(|fed| fed.replies).filter(|r| !r.is_empty() && inner.queued_in + r.len() <= INPUT_CAP);
    if let (Some(replies), Some(input)) = (replies, inner.input.as_ref()) {
        let size = replies.len();
        if input.send(Job::Raw(replies)).is_ok() {
            inner.queued_in += size;
        }
    }
}

fn pipe_reader(shared: Arc<Shared>, mut read: Box<dyn Read + Send>, dir: Dir) {
    let mut buf = vec![0u8; READ_CHUNK];
    let mut line = Vec::new();
    // A line that reached `LINE_CAP` goes at once, cut, so that a child that wrote that much and
    // waits is never waited on; the rest of it, up to its newline, is dropped.
    let mut skipping = false;
    // Bytes read and not yet counted (a read without a line's end takes no lock).
    let mut uncounted = 0u64;
    loop {
        let n = match read.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        };
        uncounted += n as u64;
        let mut rest = &buf[..n];
        let mut lines = Vec::new();
        loop {
            let newline = rest.iter().position(|&b| b == b'\n');
            if !skipping {
                let mut cut = false;
                take_upto(&mut line, &rest[..newline.unwrap_or(rest.len())], &mut cut);
                if cut {
                    lines.push((std::mem::take(&mut line), wire::LINE_CUT));
                    skipping = true;
                }
            }
            let Some(at) = newline else {
                break;
            };
            if skipping {
                skipping = false;
            } else {
                lines.push((std::mem::take(&mut line), 0));
            }
            rest = &rest[at + 1..];
        }
        if !lines.is_empty() {
            let mut inner = shared.lock();
            inner.stats.bytes_out += std::mem::take(&mut uncounted);
            for (bytes, flags) in lines {
                append(&mut inner, Line { seq: 0, dir, flags, bytes, note: None, op: 0, written: 0 });
            }
        }
    }
    let mut inner = shared.lock();
    inner.stats.bytes_out += uncounted;
    if !line.is_empty() && !skipping {
        append(&mut inner, Line { seq: 0, dir, flags: wire::LINE_EOF, bytes: line, note: None, op: 0, written: 0 });
    }
    inner.open_readers = inner.open_readers.saturating_sub(1);
    shared.wake.notify_all();
}

/// Adds to a line up to `LINE_CAP`, marking it cut once it reaches that: a line of the cap's length
/// whose newline hasn't come yet goes at once, and so is cut whenever its newline comes.
fn take_upto(line: &mut Vec<u8>, bytes: &[u8], cut: &mut bool) {
    let room = wire::LINE_CAP - line.len();
    if bytes.len() >= room {
        line.extend_from_slice(&bytes[..room]);
        *cut = true;
    } else {
        line.extend_from_slice(bytes);
    }
}

/// Appends a log entry, its seq the next one; past `LOG_CAP` the oldest go (CONTRACT.md §11).
fn append(inner: &mut Inner, mut line: Line) -> u64 {
    let log = &mut inner.log;
    line.seq = log.next;
    log.next += 1;
    log.bytes += Log::size(&line);
    let seq = line.seq;
    log.entries.push_back(line);
    inner.stats.lines += 1;
    let mut lost = None;
    while log.bytes > LOG_CAP && log.entries.len() > 1 {
        let Some(old) = log.entries.pop_front() else {
            break;
        };
        log.bytes -= Log::size(&old);
        lost = Some(old.seq);
    }
    if let Some(through) = lost {
        log.lost = Some(through);
        inner.trace.note("loglost", through);
        if let Some(ctl) = inner.ctl.as_ref() {
            ctl.out.ctl(&Ctl::LogLost { through }, Some(inner.log.next));
        }
    }
    if let Some(ctl) = inner.ctl.as_ref() {
        ctl.out.poke();
    }
    seq
}

fn input_thread(shared: Arc<Shared>, rx: mpsc::Receiver<Job>, sink: Box<dyn Write + Send>) {
    let pipe = shared.cfg.kind == Kind::Pipe;
    let mut sink = Some(sink);
    for job in rx {
        match job {
            Job::Raw(bytes) => {
                shared.lock().queued_in -= bytes.len();
                if let Some(sink) = sink.as_mut() {
                    let _ = sink.write_all(&bytes).and_then(|()| sink.flush());
                }
            }
            Job::Close { epoch, cid, op } => {
                let mut inner = shared.lock();
                if inner.fenced.contains(&epoch) {
                    inner.ledger.settle(cid, op, Answer::Failed("fenced".into()));
                    inner.trace.note("fenced", op);
                    continue;
                }
                sink = None;
                answer(&shared, &mut inner, epoch, cid, op, Ok(json!({})));
            }
            Job::Data { epoch, cid, op, mut bytes, note } => {
                // Checked as it came in (`input`).
                let owner = note.as_deref().filter(|_| !pipe).and_then(|note| serde_json::from_slice::<Owner>(note).ok());
                let seq = {
                    let mut inner = shared.lock();
                    inner.queued_in -= bytes.len() + note.as_ref().map_or(0, Vec::len);
                    if inner.fenced.contains(&epoch) {
                        // A takeover came after it: it never reaches the log or the child.
                        inner.ledger.settle(cid, op, Answer::Failed("fenced".into()));
                        inner.trace.note("fenced", op);
                        continue;
                    }
                    if sink.is_none() {
                        answer(&shared, &mut inner, epoch, cid, op, Err("closed".into()));
                        continue;
                    }
                    if pipe {
                        let line = Line { seq: 0, dir: Dir::Written, flags: 0, bytes: bytes.clone(), note, op, written: 0 };
                        let seq = append(&mut inner, line);
                        inner.log.writing = Some(seq);
                        Some(seq)
                    } else {
                        None
                    }
                };
                if pipe {
                    bytes.push(b'\n');
                }
                // A chat's line, once begun, goes whole: half a line would be the child's to
                // misread. A terminal's input stops at the step a takeover came before.
                let (written, whole) = match (sink.as_mut(), owner.as_ref()) {
                    (Some(sink), Some(owner)) => write_owned(&shared, epoch, sink.as_mut(), &bytes, owner),
                    (Some(sink), None) if pipe => write_counting(sink.as_mut(), &bytes),
                    (Some(sink), None) => write_steps(&shared, epoch, sink.as_mut(), &bytes),
                    (None, _) => (0, false),
                };
                let mut inner = shared.lock();
                inner.stats.bytes_in += written as u64;
                let mut result = json!({ "written": written, "whole": whole });
                if let Some(seq) = seq {
                    if let Some(line) = inner.log.get_mut(seq) {
                        line.written = written as u64;
                    }
                    inner.log.writing = None;
                    result["seq"] = json!(seq);
                    if let Some(ctl) = inner.ctl.as_ref() {
                        ctl.out.poke();
                    }
                }
                answer(&shared, &mut inner, epoch, cid, op, Ok(result));
            }
        }
    }
}

/// `write_counting` in steps of `INPUT_STEP`, each only while no takeover fenced `epoch`.
fn write_steps(shared: &Shared, epoch: u64, sink: &mut (dyn Write + Send), bytes: &[u8]) -> (usize, bool) {
    let mut done = 0;
    for step in bytes.chunks(INPUT_STEP) {
        if shared.lock().fenced.contains(&epoch) {
            return (done, false);
        }
        let (written, whole) = write_counting(sink, step);
        done += written;
        if !whole {
            return (done, false);
        }
    }
    (done, true)
}

/// `write_steps` for an input meant for `owner` alone: once another program holds the terminal
/// (its shell again) the rest is dropped, and what of it the terminal still held unread with it. A
/// terminal that takes nothing more is waited for here, not in a write, so that no step still
/// waiting as its owner ends goes to the shell.
fn write_owned(shared: &Shared, epoch: u64, sink: &mut (dyn Write + Send), bytes: &[u8], owner: &Owner) -> (usize, bool) {
    let mut done = 0;
    let mut waited = false;
    for step in bytes.chunks(OWNED_STEP) {
        loop {
            let pty = {
                let inner = shared.lock();
                if inner.fenced.contains(&epoch) {
                    return (done, false);
                }
                inner.pty.clone()
            };
            let Some(pty) = pty else {
                return (done, false);
            };
            if !owns_terminal(pty.as_ref(), owner) {
                if done > 0 || waited {
                    pty.drop_unread();
                }
                shared.lock().trace.note("not-its-owner", done as u64);
                return (done, false);
            }
            if pty.room(ROOM_WAIT) {
                break;
            }
            waited = true;
        }
        let (written, whole) = write_counting(sink, step);
        done += written;
        if !whole {
            return (done, false);
        }
    }
    (done, true)
}

/// Whether `owner` still holds the terminal; can't be told: not.
#[cfg(unix)]
fn owns_terminal(pty: &dyn PtyControl, owner: &Owner) -> bool {
    pty.foreground().and_then(|group| u32::try_from(group).ok()) == Some(owner.pid)
}

/// Windows has no foreground group: the shell waits for the program it started, so it takes the
/// input once that very process ended.
#[cfg(not(unix))]
fn owns_terminal(_pty: &dyn PtyControl, owner: &Owner) -> bool {
    owner.stamp.is_some() && meta::stamp(owner.pid).ok().flatten() == owner.stamp
}

/// Writes all it can: how many bytes went, and whether all did.
fn write_counting(sink: &mut (dyn Write + Send), bytes: &[u8]) -> (usize, bool) {
    let mut done = 0;
    while done < bytes.len() {
        match sink.write(&bytes[done..]) {
            Ok(0) => break,
            Ok(n) => done += n,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => break,
        }
    }
    let flushed = sink.flush().is_ok();
    (done, done == bytes.len() && flushed)
}

/// Waits for the child's end and tells it (CONTRACT.md §8): once what it wrote before is read, or
/// after `DRAIN_WAIT` when a process left in its session still holds its output open. What
/// that one writes later still comes, after the end's seq.
fn waiter(shared: Arc<Shared>, tree: Arc<Tree>) {
    let exit = child::wait(&tree);
    let mut inner = shared.lock();
    inner.exit = Some(exit);
    // The output written before the end is read first, a moment at most: a process left in the
    // session may hold the terminal open.
    let deadline = Instant::now() + DRAIN_WAIT;
    while inner.open_readers > 0 {
        let left = deadline.saturating_duration_since(Instant::now());
        if left.is_zero() {
            break;
        }
        inner = shared.wake.wait_timeout(inner, left).unwrap_or_else(|p| p.into_inner()).0;
    }
    inner.state = State::Exited;
    inner.exited_at = Some(Instant::now());
    inner.exited_seq = if shared.cfg.kind == Kind::Pty { inner.seq } else { inner.log.last() };
    inner.input = None;
    // The end says it all: nothing the program said outlives it.
    inner.program = None;
    save(&shared, &mut inner);
    let seq = inner.exited_seq;
    let after = (shared.cfg.kind == Kind::Pipe).then_some(inner.log.next);
    if let Some(ctl) = inner.ctl.as_ref() {
        ctl.out.ctl(&Ctl::Exited { code: exit.code, signal: exit.signal, seq }, after);
    }
    inner.trace.note("exited", seq);
    shared.wake.notify_all();
}

/// Ends the child's whole tree: a hang-up, then `SIGTERM`, then after `grace` `SIGKILL`
/// (CONTRACT.md §8); the processes still there.
fn end_tree(shared: &Shared, grace: Duration) -> usize {
    let tree = shared.lock().tree.clone();
    let Some(tree) = tree else {
        return 0;
    };
    let gone = |within: Duration| {
        let deadline = Instant::now() + within;
        loop {
            let exited = shared.lock().exit.is_some();
            if exited && tree.members().is_empty() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(25));
        }
    };
    tree.hang_up();
    if gone(grace.min(Duration::from_millis(500))) {
        return 0;
    }
    tree.terminate();
    if gone(grace) {
        return 0;
    }
    tree.kill();
    gone(Duration::from_secs(2));
    tree.members().len()
}

fn supervise(shared: Arc<Shared>) {
    #[cfg(target_os = "linux")]
    let mut logind_at = Instant::now();
    let mut inner = shared.lock();
    loop {
        if shared.stopping.load(Ordering::SeqCst) {
            return;
        }
        let now = Instant::now();
        let mut next: Option<Instant> = None;
        let mut soonest = |at: Instant| next = Some(next.map_or(at, |n: Instant| n.min(at)));
        if let Some(at) = inner.finishing {
            if inner.ctl.is_none() || now >= at + CLOSE_WAIT {
                break;
            }
            soonest(at + CLOSE_WAIT);
        }
        // A quiet terminal's model gives back what it keeps for scrolling.
        if !inner.trimmed {
            match inner.out_at {
                Some(at) if now >= at + QUIET_TRIM => trim(&mut inner),
                Some(at) => soonest(at + QUIET_TRIM),
                None => {}
            }
        }
        let free = inner.ctl.is_none();
        let since = inner.lost_at;
        match inner.state {
            State::Pending => {
                if now >= inner.ready_at + START_WAIT {
                    break;
                }
                soonest(inner.ready_at + START_WAIT);
            }
            State::Running if free && !inner.killing => {
                if inner.intent == Intent::End {
                    let at = since.unwrap_or(now) + GRACE_END;
                    if now >= at {
                        drop(inner);
                        end_child(&shared);
                        inner = shared.lock();
                        continue;
                    }
                    soonest(at);
                }
                #[cfg(target_os = "linux")]
                if let Some(id) = shared.logind.as_deref() {
                    if now >= logind_at + LOGIND_EVERY {
                        logind_at = now;
                        if logind_over(id) {
                            drop(inner);
                            end_child(&shared);
                            inner = shared.lock();
                            continue;
                        }
                    }
                    soonest(logind_at + LOGIND_EVERY);
                }
            }
            State::Running => {}
            State::Exited if free => {
                let keep = if inner.intent == Intent::End { GRACE_END } else { KEEP_EXITED };
                let base = match (inner.exited_at, since) {
                    (Some(a), Some(b)) => a.max(b),
                    (a, b) => a.or(b).unwrap_or(now),
                };
                if now >= base + keep {
                    break;
                }
                soonest(base + keep);
            }
            State::Exited => {}
        }
        inner = match next {
            Some(at) => {
                let left = at.saturating_duration_since(Instant::now()).max(Duration::from_millis(10));
                shared.wake.wait_timeout(inner, left).unwrap_or_else(|p| p.into_inner()).0
            }
            None => shared.wake.wait(inner).unwrap_or_else(|p| p.into_inner()),
        };
    }
    drop(inner);
    finish(&shared);
}

/// The model trimmed (`Model::trim`) once the output was quiet `QUIET_TRIM`, and the allocator
/// asked to give the room back where it keeps it (glibc; macOS's gives it back with
/// `MallocSpaceEfficient`, which the launch sets).
fn trim(inner: &mut Inner) {
    inner.trimmed = true;
    if let Some(model) = inner.model.as_mut() {
        if catch_unwind(AssertUnwindSafe(|| model.trim())).is_err() {
            degrade(inner);
        }
    }
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    // SAFETY: asks glibc's allocator to give free memory back; nothing is passed.
    unsafe {
        libc::malloc_trim(0);
    }
}

/// Ends the child without a controller to tell (the grace under `end`, logind).
fn end_child(shared: &Arc<Shared>) {
    {
        let mut inner = shared.lock();
        if inner.killing {
            return;
        }
        inner.killing = true;
        inner.trace.note("grace", 0);
    }
    end_tree(shared, KILL_GRACE);
    let mut inner = shared.lock();
    inner.finishing = Some(Instant::now());
    shared.wake.notify_all();
}

#[cfg(target_os = "linux")]
fn logind_over(id: &str) -> bool {
    match std::fs::read_to_string(format!("/run/systemd/sessions/{id}")) {
        Ok(record) => record.lines().any(|line| line.trim() == "STATE=closing"),
        Err(error) => error.kind() == io::ErrorKind::NotFound,
    }
}

/// The holder ends: its meta goes, then the process (or, in-process, its threads).
fn finish(shared: &Arc<Shared>) {
    let cfg = &shared.cfg;
    let (tree, exited) = {
        let mut inner = shared.lock();
        inner.trace.note("finish", 0);
        if let Some(ctl) = inner.ctl.take() {
            ctl.close();
        }
        (inner.tree.clone(), inner.exit.is_some())
    };
    meta::remove_own(&cfg.dir, &cfg.id, std::process::id(), &shared.stamp);
    {
        // Under the lock `Handle::wait` checks it under, so that its wake isn't missed.
        let _inner = shared.lock();
        shared.stopping.store(true, Ordering::SeqCst);
        shared.wake.notify_all();
    }
    if let Some(tree) = tree {
        if exited {
            // What the ended child left in its session is hung up, as a terminal closing does.
            tree.hang_up_rest();
            if cfg.host == Host::InProcess {
                // In the app's own process the holder's threads wait on what those hold open
                // (the terminal, the pipes), and nothing else ends them: what didn't go at the
                // hang-up is ended, as a tab closing ends its tree.
                let _ = thread::Builder::new().name("hold-sweep".into()).spawn(move || {
                    thread::sleep(SWEEP_WAIT);
                    tree.kill();
                });
            }
        } else if cfg.host == Host::InProcess {
            tree.kill();
        }
    }
    if cfg.host == Host::InProcess {
        // The accept loop is woken by a connection of its own, which it drops.
        let _ = crate::link::dial(&cfg.endpoint);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        // Another holder bound under the same path since (a retried launch) keeps its socket.
        if std::fs::metadata(&cfg.endpoint).ok().map(|meta| meta.ino()) == shared.socket {
            let _ = std::fs::remove_file(&cfg.endpoint);
        }
    }
    if cfg.host == Host::Detached {
        std::process::exit(0);
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::client::{self, CallError, Client, Event, Hello};

    const WAIT: Duration = Duration::from_secs(10);

    fn holder(kind: Kind) -> (tempfile::TempDir, Handle) {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("hold");
        meta::ensure_dir(&folder).unwrap();
        let shared = new_shared(Config {
            id: auth::hex(&auth::random(16)), dir: folder, token: auth::random(32), kind,
            spawn: Spawn { argv: vec!["/bin/cat".into()], cols: 80, rows: 24, ..Spawn::default() },
            intent: Intent::End, tab: json!({}), endpoint: dir.path().join("absent.sock").to_string_lossy().into_owned(),
            build: "test".into(), bin: String::new(), tied: true, model: true, host: Host::InProcess,
        }).unwrap();
        let supervisor = Arc::clone(&shared);
        thread::spawn(move || supervise(supervisor));
        (dir, Handle { shared })
    }

    // A socket pair exercises the real handshake, writer and client, with no listening endpoint.
    fn connect(handle: &Handle, cid: u64) -> (Client, mpsc::Receiver<Event>) {
        let (server, client) = crate::link::pair().unwrap();
        let shared = Arc::clone(&handle.shared);
        thread::spawn(move || connection(shared, server));
        client::attach(client, &Hello { id: &handle.shared.cfg.id, token: &handle.shared.cfg.token, cid, take: false, intent: Intent::End }).unwrap()
    }

    #[derive(Default)]
    struct Written(Arc<Mutex<Vec<u8>>>);
    impl Write for Written {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> io::Result<()> { Ok(()) }
    }

    #[test]
    fn full_input_retries_the_same_op_and_writes_it_once() {
        let (_dir, handle) = holder(Kind::Pipe);
        let (client, _events) = connect(&handle, 1);
        let (tx, rx) = mpsc::channel();
        {
            let mut inner = handle.shared.lock();
            inner.input = Some(tx);
            inner.queued_in = INPUT_CAP;
        }
        let op = client.op();
        assert_eq!(client.input_op(op, b"once", None, WAIT), Err(CallError::Failed("full".into())));
        handle.shared.lock().queued_in = 0;
        // The request stays pending until the test starts the child's input writer.
        assert_eq!(client.input_op(op, b"once", None, Duration::from_millis(50)), Err(CallError::Timeout));
        handle.shared.lock().input = None;
        let sink = Written::default();
        let bytes = Arc::clone(&sink.0);
        input_thread(Arc::clone(&handle.shared), rx, Box::new(sink));
        assert_eq!(client.input_op(op, b"once", None, WAIT).unwrap()["written"], 5);
        assert_eq!(*bytes.lock().unwrap(), b"once\n");
        handle.end(Duration::ZERO);
    }

    #[test]
    fn feed_retries_once_and_repairs_the_model_before_later_queries() {
        let (_dir, handle) = holder(Kind::Pty);
        let (client, events) = connect(&handle, 2);
        {
            let mut inner = handle.shared.lock();
            pty_output(&mut inner, b"\x1b[?1049h\x1b[9;9H");
            inner.queued_in = INPUT_CAP;
        }
        let bytes = b"\x1b[?1049l\x1b[2;3Hrest\r\n";
        let request = Ctl::Feed { op: client.op(), data: base64::engine::general_purpose::STANDARD.encode(bytes) };
        assert_eq!(client.again(&request, WAIT), Err(CallError::Failed("full".into())));
        handle.shared.lock().queued_in = 0;
        let result = client.again(&request, WAIT).unwrap();
        assert_eq!(client.again(&request, WAIT).unwrap(), result);
        let screen = client.call(|op| Ctl::Snapshot { op }, WAIT).unwrap();
        assert_eq!(screen["alt"], false);
        assert!(screen["data"].as_str().unwrap().contains("rest"));
        let mut seen = Vec::new();
        let end = result["seq"].as_u64().unwrap();
        while let Ok(event) = events.recv_timeout(WAIT) {
            if let Event::Output { seq, bytes } = event {
                let to = seq + bytes.len() as u64;
                seen.extend(bytes);
                if to >= end { break; }
            }
        }
        assert!(seen.ends_with(bytes));
        assert_eq!(seen.windows(bytes.len()).filter(|chunk| *chunk == bytes).count(), 1);
        // Query answers use the primary screen just restored by Feed, rather than the old alt.
        let (tx, rx) = mpsc::channel();
        {
            let mut inner = handle.shared.lock();
            inner.input = Some(tx);
            pty_output(&mut inner, b"\x1b[6n");
        }
        match rx.recv_timeout(WAIT).unwrap() {
            Job::Raw(reply) => assert_eq!(reply, b"\x1b[3;1R"),
            _ => panic!("no cursor reply"),
        }
        client.call(|op| Ctl::Detach { op, intent: Intent::Keep }, WAIT).unwrap();
        let (again, _events) = connect(&handle, 3);
        let restored = again.call(|op| Ctl::Snapshot { op }, WAIT).unwrap();
        assert_eq!(restored["alt"], false);
        assert!(restored["data"].as_str().unwrap().contains("rest"));
        handle.end(Duration::ZERO);
    }

    // Claude Code takes a terminal for one that speaks OSC 7501 only when the answer comes before
    // its device query's: in one read or cut anywhere, with the model or without it (degraded, or
    // an in-process holder in a release build, where the window answers the device query).
    #[test]
    fn osc_7501_is_answered_before_the_device_query_and_never_reaches_the_model() {
        let (_dir, handle) = holder(Kind::Pty);
        let asked: &[u8] = b"\x1b]7501;?\x07\x1b[>0q\x1b[c";
        let rest: &[u8] = b"\x1b[>0q\x1b[c";
        for degraded in [false, true] {
            for cut in [asked.len(), 1, 3, 8, 9, 10, 12] {
                let (tx, rx) = mpsc::channel();
                let seq = {
                    let mut inner = handle.shared.lock();
                    if degraded {
                        inner.model = None;
                        inner.degraded = true;
                    }
                    inner.input = Some(tx);
                    let from = inner.seq;
                    let mut scanner = status::Scanner::default();
                    scanned_output(&mut inner, &mut scanner, &asked[..cut]);
                    scanned_output(&mut inner, &mut scanner, &asked[cut..]);
                    inner.input = None;
                    inner.queued_in = 0;
                    inner.seq - from
                };
                let answers: Vec<Vec<u8>> = rx
                    .try_iter()
                    .map(|job| match job {
                        Job::Raw(bytes) => bytes,
                        _ => panic!("not an answer"),
                    })
                    .collect();
                let mut want = vec![status::ANSWER.to_vec()];
                if !degraded {
                    want.push(b"\x1b[?1;2c".to_vec());
                }
                assert_eq!(answers, want, "degraded {degraded}, cut at {cut}");
                assert_eq!(seq, rest.len() as u64, "only the rest is output: degraded {degraded}, cut at {cut}");
            }
        }
        handle.end(Duration::ZERO);
    }

    // What a program says changes while no Pitwall listens: the next controller hears where it
    // stands, never its message, and nothing of it outlives the child.
    #[test]
    fn what_a_program_said_is_told_to_the_next_controller_and_goes_with_its_end() {
        let (_dir, handle) = holder(Kind::Pty);
        let program = |events: &mpsc::Receiver<Event>| loop {
            match events.recv_timeout(WAIT).expect("no Program") {
                Event::Ctl(ctl @ Ctl::Program { .. }) => break ctl,
                _ => continue,
            }
        };
        let blocked = Ctl::Program { state: "blocked".into(), kind: Some("permission".into()), app: Some("claude-code".into()) };
        let mut scanner = status::Scanner::default();
        {
            let mut inner = handle.shared.lock();
            scanned_output(&mut inner, &mut scanner, b"a\x1b]7501;state=blocked:kind=permission:app=claude-code:msg=c2VjcmV0\x07b");
        }
        let (client, events) = connect(&handle, 6);
        assert_eq!(program(&events), blocked);
        let screen = client.call(|op| Ctl::Snapshot { op }, WAIT).unwrap();
        assert!(screen["data"].as_str().unwrap().contains("ab"));
        assert!(!screen["data"].as_str().unwrap().contains("7501"));
        {
            let mut inner = handle.shared.lock();
            // Said again, it tells nothing; a report of a background task neither.
            scanned_output(&mut inner, &mut scanner, b"\x1b]7501;state=blocked:kind=permission:app=claude-code\x07\x1b]7501;state=working:id=t1\x07");
            scanned_output(&mut inner, &mut scanner, b"\x1b]7501;state=working:app=codex\x07");
        }
        assert_eq!(program(&events), Ctl::Program { state: "working".into(), kind: None, app: Some("codex".into()) });
        {
            let mut inner = handle.shared.lock();
            scanned_output(&mut inner, &mut scanner, b"\x1b]7501;state=clear\x07");
        }
        assert_eq!(program(&events), Ctl::Program { state: "clear".into(), kind: None, app: None });
        assert!(handle.shared.lock().program.is_none());
        client.call(|op| Ctl::Detach { op, intent: Intent::Keep }, WAIT).unwrap();
        {
            let mut inner = handle.shared.lock();
            scanned_output(&mut inner, &mut scanner, b"\x1b]7501;state=idle:app=codex\x07");
        }
        let (again, events) = connect(&handle, 7);
        let idle = Ctl::Program { state: "idle".into(), kind: None, app: Some("codex".into()) };
        assert_eq!(program(&events), idle);
        // Once the shell holds the terminal (here the child is the shell), what was said goes.
        again.call(|op| Ctl::Start { op }, WAIT).unwrap();
        {
            let mut inner = handle.shared.lock();
            scanned_output(&mut inner, &mut scanner, b"\x1b]7501;state=working:app=codex\x07");
            assert!(inner.program.is_none());
        }
        assert_eq!(program(&events), Ctl::Program { state: "working".into(), kind: None, app: Some("codex".into()) });
        assert_eq!(program(&events), Ctl::Program { state: "clear".into(), kind: None, app: None });
        handle.end(Duration::ZERO);
    }

    #[test]
    fn a_pipe_refuses_feed_without_changing_its_log() {
        let (_dir, handle) = holder(Kind::Pipe);
        let (client, _events) = connect(&handle, 4);
        assert_eq!(client.call(|op| Ctl::Feed { op, data: "eA==".into() }, WAIT), Err(CallError::Failed("unsupported".into())));
        assert!(handle.shared.lock().log.entries.is_empty());
        handle.end(Duration::ZERO);
    }

    #[test]
    fn local_end_cleans_up_a_started_session_after_its_connection_is_lost() {
        let (_dir, handle) = holder(Kind::Pipe);
        let (client, _events) = connect(&handle, 5);
        // Start is sent without awaiting its answer, as in a connection lost after spawning.
        client.send(|op| Ctl::Start { op }).unwrap();
        let deadline = Instant::now() + WAIT;
        let tree = loop {
            if let Some(tree) = handle.shared.lock().tree.clone() { break tree; }
            assert!(Instant::now() < deadline, "Start never spawned");
            thread::sleep(Duration::from_millis(5));
        };
        client.close();
        handle.end(Duration::from_millis(50));
        assert!(tree.members().is_empty(), "the unseen session survived local cleanup");
        assert!(meta::list(&handle.shared.cfg.dir).is_empty());
    }

    #[derive(Default)]
    struct Closed(AtomicBool);
    impl Wire for Closed {
        fn close(&self) { self.0.store(true, Ordering::SeqCst); }
        fn set_read_timeout(&self, _: Option<Duration>) -> io::Result<()> { Ok(()) }
    }

    #[test]
    fn pipe_controls_waiting_on_a_blocked_input_still_hit_the_cap() {
        let (_dir, handle) = holder(Kind::Pipe);
        {
            let mut inner = handle.shared.lock();
            append(&mut inner, Line { seq: 0, dir: Dir::Written, flags: 0, bytes: b"blocked".to_vec(), note: None, op: 1, written: 0 });
            inner.log.writing = Some(1);
        }
        let closed = Arc::new(Closed::default());
        let wire: Arc<dyn Wire> = closed.clone();
        let out = Outbox::new(Arc::clone(&wire));
        out.push(Item::StartLog(1));
        let (shared, queued) = (Arc::clone(&handle.shared), Arc::clone(&out));
        let writer = thread::spawn(move || writer(shared, queued, Box::new(io::sink()), wire));
        let control = Ctl::Checkpoint { op: None, schema: 1, covers: 0, blob: "x".repeat(8 << 20) };
        for _ in 0..9 {
            out.ctl(&control, Some(2));
            let deadline = Instant::now() + WAIT;
            while !out.lock().items.is_empty() && !closed.0.load(Ordering::SeqCst) {
                assert!(Instant::now() < deadline, "writer never parked its controls");
                thread::sleep(Duration::from_millis(5));
            }
        }
        assert!(closed.0.load(Ordering::SeqCst), "parked controls escaped the cap");
        writer.join().unwrap();
        handle.end(Duration::ZERO);
    }
}
