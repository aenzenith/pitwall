//! The door end to end over a real socket, as the phone app talks to it: a pairing only with the
//! QR's secret, the user's yes and a locked phone; a key it doesn't know answered by nothing; an
//! act refused without its signature, with another key's, or above the phone's level; a request
//! id that doesn't rise and a phone removed cut off; a voice take held to its rights and limits,
//! and gone with its connection.

use std::io::Write;
use std::net::TcpStream;
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{Duration, Instant};

use p256::ecdsa::signature::Signer;
use p256::ecdsa::{Signature, SigningKey};
use p256::pkcs8::EncodePublicKey;
use pitwall_link::noise::{keypair, sas, Hand, Keypair, MODE_DAILY, MODE_PAIR};
use pitwall_link::qr::Qr;
use pitwall_link::wire::{Receiver, Sender};
use serde_json::{json, Value};

use crate::core::{Core, CoreConfig};

fn core_in(tmp: &Path, port: u16) -> Arc<Core> {
    let core = Core::new(
        CoreConfig {
            registry_dir: tmp.join("registry"),
            claude_dir: tmp.join("claude").join("projects"),
            codex_home: tmp.join("codex"),
            antigravity_home: tmp.join("antigravity"),
            settings_file: tmp.join("config").join("settings.json"),
            claude_settings: tmp.join("claude").join("settings.json"),
            legacy_registries: Vec::new(),
            title: "Pitwall".into(),
        },
        Arc::new(|_| {}),
    );
    let mut settings = core.settings();
    settings.phone_door.on = true;
    settings.phone_door.port = port;
    core.set_settings(settings);
    core.phone_door_follow();
    core
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

fn wait_for(mut done: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    false
}

struct Phone {
    noise: Keypair,
    act: SigningKey,
    device: String,
}

struct Line {
    stream: TcpStream,
    tx: Sender,
    rx: Receiver,
    hash: [u8; 32],
    next: u64,
}

impl Line {
    fn send(&mut self, message: &Value) {
        let bytes = serde_json::to_vec(message).unwrap();
        self.tx.send(&mut self.stream, &bytes).unwrap();
    }

    fn recv(&mut self) -> Option<Value> {
        let bytes = self.rx.recv(&mut self.stream).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    /// The Mac ends this line: read to its end, which a mere silence isn't.
    fn ends(&mut self) {
        loop {
            match self.rx.recv(&mut self.stream) {
                Ok(_) => {}
                Err(pitwall_link::LinkError::Io(error)) => {
                    assert!(!matches!(error.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut), "the line is still open");
                    return;
                }
                Err(_) => return,
            }
        }
    }

    /// The reply to request `id`, past the events before it.
    fn reply(&mut self, id: u64) -> Option<Value> {
        loop {
            let message = self.recv()?;
            if message.get("id").and_then(Value::as_u64) == Some(id) {
                return Some(message);
            }
        }
    }

    fn call(&mut self, verb: &str, args: Value) -> Option<Value> {
        self.next += 1;
        let id = self.next;
        self.send(&json!({ "id": id, "verb": verb, "args": args }));
        self.reply(id)
    }

    fn act(&mut self, phone: &Phone, signer: &SigningKey, verb: &str, args: Value) -> Option<Value> {
        self.next += 1;
        let id = self.next;
        let bytes = pitwall_link::act::act_bytes(&phone.device, &self.hash, id, verb, &args);
        let signature: Signature = signer.sign(&bytes);
        let _ = phone;
        self.send(&json!({ "id": id, "verb": verb, "args": args, "sig": pitwall_link::b64(signature.to_der().as_bytes()) }));
        self.reply(id)
    }
}

fn err(reply: &Option<Value>) -> Option<String> {
    reply.as_ref().and_then(|reply| reply.get("err")).and_then(Value::as_str).map(str::to_string)
}

/// Pairs a phone at `level`, the user saying `yes`; its device id when paired.
fn pair(core: &Arc<Core>, port: u16, level: &str, yes: bool, lock: bool) -> Option<Phone> {
    let status = core.phone_pair_start(level, "write").unwrap();
    let qr = Qr::decode(status.pairing.unwrap().qr.as_deref().unwrap()).unwrap();
    let noise = keypair().unwrap();
    let act = SigningKey::from_slice(&[7u8; 32]).unwrap();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    stream.write_all(&[MODE_PAIR]).unwrap();
    let mut hand = Hand::initiator(Some(&qr.psk().unwrap()), &noise, &qr.key().unwrap()).unwrap();
    let spki = act.verifying_key().to_public_key_der().unwrap();
    let hello = json!({ "kind": "pair", "pair": qr.pair, "name": "Test phone", "act": pitwall_link::b64(spki.as_bytes()), "lock": lock, "app": "0.1.0" });
    hand.write(&mut stream, &serde_json::to_vec(&hello).unwrap()).unwrap();
    hand.read(&mut stream).ok()?;
    let (mut tx, mut rx, hash) = hand.finish().unwrap();
    tx.send(&mut stream, br#"{"t":"pair-ready"}"#).unwrap();
    // The Mac shows the same six digits.
    assert!(wait_for(|| core.phone_status().pairing.is_some_and(|pairing| pairing.stage == "confirm" && pairing.sas.as_deref() == Some(sas(&hash).as_str()))));
    core.phone_pair_answer(yes);
    let answer: Value = serde_json::from_slice(&rx.recv(&mut stream).unwrap()).unwrap();
    if !yes {
        assert_eq!(answer["ev"], "refused");
        return None;
    }
    assert_eq!(answer["ev"], "paired");
    Some(Phone { noise, act, device: answer["device"].as_str().unwrap().to_string() })
}

fn daily(core: &Arc<Core>, port: u16, noise: &Keypair, device: &str) -> Option<Line> {
    let mac_key = {
        let store = core.door.shared.store();
        store.key().public
    };
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    stream.write_all(&[MODE_DAILY]).unwrap();
    let mut hand = Hand::initiator(None, noise, &mac_key).unwrap();
    hand.write(&mut stream, &serde_json::to_vec(&json!({ "kind": "hello", "device": device, "app": "0.1.0" })).unwrap()).unwrap();
    hand.read(&mut stream).ok()?;
    let (tx, rx, hash) = hand.finish().unwrap();
    Some(Line { stream, tx, rx, hash, next: 0 })
}

#[test]
fn pairing_needs_the_users_yes_and_a_locked_phone() {
    let tmp = tempfile::tempdir().unwrap();
    let port = free_port();
    let core = core_in(tmp.path(), port);
    // A phone without a screen lock is never paired.
    let status = core.phone_pair_start("watch", "off").unwrap();
    let qr = Qr::decode(status.pairing.unwrap().qr.as_deref().unwrap()).unwrap();
    let noise = keypair().unwrap();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    stream.write_all(&[MODE_PAIR]).unwrap();
    let mut hand = Hand::initiator(Some(&qr.psk().unwrap()), &noise, &qr.key().unwrap()).unwrap();
    let spki = SigningKey::from_slice(&[7u8; 32]).unwrap().verifying_key().to_public_key_der().unwrap();
    hand.write(&mut stream, &serde_json::to_vec(&json!({ "kind": "pair", "pair": qr.pair, "name": "x", "act": pitwall_link::b64(spki.as_bytes()), "lock": false })).unwrap()).unwrap();
    assert!(hand.read(&mut stream).is_err());
    // The user says no: nothing is kept.
    assert!(pair(&core, port, "watch", false, true).is_none());
    assert!(core.phone_status().devices.is_empty());
    // A wrong secret can't read the Mac's answer.
    let status = core.phone_pair_start("watch", "off").unwrap();
    let qr = Qr::decode(status.pairing.unwrap().qr.as_deref().unwrap()).unwrap();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    stream.write_all(&[MODE_PAIR]).unwrap();
    let mut hand = Hand::initiator(Some(&[1u8; 32]), &noise, &qr.key().unwrap()).unwrap();
    hand.write(&mut stream, &serde_json::to_vec(&json!({ "kind": "pair", "pair": qr.pair, "name": "x", "act": pitwall_link::b64(spki.as_bytes()), "lock": true })).unwrap()).unwrap();
    assert!(hand.read(&mut stream).is_err());
    assert!(core.phone_status().devices.is_empty());
}

#[test]
fn only_a_paired_key_comes_in_and_acts_are_signed_and_ranked() {
    let tmp = tempfile::tempdir().unwrap();
    let port = free_port();
    let core = core_in(tmp.path(), port);
    let phone = pair(&core, port, "answer", true, true).unwrap();
    // A key the Mac never paired hears nothing back.
    assert!(daily(&core, port, &keypair().unwrap(), &phone.device).is_none());

    let mut line = daily(&core, port, &phone.noise, &phone.device).unwrap();
    let hello = line.call("hello", json!({ "app": "0.1.0", "proto": 1 })).unwrap();
    assert_eq!(hello["data"]["level"], "answer");
    // Writing needs Yönetir: an answering phone only watches.
    assert_eq!(hello["data"]["terminal"], "watch");
    assert_eq!(line.call("view.sub", json!({})).unwrap()["ok"], true);
    // Above its level: refused before anything else.
    assert_eq!(err(&line.act(&phone, &phone.act, "server.start", json!({ "project": "x" }))).as_deref(), Some("level"));
    // An act of its level without a signature, or with another key's: refused.
    assert_eq!(err(&line.call("card.done", json!({ "id": "c1" }))).as_deref(), Some("sig"));
    let stranger = SigningKey::from_slice(&[8u8; 32]).unwrap();
    assert_eq!(err(&line.act(&phone, &stranger, "card.done", json!({ "id": "c1" }))).as_deref(), Some("sig"));
    // Its own signature gets through to the verb, which finds no such card.
    assert_eq!(err(&line.act(&phone, &phone.act, "card.done", json!({ "id": "c1" }))).as_deref(), Some("gone"));
    // The terminal's write grant is above it too.
    assert_eq!(err(&line.call("tab.input", json!({ "tab": 1, "data": "x" }))).as_deref(), Some("level"));

    // Raised to Yönetir in Settings: the connection is cut, whatever it watched with it, and the
    // phone comes back with its new right in its hello.
    core.phone_device_set(&phone.device, Some("manage"), Some("write"), None).unwrap();
    line.ends();
    let mut line = daily(&core, port, &phone.noise, &phone.device).unwrap();
    let hello = line.call("hello", json!({ "app": "0.1.0", "proto": 1 })).unwrap();
    assert_eq!((hello["data"]["level"].as_str(), hello["data"]["terminal"].as_str()), (Some("manage"), Some("write")));
    assert_eq!(err(&line.act(&phone, &phone.act, "server.start", json!({ "project": "x" }))).as_deref(), Some("gone"));
    // Keys without a grant: refused.
    assert_eq!(err(&line.call("tab.input", json!({ "tab": 1, "data": "x" }))).as_deref(), Some("grant"));
    assert_eq!(err(&line.call("tab.image", json!({ "tab": 1, "images": ["data:image/png;base64,iVBORw0KGgo="] }))).as_deref(), Some("grant"));
    // A second connection of the same phone takes the first one's place.
    let mut second = daily(&core, port, &phone.noise, &phone.device).unwrap();
    assert_eq!(second.call("hello", json!({})).unwrap()["ok"], true);
    line.ends();
    let mut line = second;

    // An id that doesn't rise ends the connection.
    line.send(&json!({ "id": 1, "verb": "hello", "args": {} }));
    line.ends();

    // Removed: its key comes in no more.
    let mut again = daily(&core, port, &phone.noise, &phone.device).unwrap();
    assert_eq!(again.call("hello", json!({})).unwrap()["ok"], true);
    core.phone_device_remove(&phone.device).unwrap();
    let mut revoked = false;
    while let Some(message) = again.recv() {
        revoked |= message.get("ev").and_then(Value::as_str) == Some("revoked");
    }
    assert!(revoked);
    assert!(daily(&core, port, &phone.noise, &phone.device).is_none());
}

/// A door for the phone app's own client (`pitwall-mobile`, `link::tests::against_a_real_mac`):
/// run by hand, never in CI. It lists a made-up project, writes the pairing's QR text into
/// `$PW_E2E_DIR/qr.txt`, says yes to the phone that shows up, and serves it for `$PW_E2E_SECS`
/// seconds; then the board's cards go into `board.json` beside it.
#[test]
#[ignore]
fn serves_a_real_phone() {
    let dir = std::path::PathBuf::from(std::env::var("PW_E2E_DIR").unwrap_or_else(|_| "/tmp/pw-e2e".into()));
    std::fs::create_dir_all(&dir).unwrap();
    let secs: u64 = std::env::var("PW_E2E_SECS").ok().and_then(|secs| secs.parse().ok()).unwrap_or(60);
    let port: u16 = std::env::var("PW_E2E_PORT").ok().and_then(|port| port.parse().ok()).unwrap_or(47699);
    let tmp = tempfile::tempdir().unwrap();
    let project = tmp.path().join("projects").join("paddock");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("package.json"), r#"{"name":"paddock","scripts":{"dev":"vite"}}"#).unwrap();
    let core = core_in(tmp.path(), port);
    core.add_project(project.to_str().unwrap()).unwrap();
    // A script lap of its, every 30 minutes, for the phone's Laps page.
    {
        use crate::core::laps::{Lap, LapKind, Place, Script, When};
        let lap = Lap {
            name: "Nightly check".into(),
            kind: LapKind::Script,
            place: Place::Project { path: project.to_string_lossy().into_owned() },
            script: Some(Script::Text { text: "echo lap-$((40+2))".into() }),
            when: When::Every { minutes: 30, from: None, to: None, days: Vec::new() },
            ..Default::default()
        };
        core.lap_save(lap).unwrap();
    }
    // A stand-in for whisper: a phone's take is written down as "merhaba", its length noted.
    let ear = FakeEar::new();
    core.phone_set_ear(ear.clone());
    let status = core.phone_pair_start("manage", "write").unwrap();
    std::fs::write(dir.join("qr.txt"), status.pairing.unwrap().qr.unwrap()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(secs);
    let mut said = false;
    let path = project.to_string_lossy().into_owned();
    while Instant::now() < deadline {
        if let Some(pairing) = core.phone_status().pairing {
            if pairing.stage == "confirm" && !said {
                std::fs::write(dir.join("sas.txt"), pairing.sas.unwrap_or_default()).unwrap();
                core.phone_pair_answer(true);
                said = true;
            }
        }
        // `touch fire` in the folder: a permission wait of the project's, as Claude's hook tells it.
        if std::fs::remove_file(dir.join("fire")).is_ok() {
            core.signals(vec![signal(crate::core::signals::SignalKind::ClaudePermission, &path)]);
        }
        // `touch names`: the Mac's "Kilit ekranında proje adı" turned on for the paired phone.
        if std::fs::remove_file(dir.join("names")).is_ok() {
            for device in core.phone_status().devices {
                core.phone_device_names(&device.id, true).unwrap();
            }
        }
        // `<name>.canvas.json` (`file` beside it, `title`, `questions`): a canvas put up by a session
        // that runs nowhere, so that its answer waits; `touch take` has it read them (`answers.json`).
        for ask in std::fs::read_dir(&dir).unwrap().flatten().map(|each| each.path()).filter(|path| path.to_string_lossy().ends_with(".canvas.json")) {
            let put: Value = serde_json::from_slice(&std::fs::read(&ask).unwrap()).unwrap();
            std::fs::remove_file(&ask).unwrap();
            let file = std::fs::canonicalize(dir.join(put["file"].as_str().unwrap())).unwrap();
            let questions = serde_json::from_value(put["questions"].clone()).unwrap();
            core.canvas_put_up(crate::agent::Agent::Claude, CANVAS_SESSION, &core.snapshot().projects[0].path, file, put["title"].as_str().unwrap().into(), questions).map(|_| ()).unwrap();
        }
        if std::fs::remove_file(dir.join("take")).is_ok() {
            std::fs::write(dir.join("answers.json"), serde_json::to_vec(&core.canvas_take_answers(crate::agent::Agent::Claude, CANVAS_SESSION)).unwrap()).unwrap();
        }
        std::fs::write(dir.join("voice.json"), serde_json::to_vec(&ear.heard.lock().unwrap().iter().map(Vec::len).collect::<Vec<_>>()).unwrap()).unwrap();
        std::thread::sleep(Duration::from_millis(50));
    }
    let cards: Vec<Value> = core.board_state().iter().map(|card| json!({ "title": card.title, "column": format!("{:?}", card.column) })).collect();
    std::fs::write(dir.join("board.json"), serde_json::to_vec(&cards).unwrap()).unwrap();
    std::fs::write(dir.join("devices.json"), serde_json::to_vec(&core.phone_status().devices.iter().map(|device| json!({ "name": device.name, "level": device.level })).collect::<Vec<_>>()).unwrap()).unwrap();
}

const CANVAS_SESSION: &str = "0b5f3a52-6c1e-4b0e-9f0a-2f6f0f5f8a11";

/// A stand-in for the Mac's whisper: what it was given, and a gate a test holds it at.
#[derive(Default)]
struct FakeEar {
    ready: std::sync::atomic::AtomicBool,
    heard: std::sync::Mutex<Vec<Vec<f32>>>,
    hold: std::sync::Mutex<bool>,
    open: std::sync::Condvar,
}

impl FakeEar {
    fn new() -> Arc<FakeEar> {
        let ear = Arc::new(FakeEar::default());
        ear.ready.store(true, std::sync::atomic::Ordering::SeqCst);
        ear
    }

    fn held(&self, held: bool) {
        *self.hold.lock().unwrap() = held;
        self.open.notify_all();
    }

    fn takes(&self) -> usize {
        self.heard.lock().unwrap().len()
    }
}

impl super::voice::Ear for FakeEar {
    fn supported(&self) -> bool {
        true
    }

    fn ready(&self, _: crate::voice::models::Model) -> bool {
        self.ready.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn write_down(&self, _: crate::voice::models::Model, samples: &[f32], _: &str, _: &str) -> Result<Option<String>, &'static str> {
        self.heard.lock().unwrap().push(samples.to_vec());
        let mut held = self.hold.lock().unwrap();
        while *held {
            held = self.open.wait(held).unwrap();
        }
        Ok(Some("merhaba".into()))
    }
}

/// `count` samples of a pattern no file holds by chance, as a phone sends them.
fn pcm(count: usize) -> String {
    let bytes: Vec<u8> = (0..count).flat_map(|i| ((i % 97) as i16 * 331 - 16000).to_le_bytes()).collect();
    pitwall_link::b64(&bytes)
}

fn voice_err(line: &mut Line, verb: &str, args: Value) -> Option<String> {
    err(&line.call(verb, args))
}

#[test]
fn a_phones_voice_needs_its_level_and_its_switch() {
    let tmp = tempfile::tempdir().unwrap();
    let port = free_port();
    let core = core_in(tmp.path(), port);
    let ear = FakeEar::new();
    core.phone_set_ear(ear.clone());
    // Bakar: no voice, whatever the switch says.
    let phone = pair(&core, port, "watch", true, true).unwrap();
    let mut line = daily(&core, port, &phone.noise, &phone.device).unwrap();
    assert_eq!(line.call("hello", json!({})).unwrap()["data"]["voice"], false);
    assert_eq!(voice_err(&mut line, "voice.begin", json!({})).as_deref(), Some("level"));
    assert_eq!(voice_err(&mut line, "voice.end", json!({ "take": "x" })).as_deref(), Some("level"));

    // Yanıtlar: the phone may speak, and a take is written down.
    core.phone_device_set(&phone.device, Some("answer"), None, None).unwrap();
    line.ends();
    let mut line = daily(&core, port, &phone.noise, &phone.device).unwrap();
    assert_eq!(line.call("hello", json!({})).unwrap()["data"]["voice"], true);
    let take = line.call("voice.begin", json!({ "lang": "tr" })).unwrap()["data"]["take"].as_str().unwrap().to_string();
    assert_eq!(line.call("voice.chunk", json!({ "take": take, "seq": 0, "pcm": pcm(1600) })).unwrap()["ok"], true);
    assert_eq!(line.call("voice.end", json!({ "take": take })).unwrap()["data"]["text"], "merhaba");
    assert_eq!(ear.takes(), 1);

    // The model missing on the Mac: the phone is told so before it records.
    ear.ready.store(false, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(voice_err(&mut line, "voice.begin", json!({})).as_deref(), Some("missing"));
    ear.ready.store(true, std::sync::atomic::Ordering::SeqCst);

    // Its switch off on the Mac: cut, and it comes back without voice; a take begun before goes.
    let take = line.call("voice.begin", json!({})).unwrap()["data"]["take"].as_str().unwrap().to_string();
    assert_eq!(line.call("voice.chunk", json!({ "take": take, "seq": 0, "pcm": pcm(1600) })).unwrap()["ok"], true);
    core.phone_device_voice(&phone.device, false).unwrap();
    line.ends();
    assert!(!core.phone_status().devices[0].voice);
    let mut line = daily(&core, port, &phone.noise, &phone.device).unwrap();
    assert_eq!(line.call("hello", json!({})).unwrap()["data"]["voice"], false);
    assert_eq!(voice_err(&mut line, "voice.begin", json!({})).as_deref(), Some("level"));
    assert_eq!(voice_err(&mut line, "voice.chunk", json!({ "take": take, "seq": 1, "pcm": pcm(16) })).as_deref(), Some("level"));
    assert_eq!(ear.takes(), 1);
}

#[test]
fn a_voice_take_is_held_to_its_limits() {
    let tmp = tempfile::tempdir().unwrap();
    let port = free_port();
    let core = core_in(tmp.path(), port);
    let ear = FakeEar::new();
    core.phone_set_ear(ear.clone());
    let phone = pair(&core, port, "answer", true, true).unwrap();
    let mut line = daily(&core, port, &phone.noise, &phone.device).unwrap();
    let begin = |line: &mut Line| line.call("voice.begin", json!({})).unwrap()["data"]["take"].as_str().unwrap().to_string();

    // A piece out of turn drops the take.
    let take = begin(&mut line);
    assert_eq!(line.call("voice.chunk", json!({ "take": take, "seq": 0, "pcm": pcm(1600) })).unwrap()["ok"], true);
    assert_eq!(voice_err(&mut line, "voice.chunk", json!({ "take": take, "seq": 2, "pcm": pcm(1600) })).as_deref(), Some("bad"));
    assert_eq!(voice_err(&mut line, "voice.chunk", json!({ "take": take, "seq": 1, "pcm": pcm(1600) })).as_deref(), Some("gone"));
    // A piece too big drops it too, unread.
    let take = begin(&mut line);
    assert_eq!(voice_err(&mut line, "voice.chunk", json!({ "take": take, "seq": 0, "pcm": pcm(super::voice::PIECE_BYTES / 2 + 1) })).as_deref(), Some("bad"));
    assert_eq!(voice_err(&mut line, "voice.end", json!({ "take": take })).as_deref(), Some("gone"));
    // A second take takes the first one's place.
    let first = begin(&mut line);
    let take = begin(&mut line);
    assert_eq!(voice_err(&mut line, "voice.chunk", json!({ "take": first, "seq": 0, "pcm": pcm(1600) })).as_deref(), Some("gone"));

    // Two minutes at most: what comes past them is let go and the phone told the take is full.
    let piece = super::voice::PIECE_BYTES / 2;
    let most = super::voice::RATE as usize * 120;
    let mut seq = 0;
    let mut full = false;
    while !full {
        let reply = line.call("voice.chunk", json!({ "take": take, "seq": seq, "pcm": pcm(piece) })).unwrap();
        assert_eq!(reply["ok"], true, "{reply}");
        full = reply["data"]["full"] == true;
        seq += 1;
    }
    assert_eq!(voice_err(&mut line, "voice.chunk", json!({ "take": take, "seq": seq, "pcm": pcm(piece) })).as_deref(), Some("limit"));
    // Held at the gate: while it is written down, no other take begins.
    ear.held(true);
    line.next += 1;
    let end_id = line.next;
    line.send(&json!({ "id": end_id, "verb": "voice.end", "args": { "take": take } }));
    assert!(wait_for(|| ear.takes() == 1));
    assert_eq!(voice_err(&mut line, "voice.begin", json!({})).as_deref(), Some("busy"));
    ear.held(false);
    assert_eq!(line.reply(end_id).unwrap()["data"]["text"], "merhaba");
    assert_eq!(ear.heard.lock().unwrap()[0].len(), most);
    // The sound went nowhere but the ear: no file holds a piece of it.
    let marker = pitwall_link::unb64(&pcm(64)).unwrap();
    let mut files = vec![tmp.path().to_path_buf()];
    while let Some(at) = files.pop() {
        if at.is_dir() {
            files.extend(std::fs::read_dir(&at).unwrap().map(|entry| entry.unwrap().path()));
        } else if let Ok(bytes) = std::fs::read(&at) {
            assert!(!bytes.windows(marker.len()).any(|window| window == marker.as_slice()), "{at:?}");
            assert!(!String::from_utf8_lossy(&bytes).contains(&pcm(48)), "{at:?}");
        }
    }
}

#[test]
fn a_voice_take_goes_with_its_connection() {
    let tmp = tempfile::tempdir().unwrap();
    let port = free_port();
    let core = core_in(tmp.path(), port);
    let ear = FakeEar::new();
    core.phone_set_ear(ear.clone());
    let phone = pair(&core, port, "answer", true, true).unwrap();

    // A take whose line dropped is gone: the next connection can't end it.
    let mut line = daily(&core, port, &phone.noise, &phone.device).unwrap();
    let take = line.call("voice.begin", json!({})).unwrap()["data"]["take"].as_str().unwrap().to_string();
    assert_eq!(line.call("voice.chunk", json!({ "take": take, "seq": 0, "pcm": pcm(1600) })).unwrap()["ok"], true);
    let conn = core.door.shared.conns().iter().find(|conn| conn.device == phone.device).cloned().unwrap();
    assert!(conn.voice_slot(|slot| slot.is_some()));
    drop(line);
    // Its sound leaves the Mac's memory with the line.
    assert!(wait_for(|| conn.voice_slot(|slot| slot.is_none())));
    drop(conn);
    let mut line = daily(&core, port, &phone.noise, &phone.device).unwrap();
    assert_eq!(voice_err(&mut line, "voice.end", json!({ "take": take })).as_deref(), Some("gone"));
    assert_eq!(ear.takes(), 0);

    // Cut while it is written down: whisper finishes, and its text goes nowhere.
    let take = line.call("voice.begin", json!({})).unwrap()["data"]["take"].as_str().unwrap().to_string();
    assert_eq!(line.call("voice.chunk", json!({ "take": take, "seq": 0, "pcm": pcm(1600) })).unwrap()["ok"], true);
    ear.held(true);
    line.next += 1;
    let end_id = line.next;
    line.send(&json!({ "id": end_id, "verb": "voice.end", "args": { "take": take } }));
    assert!(wait_for(|| ear.takes() == 1));
    core.phone_cut(Some(&phone.device));
    ear.held(false);
    let mut answered = false;
    while let Some(message) = line.recv() {
        answered |= message.get("id").and_then(Value::as_u64) == Some(end_id);
    }
    assert!(!answered);
    // The phone comes back and speaks again.
    let mut line = daily(&core, port, &phone.noise, &phone.device).unwrap();
    assert!(line.call("voice.begin", json!({})).unwrap()["data"]["take"].is_string());
}

/// A listener on 127.0.0.1 that answers every request with `status` and hands over each request
/// as it came, head and body.
fn wake_listener(status: u16) -> (String, std::sync::mpsc::Receiver<String>) {
    use std::io::{BufRead, BufReader, Read};
    let socket = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/up/AbC123", socket.local_addr().unwrap());
    let (heard, requests) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for stream in socket.incoming().flatten() {
            let mut reader = BufReader::new(stream);
            let mut request = String::new();
            let mut length = 0;
            loop {
                let mut line = String::new();
                let read = reader.read_line(&mut line).unwrap_or(0);
                request.push_str(&line);
                if read == 0 || line == "\r\n" {
                    break;
                }
                if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap_or(0);
                }
            }
            let mut body = vec![0; length];
            let _ = reader.read_exact(&mut body);
            request.push_str(&String::from_utf8_lossy(&body));
            let _ = write!(reader.get_mut(), "HTTP/1.1 {status} Answer\r\ncontent-length: 0\r\nconnection: close\r\n\r\n");
            if heard.send(request).is_err() {
                break;
            }
        }
    });
    (address, requests)
}

fn signal(kind: crate::core::signals::SignalKind, path: &str) -> crate::core::signals::Signal {
    crate::core::signals::Signal { kind, path: path.into(), name: "paddock".into(), detail: Some("Bash".into()), agent: crate::agent::Agent::Claude }
}

const QUIET: Duration = Duration::from_millis(500);

#[test]
fn a_wake_carries_nothing_and_goes_only_for_ticked_events_unmuted_while_the_door_is_open() {
    use crate::core::signals::SignalKind;
    let tmp = tempfile::tempdir().unwrap();
    let port = free_port();
    let core = core_in(tmp.path(), port);
    core.door.shared.wakes.set_window(Duration::from_millis(50));
    let phone = pair(&core, port, "watch", true, true).unwrap();
    let (address, requests) = wake_listener(201);
    core.door.shared.store().set_push(&phone.device, Some(address), vec!["permission".into()]).unwrap();
    let path = tmp.path().join("clients").join("paddock").to_string_lossy().into_owned();

    core.signals(vec![signal(SignalKind::ClaudePermission, &path)]);
    let request = requests.recv_timeout(Duration::from_secs(10)).unwrap();
    let (head, body) = request.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("POST /up/AbC123 HTTP/1.1"), "{head}");
    assert!(head.to_ascii_lowercase().contains("urgency: high"));
    // Nothing of the event: no body, no name, no path, no kind, no tool.
    assert!(body.is_empty());
    for word in ["paddock", "clients", "Bash", "permission", "claude"] {
        assert!(!request.contains(word), "{word} in {request}");
    }

    // A box the phone didn't tick wakes nothing.
    core.signals(vec![signal(SignalKind::ServerCrashed, &path)]);
    assert!(requests.recv_timeout(QUIET).is_err());

    // A muted project's event wakes nothing.
    let mut settings = core.settings();
    settings.notifications.muted = vec![path.clone()];
    core.set_settings(settings);
    core.signals(vec![signal(SignalKind::ClaudePermission, &path)]);
    assert!(requests.recv_timeout(QUIET).is_err());

    // Nor anything while the door is closed.
    let mut settings = core.settings();
    settings.notifications.muted.clear();
    settings.phone_door.on = false;
    core.set_settings(settings);
    core.phone_door_follow();
    core.signals(vec![signal(SignalKind::ClaudePermission, &path)]);
    assert!(requests.recv_timeout(QUIET).is_err());
}

#[test]
fn wakes_close_together_are_two_and_a_gone_address_is_dropped() {
    use crate::core::signals::SignalKind;
    let tmp = tempfile::tempdir().unwrap();
    let port = free_port();
    let core = core_in(tmp.path(), port);
    core.door.shared.wakes.set_window(Duration::from_millis(400));
    let phone = pair(&core, port, "watch", true, true).unwrap();
    let (address, requests) = wake_listener(200);
    core.door.shared.store().set_push(&phone.device, Some(address), vec!["permission".into(), "crashed".into()]).unwrap();
    let path = tmp.path().join("paddock").to_string_lossy().into_owned();

    // Five events at once: one wake at once, one more as the window ends.
    for _ in 0..5 {
        core.signals(vec![signal(SignalKind::ClaudePermission, &path)]);
    }
    assert!(requests.recv_timeout(Duration::from_secs(10)).is_ok());
    assert!(requests.recv_timeout(Duration::from_secs(10)).is_ok());
    assert!(requests.recv_timeout(Duration::from_millis(900)).is_err());

    // A distributor that knows the address no more: it is dropped, and the phone is shown so.
    let (gone, requests) = wake_listener(410);
    core.door.shared.store().set_push(&phone.device, Some(gone), vec!["crashed".into()]).unwrap();
    core.signals(vec![signal(SignalKind::ServerCrashed, &path)]);
    assert!(requests.recv_timeout(Duration::from_secs(10)).is_ok());
    assert!(wait_for(|| core.door.shared.store().device(&phone.device).is_some_and(|device| device.push.is_none())));
    let device = core.phone_status().devices.into_iter().find(|device| device.id == phone.device).unwrap();
    assert!(!device.wake);
}

/// A news line's handshake: the answer's payload when the Mac answered at all.
fn news(core: &Arc<Core>, port: u16, key: &Keypair) -> Option<Line> {
    let mac_key = core.door.shared.store().key().public;
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
    stream.write_all(&[pitwall_link::noise::MODE_NEWS]).unwrap();
    let mut hand = Hand::news_initiator(key, &mac_key).unwrap();
    hand.write(&mut stream, b"{}").unwrap();
    hand.read(&mut stream).ok()?;
    let (tx, rx, hash) = hand.finish().unwrap();
    Some(Line { stream, tx, rx, hash, next: 0 })
}

#[test]
fn the_news_line_names_projects_only_while_both_ends_said_so_and_hands_nothing_else() {
    use crate::core::signals::SignalKind;
    let tmp = tempfile::tempdir().unwrap();
    let port = free_port();
    let core = core_in(tmp.path(), port);
    let phone = pair(&core, port, "watch", true, true).unwrap();
    let news_key = keypair().unwrap();
    let mut line = daily(&core, port, &phone.noise, &phone.device).unwrap();
    line.call("hello", json!({ "app": "0.1.0", "proto": 1 })).unwrap();
    // The phone's own Noise key is never a news key.
    let refused = line.act(&phone, &phone.act, "news.set", json!({ "key": pitwall_link::b64(&phone.noise.public) }));
    assert_eq!(err(&refused).as_deref(), Some("bad"));
    let given = line.act(&phone, &phone.act, "news.set", json!({ "key": pitwall_link::b64(&news_key.public) }));
    assert_eq!(given.as_ref().and_then(|reply| reply["ok"].as_bool()), Some(true), "{given:?}");
    // The daily line never asks what the news line answers.
    assert_eq!(err(&line.call("notice.recent", json!({}))).as_deref(), Some("bad"));
    core.door.shared.store().set_push(&phone.device, None, vec!["permission".into()]).unwrap();

    // Names off on the Mac: the news key hears nothing back.
    assert!(news(&core, port, &news_key).is_none());
    core.phone_device_names(&phone.device, true).unwrap();
    // A key that is no phone's news key hears nothing either.
    assert!(news(&core, port, &keypair().unwrap()).is_none());

    let path = tmp.path().join("clients").join("paddock").to_string_lossy().into_owned();
    core.signals(vec![signal(SignalKind::ClaudePermission, &path), signal(SignalKind::ServerCrashed, &path)]);
    let mut lock_screen = news(&core, port, &news_key).unwrap();
    let recent = lock_screen.call("notice.recent", json!({ "since": 0 })).unwrap();
    let notices = recent["data"]["notices"].as_array().unwrap();
    // Only the box it ticked, by the project's name and the event: no path, no tool.
    assert_eq!(notices.len(), 1, "{recent}");
    assert_eq!(notices[0]["project"], "paddock");
    assert_eq!(notices[0]["event"], "claude-permission");
    let text = recent.to_string();
    for word in ["clients", "Bash", tmp.path().to_str().unwrap()] {
        assert!(!text.contains(word), "{word} in {text}");
    }
    let since = recent["data"]["now"].as_u64().unwrap();
    assert!(lock_screen.call("notice.recent", json!({ "since": since })).unwrap()["data"]["notices"].as_array().unwrap().is_empty());
    // Any other verb ends the line.
    assert_eq!(err(&lock_screen.call("hello", json!({}))).as_deref(), Some("level"));
    assert!(lock_screen.recv().is_none());

    // Names turned off on the Mac, or the key taken back, and it hears nothing again.
    core.phone_device_names(&phone.device, false).unwrap();
    assert!(news(&core, port, &news_key).is_none());
    core.phone_device_names(&phone.device, true).unwrap();
    assert!(news(&core, port, &news_key).is_some());
    let taken = line.act(&phone, &phone.act, "news.set", json!({ "key": null }));
    assert_eq!(taken.as_ref().and_then(|reply| reply["ok"].as_bool()), Some(true));
    assert!(news(&core, port, &news_key).is_none());
    assert!(core.phone_status().devices.iter().all(|device| !device.news));
}

/// What the lock screen may name is kept only while some phone may ask for it: a door closed and
/// opened again, or a phone paired anew in its own place, leaves nothing of before to read
/// (Codex's final review, M2).
#[test]
fn the_news_held_goes_with_the_last_phone_that_may_read_it() {
    use crate::core::signals::SignalKind;
    let tmp = tempfile::tempdir().unwrap();
    let port = free_port();
    let core = core_in(tmp.path(), port);
    let phone = pair(&core, port, "watch", true, true).unwrap();
    let news_key = keypair().unwrap();
    let mut line = daily(&core, port, &phone.noise, &phone.device).unwrap();
    line.call("hello", json!({ "app": "0.1.0", "proto": 1 })).unwrap();
    let given = line.act(&phone, &phone.act, "news.set", json!({ "key": pitwall_link::b64(&news_key.public) }));
    assert_eq!(given.as_ref().and_then(|reply| reply["ok"].as_bool()), Some(true), "{given:?}");
    core.door.shared.store().set_push(&phone.device, None, vec!["permission".into()]).unwrap();
    core.phone_device_names(&phone.device, true).unwrap();
    let path = tmp.path().join("clients").join("paddock").to_string_lossy().into_owned();
    core.signals(vec![signal(SignalKind::ClaudePermission, &path)]);
    assert_eq!(core.door.shared.notices.recent(&["permission".into()], 0, super::now_ms()).len(), 1);
    drop(line);

    // The door closed: nothing of before is held for when it opens again.
    let mut settings = core.settings();
    settings.phone_door.on = false;
    core.set_settings(settings);
    core.phone_door_follow();
    assert!(core.door.shared.notices.recent(&["permission".into()], 0, super::now_ms()).is_empty(), "the door closed and the news stayed");
}

/// A news line lasts its 15 seconds whole, however slowly its bytes come: one byte now and then
/// keeps no connection's place (Codex's final review, M3).
#[test]
fn a_news_line_that_drips_ends_on_time() {
    use std::io::Read;
    let tmp = tempfile::tempdir().unwrap();
    let port = free_port();
    let _core = core_in(tmp.path(), port);
    let started = Instant::now();
    let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
    stream.write_all(&[pitwall_link::noise::MODE_NEWS, 0xff, 0xff]).unwrap();
    // Asked now and then, never by a read that times out: Windows leaves such a socket undefined.
    stream.set_nonblocking(true).unwrap();
    let mut closed = None;
    while started.elapsed() < Duration::from_secs(22) {
        let mut byte = [0u8; 1];
        match stream.read(&mut byte) {
            Ok(0) => {
                closed = Some(started.elapsed());
                break;
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(400)),
            // Reset or aborted: the door let go with our last byte unread.
            Err(_) => {
                closed = Some(started.elapsed());
                break;
            }
            Ok(_) => panic!("the door answered a handshake it never had"),
        }
        if stream.write_all(&[0]).is_err() {
            closed = Some(started.elapsed());
            break;
        }
    }
    assert!(closed.is_some_and(|after| (Duration::from_secs(14)..=Duration::from_secs(16)).contains(&after)), "not its 15 seconds: {:?}", closed.unwrap_or(started.elapsed()));
}

/// A malformed piece drops its take, and one take at a time waits for whisper, whichever line it
/// came on: a phone that reconnects while its last take is written down is told the Mac is busy,
/// rather than piling takes up in memory (Codex's final review, M4 and M5).
#[test]
fn a_bad_piece_drops_its_take_and_whisper_takes_one_at_a_time() {
    let tmp = tempfile::tempdir().unwrap();
    let port = free_port();
    let core = core_in(tmp.path(), port);
    let ear = FakeEar::new();
    core.phone_set_ear(ear.clone());
    let phone = pair(&core, port, "answer", true, true).unwrap();
    let mut line = daily(&core, port, &phone.noise, &phone.device).unwrap();
    let begin = |line: &mut Line| line.call("voice.begin", json!({})).unwrap()["data"]["take"].as_str().unwrap().to_string();

    // A piece without its sound, or with none, drops the take whole.
    let take = begin(&mut line);
    assert_eq!(voice_err(&mut line, "voice.chunk", json!({ "take": take, "seq": 0 })).as_deref(), Some("bad"));
    assert_eq!(voice_err(&mut line, "voice.chunk", json!({ "take": take, "seq": 0, "pcm": pcm(1600) })).as_deref(), Some("gone"));
    let take = begin(&mut line);
    assert_eq!(voice_err(&mut line, "voice.chunk", json!({ "take": take, "seq": 0, "pcm": "" })).as_deref(), Some("bad"));
    assert_eq!(voice_err(&mut line, "voice.end", json!({ "take": take })).as_deref(), Some("gone"));

    // One take held at whisper's gate; the line cut and the phone back with another.
    let take = begin(&mut line);
    assert_eq!(line.call("voice.chunk", json!({ "take": take, "seq": 0, "pcm": pcm(1600) })).unwrap()["ok"], true);
    ear.held(true);
    line.next += 1;
    line.send(&json!({ "id": line.next, "verb": "voice.end", "args": { "take": take } }));
    assert!(wait_for(|| ear.takes() == 1));
    core.phone_cut(Some(&phone.device));
    line.ends();
    let mut line = daily(&core, port, &phone.noise, &phone.device).unwrap();
    let take = begin(&mut line);
    assert_eq!(line.call("voice.chunk", json!({ "take": take, "seq": 0, "pcm": pcm(1600) })).unwrap()["ok"], true);
    assert_eq!(voice_err(&mut line, "voice.end", json!({ "take": take })).as_deref(), Some("busy"));
    assert_eq!(ear.takes(), 1);
    ear.held(false);
    // Once whisper is free, the next take is written down.
    let take = begin(&mut line);
    assert_eq!(line.call("voice.chunk", json!({ "take": take, "seq": 0, "pcm": pcm(1600) })).unwrap()["ok"], true);
    assert!(wait_for(|| !core.door.shared.voice_writing.load(Ordering::SeqCst)));
    assert_eq!(line.call("voice.end", json!({ "take": take })).unwrap()["data"]["text"], "merhaba");
}

/// A canvas's page is a file of the user's: a phone is given that page and what stands beside it
/// alone, by a word of its own connection's, never a path of the Mac's, and nothing of a project
/// that isn't listed.
#[test]
fn a_phone_reads_a_canvas_page_and_nothing_else_of_the_disk() {
    use crate::agent::Agent;
    let tmp = tempfile::tempdir().unwrap();
    let port = free_port();
    let core = core_in(tmp.path(), port);
    let project = std::fs::canonicalize(tmp.path()).unwrap().join("paddock");
    let folder = project.join("boards");
    std::fs::create_dir_all(folder.join(".git")).unwrap();
    std::fs::write(project.join("package.json"), "{}").unwrap();
    std::fs::write(project.join("above.png"), "above").unwrap();
    std::fs::write(folder.join(".env"), "SECRET").unwrap();
    std::fs::write(folder.join(".git").join("a.png"), "SECRET").unwrap();
    std::fs::write(folder.join("notes.txt"), "SECRET").unwrap();
    std::fs::write(folder.join("a b.png"), "a picture").unwrap();
    let long = format!("<link rel=preconnect href=https://example.com><p>{}</p>", "x".repeat(700 << 10));
    std::fs::write(folder.join("page.html"), &long).unwrap();
    core.add_project(project.to_str().unwrap()).unwrap();
    let listed = core.snapshot().projects[0].path.clone();
    let ask = |at: &str, session: &str| core.canvas_put_up(Agent::Claude, session, at, folder.join("page.html"), "Boards".into(), Vec::new()).map(|_| ()).unwrap();
    ask(&listed, "0b5f3a52-6c1e-4b0e-9f0a-2f6f0f5f8a11");
    ask("/elsewhere/unlisted", "11111111-2222-4333-8444-555555555555");
    let ids: Vec<(String, String)> = core.snapshot().canvases.iter().map(|canvas| (canvas.id.clone(), canvas.project.clone())).collect();
    let id_of = |at: &str| ids.iter().find(|(_, project)| project == at).unwrap().0.clone();

    let phone = pair(&core, port, "watch", true, true).unwrap();
    let mut line = daily(&core, port, &phone.noise, &phone.device).unwrap();
    assert_eq!(line.call("hello", json!({ "app": "1", "proto": 1 })).unwrap()["data"]["canvases"], 1);
    let view = line.call("view.sub", json!({})).unwrap();
    let shown = view["data"]["canvases"].as_array().unwrap();
    assert_eq!((shown.len(), &shown[0]["title"], &shown[0]["stand"]), (1, &json!("Boards"), &json!("waiting")));
    assert_eq!(err(&line.call("canvas.get", json!({ "id": id_of("/elsewhere/unlisted") }))).as_deref(), Some("gone"));

    let opened = line.call("canvas.get", json!({ "id": id_of(&listed) })).unwrap();
    for text in [&view, &opened] {
        assert!(!text.to_string().contains("page.html") && !text.to_string().contains(project.to_str().unwrap()), "{text}");
    }
    let word = opened["data"]["page"].as_str().unwrap().to_string();
    let read = |line: &mut Line, word: &str, path: &str, from: u64| line.call("canvas.read", json!({ "page": word, "path": path, "from": from }));

    // The page whole, though its file is written over between two pieces.
    let first = read(&mut line, &word, "", 0).unwrap()["data"].clone();
    std::fs::write(folder.join("page.html"), "<p>another</p>").unwrap();
    let mut bytes = pitwall_link::unb64(first["data"].as_str().unwrap()).unwrap();
    let rest = read(&mut line, &word, "", bytes.len() as u64).unwrap();
    bytes.extend(pitwall_link::unb64(rest["data"]["data"].as_str().unwrap()).unwrap());
    assert_eq!((bytes.len(), first["size"].as_u64()), (long.len(), Some(long.len() as u64)));
    let text = String::from_utf8(bytes).unwrap();
    assert!(text.ends_with("x</p>") && !text.contains("preconnect"));
    // Its last piece went: nothing of it is held to read on from.
    assert_eq!(err(&read(&mut line, &word, "", 10)).as_deref(), Some("gone"));

    let beside = read(&mut line, &word, "a%20b.png", 2).unwrap()["data"].clone();
    assert_eq!((pitwall_link::unb64(beside["data"].as_str().unwrap()).unwrap(), beside["size"].as_u64(), &beside["kind"]), (b"picture".to_vec(), Some(9), &json!("image/png")));
    for path in ["../above.png", "%2e%2e/above.png", ".env", ".git/a.png", "notes.txt", "page.html", "/etc/hosts", "gone.png"] {
        assert_eq!(err(&read(&mut line, &word, path, 0)).as_deref(), Some("gone"), "{path}");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(project.join("above.png"), folder.join("out.png")).unwrap();
        assert_eq!(err(&read(&mut line, &word, "out.png", 0)).as_deref(), Some("gone"));
        // The page swapped for a link elsewhere since it was opened.
        std::fs::write(project.join("other.html"), "other").unwrap();
        std::fs::remove_file(folder.join("page.html")).unwrap();
        std::os::unix::fs::symlink(project.join("other.html"), folder.join("page.html")).unwrap();
        assert_eq!(err(&read(&mut line, &word, "", 0)).as_deref(), Some("gone"));
    }

    // The word is this connection's, until it is closed.
    let other = pair(&core, port, "watch", true, true).unwrap();
    let mut second = daily(&core, port, &other.noise, &other.device).unwrap();
    assert_eq!(err(&read(&mut second, &word, "a%20b.png", 0)).as_deref(), Some("gone"));
    line.call("canvas.close", json!({ "page": word })).unwrap();
    assert_eq!(err(&read(&mut line, &word, "a%20b.png", 0)).as_deref(), Some("gone"));
}

/// An answer from a phone goes to the very asking it showed, signed, and once: a canvas put up again
/// since takes none of it, nor does one that was answered meanwhile.
#[test]
fn a_phones_answer_goes_to_the_asking_it_showed_once() {
    use crate::agent::Agent;
    let tmp = tempfile::tempdir().unwrap();
    let port = free_port();
    let core = core_in(tmp.path(), port);
    let project = std::fs::canonicalize(tmp.path()).unwrap().join("paddock");
    std::fs::create_dir_all(&project).unwrap();
    std::fs::write(project.join("package.json"), "{}").unwrap();
    std::fs::write(project.join("page.html"), "<p>hi</p>").unwrap();
    core.add_project(project.to_str().unwrap()).unwrap();
    let listed = core.snapshot().projects[0].path.clone();
    let session = "0b5f3a52-6c1e-4b0e-9f0a-2f6f0f5f8a11";
    let ask = || core.canvas_put_up(Agent::Claude, session, &listed, project.join("page.html"), "Boards".into(), Vec::new()).map(|_| ()).unwrap();
    ask();
    let now = || core.snapshot().canvases[0].clone();
    let first = now();
    std::thread::sleep(Duration::from_millis(5));
    ask();
    assert_eq!(now().id, first.id);

    let watcher = pair(&core, port, "watch", true, true).unwrap();
    let mut line = daily(&core, port, &watcher.noise, &watcher.device).unwrap();
    let words = |at: u64| json!({ "id": first.id, "at": at, "decision": { "picks": {}, "notes": {}, "free": "go on" } });
    assert_eq!(err(&line.act(&watcher, &watcher.act, "canvas.send", words(now().at))).as_deref(), Some("level"));

    let phone = pair(&core, port, "answer", true, true).unwrap();
    let mut line = daily(&core, port, &phone.noise, &phone.device).unwrap();
    assert_eq!(err(&line.call("canvas.send", words(now().at))).as_deref(), Some("sig"));
    assert_eq!(err(&line.act(&phone, &phone.act, "canvas.send", words(first.at))).as_deref(), Some("stale"));
    assert_eq!(now().stand, crate::core::Stand::Waiting);
    let empty = json!({ "id": first.id, "at": now().at, "decision": {} });
    assert_eq!(err(&line.act(&phone, &phone.act, "canvas.send", empty)).as_deref(), Some("bad"));

    // Its session runs nowhere: the answer is held, taken back and given again, and never twice.
    let sent = line.act(&phone, &phone.act, "canvas.send", words(now().at)).unwrap();
    assert_eq!(sent["ok"], true, "{sent}");
    assert_eq!(err(&line.act(&phone, &phone.act, "canvas.send", words(now().at))).as_deref(), Some("stale"));
    assert_eq!(err(&line.act(&phone, &phone.act, "canvas.resume", json!({ "id": first.id }))).as_deref(), Some("level"));
    assert_eq!(line.act(&phone, &phone.act, "canvas.takeBack", json!({ "id": first.id })).unwrap()["ok"], true);
    assert_eq!(now().stand, crate::core::Stand::Waiting);
    assert_eq!(line.act(&phone, &phone.act, "canvas.send", words(now().at)).unwrap()["ok"], true);
    // One that reads its answers itself took it: it went, and no phone takes it back.
    assert_eq!(core.canvas_take_answers(Agent::Claude, session).len(), 1);
    assert_eq!(err(&line.act(&phone, &phone.act, "canvas.takeBack", json!({ "id": first.id }))).as_deref(), Some("stale"));
    assert_eq!(err(&line.act(&phone, &phone.act, "canvas.send", words(now().at))).as_deref(), Some("stale"));
}

/// A new canvas wakes the phones that ticked its box, as any event does: nothing of it is said, and
/// a muted project's wakes none. The phone channel is never told of one (`relay::offer`).
#[test]
fn a_canvas_wakes_a_phone_that_asked_and_names_nothing() {
    use crate::agent::Agent;
    let tmp = tempfile::tempdir().unwrap();
    let port = free_port();
    let core = core_in(tmp.path(), port);
    core.door.shared.wakes.set_window(Duration::from_millis(50));
    let phone = pair(&core, port, "watch", true, true).unwrap();
    let (address, requests) = wake_listener(201);
    let mut line = daily(&core, port, &phone.noise, &phone.device).unwrap();
    line.call("hello", json!({ "app": "1", "proto": 1 })).unwrap();
    line.act(&phone, &phone.act, "push.set", json!({ "endpoint": null, "events": ["canvas", "nonsense"] })).unwrap();
    let boxes = core.door.shared.store().devices()[0].push_events.clone();
    assert_eq!(boxes, ["canvas"]);
    core.door.shared.store().set_push(&phone.device, Some(address), boxes).unwrap();
    let project = tmp.path().join("clients").join("paddock").to_string_lossy().into_owned();
    std::fs::write(tmp.path().join("page.html"), "<p>hi</p>").unwrap();
    let ask = || core.canvas_put_up(Agent::Claude, "0b5f3a52-6c1e-4b0e-9f0a-2f6f0f5f8a11", &project, tmp.path().join("page.html"), "Secret boards".into(), Vec::new()).map(|_| ()).unwrap();
    ask();
    let request = requests.recv_timeout(Duration::from_secs(10)).unwrap();
    for word in ["paddock", "Secret", "canvas"] {
        assert!(!request.contains(word), "{word} in {request}");
    }
    let mut settings = core.settings();
    settings.notifications.muted = vec![project.clone()];
    core.set_settings(settings);
    ask();
    assert!(requests.recv_timeout(QUIET).is_err());
}
