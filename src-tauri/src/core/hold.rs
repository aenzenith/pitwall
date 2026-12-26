//! Sessions held by `pitwall-hold` (`src-tauri/hold`; the contract between the two is
//! `src-tauri/hold/CONTRACT.md`): the core's side. A terminal's shell is started by a holder and
//! the core is its client: what the shell writes comes as the holder's output, what is typed goes
//! as its input, and the tab's end is the holder's `Kill`. A chat's process (`core/chat.rs`) is
//! held the same way through its pipes (`Kind::Pipe`): what the core writes goes as one line per
//! input, what it writes comes as the holder's lines, and its end is the holder's too.
//!
//! An ordinary terminal tab's holder is a process of its own (the bundled `pitwall-hold`, on
//! Windows with its ConPTY, copied into `<config>/hold/bin/<sha16>/` and run from there,
//! CONTRACT.md §2),
//! so the tab outlives Pitwall: an update's restart and a switch between the installed app and a
//! dev build hand it over, a quit keeps it when Settings › General or the chequered flag says
//! so, and a crash leaves it ten minutes for the next start (`Core::reattach_holders`). On Windows
//! only once a holder of this very build was seen to outlive its connection there
//! (`Holds::apart`). An administrator's tab and the laps' own keep their holder on threads of
//! Pitwall's own (`Host::InProcess`) and end with it, as does a tab whose holder couldn't be
//! started apart (no bundled binary, as under `cargo test`, or a launch that failed): such a tab
//! is never counted as one that runs on. Where Pitwall's build aborts on a panic (a release), an
//! in-process holder keeps no terminal model and answers no query, so the window's terminal
//! answers them, as before.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Condvar, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use base64::Engine;

use pitwall_hold::auth;
use pitwall_hold::child::Spawn;
use pitwall_hold::client::{self, CallError, Client, ConnectError, Hello};
use pitwall_hold::launch::{self, Boot};
use pitwall_hold::meta::{self, Life, Meta};
use pitwall_hold::proto::{self, Intent, Owner, State};

pub(super) use pitwall_hold::client::Event;
pub(super) use pitwall_hold::proto::{Ctl, Kind};
pub(super) use pitwall_hold::wire::{Dir, LINE_CAP, LINE_CUT, LINE_EOF};
use pitwall_hold::server::{Handle, Host};
use portable_pty::CommandBuilder;
use serde_json::Value;

/// The file in `<config>/hold` that says which build's trial was run and what came of it
/// (`Holds::apart`): `<sha16> passed`, or `failed`.
const TRIAL: &str = "trial";
const PASSED: &str = "passed";
/// How long after its start a trial under way is waited for by the tabs that open; past it they end
/// with Pitwall.
const TRIAL_PATIENCE: Duration = Duration::from_secs(10);
/// Where the trial's holder keeps its meta.
const TRIAL_DIR: &str = "trial-run";
/// How long the trial's shell has to write, and an ended holder's process to be gone.
const TRIAL_WAIT: Duration = Duration::from_secs(8);
const GONE_WAIT: Duration = Duration::from_secs(8);
const START_WAIT: Duration = Duration::from_secs(10);
/// What is typed goes in pieces of at most this, each waited for.
const INPUT_PIECE: usize = 1 << 20;
/// `Held::write_for` with a holder that doesn't look at an input's owner itself.
const OWNED_PIECE: usize = 256;
const INPUT_WAIT: Duration = Duration::from_secs(30);
const FULL_RETRY: Duration = Duration::from_millis(50);
/// How long a quit waits for a holder to take its intent and let go, or to end its child.
const LEAVE_WAIT: Duration = Duration::from_secs(2);
/// A `Kill` at a quit: what the child is given between `SIGTERM` and `SIGKILL`, and how long its
/// answer is waited for (the holder answers once the session is empty, or 2 s after `SIGKILL`).
const QUIT_KILL_MS: u64 = 600;
const KILL_WAIT: Duration = Duration::from_secs(4);
/// How long a holder found at a start is given to answer its connection.
const ATTACH_WAIT: Duration = Duration::from_secs(2);
/// How long a holder has to tell where its chat's log ends (`Held::log_last`).
const STATUS_WAIT: Duration = Duration::from_secs(2);
/// How long a quit that lets a holder run on waits for what was typed and not yet taken.
const DRAIN_WAIT: Duration = Duration::from_secs(5);
/// How many lines of a terminal's history come back with its screen at a start.
const HISTORY_LINES: u32 = 2000;
/// The schema of a chat's checkpoint (`Held::checkpoint`, `core/chat.rs` `Kept`): a core finds
/// no other usable.
pub(super) const CHAT_SCHEMA: u32 = 1;

/// What a quit does to the sessions that run in holders of their own (`Core::dispose`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Leave {
    /// They end with Pitwall: Settings' "Kapansın", the chequered flag's "Hepsini kapat".
    End,
    /// They run on until a Pitwall takes them back: Settings' "Sürsün", the chequered flag's
    /// "Ajanlar çalışsın, kapat".
    Keep,
    /// They run on for the Pitwall that comes right after: an update's restart, a switch between
    /// the installed app and a dev build.
    Handover,
}

impl Leave {
    fn intent(self) -> Intent {
        match self {
            Leave::End => Intent::End,
            Leave::Keep => Intent::Keep,
            Leave::Handover => Intent::Handover,
        }
    }
}

/// What was asked of this quit (`Holds::asked`): nothing yet, then the last word.
const ASKED_NOTHING: u8 = 0;
const ASKED_END: u8 = 1;
const ASKED_KEEP: u8 = 2;
const ASKED_HANDOVER: u8 = 3;

/// What became of a holder found at a start (`Core::reattach_holders`), by its id.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Found {
    /// Taken back as this tab.
    Tab(u64),
    /// Running, but not ours to take: another Pitwall holds it, or it can't be reached. Its
    /// session is neither opened again nor ended.
    Elsewhere,
    /// Its child ended while no Pitwall was there: as a tab whose shell ended, it is gone, and
    /// no record opens it again.
    Ended,
}

/// The core's holders: its client id, their folder, the binary detached ones run from.
pub(super) struct Holds {
    cid: u64,
    /// `<config>/hold`.
    dir: PathBuf,
    /// The settings' folder, under which the holder's binary is copied (`hold/bin`).
    config: PathBuf,
    /// What this quit was asked to do (`ASKED_*`); nothing: Settings decides (`Core::leaving`).
    asked: AtomicU8,
    /// A terminal model is kept where a panic unwinds: Pitwall's release aborts on one.
    model: bool,
    /// The bundled holder beside the app's executable, where there is one.
    sidecar: Option<PathBuf>,
    /// Its copy in `<config>/hold/bin/<sha16>/` and that folder's name, made the first time one
    /// is needed and again when it is gone (another Pitwall's sweep took an old folder no holder
    /// ran from); none: holders run in-process.
    bin: Mutex<Option<(PathBuf, String)>>,
    /// Whether holders of their own work on this computer (`Holds::apart`), and what tells those
    /// that wait for it.
    trial: (Mutex<Trial>, Condvar),
    /// Whether a holder of its own holds, or held, a session of this Pitwall.
    kept_apart: AtomicBool,
    /// The holders this start found, by id (`Found`).
    pub(super) found: Mutex<HashMap<String, Found>>,
    /// The discovery ran whole: a holder it doesn't name is gone. Until then, or when it couldn't
    /// run, every holder a record names is taken as another Pitwall's, so that its session is
    /// never opened a second time beside it (`Holds::found`).
    discovered: AtomicBool,
    /// The discovery lock, held from the discovery until the records were put back
    /// (`Core::discovery_over`), so that no other Pitwall finds the same holders or opens the same
    /// sessions meanwhile.
    discovery: Mutex<Option<meta::DiscoveryLock>>,
}

