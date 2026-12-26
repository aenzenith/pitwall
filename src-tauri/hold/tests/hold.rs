//! The contract's behaviour, held by a holder on threads of the test (CONTRACT.md §12: handshake,
//! takeover, op retry, `Kill`, the chat's log).

#![cfg(unix)]

use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use pitwall_hold::auth;
use pitwall_hold::child::{Spawn, Tree};
use pitwall_hold::client::{self, CallError, Client, ConnectError, Event, Hello};
use pitwall_hold::launch::{self, Boot, Ready};
use pitwall_hold::proto::{Ctl, Intent, Kind};
use pitwall_hold::server::{Handle, Host};
use pitwall_hold::wire::Dir;
use serde_json::{json, Value};

const WAIT: Duration = Duration::from_secs(10);

struct Held {
    _dir: tempfile::TempDir,
    boot: Boot,
    handle: Handle,
    ready: Ready,
}

fn hold(kind: Kind, argv: &[&str]) -> Held {
    let dir = tempfile::tempdir().unwrap();
    let id = format!("{}-{}", auth::hex(&auth::random(8)), auth::hex(&auth::random(8)));
    let env: Vec<(String, String)> = vec![
        ("PATH".into(), "/usr/bin:/bin".into()),
        ("TERM".into(), "xterm-256color".into()),
        ("LANG".into(), "C".into()),
    ];
    let boot = Boot {
        v: 1,
        id,
        dir: dir.path().join("hold"),
        token: auth::hex(&auth::random(32)),
        kind,
        spawn: Spawn { argv: argv.iter().map(|a| a.to_string()).collect(), env, cwd: Some("/".into()), cols: 80, rows: 24, login: false },
        intent: Intent::End,
        tab: json!({ "project": "made-up" }),
        bin: String::new(),
        tied: false,
        model: true,
    };
    let (handle, ready) = launch::serve(boot.clone(), Host::InProcess).unwrap();
    Held { _dir: dir, boot, handle, ready }
}

fn attach(held: &Held, cid: u64, take: bool) -> Result<(Client, Receiver<Event>), ConnectError> {
    let token = auth::unhex(&held.boot.token).unwrap();
    let hello = Hello { id: &held.boot.id, token: &token, cid, take, intent: Intent::End };
    client::connect(held.ready.endpoint.as_deref().unwrap(), &hello)
}

/// Output until `want` shows, as text.
fn output_until(events: &Receiver<Event>, want: &str) -> String {
    let deadline = Instant::now() + WAIT;
    let mut seen = Vec::new();
    while Instant::now() < deadline {
        match events.recv_timeout(Duration::from_millis(100)) {
            Ok(Event::Output { bytes, .. }) => {
                seen.extend_from_slice(&bytes);
                if String::from_utf8_lossy(&seen).contains(want) {
                    return String::from_utf8_lossy(&seen).into_owned();
                }
            }
            Ok(Event::Closed) => break,
            _ => {}
        }
    }
    panic!("{want:?} never came: {:?}", String::from_utf8_lossy(&seen));
}

fn lines_until(events: &Receiver<Event>, count: usize) -> Vec<pitwall_hold::wire::Line> {
    lines_within(events, count, WAIT)
}

fn lines_within(events: &Receiver<Event>, count: usize, wait: Duration) -> Vec<pitwall_hold::wire::Line> {
    let deadline = Instant::now() + wait;
    let mut lines = Vec::new();
    while Instant::now() < deadline && lines.len() < count {
        match events.recv_timeout(Duration::from_millis(100)) {
            Ok(Event::Line(line)) => lines.push(line),
            Ok(Event::Closed) => break,
            _ => {}
        }
    }
    lines
}

fn start(client: &Client) -> Value {
    client.call(|op| Ctl::Start { op }, WAIT).unwrap()
}

fn wait_ended(handle: &Handle) {
    let deadline = Instant::now() + WAIT;
    while !handle.ended() {
        assert!(Instant::now() < deadline, "the holder never ended");
        std::thread::sleep(Duration::from_millis(20));
    }
}

