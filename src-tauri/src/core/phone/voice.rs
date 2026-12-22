//! A phone's voice typing (`voice.begin`, `voice.chunk`, `voice.end`; the user's word, 19 Dec
//! 2026): the phone records, its sound comes over the door's encrypted line in pieces, and this
//! Mac's whisper writes it down (`crate::voice`, the chat's model and language), the text going
//! back into the phone's box. A take lives in the connection's memory alone: 16 kHz mono, two
//! minutes at most, one at a time, dropped once written down, once it waited ten seconds for a
//! piece, and with its connection (a phone's rights or switch changing cut it). Nothing of it is
//! written down, logged or sent anywhere else.

use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use pitwall_link::rights::Level;
use serde_json::{json, Value};

use super::conn::Conn;
use crate::core::Core;
use crate::voice::models::Model;

/// The rate a phone's sound comes at: whisper's own.
pub const RATE: u32 = crate::voice::engine::RATE;
/// The longest take, in seconds (as the chat's own, `capture::LONGEST`).
const LONGEST_SECS: usize = 120;
/// The samples of the longest take.
const MOST_SAMPLES: usize = RATE as usize * LONGEST_SECS;
/// One piece's bytes at most (16-bit samples: about two seconds).
pub const PIECE_BYTES: usize = 64 * 1024;
/// A take that heard nothing for this long is dropped.
const STALE: Duration = Duration::from_secs(10);

/// What writes a phone's take down: the app's own voice (`crate::voice::Voice`), handed in at a
/// start; a test's stand-in.
pub trait Ear: Send + Sync {
    /// Whether this Mac's processor can run whisper at all (`engine::supported`).
    fn supported(&self) -> bool;
    /// Whether `model`'s files are here.
    fn ready(&self, model: Model) -> bool;
    /// The take's text, `None` when it held no speech; the problem as the phone is told it
    /// (`missing`, `failed`).
    fn write_down(&self, model: Model, samples: &[f32], language: &str, prompt: &str) -> Result<Option<String>, &'static str>;
}

pub(super) struct Take {
    id: String,
    /// The next piece's number.
    next: u64,
    samples: Vec<i16>,
    heard: Instant,
    model: Model,
    language: String,
    prompt: String,
}

/// A connection's one take: recording, or being written down (a new one waits for its text).
pub(super) enum Slot {
    Open(Take),
    Writing(String),
}