/// One held session: its connection and, in-process, its holder.
pub(super) struct Held {
    pub client: Client,
    pub child: Option<u32>,
    /// The holder answers the terminal's queries: the window's terminal answers none. Its model
    /// can go (`Degraded`), never come back.
    pub answers: AtomicBool,
    /// The holder's id: its meta's name (`<config>/hold/<id>.json`).
    pub id: String,
    /// The holder is a process of its own, which outlives Pitwall when let go (`Held::leave`).
    pub detached: bool,
    /// The connection is being let go (a quit that keeps the session): its end is no end of the
    /// child's.
    pub letting_go: AtomicBool,
    /// What was typed and handed to the terminal's writer, not yet taken by the holder
    /// (`terminal::Input`).
    pub queued: AtomicUsize,
    /// An in-process holder: its child ends through it when its connection can't be trusted.
    host: Option<Arc<Handle>>,
    /// Held from reading what the tab is to sending it (`Core::held_meta`), so that a meta read
    /// earlier never reaches the holder after one read later.
    pub meta_lock: Mutex<()>,
}

/// A found terminal's screen (`Held::screen`).
#[derive(Default)]
pub(super) struct Shown {
    pub text: String,
    pub pending: Vec<u8>,
    pub seq: u64,
}

/// What is known of holders of their own on this computer.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Trial {
    Unknown,
    /// Being found out by the start's own thread (`Core::try_holders`), since then.
    Running(Instant),
    Known(bool),
}

/// Why a detached holder didn't take a session.
enum Refused {
    /// Before its child could start: nothing runs, and an in-process holder may take it instead.
    Before(String),
    /// As `Before`, and by the holder's own fault, not its child's: it didn't start, didn't answer
    /// or couldn't leave Pitwall.
    Holder(String),
    /// Its child may have started and couldn't be made sure of: the session fails, so that it
    /// never runs twice.
    Lost(String),
}

impl Holds {
    pub(super) fn new(config: &Path) -> Holds {
        Holds {
            cid: auth::random_u64() >> 1,
            dir: config.join("hold"),
            config: config.to_path_buf(),
            asked: AtomicU8::new(ASKED_NOTHING),
            model: cfg!(panic = "unwind"),
            sidecar: sidecar(),
            bin: Mutex::new(None),
            trial: (Mutex::new(Trial::Unknown), Condvar::new()),
            kept_apart: AtomicBool::new(false),
            found: Mutex::new(HashMap::new()),
            discovered: AtomicBool::new(false),
            discovery: Mutex::new(None),
        }
    }

    /// Tabs from now on in holders of their own, run from the holder `build.rs` built (tests,
    /// which run from cargo's folder with no sidecar beside them).
    #[cfg(test)]
    pub(super) fn detach_in_tests(&self) {
        let conpty = Path::new(env!("CARGO_MANIFEST_DIR")).join("windows").join("conpty");
        let installed = launch::install(Path::new(env!("PITWALL_HOLD_SIDECAR")), &beside(&conpty), &self.config).expect("the holder is copied");
        let mut bin = self.bin.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        assert!(bin.is_none(), "the holder's copy was made already");
        *bin = Some(installed);
    }

    /// The holder's own copy to run: made the first time one is needed, and made again when the
    /// copy is no longer there.
    fn binary(&self) -> Option<(PathBuf, String)> {
        let mut bin = self.bin.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        if bin.as_ref().is_some_and(|(path, _)| path.is_file()) {
            return bin.clone();
        }
        let sidecar = self.sidecar.as_ref()?;
        match launch::install(sidecar, &beside(sidecar.parent()?), &self.config) {
            Ok(installed) => {
                *bin = Some(installed.clone());
                Some(installed)
            }
            Err(error) => {
                eprintln!("[pitwall] hold: the holder couldn't be copied ({error}); tabs end with Pitwall");
                None
            }
        }
    }

    /// Whether a tab's holder can be a process of its own here. On macOS and Linux it can. On
    /// Windows it is tried rather than believed: a job Pitwall was started in, a policy or a virus
    /// scanner may hold such a process back, and then every tab ends with Pitwall as it always did
    /// and no setting promises more. A tab that opens while the start's trial runs waits for it,
    /// `TRIAL_PATIENCE` at most.
    pub(super) fn apart(&self) -> bool {
        if cfg!(unix) {
            return true;
        }
        if !launch::can_leave() {
            return false;
        }
        let (lock, told) = &self.trial;
        let trial = lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        // Counted from the trial's start: the tabs a start puts back wait one after another, and
        // the window with them.
        let left = match *trial {
            Trial::Running(since) => TRIAL_PATIENCE.saturating_sub(since.elapsed()),
            _ => Duration::ZERO,
        };
        let (trial, _) = told.wait_timeout_while(trial, left, |trial| matches!(trial, Trial::Running(_))).unwrap_or_else(|poisoned| poisoned.into_inner());
        match *trial {
            Trial::Known(known) => return known,
            Trial::Running(_) => return false,
            Trial::Unknown => {}
        }
        drop(trial);
        self.found_out()
    }

    /// Finds out whether holders of their own work here and tells those that wait: a holder of
    /// this build that passed before is not tried again (`TRIAL`), one that failed is, and so is
    /// any while Pitwall sits in a job, which that word says nothing of.
    fn found_out(&self) -> bool {
        // A trial a crash cut short left its holder, which nothing else looks for.
        end_trials(&self.dir);
        let known = cfg!(unix)
            || launch::can_leave()
                && self.binary().is_some_and(|(bin, sha)| {
                    let kept = std::fs::read_to_string(self.dir.join(TRIAL)).unwrap_or_default();
                    !launch::in_job() && kept.trim().split_once(' ') == Some((sha.as_str(), PASSED)) || self.tried(&bin, &sha)
                });
        self.know(known);
        known
    }

    fn know(&self, apart: bool) {
        let (lock, told) = &self.trial;
        *lock.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Trial::Known(apart);
        told.notify_all();
    }