// Whoever doesn't hold the token gets nothing, and the holder never shows its own proof to them.
#[test]
fn only_the_token_opens_a_holder() {
    let held = hold(Kind::Pty, &["/bin/cat"]);
    let wrong = auth::random(32);
    let hello = Hello { id: &held.boot.id, token: &wrong, cid: 1, take: false, intent: Intent::End };
    let started = Instant::now();
    match client::connect(held.ready.endpoint.as_deref().unwrap(), &hello) {
        Err(ConnectError::Refused(reason)) => assert_eq!(reason, "auth"),
        other => panic!("a wrong token got in: {:?}", other.map(|_| ())),
    }
    assert!(started.elapsed() >= Duration::from_millis(190));
    // The meta never names a child before a controller asked for one.
    let metas = pitwall_hold::meta::list(&held.boot.dir);
    assert_eq!(metas.len(), 1);
    assert_eq!(metas[0].child, None);
    let (client, _events) = attach(&held, 2, false).unwrap();
    client.call(|op| Ctl::Kill { op, grace_ms: 200 }, WAIT).unwrap();
    drop(client);
    wait_ended(&held.handle);
}

// Two cores never both act on one child: a second one waits its turn or fences the first.
#[test]
fn one_controller_at_a_time() {
    let held = hold(Kind::Pty, &["/bin/cat"]);
    let (first, first_events) = attach(&held, 10, false).unwrap();
    start(&first);
    match attach(&held, 11, false) {
        Err(ConnectError::Refused(reason)) => assert_eq!(reason, "busy"),
        other => panic!("a second controller got in: {:?}", other.map(|_| ())),
    }
    let (second, second_events) = attach(&held, 12, true).unwrap();
    assert_eq!(second.welcome.epoch, 2);
    let deadline = Instant::now() + WAIT;
    let mut evicted = false;
    while Instant::now() < deadline {
        match first_events.recv_timeout(Duration::from_millis(100)) {
            Ok(Event::Ctl(Ctl::Evicted)) => evicted = true,
            Ok(Event::Closed) => break,
            _ => {}
        }
    }
    assert!(evicted, "the fenced controller wasn't told");
    // Clients turned away while it holds the holder take none of its room in the ledger.
    for cid in 100..110 {
        assert!(matches!(attach(&held, cid, false), Err(ConnectError::Refused(_))));
    }
    // Nothing of the fenced one reaches the child.
    assert_eq!(first.input(b"fenced\n", None, Duration::from_millis(500)), Err(CallError::Closed));
    second.input(b"second\n", None, WAIT).unwrap();
    let seen = output_until(&second_events, "second\r\nsecond");
    assert!(!seen.contains("fenced"), "{seen:?}");
    // A client id the holder forgot is never taken for a new one.
    for cid in 20..30 {
        let (client, _events) = attach(&held, cid, true).unwrap();
        drop(client);
    }
    match attach(&held, 10, true) {
        Err(ConnectError::Refused(reason)) => assert_eq!(reason, "stale"),
        other => panic!("a forgotten client id got in: {:?}", other.map(|_| ())),
    }
    let (last, _events) = attach(&held, 31, true).unwrap();
    last.call(|op| Ctl::Kill { op, grace_ms: 200 }, WAIT).unwrap();
    drop(last);
    wait_ended(&held.handle);
}

