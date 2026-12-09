//! The core's side of a connection to a holder: the handshake, ops and what the holder sends
//! (CONTRACT.md §6–§8).

use std::collections::HashMap;
use std::io::{self, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde_json::Value;

use crate::auth;
use crate::link::{self, Link, Wire};
use crate::proto::{self, Ctl, ExitInfo, Intent, Kind, State};
use crate::server::{client_mac, server_mac, ClientProof};
use crate::wire::{self, Line, Msg};

const HELLO_WAIT: Duration = Duration::from_secs(5);
/// How long a write to the holder may wait for it to read (§8): one that doesn't read for this
/// long is stopped or hung, and its connection is ended rather than every writer held.
const WRITE_WAIT: Duration = Duration::from_secs(10);

/// Who connects and how.
pub struct Hello<'a> {
    pub id: &'a str,
    pub token: &'a [u8],
    /// Random per core process, never used again.
    pub cid: u64,
    pub take: bool,
    pub intent: Intent,
}

#[derive(Debug, Clone)]
pub struct Welcome {
    pub proto: u32,
    pub epoch: u64,
    pub kind: Kind,
    pub state: State,
    pub child: Option<u32>,
    pub cols: u16,
    pub rows: u16,
    pub exited: Option<ExitInfo>,
    pub tied: bool,
    pub features: Vec<String>,
}

#[derive(Debug)]
pub enum ConnectError {
    Io(io::Error),
    /// The holder said no: `auth`, `proto`, `busy`, `stale`, `ending`.
    Refused(String),
    /// Not a holder this client can speak with, or one that failed its proof.
    NotHolder,
}

impl From<io::Error> for ConnectError {
    fn from(error: io::Error) -> Self {
        ConnectError::Io(error)
    }
}

#[derive(Debug, PartialEq)]
pub enum CallError {
    /// The holder's `Failed` code.
    Failed(String),
    Timeout,
    Closed,
}

/// What the holder sends besides answers.
#[derive(Debug)]
pub enum Event {
    Output { seq: u64, bytes: Vec<u8> },
    Line(Line),
    Ctl(Ctl),
    Closed,
}

type Waiters = Arc<Mutex<HashMap<u64, mpsc::Sender<Result<Value, String>>>>>;

pub struct Client {
    write: Mutex<Box<dyn Write + Send>>,
    wire: Arc<dyn Wire>,
    next_op: AtomicU64,
    waiting: Waiters,
    closed: Arc<AtomicBool>,
    pub welcome: Welcome,
}

fn send(write: &mut dyn Write, buf: &[u8]) -> io::Result<()> {
    write.write_all(buf)?;
    write.flush()
}

/// Connects to a holder's endpoint and proves itself; what the holder sends comes on the receiver.
pub fn connect(endpoint: &str, hello: &Hello<'_>) -> Result<(Client, mpsc::Receiver<Event>), ConnectError> {
    let link = link::dial(endpoint)?;
    attach(link, hello)
}

/// The handshake over a link already made.
pub fn attach(link: Link, hello: &Hello<'_>) -> Result<(Client, mpsc::Receiver<Event>), ConnectError> {
    let Link { read, mut write, wire } = link;
    let fail = |wire: &Arc<dyn Wire>, error: ConnectError| {
        wire.close();
        Err(error)
    };
    wire.set_read_timeout(Some(HELLO_WAIT))?;
    let mut reader = wire::Reader::new(read);
    let Ok(Some(Msg::Control(json))) = reader.message() else {
        return fail(&wire, ConnectError::NotHolder);
    };
    let Ok(Ctl::ServerHello { magic, proto: range, id, nonce: server_nonce, .. }) = proto::parse(&json) else {
        return fail(&wire, ConnectError::NotHolder);
    };
    if magic != proto::MAGIC || id != hello.id {
        return fail(&wire, ConnectError::NotHolder);
    }
    let version = range[1].min(proto::PROTO_MAX);
    if version < range[0].max(proto::PROTO_MIN) {
        return fail(&wire, ConnectError::Refused("proto".into()));
    }
    let nonce = auth::hex(&auth::random(16));
    let proof = ClientProof { nonce: &nonce, proto: version, cid: hello.cid, take: hello.take, intent: hello.intent };
    let mac = auth::hex(&client_mac(hello.token, hello.id, &server_nonce, &proof));
    let mut buf = Vec::new();
    wire::put_control(
        &mut buf,
        &Ctl::ClientHello { proto: version, cid: hello.cid, nonce: nonce.clone(), take: hello.take, intent: hello.intent, mac }
            .to_json(),
    );
    send(write.as_mut(), &buf)?;
    let Ok(Some(Msg::Control(json))) = reader.message() else {
        return fail(&wire, ConnectError::NotHolder);
    };
    let welcome = match proto::parse(&json) {
        Ok(Ctl::Welcome { proto: version, epoch, kind, state, child, cols, rows, exited, tied, features, mac }) => {
            let expected = server_mac(hello.token, hello.id, &nonce, &server_nonce, version, epoch, &features);
            if !auth::same(&expected, &auth::unhex(&mac).unwrap_or_default()) {
                return fail(&wire, ConnectError::NotHolder);
            }
            Welcome { proto: version, epoch, kind, state, child, cols, rows, exited, tied, features }
        }
        Ok(Ctl::Refused { reason }) => return fail(&wire, ConnectError::Refused(reason)),
        _ => return fail(&wire, ConnectError::NotHolder),
    };
    wire.set_read_timeout(None)?;
    wire.set_write_timeout(Some(WRITE_WAIT))?;
    let waiting: Waiters = Arc::default();
    let (events, rx) = mpsc::channel();
    let routes = Arc::clone(&waiting);
    let reader_wire = Arc::clone(&wire);
    let closed = Arc::new(AtomicBool::new(false));
    let reader_closed = Arc::clone(&closed);
    thread::Builder::new().name("hold-client".into()).spawn(move || {
        while let Ok(Some(msg)) = reader.message() {
            let event = match msg {
                Msg::Output { seq, bytes } => Event::Output { seq, bytes },
                Msg::Line(line) => Event::Line(line),
                Msg::Control(json) => match proto::parse(&json) {
                    Ok(Ctl::Done { op, result }) => match routes.lock().unwrap_or_else(|p| p.into_inner()).remove(&op) {
                        Some(waiter) => {
                            let _ = waiter.send(Ok(result));
                            continue;
                        }
                        None => Event::Ctl(Ctl::Done { op, result }),
                    },
                    Ok(Ctl::Failed { op, code }) => match routes.lock().unwrap_or_else(|p| p.into_inner()).remove(&op) {
                        Some(waiter) => {
                            let _ = waiter.send(Err(code));
                            continue;
                        }
                        None => Event::Ctl(Ctl::Failed { op, code }),
                    },
                    Ok(ctl) => Event::Ctl(ctl),
                    Err(_) => continue,
                },
                Msg::Input { .. } | Msg::Unknown { .. } => continue,
            };
            if events.send(event).is_err() {
                break;
            }
        }
        reader_wire.close();
        reader_closed.store(true, Ordering::SeqCst);
        routes.lock().unwrap_or_else(|p| p.into_inner()).clear();
        let _ = events.send(Event::Closed);
    })?;
    let client = Client {
        write: Mutex::new(write),
        wire,
        next_op: AtomicU64::new(auth::random_u64() >> 2),
        waiting,
        closed,
        welcome,
    };
    Ok((client, rx))
}