    /// Whether tabs are known to outlive Pitwall here, asked of nothing and waiting for nothing:
    /// what the windows show (`Snapshot::sessions_apart`).
    pub(super) fn known_apart(&self) -> bool {
        cfg!(unix) || *self.trial.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) == Trial::Known(true)
    }

    /// A holder that passed its trial failed since (a policy, a virus scanner): from here on tabs
    /// end with Pitwall, nothing promises more, and the next start tries again.
    fn failed_since(&self) {
        if cfg!(windows) {
            let _ = std::fs::remove_file(self.dir.join(TRIAL));
            self.know(false);
        }
    }

    /// Runs the trial and keeps what came of it for this build.
    fn tried(&self, bin: &Path, sha: &str) -> bool {
        let outcome = self.trial(bin, sha);
        if let Err(error) = &outcome {
            eprintln!("[pitwall] hold: a holder of its own doesn't work here ({error}); tabs end with Pitwall");
        }
        let _ = std::fs::write(self.dir.join(TRIAL), format!("{sha} {}", if outcome.is_ok() { PASSED } else { "failed" }));
        outcome.is_ok()
    }

    /// One round with a short-lived holder, in a folder of its own that no Pitwall looks for tabs
    /// in: a shell started in it writes to its screen, the connection is let go as at a quit, and
    /// a new one finds the holder and that screen; then the shell and the holder end.
    fn trial(&self, bin: &Path, sha: &str) -> Result<(), String> {
        let dir = self.dir.join(TRIAL_DIR);
        meta::ensure_dir(&dir).map_err(|error| error.to_string())?;
        // What the trial shows is worked out by the shell, so that its command alone never passes.
        let argv: &[&str] = if cfg!(windows) { &["cmd.exe", "/d", "/k", "set /a 123456+1"] } else { &["/bin/sh", "-c", "echo $((123456+1)); exec cat"] };
        let spawn = Spawn {
            argv: argv.iter().map(|arg| arg.to_string()).collect(),
            env: std::env::vars_os().filter_map(|(key, value)| Some((key.into_string().ok()?, value.into_string().ok()?))).collect(),
            cwd: None,
            cols: 80,
            rows: 24,
            login: false,
        };
        let shows = |held: &Held| crate::process::wait_until(TRIAL_WAIT, || held.screen().is_some_and(|shown| shown.text.contains("123457")));
        let outcome = (|| {
            let (held, events) = self.open_detached(&dir, bin, sha, Kind::Pty, &spawn, &Value::Null).map_err(|refused| match refused {
                Refused::Before(error) | Refused::Holder(error) | Refused::Lost(error) => error,
            })?;
            if !shows(&held) {
                return Err("nothing on its screen".into());
            }
            if !held.leave(Leave::Handover) {
                return Err("it couldn't be let go".into());
            }
            let id = held.id.clone();
            drop((held, events));
            let meta = meta::list(&dir).into_iter().find(|meta| meta.id == id).ok_or("no meta")?;
            if meta::life(&meta) != Life::Alive {
                return Err("it went with its connection".into());
            }
            let (held, _events) = self.attach(&meta).map_err(|error| format!("{error:?}"))?;
            if !shows(&held) {
                return Err("its screen didn't come back".into());
            }
            let ended = held.leave(Leave::End);
            // A holder stays a few seconds for the one connected to it to go first.
            held.client.close();
            if !ended || !crate::process::wait_until(GONE_WAIT, || meta::life(&meta) == Life::Dead) {
                return Err("it didn't end".into());
            }
            Ok(())
        })();
        end_trials(&self.dir);
        outcome
    }

    /// Starts `spawn` in a holder of its own and attaches to it; what it sends comes on the
    /// receiver (`Event`). `detach`: a process of its own, which can outlive Pitwall, where this
    /// system has one; else, or when it can't start, on Pitwall's threads.
    pub(super) fn open(&self, kind: Kind, spawn: Spawn, tab: Value, detach: bool) -> Result<(Held, Receiver<Event>), String> {
        if detach && self.apart() {
            if let Some((bin, sha)) = self.binary() {
                match self.open_detached(&self.dir, &bin, &sha, kind, &spawn, &tab) {
                    Ok(opened) => {
                        self.kept_apart.store(true, Ordering::SeqCst);
                        return Ok(opened);
                    }
                    Err(Refused::Lost(error)) => return Err(format!("hold: {error}")),
                    Err(Refused::Holder(error)) => {
                        eprintln!("[pitwall] hold: a holder of its own didn't start ({error}); this tab ends with Pitwall");
                        self.failed_since();
                    }
                    Err(Refused::Before(error)) => eprintln!("[pitwall] hold: a holder of its own didn't start ({error}); this tab ends with Pitwall"),
                }
            }
        }
        self.open_in_process(kind, spawn, tab)
    }

    fn open_in_process(&self, kind: Kind, spawn: Spawn, tab: Value) -> Result<(Held, Receiver<Event>), String> {
        let token = auth::random(32);
        let boot = Boot {
            v: 1,
            id: crate::start::new_uuid(),
            dir: self.dir.clone(),
            token: auth::hex(&token),
            kind,
            spawn,
            intent: Intent::End,
            tab,
            bin: String::new(),
            tied: true,
            model: self.model,
        };
        let id = boot.id.clone();
        let (handle, ready) = launch::serve(boot, Host::InProcess).map_err(|code| format!("hold: {code}"))?;
        let Some(endpoint) = ready.endpoint else {
            handle.end(Duration::ZERO);
            return Err("hold: no endpoint".into());
        };
        let hello = Hello { id: &id, token: &token, cid: self.cid, take: false, intent: Intent::End };
        let (client, events) = match client::connect(&endpoint, &hello) {
            Ok(connected) => connected,
            Err(error) => {
                handle.end(Duration::ZERO);
                return Err(format!("hold: {error:?}"));
            }
        };
        let answers = client.welcome.features.iter().any(|f| f == "replies-xterm6") && self.model;
        match client.call(|op| Ctl::Start { op }, START_WAIT) {
            Ok(started) => {
                let child = started.get("child").and_then(Value::as_u64).and_then(|pid| u32::try_from(pid).ok());
                Ok((Held { client, child, answers: AtomicBool::new(answers), id, detached: false, letting_go: AtomicBool::new(false), queued: AtomicUsize::new(0), host: Some(Arc::new(handle)), meta_lock: Mutex::new(()) }, events))
            }
            Err(error) => {
                // Start may have spawned the child before its answer was lost: the holder's own
                // handle fences a late Start and ends its session, with no connection needed.
                handle.end(Duration::ZERO);
                Err(match error {
                    CallError::Failed(code) => format!("hold: {code}"),
                    other => format!("hold: {other:?}"),
                })
            }
        }
    }

    /// A holder of its own (CONTRACT.md §3): launched from its copy, handed its boot on its stdin,
    /// connected to, and asked to start the child. `dir`: where its meta goes.
    fn open_detached(&self, dir: &Path, bin: &Path, sha: &str, kind: Kind, spawn: &Spawn, tab: &Value) -> Result<(Held, Receiver<Event>), Refused> {
        let token = auth::random(32);
        let boot = Boot {
            v: 1,
            id: crate::start::new_uuid(),
            dir: dir.to_path_buf(),
            token: auth::hex(&token),
            kind,
            spawn: spawn.clone(),
            intent: Intent::End,
            tab: tab.clone(),
            bin: sha.to_string(),
            tied: false,
            model: true,
        };
        let ready = launch::launch(bin, &boot).map_err(|error| Refused::Holder(error.to_string()))?;
        if !ready.ok {
            return Err(Refused::Holder(ready.error.unwrap_or_else(|| "ready".into())));
        }
        // Unconnected, the holder starts no child and ends itself (§3): so does one that couldn't
        // leave Pitwall (Windows' job) and would end with it, not one of its own.
        if ready.tied {
            return Err(Refused::Holder("tied".into()));
        }
        let endpoint = ready.endpoint.ok_or_else(|| Refused::Holder("endpoint".into()))?;
        let hello = Hello { id: &boot.id, token: &token, cid: self.cid, take: false, intent: Intent::End };
        let (client, events) = client::connect(&endpoint, &hello).map_err(|error| Refused::Holder(format!("{error:?}")))?;
        let answers = client.welcome.features.iter().any(|f| f == "replies-xterm6");
        match client.call(|op| Ctl::Start { op }, START_WAIT) {
            Ok(started) => {
                let child = started.get("child").and_then(Value::as_u64).and_then(|pid| u32::try_from(pid).ok());
                Ok((Held { client, child, answers: AtomicBool::new(answers), id: boot.id, detached: true, letting_go: AtomicBool::new(false), queued: AtomicUsize::new(0), host: None, meta_lock: Mutex::new(()) }, events))
            }
            Err(CallError::Failed(code)) => {
                // No child: the holder goes once let go.
                let _ = client.call(|op| Ctl::Release { op }, LEAVE_WAIT);
                Err(Refused::Before(code))
            }
            Err(error) => {
                // The child may have started: it is ended before anything else is tried.
                drop(events);
                if self.end_lost(dir, &boot.id, &token, &endpoint, &client) {
                    Err(Refused::Before(format!("{error:?}")))
                } else {
                    Err(Refused::Lost(format!("{error:?}")))
                }
            }
        }
    }

    /// Ends a detached holder whose start went unanswered: over its connection, else over a new
    /// one that takes it, else its own process by the number its meta gives, while that number
    /// is still the holder's (its stamp). Whether it is known to be ended.
    fn end_lost(&self, dir: &Path, id: &str, token: &[u8], endpoint: &str, client: &Client) -> bool {
        if client.call(|op| Ctl::Kill { op, grace_ms: 0 }, KILL_WAIT).is_ok() {
            return true;
        }
        client.close();
        let hello = Hello { id, token, cid: self.cid, take: true, intent: Intent::End };
        if let Ok((again, _events)) = client::connect(endpoint, &hello) {
            if again.call(|op| Ctl::Kill { op, grace_ms: 0 }, KILL_WAIT).is_ok() {
                return true;
            }
        }
        let Some(meta) = meta::list(dir).into_iter().find(|meta| meta.id == id) else {
            // No meta: it never got far enough to start anything, or it is gone.
            return true;
        };
        kill_holder(&meta)
    }

    /// Connects to a holder a start found running (`Core::reattach_holders`), never taking it
    /// from another controller.
    pub(super) fn attach(&self, meta: &Meta) -> Result<(Held, Receiver<Event>), ConnectError> {
        let token = auth::unhex(&meta.token).filter(|token| token.len() == 32).ok_or(ConnectError::NotHolder)?;
        let hello = Hello { id: &meta.id, token: &token, cid: self.cid, take: false, intent: Intent::End };
        let (client, events) = client::connect(&meta.endpoint, &hello)?;
        let answers = client.welcome.features.iter().any(|f| f == "replies-xterm6");
        let child = client.welcome.child;
        self.kept_apart.store(true, Ordering::SeqCst);
        let held = Held { client, child, answers: AtomicBool::new(answers), id: meta.id.clone(), detached: true, letting_go: AtomicBool::new(false), queued: AtomicUsize::new(0), host: None, meta_lock: Mutex::new(()) };
        Ok((held, events))
    }

    /// What this start found of holder `id`; none: it is gone. While the discovery didn't run
    /// whole, a holder it doesn't name may still run, and counts as another Pitwall's.
    pub(super) fn found(&self, id: &str) -> Option<Found> {
        let found = self.found.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).get(id).copied();
        found.or_else(|| (!self.discovered.load(Ordering::SeqCst)).then_some(Found::Elsewhere))
    }
}