// What a controller that detached had typed still reaches the child, whoever attaches next: a
// quit that keeps the session never loses what was typed before it. Only a takeover fences.
#[test]
fn what_a_detached_controller_typed_still_reaches_the_child() {
    let dir = tempfile::tempdir().unwrap();
    let typed = dir.path().join("typed");
    // The child takes nothing for a second, then all of it.
    let script = format!("stty raw -echo; echo ready; sleep 1; head -c 50000 > '{}'; echo taken", typed.display());
    let held = hold(Kind::Pty, &["/bin/sh", "-c", &script]);
    let (first, first_events) = attach(&held, 10, false).unwrap();
    start(&first);
    output_until(&first_events, "ready");
    first.input_later(&vec![b'a'; 50_000]).unwrap();
    first.call(|op| Ctl::Detach { op, intent: Intent::Keep }, WAIT).unwrap();
    drop(first);
    let (second, second_events) = attach(&held, 11, false).unwrap();
    output_until(&second_events, "taken");
    assert_eq!(std::fs::metadata(&typed).unwrap().len(), 50_000);
    second.call(|op| Ctl::Kill { op, grace_ms: 200 }, WAIT).unwrap();
    drop(second);
    wait_ended(&held.handle);
}

// An op sent again after a lost answer is never done twice; a line typed twice would run twice.
#[test]
fn an_op_sent_again_is_done_once() {
    let held = hold(Kind::Pipe, &["/bin/cat"]);
    let (client, events) = attach(&held, 40, false).unwrap();
    start(&client);
    let op = client.op();
    let first = client.input_op(op, b"once", Some(b"note"), WAIT).unwrap();
    assert_eq!(first["written"], 5);
    assert_eq!(client.input_op(op, b"once", Some(b"note"), WAIT).unwrap(), first);
    assert_eq!(client.input_op(op, b"twice", Some(b"note"), WAIT), Err(CallError::Failed("conflict".into())));
    let ctl = Ctl::SetMeta { op: client.op(), tab: json!({ "name": "renamed" }) };
    assert_eq!(client.again(&ctl, WAIT).unwrap(), client.again(&ctl, WAIT).unwrap());
    let lines = lines_until(&events, 2);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert_eq!((lines[0].dir, lines[0].bytes.as_slice(), lines[0].written), (Dir::Written, &b"once"[..], 5));
    assert_eq!((lines[1].dir, lines[1].bytes.as_slice()), (Dir::Stdout, &b"once"[..]));
    assert!(lines_within(&events, 1, Duration::from_millis(300)).is_empty(), "a line was written twice");
    assert_eq!(pitwall_hold::meta::list(&held.boot.dir)[0].tab, json!({ "name": "renamed" }));
    client.call(|op| Ctl::Kill { op, grace_ms: 200 }, WAIT).unwrap();
    drop(client);
    wait_ended(&held.handle);
}

// A chat's lines come back after its core went, from its checkpoint on, notes and counts with them.
#[test]
fn a_chat_is_replayed_from_its_checkpoint() {
    let held = hold(Kind::Pipe, &["/bin/cat"]);
    let (client, events) = attach(&held, 50, false).unwrap();
    start(&client);
    let mut lines = Vec::new();
    for (i, text) in ["one", "two", "three"].iter().enumerate() {
        client.input(text.as_bytes(), Some(format!("n{i}").as_bytes()), WAIT).unwrap();
        // Each request and its answer, in that order.
        lines.extend(lines_until(&events, 2));
    }
    assert_eq!(lines.len(), 6);
    // The checkpoint covers what the core processed: the first request and its answer.
    let covers = lines[1].seq;
    let answer = client.call(|op| Ctl::Checkpoint { op: Some(op), schema: 1, covers, blob: "c3RhdGU=".into() }, WAIT);
    assert_eq!(answer.unwrap()["covers"], covers);
    assert_eq!(
        client.call(|op| Ctl::Checkpoint { op: Some(op), schema: 1, covers: covers - 1, blob: String::new() }, WAIT),
        Err(CallError::Failed("stale".into()))
    );
    client.call(|op| Ctl::Detach { op, intent: Intent::Keep }, WAIT).unwrap();
    drop(client);
    std::thread::sleep(Duration::from_millis(100));
    let (again, events) = attach(&held, 51, false).unwrap();
    let deadline = Instant::now() + WAIT;
    let mut checkpoint = None;
    let mut replay = Vec::new();
    while Instant::now() < deadline && replay.len() < 4 {
        match events.recv_timeout(Duration::from_millis(100)) {
            Ok(Event::Ctl(Ctl::Checkpoint { covers, blob, .. })) => {
                assert!(replay.is_empty(), "lines came before the checkpoint");
                checkpoint = Some((covers, blob));
            }
            Ok(Event::Line(line)) => replay.push(line),
            _ => {}
        }
    }
    assert_eq!(checkpoint, Some((covers, "c3RhdGU=".to_string())));
    let seqs: Vec<u64> = replay.iter().map(|l| l.seq).collect();
    assert_eq!(seqs, (covers + 1..covers + 5).collect::<Vec<_>>());
    let written: Vec<_> = replay.iter().filter(|l| l.dir == Dir::Written).collect();
    assert_eq!(written.len(), 2);
    assert_eq!(written[0].note.as_deref(), Some(&b"n1"[..]));
    assert_eq!(written[0].written, 4);
    again.call(|op| Ctl::Kill { op, grace_ms: 200 }, WAIT).unwrap();
    drop(again);
    wait_ended(&held.handle);
}