impl Client {
    /// The next op's number.
    pub fn op(&self) -> u64 {
        self.next_op.fetch_add(1, Ordering::SeqCst)
    }

    /// A write that failed, or wasn't taken within `WRITE_WAIT`, may have cut a frame: the
    /// connection ends with it.
    fn put(&self, buf: &[u8]) -> io::Result<()> {
        let mut write = self.write.lock().unwrap_or_else(|p| p.into_inner());
        let sent = send(write.as_mut(), buf);
        if sent.is_err() {
            self.wire.close();
        }
        sent
    }

    fn wait_for(&self, op: u64, buf: &[u8], timeout: Duration) -> Result<Value, CallError> {
        let (tx, rx) = mpsc::channel();
        self.waiting.lock().unwrap_or_else(|p| p.into_inner()).insert(op, tx);
        // Looked at after the waiter is in: the reader marks the end before it lets the waiters go.
        if self.closed.load(Ordering::SeqCst) || self.put(buf).is_err() {
            self.waiting.lock().unwrap_or_else(|p| p.into_inner()).remove(&op);
            return Err(CallError::Closed);
        }
        match rx.recv_timeout(timeout) {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(code)) => Err(CallError::Failed(code)),
            Err(mpsc::RecvTimeoutError::Timeout) => {
                self.waiting.lock().unwrap_or_else(|p| p.into_inner()).remove(&op);
                Err(CallError::Timeout)
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => Err(CallError::Closed),
        }
    }

    /// Sends a control with a new op and waits for its answer.
    pub fn call(&self, make: impl FnOnce(u64) -> Ctl, timeout: Duration) -> Result<Value, CallError> {
        let ctl = make(self.op());
        self.again(&ctl, timeout)
    }

    /// Sends a control as it is, its op too: a lost answer is asked for again so (CONTRACT.md §8).
    pub fn again(&self, ctl: &Ctl, timeout: Duration) -> Result<Value, CallError> {
        let op = ctl.op().ok_or(CallError::Failed("no-op".into()))?;
        let mut buf = Vec::new();
        wire::put_control(&mut buf, &ctl.to_json());
        self.wait_for(op, &buf, timeout)
    }

    /// Sends a control with a new op without waiting: its answer comes as an event.
    pub fn send(&self, make: impl FnOnce(u64) -> Ctl) -> io::Result<u64> {
        let op = self.op();
        let mut buf = Vec::new();
        wire::put_control(&mut buf, &make(op).to_json());
        self.put(&buf)?;
        Ok(op)
    }

    /// Sends input with the op given and waits for its answer.
    pub fn input_op(&self, op: u64, bytes: &[u8], note: Option<&[u8]>, timeout: Duration) -> Result<Value, CallError> {
        let mut buf = Vec::new();
        wire::put_input(&mut buf, op, bytes, note);
        self.wait_for(op, &buf, timeout)
    }

    /// Sends input and waits for its answer.
    pub fn input(&self, bytes: &[u8], note: Option<&[u8]>, timeout: Duration) -> Result<Value, CallError> {
        self.input_op(self.op(), bytes, note, timeout)
    }

    /// Sends input without waiting; its answer comes as an event.
    pub fn input_later(&self, bytes: &[u8]) -> io::Result<u64> {
        let op = self.op();
        let mut buf = Vec::new();
        wire::put_input(&mut buf, op, bytes, None);
        self.put(&buf)?;
        Ok(op)
    }

    /// Writes raw frames (tests).
    pub fn raw(&self, buf: &[u8]) -> io::Result<()> {
        self.put(buf)
    }

    pub fn close(&self) {
        self.wire.close();
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        self.wire.close();
    }
}