/// At an uninstall (`uninstall.rs`): every holder a Pitwall left running ends, its child's session
/// with it, and the holders' folder goes, their metas and the copies of their binary. A holder
/// that couldn't be ended, or told apart from another process, keeps its meta and the folder:
/// a Pitwall installed again finds it.
pub(super) fn end_every_holder(config: &Path) {
    let dir = config.join("hold");
    if !dir.is_dir() {
        return;
    }
    {
        let _lock = meta::lock_discovery(&dir).ok();
        // A trial cut short may have left its holder (`Holds::trial`).
        end_trials(&dir);
        if !end_all_in(&dir) {
            for meta in meta::list(&dir).into_iter().filter(|meta| meta::life(meta) == Life::Dead) {
                meta::remove(&dir, &meta.id);
            }
            return;
        }
    }
    // Windows deletes no program that runs, nor one a virus scanner still reads.
    crate::process::wait_until(REMOVE_WAIT, || std::fs::remove_dir_all(&dir).is_ok() || !dir.exists());
}

/// How long the holders' folder is tried to be deleted at an uninstall.
const REMOVE_WAIT: Duration = Duration::from_secs(3);

/// Ends what a trial left in `dir`, the holders' folder; its own folder stays while one of its
/// holders does, for the next look to find it.
fn end_trials(dir: &Path) {
    let dir = dir.join(TRIAL_DIR);
    if dir.is_dir() && end_all_in(&dir) {
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Ends every holder whose meta is in `dir`, all at once, so that however many there are and
/// however slowly their children go it takes no longer than one; whether none is left, their
/// processes gone too. One that can't be looked at counts as left.
fn end_all_in(dir: &Path) -> bool {
    let ends: Vec<_> = meta::list(dir)
        .into_iter()
        .filter(|meta| meta::life(meta) == Life::Alive)
        .map(|meta| {
            thread::spawn(move || {
                let token = auth::unhex(&meta.token).filter(|token| token.len() == 32);
                let hello = token.as_deref().map(|token| Hello { id: &meta.id, token, cid: auth::random_u64() >> 1, take: true, intent: Intent::End });
                let ended = hello.and_then(|hello| client::connect(&meta.endpoint, &hello).ok()).is_some_and(|(client, _events)| client.call(|op| Ctl::Kill { op, grace_ms: QUIT_KILL_MS }, KILL_WAIT).is_ok());
                // A holder on a Pitwall's own threads (it has no binary): that process is Pitwall
                // itself, never ended for one tab of it.
                if meta.bin.is_empty() {
                    return;
                }
                // It answers once its child's session is gone, and goes itself a moment later.
                if !ended || !crate::process::wait_until(GONE_WAIT, || meta::life(&meta) != Life::Alive) {
                    kill_holder(&meta);
                }
            })
        })
        .collect();
    for end in ends {
        let _ = end.join();
    }
    meta::look(dir).is_ok_and(|(metas, unread)| unread.is_empty() && metas.iter().all(|meta| meta::life(meta) == Life::Dead))
}

/// The bundled holder beside the app's executable (`bundle.externalBin`; `tauri dev` puts it
/// beside the dev build too).
fn sidecar() -> Option<PathBuf> {
    let name = if cfg!(windows) { "pitwall-hold.exe" } else { "pitwall-hold" };
    let path = std::env::current_exe().ok()?.parent()?.join(name);
    path.is_file().then_some(path)
}

/// What the holder's copy needs beside it, from `dir`: on Windows the ConPTY Pitwall ships
/// (`tauri.windows.conf.json`), where it is there; without it the holder takes Windows' own.
fn beside(dir: &Path) -> Vec<PathBuf> {
    if !cfg!(windows) {
        return Vec::new();
    }
    let files = ["conpty.dll", "OpenConsole.exe"].map(|name| dir.join(name));
    if files.iter().all(|file| file.is_file()) { files.to_vec() } else { Vec::new() }
}

/// Ends a holder that can't be reached, by its process: a `SIGTERM`, on which it ends its child's
/// whole session and then itself (`launch::block_term`), and a `SIGKILL` if it is still there
/// after `TERM_WAIT`. Only while its number is still the holder's: its stamp, the start time the
/// OS gives, is the one its meta has (on Linux held by a pidfd from the check to the signal).
/// Whether the holder and its session are known to be ended: one that had to be killed may have
/// left its child's session behind.
#[cfg(unix)]
fn kill_holder(meta: &Meta) -> bool {
    let Ok(pid) = libc::pid_t::try_from(meta.pid) else {
        return false;
    };
    if pid <= 1 {
        return false;
    }
    let Some(holder) = Pinned::of(pid, meta) else {
        return meta::life(meta) == Life::Dead;
    };
    if !holder.signal(meta, libc::SIGTERM) {
        return meta::life(meta) == Life::Dead;
    }
    if crate::process::wait_until(TERM_WAIT, || meta::life(meta) != Life::Alive) {
        return meta::life(meta) == Life::Dead;
    }
    holder.signal(meta, libc::SIGKILL);
    false
}

/// How long a holder told to end by `SIGTERM` is given: its child's grace and its own goodbye.
#[cfg(unix)]
const TERM_WAIT: Duration = Duration::from_secs(4);

/// A holder's process, pinned while its identity holds: on Linux a pidfd opened before the check,
/// which no other process can ever stand for (none to be had, the holder is left alone); elsewhere its number, checked again before each
/// signal (macOS hands numbers out in rising order and wraps only after 99,998, so one freed
/// between the check and the signal isn't handed out again within it).
#[cfg(unix)]
struct Pinned {
    #[cfg(not(target_os = "linux"))]
    pid: libc::pid_t,
    #[cfg(target_os = "linux")]
    fd: std::os::fd::OwnedFd,
}

#[cfg(unix)]
impl Pinned {
    fn of(pid: libc::pid_t, meta: &Meta) -> Option<Pinned> {
        #[cfg(target_os = "linux")]
        let fd = {
            use std::os::fd::FromRawFd;
            // SAFETY: pidfd_open takes a pid and flags; a descriptor it returns is ours to own.
            let fd = unsafe { libc::syscall(libc::SYS_pidfd_open, pid, 0) };
            // None to be had (an old kernel, a sandbox, no descriptor left): the number alone can't
            // be held from the check to the signal on Linux, which hands freed ones out again.
            if fd < 0 {
                return None;
            }
            unsafe { std::os::fd::OwnedFd::from_raw_fd(fd as i32) }
        };
        if meta::life(meta) != Life::Alive {
            return None;
        }
        Some(Pinned {
            #[cfg(not(target_os = "linux"))]
            pid,
            #[cfg(target_os = "linux")]
            fd,
        })
    }

    /// Whether the signal went to the holder.
    #[cfg(target_os = "linux")]
    fn signal(&self, _meta: &Meta, signal: libc::c_int) -> bool {
        use std::os::fd::AsRawFd;
        // SAFETY: a signal through a pidfd checked to be the holder's.
        unsafe { libc::syscall(libc::SYS_pidfd_send_signal, self.fd.as_raw_fd(), signal, std::ptr::null::<libc::siginfo_t>(), 0) == 0 }
    }

    /// Whether the signal went to the holder.
    #[cfg(not(target_os = "linux"))]
    fn signal(&self, meta: &Meta, signal: libc::c_int) -> bool {
        if meta::life(meta) != Life::Alive {
            return false;
        }
        // SAFETY: a signal to the one process whose identity was just checked.
        unsafe { libc::kill(self.pid, signal) == 0 }
    }
}

/// Ends a holder that can't be reached, by its process, and waits for it. Its child and all that
/// started go with it: they are in a job only the holder holds (`child.rs`). Only while its number
/// is still the holder's: the handle keeps the number from being used again while its stamp is
/// looked at. Whether it is known to be ended.
#[cfg(windows)]
fn kill_holder(meta: &Meta) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, WAIT_OBJECT_0};
    use windows_sys::Win32::System::Threading::{OpenProcess, TerminateProcess, WaitForSingleObject, PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE, PROCESS_TERMINATE};
    // SAFETY: a handle to one process, checked to be the holder's while it is held, and closed here.
    unsafe {
        let process = OpenProcess(PROCESS_TERMINATE | PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION, 0, meta.pid);
        if process.is_null() {
            return meta::life(meta) == Life::Dead;
        }
        let ended = match meta::life(meta) {
            Life::Alive => TerminateProcess(process, 1) != 0 && WaitForSingleObject(process, KILL_WAIT.as_millis() as u32) == WAIT_OBJECT_0,
            life => life == Life::Dead,
        };
        CloseHandle(process);
        ended
    }
}