// `Kill` leaves nothing of the child's session behind: a tab closed must not leave jobs running.
#[test]
fn kill_ends_the_whole_session() {
    let held = hold(Kind::Pty, &["/bin/sh", "-c", "sleep 300 & sleep 300 & echo up; exec sleep 300"]);
    let (client, events) = attach(&held, 60, false).unwrap();
    let child = start(&client)["child"].as_u64().unwrap() as u32;
    output_until(&events, "up");
    let tree = Tree::new(child);
    let deadline = Instant::now() + WAIT;
    while tree.members().len() < 3 {
        assert!(Instant::now() < deadline, "the jobs never started");
        std::thread::sleep(Duration::from_millis(20));
    }
    let done = client.call(|op| Ctl::Kill { op, grace_ms: 500 }, WAIT).unwrap();
    assert_eq!(done["stragglers"], 0);
    assert!(tree.members().is_empty());
    drop(client);
    wait_ended(&held.handle);
    assert!(pitwall_hold::meta::list(&held.boot.dir).is_empty(), "the meta stayed");
}

// A snapshot taken mid-stream and the output after it make the screen the client would have had.
#[test]
fn a_snapshot_lines_up_with_the_output() {
    let held = hold(Kind::Pty, &["/bin/sh", "-c", "printf 'a\\033[1;31mb'; read x; printf 'c'; exec cat"]);
    let (client, events) = attach(&held, 70, false).unwrap();
    start(&client);
    output_until(&events, "b");
    let screen = client.call(|op| Ctl::Snapshot { op }, WAIT).unwrap();
    let seq = screen["seq"].as_u64().unwrap();
    assert!(screen["data"].as_str().unwrap().contains('b'));
    client.input(b"\r", None, WAIT).unwrap();
    let deadline = Instant::now() + WAIT;
    let mut after = Vec::new();
    while Instant::now() < deadline && !String::from_utf8_lossy(&after).contains('c') {
        if let Ok(Event::Output { seq: at, bytes }) = events.recv_timeout(Duration::from_millis(100)) {
            if at >= seq {
                after.extend_from_slice(&bytes);
            }
        }
    }
    assert!(String::from_utf8_lossy(&after).contains('c'));
    let resized = client.call(|op| Ctl::Resize { op, cols: 100, rows: 30 }, WAIT).unwrap();
    assert!(resized["seq"].as_u64().unwrap() >= seq);
    let screen = client.call(|op| Ctl::Snapshot { op }, WAIT).unwrap();
    assert_eq!((screen["cols"].as_u64(), screen["rows"].as_u64()), (Some(100), Some(30)));
    client.call(|op| Ctl::Kill { op, grace_ms: 200 }, WAIT).unwrap();
    drop(client);
    wait_ended(&held.handle);
}

