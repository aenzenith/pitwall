//! The door end to end over a real socket, as the phone app talks to it: a pairing only with the
//! QR's secret, the user's yes and a locked phone; a key it doesn't know answered by nothing; an
//! act refused without its signature, with another key's, or above the phone's level; a request
//! id that doesn't rise and a phone removed cut off.

use std::io::Write;
use std::net::TcpStream;
use std::path::Path;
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
    while line.recv().is_some() {}
    let mut line = daily(&core, port, &phone.noise, &phone.device).unwrap();
    let hello = line.call("hello", json!({ "app": "0.1.0", "proto": 1 })).unwrap();
    assert_eq!((hello["data"]["level"].as_str(), hello["data"]["terminal"].as_str()), (Some("manage"), Some("write")));
    assert_eq!(err(&line.act(&phone, &phone.act, "server.start", json!({ "project": "x" }))).as_deref(), Some("gone"));
    // Keys without a grant: refused.
    assert_eq!(err(&line.call("tab.input", json!({ "tab": 1, "data": "x" }))).as_deref(), Some("grant"));
    // A second connection of the same phone takes the first one's place.
    let mut second = daily(&core, port, &phone.noise, &phone.device).unwrap();
    assert_eq!(second.call("hello", json!({})).unwrap()["ok"], true);
    assert!(line.recv().is_none());
    let mut line = second;

    // An id that doesn't rise ends the connection.
    line.send(&json!({ "id": 1, "verb": "hello", "args": {} }));
    assert!(line.recv().is_none());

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
    let status = core.phone_pair_start("manage", "write").unwrap();
    std::fs::write(dir.join("qr.txt"), status.pairing.unwrap().qr.unwrap()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(secs);
    let mut said = false;
    while Instant::now() < deadline {
        if let Some(pairing) = core.phone_status().pairing {
            if pairing.stage == "confirm" && !said {
                std::fs::write(dir.join("sas.txt"), pairing.sas.unwrap_or_default()).unwrap();
                core.phone_pair_answer(true);
                said = true;
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let cards: Vec<Value> = core.board_state().iter().map(|card| json!({ "title": card.title, "column": format!("{:?}", card.column) })).collect();
    std::fs::write(dir.join("board.json"), serde_json::to_vec(&cards).unwrap()).unwrap();
    std::fs::write(dir.join("devices.json"), serde_json::to_vec(&core.phone_status().devices.iter().map(|device| json!({ "name": device.name, "level": device.level })).collect::<Vec<_>>()).unwrap()).unwrap();
}