/// Whether `owner` holds the terminal of shell `child`; can't be told: not.
fn holds_terminal(child: u32, owner: &Owner) -> bool {
    #[cfg(unix)]
    return crate::process::terminal_group(child) == Some(owner.pid);
    #[cfg(not(unix))]
    {
        let _ = child;
        owner.stamp.is_some() && meta::stamp(owner.pid).ok().flatten() == owner.stamp
    }
}

impl Held {
    pub(super) fn resize(&self, cols: u16, rows: u16) {
        let (cols, rows) = fit(cols, rows);
        let _ = self.client.send(|op| Ctl::Resize { op, cols, rows });
    }

    /// Writes what is typed, as a terminal's own write would: it waits until the child took it,
    /// and while the holder's input is full it tries again, so nothing typed is lost. False once
    /// the holder takes no more (the child ended, the connection went).
    pub(super) fn write(&self, bytes: &[u8]) -> bool {
        self.write_piece(bytes, None)
    }

    /// `write`, for the program that holds the terminal as `owner` says: what still waits once
    /// another does (its shell again) is dropped (the `owned-input` feature). With a holder of
    /// before the feature it is looked at here, before each short piece.
    pub(super) fn write_for(&self, bytes: &[u8], owner: &Owner) -> bool {
        if self.client.welcome.features.iter().any(|feature| feature == "owned-input") {
            return serde_json::to_vec(owner).is_ok_and(|note| self.write_piece(bytes, Some(&note)));
        }
        for piece in bytes.chunks(OWNED_PIECE) {
            if !self.child.is_some_and(|child| holds_terminal(child, owner)) {
                return true;
            }
            if !self.write_piece(piece, None) {
                return false;
            }
        }
        true
    }

    fn write_piece(&self, bytes: &[u8], note: Option<&[u8]>) -> bool {
        for piece in bytes.chunks(INPUT_PIECE) {
            let op = self.client.op();
            loop {
                match self.client.input_op(op, piece, note, INPUT_WAIT) {
                    Ok(_) => break,
                    // Not taken: the same op goes again later.
                    Err(CallError::Failed(code)) if code == "full" => thread::sleep(FULL_RETRY),
                    // Still being written: asked again, the holder answers once it is.
                    Err(CallError::Timeout) => {}
                    Err(_) => return false,
                }
            }
        }
        true
    }

    /// Output Pitwall itself puts in the terminal (`Feed`), into the holder's stream in its order
    /// with the child's, so that the holder's screen and a later reattach show it too. False when
    /// the holder can't take it (no `feed`): the caller hands it to the window alone. A piece
    /// that failed otherwise is not sent the window's way as well.
    pub(super) fn feed(&self, bytes: &[u8]) -> bool {
        if !self.client.welcome.features.iter().any(|feature| feature == "feed") {
            return false;
        }
        for piece in bytes.chunks(INPUT_PIECE) {
            let request = Ctl::Feed { op: self.client.op(), data: base64::engine::general_purpose::STANDARD.encode(piece) };
            loop {
                match self.client.again(&request, INPUT_WAIT) {
                    Ok(_) => break,
                    Err(CallError::Failed(code)) if code == "full" => thread::sleep(FULL_RETRY),
                    Err(CallError::Timeout) => {}
                    Err(_) => return true,
                }
            }
        }
        true
    }

    /// Ends the child's whole session (`Kill`); the holder then ends. An in-process holder is
    /// ended through its own handle, which needs no working connection, on a thread of its own:
    /// the caller (a tab closed from the window) doesn't wait.
    pub(super) fn kill(&self) {
        match &self.host {
            Some(host) => end_host(host),
            None => {
                let _ = self.client.send(|op| Ctl::Kill { op, grace_ms: QUIT_KILL_MS });
            }
        }
    }

    /// Ends the child's whole session (`Kill`) and waits for the holder's answer: a session that
    /// must be gone before anything opens it again. Whether it answered.
    pub(super) fn end_now(&self) -> bool {
        self.client.call(|op| Ctl::Kill { op, grace_ms: QUIT_KILL_MS }, KILL_WAIT).is_ok()
    }

    /// The child ended and its end was taken: the holder may go.
    pub(super) fn release(&self) {
        match &self.host {
            Some(host) => host.release(),
            None => {
                let _ = self.client.send(|op| Ctl::Release { op });
            }
        }
    }

    /// What the tab is, for the next Pitwall that finds the holder (`SetMeta`): a detached
    /// holder's alone.
    pub(super) fn set_meta(&self, tab: Value) {
        if self.detached {
            let _ = self.client.send(|op| Ctl::SetMeta { op, tab });
        }
    }

    /// At a quit (CONTRACT.md §4): a detached holder kept (`Keep`, `Handover`) takes the intent
    /// and is let go, each step answered before the next; ended (`End`), its child's session is
    /// ended and waited for. An in-process holder's child always ends. Whether the holder did as
    /// asked.
    pub(super) fn leave(&self, leave: Leave) -> bool {
        if let Some(host) = &self.host {
            host.end(Duration::from_millis(QUIT_KILL_MS));
            return true;
        }
        if leave == Leave::End {
            return self.client.call(|op| Ctl::Kill { op, grace_ms: QUIT_KILL_MS }, KILL_WAIT).is_ok();
        }
        // What was typed before the quit reaches the child first: the connection that carries it
        // goes with the detach. A paste a slow child takes longer than the wait is cut there.
        let drained = crate::process::wait_until(DRAIN_WAIT, || self.queued.load(Ordering::SeqCst) == 0);
        if !drained {
            eprintln!("[pitwall] hold: a tab's input wasn't all taken before it was let go");
        }
        let intent = leave.intent();
        self.letting_go.store(true, Ordering::SeqCst);
        let kept = self.client.call(|op| Ctl::SetIntent { op, intent }, LEAVE_WAIT).is_ok() && self.client.call(|op| Ctl::Detach { op, intent }, LEAVE_WAIT).is_ok();
        if !kept {
            // A holder that didn't answer keeps the intent it had: under `end`, the next start
            // has ten minutes to take it back.
            self.letting_go.store(false, Ordering::SeqCst);
        }
        kept
    }