// The real thing: a holder of its own process holds the child after its client went away, and
// the next client finds the screen as it was.
#[test]
fn a_detached_holder_outlives_its_client() {
    let dir = tempfile::tempdir().unwrap();
    let boot = Boot {
        v: 1,
        id: format!("{}-{}", auth::hex(&auth::random(8)), auth::hex(&auth::random(8))),
        dir: dir.path().join("hold"),
        token: auth::hex(&auth::random(32)),
        kind: Kind::Pty,
        spawn: Spawn {
            argv: vec!["/bin/cat".into()],
            env: vec![("PATH".into(), "/usr/bin:/bin".into())],
            cwd: Some("/".into()),
            cols: 60,
            rows: 12,
            login: false,
        },
        intent: Intent::End,
        tab: json!({}),
        bin: String::new(),
        tied: false,
        model: true,
    };
    let ready = launch::launch(std::path::Path::new(env!("CARGO_BIN_EXE_pitwall-hold")), &boot).unwrap();
    assert!(ready.ok && !ready.tied, "{ready:?}");
    let pid = ready.pid.unwrap();
    assert_ne!(pid, std::process::id());
    let endpoint = ready.endpoint.clone().unwrap();
    let token = auth::unhex(&boot.token).unwrap();
    let hello = |cid| Hello { id: &boot.id, token: &token, cid, take: false, intent: Intent::Keep };
    let (client, events) = client::connect(&endpoint, &hello(80)).unwrap();
    start(&client);
    client.input(b"kept\n", None, WAIT).unwrap();
    output_until(&events, "kept\r\nkept");
    client.call(|op| Ctl::Detach { op, intent: Intent::Keep }, WAIT).unwrap();
    drop(client);
    std::thread::sleep(Duration::from_millis(200));
    let metas = pitwall_hold::meta::list(&boot.dir);
    assert_eq!(metas.len(), 1);
    assert_eq!(pitwall_hold::meta::life(&metas[0]), pitwall_hold::meta::Life::Alive);
    let (again, _events) = client::connect(&endpoint, &hello(81)).unwrap();
    assert_eq!(again.welcome.state, pitwall_hold::proto::State::Running);
    let screen = again.call(|op| Ctl::Snapshot { op }, WAIT).unwrap();
    assert!(screen["data"].as_str().unwrap().contains("kept"), "{screen}");
    assert_eq!(again.call(|op| Ctl::Kill { op, grace_ms: 300 }, WAIT).unwrap()["stragglers"], 0);
    drop(again);
    let deadline = Instant::now() + WAIT;
    while pitwall_hold::meta::stamp(pid).unwrap().is_some() {
        assert!(Instant::now() < deadline, "the holder never ended");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(pitwall_hold::meta::list(&boot.dir).is_empty());
}

// A holder no core can reach is told to end by `SIGTERM` (an uninstall, a start that went
// unanswered): it ends its child's whole session first, the jobs that shrug off a hang-up too, which
// would otherwise run on unseen with no holder left to end them.
#[test]
fn a_holder_told_to_end_takes_its_session_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let boot = Boot {
        v: 1,
        id: format!("{}-{}", auth::hex(&auth::random(8)), auth::hex(&auth::random(8))),
        dir: dir.path().join("hold"),
        token: auth::hex(&auth::random(32)),
        kind: Kind::Pty,
        spawn: Spawn {
            argv: ["/bin/sh", "-c", "trap '' HUP; sleep 300 & echo up; exec sleep 300"].map(str::to_string).to_vec(),
            env: vec![("PATH".into(), "/usr/bin:/bin".into())],
            cwd: Some("/".into()),
            cols: 60,
            rows: 12,
            login: false,
        },
        intent: Intent::End,
        tab: json!({}),
        bin: String::new(),
        tied: false,
        model: true,
    };
    let ready = launch::launch(std::path::Path::new(env!("CARGO_BIN_EXE_pitwall-hold")), &boot).unwrap();
    let pid = ready.pid.unwrap();
    let token = auth::unhex(&boot.token).unwrap();
    let hello = Hello { id: &boot.id, token: &token, cid: 90, take: false, intent: Intent::Keep };
    let (client, events) = client::connect(&ready.endpoint.clone().unwrap(), &hello).unwrap();
    let child = start(&client)["child"].as_u64().unwrap() as u32;
    output_until(&events, "up");
    let tree = Tree::new(child);
    let deadline = Instant::now() + WAIT;
    while tree.members().len() < 2 {
        assert!(Instant::now() < deadline, "the jobs never started");
        std::thread::sleep(Duration::from_millis(20));
    }
    client.call(|op| Ctl::Detach { op, intent: Intent::Keep }, WAIT).unwrap();
    drop(client);
    // SAFETY: the holder this test launched.
    assert_eq!(unsafe { libc::kill(pid as libc::pid_t, libc::SIGTERM) }, 0);
    let deadline = Instant::now() + WAIT;
    while pitwall_hold::meta::stamp(pid).unwrap().is_some() || !tree.members().is_empty() {
        if Instant::now() > deadline {
            for member in tree.members() {
                // SAFETY: a process of the session this test started.
                unsafe { libc::kill(member, libc::SIGKILL) };
            }
            panic!("the session outlived its holder");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

// A core that comes back after its child ended learns the end, with the seq it came at: else its
// tab would wait for an end that never comes.
#[test]
fn an_end_is_told_again_to_the_next_controller() {
    let held = hold(Kind::Pipe, &["/bin/sh", "-c", "echo bye"]);
    let (client, events) = attach(&held, 60, false).unwrap();
    start(&client);
    let deadline = Instant::now() + WAIT;
    let mut told = None;
    while Instant::now() < deadline && told.is_none() {
        if let Ok(Event::Ctl(Ctl::Exited { code, seq, .. })) = events.recv_timeout(Duration::from_millis(100)) {
            told = Some((code, seq));
        }
    }
    let (code, seq) = told.expect("the end wasn't told");
    assert_eq!(code, Some(0));
    drop(client);
    std::thread::sleep(Duration::from_millis(100));
    let (again, events) = attach(&held, 61, false).unwrap();
    assert_eq!(again.welcome.state, pitwall_hold::proto::State::Exited);
    let deadline = Instant::now() + WAIT;
    let mut lines = 0;
    let mut retold = None;
    while Instant::now() < deadline && retold.is_none() {
        match events.recv_timeout(Duration::from_millis(100)) {
            Ok(Event::Line(_)) => lines += 1,
            Ok(Event::Ctl(Ctl::Exited { code, seq, .. })) => retold = Some((code, seq)),
            _ => {}
        }
    }
    assert_eq!(retold, Some((code, seq)));
    assert_eq!(lines, 1, "the end came before the line it follows");
    again.call(|op| Ctl::Release { op }, WAIT).unwrap();
    drop(again);
    wait_ended(&held.handle);
}

// Linux ties a child's parent-death signal to the thread that started it: a chat started from a
// connection's thread was ended as soon as that connection went, its holder alive.
#[cfg(target_os = "linux")]
#[test]
fn a_chat_outlives_the_connection_that_started_it() {
    let held = hold(Kind::Pipe, &["/bin/sleep", "30"]);
    let (client, _events) = attach(&held, 70, false).unwrap();
    let child = start(&client)["child"].as_u64().unwrap() as i32;
    client.call(|op| Ctl::Detach { op, intent: Intent::Keep }, WAIT).unwrap();
    drop(client);
    std::thread::sleep(Duration::from_millis(500));
    // SAFETY: signal 0 only asks whether the process is there.
    assert_eq!(unsafe { libc::kill(child, 0) }, 0, "the chat ended with its connection");
    let (again, _events) = attach(&held, 71, false).unwrap();
    again.call(|op| Ctl::Kill { op, grace_ms: 200 }, WAIT).unwrap();
    drop(again);
    wait_ended(&held.handle);
}


/// A shell with a program in front of it that reads nothing and then ends, `keys` waiting for it,
/// with `owned` its group's; whether a command in them ran in the shell.
fn keys_past_a_programs_end(owned: bool) -> (Value, bool) {
    let dir = tempfile::tempdir().unwrap();
    let held = hold(Kind::Pty, &["/bin/sh", "-i"]);
    let (client, events) = attach(&held, 71, false).unwrap();
    start(&client);
    client.input(format!("cd '{}'\r", dir.path().display()).as_bytes(), None, WAIT).unwrap();
    client.input(b"sh -c 'stty raw -echo; echo up-$((40+2)); sleep 2; stty sane'\r", None, WAIT).unwrap();
    output_until(&events, "up-42");
    let shell = pitwall_hold::meta::list(&held.boot.dir)[0].child.unwrap();
    // The program under the shell: a group of its own.
    let ps = std::process::Command::new("ps").args(["-o", "tpgid=", "-p", &shell.to_string()]).output().unwrap();
    let group: u32 = String::from_utf8_lossy(&ps.stdout).trim().parse().unwrap();
    assert_ne!(group, shell);
    let owner = serde_json::to_vec(&json!({ "pid": group })).unwrap();
    let keys = format!("{}\rtouch leaked\r", ":\r".repeat(4000));
    let done = client.input(keys.as_bytes(), owned.then_some(owner.as_slice()), WAIT * 3).unwrap();
    client.input(b"\rtouch mine\r", None, WAIT).unwrap();
    let deadline = Instant::now() + WAIT * 2;
    while !dir.path().join("mine").exists() {
        assert!(Instant::now() < deadline, "the shell takes no more input");
        std::thread::sleep(Duration::from_millis(20));
    }
    client.call(|op| Ctl::Kill { op, grace_ms: 200 }, WAIT).unwrap();
    (done, dir.path().join("leaked").exists())
}

// Keys for a program that ended while they waited never run in its shell; without their owner
// they do, as anything typed into a terminal does.
#[test]
fn input_with_an_owner_goes_to_no_other_program() {
    let (done, leaked) = keys_past_a_programs_end(false);
    assert!(done["whole"] == true && leaked, "the stand-in proves nothing: {done}");
    let (done, leaked) = keys_past_a_programs_end(true);
    assert!(!leaked, "keys ran in the shell: {done}");
    assert_eq!(done["whole"], false);
}

// An owner that still holds the terminal gets all of a paste larger than the terminal's queue,
// however late it reads, and one that isn't there gets nothing.
#[test]
fn input_reaches_the_owner_it_names_whole() {
    let held = hold(Kind::Pty, &["/bin/sh", "-c", "stty raw -echo; echo up-$((40+2)); sleep 1; head -c 20000 | cksum; sleep 5"]);
    let (client, events) = attach(&held, 72, false).unwrap();
    start(&client);
    output_until(&events, "up-42");
    let child = pitwall_hold::meta::list(&held.boot.dir)[0].child.unwrap();
    let nobody = serde_json::to_vec(&json!({ "pid": 1 })).unwrap();
    assert_eq!(client.input(b"lost", Some(&nobody), WAIT).unwrap()["written"], 0);
    let owner = serde_json::to_vec(&json!({ "pid": child })).unwrap();
    assert_eq!(client.input("p".repeat(20000).as_bytes(), Some(&owner), WAIT).unwrap()["whole"], true);
    let cksum = std::process::Command::new("sh").args(["-c", "head -c 20000 /dev/zero | tr '\\0' p | cksum"]).output().unwrap();
    output_until(&events, String::from_utf8_lossy(&cksum.stdout).split(' ').next().unwrap());
    assert_eq!(client.input(b"x", Some(b"not json"), WAIT), Err(CallError::Failed("malformed".into())));
    client.call(|op| Ctl::Kill { op, grace_ms: 200 }, WAIT).unwrap();
}