type Answer = Result<Value, (&'static str, String)>;

fn fail(code: &'static str) -> (&'static str, String) {
    (code, String::new())
}

fn take_arg(args: &Value) -> Result<&str, (&'static str, String)> {
    args.get("take").and_then(Value::as_str).ok_or_else(|| fail("bad"))
}

impl Core {
    /// How the door writes a phone's take down (`crate::voice` lives beside the core).
    pub fn phone_set_ear(&self, ear: Arc<dyn Ear>) {
        *self.door.shared.ear.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(ear);
    }

    fn phone_ear(&self) -> Option<Arc<dyn Ear>> {
        self.door.shared.ear.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }

    /// Whether phone `device` may speak to this Mac now: Yanıtlar or more, its switch on (Settings
    /// › Telefon) and whisper able to run here. The model may still be missing: the phone is told
    /// so when it begins.
    pub(super) fn phone_voice_on(&self, device: &str) -> bool {
        let allowed = {
            let store = self.door.shared.store();
            store.device(device).is_some_and(|found| found.voice && Level::parse(&found.level).unwrap_or_default() >= Level::Answer)
        };
        allowed && self.phone_ear().is_some_and(|ear| ear.supported())
    }

    /// A paired phone's voice switch, changed in Settings: its connection is cut, its take with
    /// it, and it comes back with the switch in its hello.
    pub fn phone_device_voice(self: &Arc<Self>, id: &str, on: bool) -> Result<(), String> {
        let before = self.door.shared.store().device(id).map(|found| found.voice);
        self.door.shared.store().set_voice(id, on)?;
        if before != Some(on) {
            self.phone_cut_as(Some(id), "rules");
        }
        self.door.shared.dirty.store(true, std::sync::atomic::Ordering::Relaxed);
        Ok(())
    }
}

/// `voice.begin` and `voice.chunk`, as the door's verbs run them.
pub(super) fn run(core: &Arc<Core>, conn: &Arc<Conn>, verb: &str, args: &Value) -> Answer {
    if !core.phone_voice_on(&conn.device) {
        return Err(fail("level"));
    }
    match verb {
        "voice.begin" => begin(core, conn, args),
        "voice.chunk" => piece(conn, args),
        _ => Err(fail("bad")),
    }
}

fn begin(core: &Arc<Core>, conn: &Arc<Conn>, args: &Value) -> Answer {
    let Some(ear) = core.phone_ear() else {
        return Err(fail("unsupported"));
    };
    let (model, spoken, mac_language) = {
        let settings = core.settings();
        (settings.chat.voice_model, settings.chat.voice_language, crate::i18n::resolve(&settings.language))
    };
    let model = Model::parse(&model).unwrap_or(Model::Small);
    if !ear.ready(model) {
        return Err(fail("missing"));
    }
    // The phone's own language stands for the window's when the chat's setting says `app`.
    let phone_language = args.get("lang").and_then(Value::as_str).filter(|word| word.len() <= 16).map(str::to_string);
    let language = crate::voice::language_of(&spoken, phone_language.as_deref().unwrap_or(mac_language));
    // The prompt whisper is given is the project's folder name alone, as the chat's.
    let prompt = match args.get("project").and_then(Value::as_str) {
        Some(key) => {
            let path = core.phone_project(key).ok_or_else(|| fail("gone"))?;
            std::path::Path::new(&path).file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default()
        }
        None => String::new(),
    };
    let id = pitwall_link::hex(&pitwall_link::random32()[..8]);
    conn.voice_slot(|slot| {
        if matches!(slot, Some(Slot::Writing(_))) {
            return Err(fail("busy"));
        }
        // A take under way before is dropped: one at a time.
        *slot = Some(Slot::Open(Take { id: id.clone(), next: 0, samples: Vec::new(), heard: Instant::now(), model, language, prompt }));
        Ok(json!({ "take": id, "rate": RATE, "max": LONGEST_SECS, "piece": PIECE_BYTES }))
    })
}

/// A piece of the take: `seq` the next one's number, `pcm` 16-bit little-endian samples in
/// base64. Anything out of turn or malformed drops the take; past two minutes the rest is let go
/// and the phone told the take is full.
fn piece(conn: &Arc<Conn>, args: &Value) -> Answer {
    let id = take_arg(args)?;
    let seq = args.get("seq").and_then(Value::as_u64);
    let pcm = args.get("pcm").and_then(Value::as_str);
    conn.voice_slot(|slot| {
        let Some(Slot::Open(take)) = slot.as_mut().filter(|slot| matches!(slot, Slot::Open(take) if take.id == id)) else {
            return Err(fail("gone"));
        };
        // Ten quiet seconds drop it here too, not only at the loop's look.
        if take.heard.elapsed() >= STALE {
            *slot = None;
            return Err(fail("gone"));
        }
        // Looked at before it is decoded: a piece too long is never read. One without its number,
        // its sound or with no sound at all drops the take whole, as one out of turn does.
        let bytes = match (seq, pcm) {
            (Some(seq), Some(pcm)) if seq == take.next && pcm.len() <= PIECE_BYTES.div_ceil(3) * 4 => pitwall_link::unb64(pcm),
            _ => None,
        };
        let Some(bytes) = bytes.filter(|bytes| !bytes.is_empty() && bytes.len() <= PIECE_BYTES && bytes.len() % 2 == 0) else {
            *slot = None;
            return Err(fail("bad"));
        };
        if take.samples.len() >= MOST_SAMPLES {
            return Err(fail("limit"));
        }
        take.next += 1;
        take.heard = Instant::now();
        let room = MOST_SAMPLES - take.samples.len();
        take.samples.extend(bytes.as_chunks::<2>().0.iter().take(room).map(|pair| i16::from_le_bytes(*pair)));
        Ok(json!({ "full": take.samples.len() >= MOST_SAMPLES }))
    })
}

/// `voice.end`: the take is written down off the connection's thread and its text is the reply
/// (`null` when it held no speech); `drop` lets it go unwritten. The reply goes only while the
/// connection stands and the phone may still speak: whisper can't be stopped midway, so a take
/// whose connection closed meanwhile finishes in memory and its text is dropped.
pub(super) fn end(core: &Arc<Core>, conn: &Arc<Conn>, id: u64, args: &Value) {
    let reply = |result: Answer| conn.reply(id, result);
    if !core.phone_voice_on(&conn.device) {
        conn.voice_slot(|slot| *slot = None);
        return reply(Err(fail("level")));
    }
    let Ok(take_id) = take_arg(args) else {
        return reply(Err(fail("bad")));
    };
    let dropped = args.get("drop").and_then(Value::as_bool) == Some(true);
    let taken = conn.voice_slot(|slot| match slot.take() {
        // Quiet for ten seconds: dropped, whatever the loop's look hasn't seen yet.
        Some(Slot::Open(take)) if take.id == take_id && take.heard.elapsed() >= STALE => None,
        Some(Slot::Open(take)) if take.id == take_id => {
            if !dropped && !take.samples.is_empty() {
                *slot = Some(Slot::Writing(take.id.clone()));
            }
            Some(take)
        }
        other => {
            *slot = other;
            None
        }
    });
    let Some(take) = taken else {
        return reply(Err(fail("gone")));
    };
    if dropped || take.samples.is_empty() {
        return reply(Ok(json!({ "text": Value::Null })));
    }
    let Some(ear) = core.phone_ear() else {
        conn.voice_slot(|slot| *slot = None);
        return reply(Err(fail("unsupported")));
    };
    // One phone's take at a time goes to whisper: another, from a line that came back while the
    // last one is still written down, is let go at once rather than held in memory behind it.
    let shared = Arc::clone(&core.door.shared);
    if shared.voice_writing.swap(true, std::sync::atomic::Ordering::SeqCst) {
        conn.voice_slot(|slot| *slot = None);
        return reply(Err(fail("busy")));
    }
    /// Lets whisper's place go however the worker ends.
    struct Writing(Arc<super::Shared>);
    impl Drop for Writing {
        fn drop(&mut self) {
            self.0.voice_writing.store(false, std::sync::atomic::Ordering::SeqCst);
        }
    }
    let writing = Writing(shared);
    let core: Weak<Core> = Arc::downgrade(core);
    let spawned = std::thread::Builder::new().name("phone-voice".into()).spawn({
        let conn = Arc::clone(conn);
        move || {
            let _writing = writing;
            let Take { id: take_id, samples, model, language, prompt, .. } = take;
            let samples: Vec<f32> = samples.into_iter().map(|sample| f32::from(sample) / 32768.0).collect();
            let written = ear.write_down(model, &samples, &language, &prompt);
            drop(samples);
            let still = conn.voice_slot(|slot| {
                let ours = matches!(slot, Some(Slot::Writing(writing)) if *writing == take_id);
                if ours {
                    *slot = None;
                }
                ours
            });
            let may = still && !conn.is_closed() && core.upgrade().is_some_and(|core| core.phone_voice_on(&conn.device));
            if may {
                conn.reply(id, written.map(|text| json!({ "text": text })).map_err(fail));
            }
        }
    });
    if spawned.is_err() {
        conn.voice_slot(|slot| *slot = None);
        conn.reply(id, Err(fail("failed")));
    }
}

/// A take that heard nothing for ten seconds is dropped (the phone's loop's look).
pub(super) fn sweep(conn: &Conn) {
    conn.voice_slot(|slot| {
        if matches!(slot, Some(Slot::Open(take)) if take.heard.elapsed() >= STALE) {
            *slot = None;
        }
    });
}

impl Ear for crate::voice::Voice {
    fn supported(&self) -> bool {
        crate::voice::engine::supported()
    }

    fn ready(&self, model: Model) -> bool {
        self.model_ready(model)
    }

    fn write_down(&self, model: Model, samples: &[f32], language: &str, prompt: &str) -> Result<Option<String>, &'static str> {
        self.transcribe(model, samples, language, prompt)
    }
}