    /// The snapshot of its screen and the history above it, as one text a fresh terminal draws
    /// (CONTRACT.md §10): the history's lines up to the snapshot's moment, the screen pushed below
    /// them, then the screen and its modes; the bytes its parser held unfinished, which go into
    /// the output's stream ahead of what comes after, so that a character cut between the two is
    /// read whole; and the output's seq it stands at. None when the holder keeps no model, or
    /// didn't answer in time: the terminal shows what comes from now on.
    pub(super) fn screen(&self) -> Option<Shown> {
        let snapshot = match self.client.call(|op| Ctl::Snapshot { op }, ATTACH_WAIT) {
            Ok(value) => serde_json::from_value::<proto::Screen>(value).ok()?,
            Err(CallError::Failed(code)) if code == "degraded" => {
                // Its model is gone: the window's terminal answers the queries from now on.
                self.answers.store(false, Ordering::SeqCst);
                return None;
            }
            // Slow, not gone: the holder still answers the queries, and no second answer is made.
            Err(_) => return None,
        };
        let mut text = String::new();
        let before = snapshot.history_end;
        if let Ok(history) = self.client.call(|op| Ctl::History { op, before, max_lines: HISTORY_LINES }, ATTACH_WAIT) {
            for line in history.get("lines").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str) {
                text.push_str(line);
                text.push_str("\x1b[0m\r\n");
            }
        }
        if let Some(open) = &snapshot.history_open {
            text.push_str(open);
            text.push_str("\x1b[0m\r\n");
        }
        if !text.is_empty() {
            // The history scrolls up into the terminal's own scrollback, the screen left empty.
            text.push_str(&"\r\n".repeat(usize::from(snapshot.rows)));
            text.push_str("\x1b[H");
        }
        text.push_str(&snapshot.data);
        let pending = base64::engine::general_purpose::STANDARD.decode(&snapshot.pending).unwrap_or_default();
        Some(Shown { text, pending, seq: snapshot.seq })
    }

    /// Writes one line to a chat's child, the holder adding its newline: it waits until the child
    /// took it whole, and a line the holder's input had no room for, or whose answer was slow, goes
    /// again under the same op, which the holder never writes twice. False once the holder takes
    /// no more (the child's input closed, the child ended, the connection went), or took a line
    /// only in part: nothing after it may go, since the child misreads what follows half a line.
    /// A line the holder can never take (past `LINE_CAP`, which `Core::chat_send` refuses before)
    /// is let go and the next one goes.
    pub(super) fn write_line(&self, line: &[u8]) -> bool {
        self.write_noted(line, None)
    }

    /// A last line at a quit: given `LEAVE_WAIT` and no more, for a child that reads nothing would
    /// hold the quit for good. One the holder already took still reaches the child when it reads.
    pub(super) fn write_last(&self, line: &[u8]) {
        let _ = self.client.input_op(self.client.op(), line, None, LEAVE_WAIT);
    }

    /// `write_line`, with the note the holder keeps beside the line in its log (CONTRACT.md §11):
    /// what a core that comes back to the holder needs to know of the line (a Codex chat's
    /// JSON-RPC call).
    pub(super) fn write_noted(&self, line: &[u8], note: Option<&[u8]>) -> bool {
        let op = self.client.op();
        loop {
            match self.client.input_op(op, line, note, INPUT_WAIT) {
                Ok(result) => return result.get("whole").and_then(Value::as_bool).unwrap_or(true),
                Err(CallError::Failed(code)) if code == "full" => thread::sleep(FULL_RETRY),
                Err(CallError::Failed(code)) if code == "too-large" || code == "malformed" => {
                    eprintln!("[pitwall] hold: a chat's line was refused ({code})");
                    return true;
                }
                Err(CallError::Timeout) => {}
                Err(_) => return false,
            }
        }
    }

    /// The last entry of a chat's log (`Status`'s `seq`): as the core attached, where what the
    /// holder replays of it ends. None when the holder doesn't answer.
    pub(super) fn log_last(&self) -> Option<u64> {
        self.client.call(|op| Ctl::Status { op }, STATUS_WAIT).ok()?.get("seq").and_then(Value::as_u64)
    }

    /// Closes a chat's child's stdin once what was written before it went: Claude's CLI writes
    /// its transcript and ends at that.
    pub(super) fn close_input(&self) {
        let _ = self.client.send(|op| Ctl::CloseInput { op });
    }

    /// A chat's checkpoint (CONTRACT.md §11): what the core holds of the chat once it read the
    /// holder's log up to `covers` (`blob`, schema `CHAT_SCHEMA`), which the holder hands the
    /// next core that takes it, with the log's lines after it; the lines up to it go.
    pub(super) fn checkpoint(&self, covers: u64, blob: String) {
        let _ = self.client.send(|op| Ctl::Checkpoint { op: Some(op), schema: CHAT_SCHEMA, covers, blob });
    }

    /// Ends the child's whole session (`Kill`): a hang-up, `SIGTERM`, and `SIGKILL` once `grace`
    /// is over; none: at once. The holder then ends.
    pub(super) fn end(&self, grace: Duration) {
        // A grace of 0 is the holder's own default: at once is a millisecond.
        let grace_ms = u64::try_from(grace.as_millis()).unwrap_or(u64::MAX).max(1);
        let _ = self.client.send(|op| Ctl::Kill { op, grace_ms });
    }

}

/// An in-process holder goes with its last owner: its child's session ends, even when the
/// connection that would have said so is gone. A detached one lives by its intent.
impl Drop for Held {
    fn drop(&mut self) {
        if let Some(host) = &self.host {
            end_host(host);
        }
    }
}

/// Ends an in-process holder's child's session on a thread of its own.
fn end_host(host: &Arc<Handle>) {
    if host.ended() {
        return;
    }
    let host = Arc::clone(host);
    let _ = thread::Builder::new().name("hold-end".into()).spawn(move || host.end(Duration::from_millis(QUIT_KILL_MS)));
}

/// What draws a terminal again after output was lost: a reset, then the holder's screen (`None`:
/// its model is gone, and the terminal shows what comes after).
pub(super) fn redraw(screen: Option<&proto::Screen>) -> Vec<u8> {
    let mut bytes = b"\x1bc".to_vec();
    if let Some(screen) = screen {
        bytes.extend_from_slice(screen.data.as_bytes());
        bytes.extend(base64::engine::general_purpose::STANDARD.decode(&screen.pending).unwrap_or_default());
    }
    bytes
}

/// When a holder started, from its stamp (`meta::stamp`: macOS's `secs.micros`, Linux's
/// `boot:ticks`), for the order its tab comes back in; one that can't be read last.
fn started(stamp: &str) -> (u64, u64) {
    let time = stamp.rsplit(':').next().unwrap_or(stamp);
    let mut parts = time.split('.').map(|part| part.parse::<u64>().unwrap_or(u64::MAX));
    (parts.next().unwrap_or(u64::MAX), parts.next().unwrap_or(0))
}

/// A size the holder takes: within its bounds (`proto::size_ok`), a window far wider than a
/// terminal ever is drawn at the most it holds, never refused.
fn fit(cols: u16, rows: u16) -> (u16, u16) {
    let cols = cols.clamp(1, proto::MAX_COLS);
    let rows = rows.clamp(1, proto::MAX_ROWS).min(u16::try_from(proto::MAX_CELLS / u32::from(cols)).unwrap_or(u16::MAX));
    (cols, rows)
}

/// What a holder starts, from the command a terminal would have run itself.
pub(super) fn spawn_of(command: &CommandBuilder, cols: u16, rows: u16) -> Spawn {
    let (cols, rows) = fit(cols, rows);
    Spawn {
        argv: command.get_argv().iter().map(|arg| arg.to_string_lossy().into_owned()).collect(),
        env: command.iter_full_env_as_str().map(|(key, value)| (key.to_string(), value.to_string())).collect(),
        cwd: command.get_cwd().map(|cwd| cwd.to_string_lossy().into_owned()),
        cols,
        rows,
        login: command.is_default_prog(),
    }
}

/// What a holder starts, from the command a chat would have run itself: its program and
/// arguments, its folder, and its whole environment, the app's own as the command changes it.
pub(super) fn spawn_of_command(command: &std::process::Command) -> Spawn {
    let same = |a: &str, b: &str| if cfg!(windows) { a.eq_ignore_ascii_case(b) } else { a == b };
    let mut env: Vec<(String, String)> = std::env::vars_os().filter_map(|(key, value)| Some((key.into_string().ok()?, value.into_string().ok()?))).collect();
    for (key, value) in command.get_envs() {
        let Some(key) = key.to_str() else {
            continue;
        };
        match value.map(|value| value.to_str()) {
            Some(Some(value)) => match env.iter_mut().find(|(set, _)| same(set, key)) {
                Some(entry) => entry.1 = value.to_string(),
                None => env.push((key.to_string(), value.to_string())),
            },
            // Taken out, or a value that isn't text: the child goes without it.
            _ => env.retain(|(set, _)| !same(set, key)),
        }
    }
    let argv = std::iter::once(command.get_program()).chain(command.get_args()).map(|arg| arg.to_string_lossy().into_owned()).collect();
    Spawn {
        argv,
        env,
        cwd: command.get_current_dir().map(|cwd| cwd.to_string_lossy().into_owned()),
        cols: 80,
        rows: 24,
        login: false,
    }
}

impl super::Core {
    /// The quit on its way lets the sessions run on ("Ajanlar çalışsın, kapat"), whatever
    /// Settings says.
    pub fn keep_sessions_at_quit(&self) {
        self.holds.asked.store(ASKED_KEEP, Ordering::SeqCst);
    }

    /// The quit on its way ends every session ("Hepsini kapat"), whatever Settings says.
    pub fn end_sessions_at_quit(&self) {
        self.holds.asked.store(ASKED_END, Ordering::SeqCst);
    }

    /// The exit on its way hands the sessions over to the Pitwall that starts next: an update's
    /// restart, a switch between the installed app and a dev build. They always run on.
    pub fn hand_over_sessions(&self) {
        self.holds.asked.store(ASKED_HANDOVER, Ordering::SeqCst);
    }

    /// The exit didn't happen (an update that failed to install): the next quit decides anew.
    pub fn sessions_stay(&self) {
        self.holds.asked.store(ASKED_NOTHING, Ordering::SeqCst);
    }

    /// What this quit does to the sessions held apart: what was asked of it, else what Settings ›
    /// General says (a quit the chequered flag doesn't hold: its switch off, nothing open, the
    /// Dock's Quit, a logout, an install on quit).
    pub(super) fn leaving(&self) -> Leave {
        match self.holds.asked.load(Ordering::SeqCst) {
            ASKED_END => Leave::End,
            ASKED_KEEP => Leave::Keep,
            ASKED_HANDOVER => Leave::Handover,
            // Where tabs end with Pitwall the setting doesn't show, and a word it still holds says
            // nothing, unless some do run apart.
            _ if (self.holds.known_apart() || self.holds.kept_apart.load(Ordering::SeqCst)) && self.lock().settings.sessions_at_quit == "keep" => Leave::Keep,
            _ => Leave::End,
        }
    }

    /// A detached holder a quit that ends every session couldn't reach (`Held::leave` failed):
    /// ended by its process, as an uninstall ends one, so that its shell doesn't outlive Pitwall
    /// by the ten minutes of its grace.
    pub(super) fn end_unreached(&self, id: &str) {
        if let Some(meta) = meta::list(&self.holds.dir).into_iter().find(|meta| meta.id == id) {
            if meta::life(&meta) == Life::Alive {
                kill_holder(&meta);
            }
        }
    }

    /// Whether this quit lets the sessions held apart run on.
    pub(super) fn keeps_sessions(&self) -> bool {
        self.leaving() != Leave::End
    }

    /// At a start: whether tabs and chats can outlive Pitwall here (`Holds::apart`), found out off
    /// this thread and told to the windows, whose quit choices show only then.
    pub fn try_holders(self: &std::sync::Arc<Self>) {
        // From here on: a tab the start puts back waits for this rather than try it itself.
        *self.holds.trial.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Trial::Running(Instant::now());
        let core = std::sync::Arc::clone(self);
        thread::spawn(move || {
            if core.holds.found_out() {
                core.notify();
            }
        });
    }

    /// At a start, before anything else of the terminals and before any cleanup of processes
    /// (CONTRACT.md §5): every holder a Pitwall before this one left running is taken back, under
    /// the discovery lock, so that the installed app and a dev build never both take one. A
    /// running terminal comes back as its tab; one whose child ended meanwhile is let go; one of
    /// the laps', or of a place no longer the terminals', is ended; one another Pitwall holds, or
    /// that doesn't answer, is left alone (`Found::Elsewhere`); a dead one's meta is removed.
    /// The copies of the holder's binary no meta names go too. The tabs taken back.
    pub fn reattach_holders(self: &std::sync::Arc<Self>) -> usize {
        let dir = self.holds.dir.clone();
        if !dir.is_dir() {
            // No holder ever ran here.
            self.holds.discovered.store(true, Ordering::SeqCst);
            return 0;
        }
        let Ok(lock) = meta::lock_discovery(&dir) else {
            eprintln!("[pitwall] hold: the discovery lock couldn't be taken; no held tab is opened again");
            return 0;
        };
        let Ok((mut metas, unread)) = meta::look(&dir) else {
            eprintln!("[pitwall] hold: the holders' folder couldn't be read; no held tab is opened again");
            return 0;
        };
        // One whose meta can't be read may run: its session is opened by nothing.
        for id in &unread {
            self.found_as(id, Found::Elsewhere);
        }
        // In the order their holders started, the order the tabs were opened in: after a crash
        // no record says how they stood, and the folder's own order is none.
        metas.sort_by_key(|meta| started(&meta.stamp));
        let named: Vec<String> = metas.iter().map(|meta| meta.bin.clone()).filter(|bin| !bin.is_empty()).collect();
        let mut back = 0;
        for meta in metas {
            match meta::life(&meta) {
                Life::Dead => {
                    meta::remove(&dir, &meta.id);
                    #[cfg(unix)]
                    if meta.endpoint.ends_with(".sock") && Path::new(&meta.endpoint).starts_with(&dir) {
                        let _ = std::fs::remove_file(&meta.endpoint);
                    }
                    continue;
                }
                Life::Unknown => {
                    self.found_as(&meta.id, Found::Elsewhere);
                    continue;
                }
                Life::Alive => {}
            }
            // A pending one ends itself without a child (§3), unless it is one that couldn't write
            // down that its child runs; one in-process was a Pitwall's own threads, gone with it,
            // unless that Pitwall still runs. Neither is opened a second time.
            if meta.state == State::Pending || meta.tied {
                self.found_as(&meta.id, Found::Elsewhere);
                continue;
            }
            let (held, events) = match self.holds.attach(&meta) {
                Ok(attached) => attached,
                Err(_) => {
                    self.found_as(&meta.id, Found::Elsewhere);
                    continue;
                }
            };
            let tab: super::terminal::TabMeta = serde_json::from_value(meta.tab.clone()).unwrap_or_default();
            if held.client.welcome.state == State::Exited {
                // Its child ended while no Pitwall was there: a shell's tab never comes back; a
                // chat's process that ended is opened again on its session by the record that
                // names it, as one whose holder is gone.
                let _ = held.client.call(|op| Ctl::Release { op }, ATTACH_WAIT);
                if !(held.client.welcome.kind == Kind::Pipe && tab.kind == super::chat::CHAT) {
                    self.found_as(&meta.id, Found::Ended);
                }
                continue;
            }
            let place = self.terminal_places().iter().any(|place| crate::registry::same_path(place, &tab.path)) && Path::new(&tab.path).is_dir();
            let chat = held.client.welcome.kind == Kind::Pipe && tab.kind == super::chat::CHAT;
            if tab.apart || !place || !(chat || held.client.welcome.kind == Kind::Pty && tab.kind != super::chat::CHAT) {
                // The laps' own never come back (`TerminalView::apart`), nor a tab of a place the
                // terminals no longer have.
                let _ = held.client.call(|op| Ctl::Kill { op, grace_ms: QUIT_KILL_MS }, KILL_WAIT);
                continue;
            }
            if chat {
                // A chat comes back from its checkpoint (`chat_back_held`); one that can't was
                // ended, and the record that names it opens its session again, as when its holder
                // is gone; while its end isn't sure, nothing opens it a second time.
                match self.chat_back_held(held, events, &meta.tab) {
                    Ok(id) => {
                        self.found_as(&meta.id, Found::Tab(id));
                        back += 1;
                    }
                    Err(true) => {}
                    Err(false) => self.found_as(&meta.id, Found::Elsewhere),
                }
                continue;
            }
            if let Some(id) = self.terminal_back(held, events, tab) {
                self.found_as(&meta.id, Found::Tab(id));
                back += 1;
            }
        }
        if unread.is_empty() {
            launch::sweep_bins(&self.holds.config, &named);
        }
        self.holds.discovered.store(true, Ordering::SeqCst);
        *self.holds.discovery.lock().unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(lock);
        if back > 0 {
            self.notify();
        }
        back
    }

    /// The records were put back (`restore`, `resume_start`): another Pitwall may look now.
    pub fn discovery_over(&self) {
        self.holds.discovery.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).take();
    }

    fn found_as(&self, id: &str, found: Found) {
        self.holds.found.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).insert(id.to_string(), found);
    }
}

/// On every system, Windows' CI among them.
#[cfg(test)]
mod apart_tests {
    use super::*;

    /// The trial that decides on Windows whether tabs outlive Pitwall passes with the real holder
    /// and leaves nothing; a session kept past its connection runs on, and an uninstall ends it
    /// and takes the folder with it. A holder left behind would run on unseen with no Pitwall to
    /// end it.
    #[test]
    fn a_holder_passes_the_trial_and_an_uninstall_leaves_none() {
        // Cargo's own job lets a process leave (1.101 on), the one around it may not and can't be read.
        if launch::in_job() {
            eprintln!("left out: this test runs in a job");
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let holds = Holds::new(tmp.path());
        holds.detach_in_tests();
        let (bin, sha) = holds.binary().unwrap();
        assert_eq!(holds.trial(&bin, &sha), Ok(()));
        assert!(!holds.dir.join(TRIAL_DIR).exists());

        let argv: &[&str] = if cfg!(windows) { &["cmd.exe", "/d"] } else { &["/bin/cat"] };
        let spawn = Spawn { argv: argv.iter().map(|arg| arg.to_string()).collect(), env: std::env::vars().collect(), cwd: None, cols: 80, rows: 24, login: false };
        let (held, events) = holds.open(Kind::Pty, spawn, Value::Null, true).unwrap();
        assert!(held.detached && held.leave(Leave::Keep));
        let id = held.id.clone();
        drop((held, events));
        let meta = meta::list(&holds.dir).into_iter().find(|meta| meta.id == id).unwrap();
        let child = meta.child.and_then(|child| Some((child, meta::stamp(child).ok()??))).unwrap();
        assert_eq!(meta::life(&meta), Life::Alive);

        end_every_holder(tmp.path());
        assert_eq!(meta::life(&meta), Life::Dead);
        assert_ne!(meta::stamp(child.0).ok().flatten(), Some(child.1));
        assert!(!holds.dir.exists());
    }

    /// A trial that passed is kept for its build; one of another build, or that failed, says
    /// nothing, and the holder is tried.
    #[test]
    #[cfg(windows)]
    fn a_trial_is_kept_for_its_own_build() {
        // In a job a trial kept is never taken at its word.
        if launch::in_job() {
            return;
        }
        for (kept, tried) in [("of-this passed", false), ("of-this failed", true), ("0000000000000000 passed", true)] {
            let tmp = tempfile::tempdir().unwrap();
            let holds = Holds::new(tmp.path());
            holds.detach_in_tests();
            let (bin, sha) = holds.binary().unwrap();
            let kept = kept.replace("of-this", &sha);
            std::fs::write(holds.dir.join(TRIAL), &kept).unwrap();
            // A binary that starts nothing: only a trial would notice.
            std::fs::write(&bin, "").unwrap();
            assert_eq!(holds.apart(), !tried, "{kept}");
        }
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use pitwall_hold::wire::Line;

    /// A meta whose process number another process has now (its stamp differs) gets no signal:
    /// that process isn't Pitwall's.
    #[test]
    fn a_holders_number_used_again_is_never_signalled() {
        let mut other = std::process::Command::new("sleep").arg("30").spawn().unwrap();
        let meta: Meta = serde_json::from_value(serde_json::json!({
            "schema": 1, "id": "a", "proto": [1, 1], "build": "", "pid": other.id(), "stamp": "a holder's, long gone",
            "state": "running", "child": null, "endpoint": "", "token": "", "kind": "pty", "intent": "end", "tied": false,
        }))
        .unwrap();
        assert_eq!(meta::life(&meta), Life::Dead);
        kill_holder(&meta);
        thread::sleep(Duration::from_millis(100));
        assert!(other.try_wait().unwrap().is_none(), "a process that isn't the holder was signalled");
        let _ = other.kill();
        let _ = other.wait();
    }

    /// A chat's line reaches its child once and whole, logged before what the child answers to
    /// it, and the child's end comes after the last line it wrote: a message lost or doubled, or
    /// a last frame read after the end was told (and dropped), would go unseen.
    #[test]
    fn a_chats_line_goes_once_before_its_answer_and_the_end_comes_last() {
        let tmp = tempfile::tempdir().unwrap();
        let holds = Holds::new(tmp.path());
        let script = r#"IFS= read -r line; printf 'got %s\n' "$line"; echo oops >&2; IFS= read -r rest; printf 'eof:%s' "$rest""#;
        let spawn = Spawn {
            argv: ["/bin/sh", "-c", script].map(str::to_string).to_vec(),
            env: vec![("PATH".into(), "/usr/bin:/bin".into())],
            cwd: None,
            cols: 80,
            rows: 24,
            login: false,
        };
        let (held, events) = holds.open(Kind::Pipe, spawn, serde_json::json!({ "kind": "chat" }), false).unwrap();
        assert!(held.child.is_some());
        assert!(held.write_line(br#"{"type":"user"}"#));
        held.close_input();

        let mut lines: Vec<Line> = Vec::new();
        let end = loop {
            match events.recv_timeout(Duration::from_secs(10)).expect("the holder went quiet") {
                Event::Line(line) => lines.push(line),
                Event::Ctl(Ctl::Exited { code, seq, .. }) => break (code, seq),
                Event::Closed => panic!("the holder went without telling the end"),
                _ => {}
            }
        };
        let of = |dir: Dir| lines.iter().filter(|line| line.dir == dir).map(|line| String::from_utf8_lossy(&line.bytes).into_owned()).collect::<Vec<_>>();
        assert_eq!(of(Dir::Written), [r#"{"type":"user"}"#]);
        assert_eq!(of(Dir::Stdout), ["got {\"type\":\"user\"}", "eof:"]);
        assert_eq!(of(Dir::Stderr), ["oops"]);
        let written = lines.iter().find(|line| line.dir == Dir::Written).unwrap();
        assert_eq!(written.written, written.bytes.len() as u64 + 1, "the line and its newline, whole");
        assert!(written.seq < lines.iter().find(|line| line.dir == Dir::Stdout).unwrap().seq);
        assert!(lines.windows(2).all(|pair| pair[1].seq == pair[0].seq + 1), "every line of the log, in order");
        // stdout and stderr are read apart, so which of their last lines is logged last isn't
        // fixed: stdout's own last one carries the mark of a frame with no newline.
        assert_eq!(lines.iter().rfind(|line| line.dir == Dir::Stdout).unwrap().flags & LINE_EOF, LINE_EOF);
        assert_eq!(end, (Some(0), lines.last().unwrap().seq));
        held.release();
    }
}
