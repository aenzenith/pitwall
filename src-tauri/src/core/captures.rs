//! "Önce / Sonra": a project's pages as they were before a card's work and once it is done, compared
//! (`crate::capture` takes them). Which ones is the card's own agent's to say, over the radio right
//! before its first edit (`page_shots`, `captures_named`); the user may list some to be taken with
//! every card too.
//!
//! The first pictures are taken before the agent starts (`captures_before`, from `launch_card`),
//! never for more than `BEFORE_WITHIN`, and only while the project's switch is on; the second ones
//! once the card reached review and its turn is over (`captures_after`, `captures_tick`), off every
//! lock and on a thread of their own. Each run writes into a folder of its own, and what it took
//! goes to the card only while it is the card's latest run and the project still asks for it
//! (`capture_publish`). A page is only ever told as what it was: one that came as an
//! error, a sign-in or another page has a reason in place of a picture (`Why`).
//!
//! What is kept is `captures/<card>/` beside the settings, readable by the user alone and in no
//! backup: the pictures and an `index.json`. It goes with the card, when the card is done, and
//! after `KEPT_MS`. A project's sign-in for its captures is a store of the engine's of its own
//! (`capture-logins/<id>`, the id told from the project's folder), made when the user signs in and
//! deleted when they say so or the project leaves Pitwall: one the system won't let go of is used
//! no more and tried again at the next start (`SignIn::marker`). Nothing of a page or its address is logged.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::OnceLock;

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tauri::Url;

use super::board::Column;
use super::send::{SendResult, SendSkip};
use super::*;
use crate::capture::diff::{changes, Pixels, Region};
use crate::capture::{self, Job, Lens, Shot, SignIn, Sink, Why};
use crate::settings::ProjectCapture;

const DIR: &str = "captures";
const LOGINS: &str = "capture-logins";
const INDEX: &str = "index.json";
/// A run's own folder: `.run-<pid>-<n>`, beside the cards'.
const RUN: &str = ".run-";

/// The most a give waits for the pictures from before it, and when the last of them must be on its
/// way for that.
const BEFORE_WITHIN: Duration = Duration::from_secs(8);
const BEFORE_LAST: Duration = Duration::from_millis(7500);
/// The most a page is given once the work is done, when nobody waits for it.
const PAGE_WITHIN: Duration = Duration::from_secs(30);
/// How long pictures stay at most.
const KEPT_MS: u64 = 14 * 24 * 60 * 60 * 1000;
/// How often the ones that stood too long are looked for.
const SWEEP_MS: u64 = 60 * 60 * 1000;
/// The most an agent waits for the pages it named, and when the last of them must be on its way.
const NAMED_WITHIN: Duration = Duration::from_secs(20);
const NAMED_LAST: Duration = Duration::from_millis(19_000);
/// The most pages an agent names at once, and for one card.
pub(super) const NAMED_ONCE: usize = 4;
const NAMED_MOST: usize = 8;
/// How long a session that rests is waited for before a picture is sent to it.
const WAKE_WITHIN: Duration = Duration::from_secs(20);

/// One page at one width, before or after: its picture's size, or why there is none.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Side {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<(u32, u32)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missed: Option<Why>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pair {
    /// Its pictures' number in the card's folder.
    pub n: usize,
    pub page: String,
    pub width: u32,
    /// The card's agent named it: taken whatever the project lists.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub named: bool,
    /// When its earlier picture was taken, as the card's others were not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before_at: Option<u64>,
    /// The project had changes since the card was given when that was.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub late: bool,
    pub before: Side,
    #[serde(default)]
    pub after: Option<Side>,
    /// What changed, in the later picture's pixels; none while one of the two is missing.
    #[serde(default)]
    pub changed: Option<Vec<Region>>,
}

/// A card's pictures, as `index.json` has them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureSet {
    pub card: String,
    /// The project whose pages they are: a card moved to another one leaves them behind.
    pub path: String,
    pub before_at: u64,
    #[serde(default)]
    pub after_at: Option<u64>,
    /// Another card of the project was worked on meanwhile: what changed may be its.
    #[serde(default)]
    pub others: bool,
    pub pairs: Vec<Pair>,
}

/// A card's pictures as the window has them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureView {
    #[serde(flatten)]
    pub set: CaptureSet,
    /// The ones being taken now: `before` or `after`.
    pub taking: Option<&'static str>,
    /// The later ones wait for the turn's end.
    pub waiting: bool,
}

/// What a page gave when the user tried it: the server's answer, or why it can't be taken.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureTry {
    pub page: String,
    pub status: Option<u16>,
    pub missed: Option<Why>,
}

/// What the project's dialog needs to know of this computer and of its sign-in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureMeans {
    pub supported: bool,
    /// A sign-in can be kept for the captures here (macOS 14 on, Windows, Linux).
    pub signs_in: bool,
    /// The project has one.
    pub signed_in: bool,
}

/// What became of a marked picture given to the card's session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureSent {
    /// Why it wasn't given; none: it was.
    pub skipped: Option<SendSkip>,
    /// It stands in the agent's input without its Return: a dialog opened in between.
    pub typed: bool,
}

/// A pair's earlier or later picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Which {
    Before,
    After,
}

#[derive(Default)]
struct Held {
    sets: HashMap<String, CaptureSet>,
    /// The cards whose later pictures are to be taken.
    waiting: HashSet<String>,
    taking: HashMap<String, &'static str>,
    /// The latest run of each card whose pictures are being taken.
    runs: HashMap<String, u64>,
}

/// One time a card's pictures are taken.
#[derive(Debug, Clone)]
struct Run {
    id: u64,
    card: String,
    path: String,
    which: Which,
    /// Earlier pictures of pages the agent named, put beside those the card has.
    adds: bool,
    folder: PathBuf,
}

/// Why an agent's pages weren't taken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Unnamed {
    /// The project's switch is off, or this system takes no pictures.
    Off,
    /// The card has as many as it can hold.
    Full,
    /// Others of the card were being taken all the while, or it left meanwhile.
    Busy,
}

pub(super) struct Captures {
    dir: PathBuf,
    logins: PathBuf,
    lens: OnceLock<Arc<dyn Lens>>,
    /// A leaf: nothing is locked, read or written under it.
    held: Mutex<Held>,
    /// Held only while a card's folder is put in place or deleted, before `held`.
    files: Mutex<()>,
    /// The runs so far.
    runs: AtomicU64,
    /// When the ones that stood too long were last looked for (ms); 0: not since the start.
    swept: AtomicU64,
    /// The later pictures of a card are being taken.
    busy: AtomicBool,
    /// Cards are given at their moment on a thread of their own (`captures_hold_due`).
    due_busy: AtomicBool,
    /// Gives waiting for their pictures: the later ones of other cards let them go first.
    hurry: AtomicUsize,
}

impl Captures {
    pub(super) fn load(settings_file: &Path) -> Self {
        let dir = settings_file.with_file_name(DIR);
        let mut held = Held::default();
        for entry in fs::read_dir(&dir).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with(RUN) {
                let _ = fs::remove_dir_all(entry.path());
                continue;
            }
            let set = crate::files::read_regular_string(&entry.path().join(INDEX), 1 << 20).and_then(|text| serde_json::from_str::<CaptureSet>(&text).ok());
            match set.filter(|set| set.card == name && is_card(&name)) {
                Some(set) => {
                    held.sets.insert(name, set);
                }
                // Cut off half way: nothing could be shown of it.
                None if is_card(&name) => {
                    let _ = fs::remove_dir_all(entry.path());
                }
                None => {}
            }
        }
        Self {
            dir,
            logins: settings_file.with_file_name(LOGINS),
            lens: OnceLock::new(),
            held: Mutex::new(held),
            files: Mutex::new(()),
            runs: AtomicU64::new(0),
            swept: AtomicU64::new(0),
            busy: AtomicBool::new(false),
            due_busy: AtomicBool::new(false),
            hurry: AtomicUsize::new(0),
        }
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn folder(&self, card: &str) -> PathBuf {
        self.dir.join(card)
    }

    fn sign_in_of(&self, path: &str) -> SignIn {
        let id: String = Sha256::digest(path.as_bytes()).iter().take(16).map(|byte| format!("{byte:02x}")).collect();
        SignIn { folder: self.logins.join(&id), id }
    }

    /// A new run for `card`, the latest one from now.
    fn begin(&self, held: &mut Held, card: &Card, which: Which) -> Run {
        let id = self.runs.fetch_add(1, Ordering::SeqCst) + 1;
        held.runs.insert(card.id.clone(), id);
        held.taking.insert(card.id.clone(), if which == Which::Before { "before" } else { "after" });
        Run { id, card: card.id.clone(), path: card.path.clone(), which, adds: false, folder: self.dir.join(format!("{RUN}{}-{id}", std::process::id())) }
    }

    /// Nothing took `run`'s place, and its card's pictures weren't let go.
    fn current(&self, run: &Run) -> bool {
        self.held().runs.get(&run.card) == Some(&run.id)
    }

    /// `taken` as a side of a pair, its picture written into the run's folder.
    fn keep(&self, run: &Run, n: usize, taken: Result<capture::Picture, Why>) -> Side {
        let side = taken.and_then(|picture| {
            let size = png_size(&picture.png).ok_or(Why::Failed)?;
            write_bytes(&run.folder.join(file_name(n, run.which)), &picture.png).map(|()| size).map_err(|_| Why::Failed)
        });
        match side {
            Ok(size) => Side { size: Some(size), missed: None },
            Err(why) => Side { size: None, missed: Some(why) },
        }
    }

    /// Puts what `run` took in its card's folder, with `set` to tell it: the earlier pictures in
    /// place of all that is there, the later ones beside them. With `files` held.
    fn settle(&self, run: &Run, set: &CaptureSet) -> bool {
        let folder = self.folder(&run.card);
        let Ok(index) = serde_json::to_string(set) else {
            return false;
        };
        if run.adds {
            let taken = |pair: &&Pair| pair.before.size.is_some() && run.folder.join(file_name(pair.n, Which::Before)).exists();
            return private_dir(&folder)
                && set.pairs.iter().filter(taken).map(|pair| file_name(pair.n, Which::Before)).all(|name| fs::rename(run.folder.join(&name), folder.join(&name)).is_ok())
                && write_private(&folder.join(INDEX), &index).is_ok();
        }
        if run.which == Which::Before {
            let whole = private_dir(&run.folder) && write_private(&run.folder.join(INDEX), &index).is_ok();
            let _ = fs::remove_dir_all(&folder);
            return whole && fs::rename(&run.folder, &folder).is_ok();
        }
        let after = |pair: &&Pair| pair.after.as_ref().is_some_and(|side| side.size.is_some());
        if !set.pairs.iter().filter(after).map(|pair| file_name(pair.n, Which::After)).all(|name| fs::rename(run.folder.join(&name), folder.join(&name)).is_ok()) {
            return false;
        }
        if write_private(&folder.join(INDEX), &index).is_err() {
            return false;
        }
        // Those of a page that is taken no more.
        for entry in fs::read_dir(&folder).into_iter().flatten().flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name != INDEX && !set.pairs.iter().any(|pair| [Which::Before, Which::After].iter().any(|which| file_name(pair.n, *which) == name)) {
                let _ = fs::remove_file(entry.path());
            }
        }
        true
    }

    fn picture(&self, card: &str, n: usize, which: Which) -> Option<Vec<u8>> {
        crate::files::read_regular(&self.folder(card).join(file_name(n, which)), 64 << 20)
    }
}

/// A card's id as the board makes them: never a path.
fn is_card(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn file_name(n: usize, which: Which) -> String {
    format!("{n}-{}.png", if which == Which::Before { "before" } else { "after" })
}

/// A folder only the user can open; on Windows it is in the user's own `AppData`, whose access it
/// takes over.
fn private_dir(dir: &Path) -> bool {
    let made = fs::create_dir_all(dir);
    #[cfg(unix)]
    if made.is_ok() {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dir, fs::Permissions::from_mode(0o700));
    }
    made.is_ok()
}

fn write_bytes(file: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    // One from the time before: a new file, so its rights are ours.
    let _ = fs::remove_file(file);
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(file)?.write_all(bytes)
}

/// A PNG's width and height, off its first chunk.
fn png_size(png: &[u8]) -> Option<(u32, u32)> {
    let side = |at: usize| png.get(at..at + 4).map(|bytes| u32::from_be_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]));
    (png.starts_with(b"\x89PNG\r\n\x1a\n")).then_some((side(16)?, side(20)?))
}

/// Sets a flag back however its work ends.
struct Down<'a>(&'a AtomicBool);

impl Drop for Down<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

/// What a run took so far, as each shot comes. Closed once its time is over: what comes later is no
/// longer from the moment it was to show.
struct Book {
    core: Arc<Core>,
    run: Run,
    set: Mutex<Option<CaptureSet>>,
}

impl Book {
    fn new(core: &Arc<Core>, run: Run, set: CaptureSet) -> Self {
        Self { core: Arc::clone(core), run, set: Mutex::new(Some(set)) }
    }

    /// The run's folder, made once: one that was put in place is never made again by a shot that
    /// came late.
    fn folder(&self) {
        private_dir(&self.core.captures.dir);
        private_dir(&self.run.folder);
    }

    fn set(&self) -> MutexGuard<'_, Option<CaptureSet>> {
        self.set.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Its pairs changed by `with`, while it is open.
    fn write(&self, mut with: impl FnMut(&mut Pair)) {
        self.set().iter_mut().flat_map(|set| set.pairs.iter_mut()).for_each(&mut with);
    }

    /// What it holds, once.
    fn close(&self) -> Option<CaptureSet> {
        self.set().take()
    }
}

impl Sink for Book {
    fn wants(&self, page: &str) -> bool {
        let named = self.set().as_ref().map(|set| set.pairs.iter().any(|pair| pair.named && pair.page == page));
        let Some(named) = named else {
            return false;
        };
        self.core.capture_goes_on(&self.run) && self.core.capture_wanted(&self.run.path).is_some_and(|wanted| named || wanted.pages.iter().any(|own| own == page))
    }

    fn took(&self, Shot { page, width, taken }: Shot) {
        let found = self.set().as_ref().and_then(|set| set.pairs.iter().find(|pair| pair.page == page && pair.width == width).cloned());
        let Some(pair) = found else {
            return;
        };
        let captures = &self.core.captures;
        // Written and compared with nothing locked.
        let (later, png) = (self.run.which == Which::After, taken.as_ref().ok().map(|picture| picture.png.clone()));
        let side = captures.keep(&self.run, pair.n, taken);
        let changed = png.filter(|_| later && side.size.is_some() && pair.before.size.is_some()).and_then(|after| {
            let before = captures.picture(&self.run.card, pair.n, Which::Before)?;
            changes(&Pixels::from_png(&before)?, &Pixels::from_png(&after)?)
        });
        self.write(|own| {
            if own.n != pair.n {
                return;
            }
            if later {
                own.after = Some(side.clone());
                own.changed = changed.clone();
            } else {
                own.before = side.clone();
            }
        });
    }
}

/// Every shot, for a page only tried.
#[derive(Default)]
struct Tried(Mutex<Vec<Shot>>);

impl Sink for Tried {
    fn wants(&self, _: &str) -> bool {
        true
    }

    fn took(&self, shot: Shot) {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner()).push(shot);
    }
}

impl Core {
    /// The app is up: pictures can be taken with `lens`.
    pub fn captures_lens(&self, lens: Arc<dyn Lens>) {
        let _ = self.captures.lens.set(lens);
    }

    /// The pictures of cards that went while Pitwall was closed, or that stood too long, go: once
    /// after the start and every hour. After the start the sign-ins of folders that aren't listed go
    /// too, and those that couldn't be deleted before.
    fn captures_look_after(self: &Arc<Self>) {
        let (now, swept) = (now_ms(), self.captures.swept.load(Ordering::SeqCst));
        if self.captures.lens.get().is_none() || now.saturating_sub(swept) < SWEEP_MS {
            return;
        }
        self.captures.swept.store(now, Ordering::SeqCst);
        let (cards, sound) = {
            let board = self.board();
            (board.cards.clone(), !board.read_only())
        };
        if sound && !self.lock().board_unsaved {
            self.captures_sweep(&cards, now);
        }
        if swept > 0 {
            return;
        }
        let known: HashSet<String> = self.listed_paths().iter().map(|path| self.captures.sign_in_of(path).id).collect();
        let core = Arc::clone(self);
        thread::spawn(move || {
            let names = fs::read_dir(&core.captures.logins).into_iter().flatten().flatten().map(|entry| entry.file_name().to_string_lossy().into_owned());
            let ids: HashSet<String> = names.map(|name| name.trim_end_matches(".forget").to_string()).filter(|id| id.len() == 32 && id.chars().all(|c| c.is_ascii_hexdigit())).collect();
            for id in ids {
                let store = SignIn { folder: core.captures.logins.join(&id), id };
                if !known.contains(&store.id) || store.marker().exists() {
                    core.capture_forget_store(&store);
                }
            }
        });
    }

    /// Every card's pictures, for the window.
    pub fn captures(&self) -> Vec<CaptureView> {
        let held = self.captures.held();
        let mut views: Vec<CaptureView> =
            held.sets.values().map(|set| CaptureView { set: set.clone(), taking: held.taking.get(&set.card).copied(), waiting: held.waiting.contains(&set.card) }).collect();
        views.sort_by(|a, b| a.set.card.cmp(&b.set.card));
        views
    }

    fn captures_told(&self) {
        self.emit(CoreEvent::Captures(self.captures()));
    }

    /// What the project at `path` has taken, while its switch is on; the pages it lists, none too.
    fn capture_wanted(&self, path: &str) -> Option<ProjectCapture> {
        if !capture::supported() || self.captures.lens.get().is_none() {
            return None;
        }
        self.lock().settings.project(path).capture.filter(|capture| capture.on).map(ProjectCapture::checked)
    }

    /// Whether `run` is still for its card as it stands: nothing took its place, the card is there,
    /// in the same project, and in review for the later pictures.
    fn capture_goes_on(&self, run: &Run) -> bool {
        self.captures.current(run) && self.board().cards.iter().any(|card| card.id == run.card && card.path == run.path && (run.which == Which::Before || card.column == Column::Review))
    }

    /// Whether the cards of the project at `path` ask their agent for the pages (`page_shots`).
    pub(super) fn captures_ask(&self, path: &str) -> bool {
        self.capture_wanted(path).is_some()
    }

    /// Takes the pages the project of `card` lists before its agent starts. False, at once, when it
    /// lists none. Its dev server not running, that is told in place of the pictures and
    /// nothing is waited for. With no lock held; `BEFORE_WITHIN` at most, all of it: what isn't
    /// there by then is told as too slow, what is there stays.
    pub(super) fn captures_before(self: &Arc<Self>, card: &Card) -> bool {
        let started = Instant::now();
        let Some(wanted) = self.capture_wanted(&card.path).filter(|wanted| !wanted.pages.is_empty()) else {
            // What a give before this one took is no longer from before this work.
            if self.captures_drop(&card.id) {
                self.captures_told();
            }
            return false;
        };
        if !is_card(&card.id) {
            return false;
        }
        let pairs = wanted.pages.iter().flat_map(|page| wanted.widths.iter().map(move |width| (page, width))).enumerate();
        let slow = || Side { size: None, missed: Some(Why::Slow) };
        let set = CaptureSet {
            card: card.id.clone(),
            path: card.path.clone(),
            before_at: now_ms(),
            after_at: None,
            others: false,
            pairs: pairs.map(|(n, (page, width))| Pair { n, page: page.clone(), width: *width, named: false, before_at: None, late: false, before: slow(), after: None, changed: None }).collect(),
        };
        let run = {
            let mut held = self.captures.held();
            held.waiting.remove(&card.id);
            held.sets.insert(card.id.clone(), set.clone());
            self.captures.begin(&mut held, card, Which::Before)
        };
        self.captures_told();

        // All of it apart, the address looked up and the files written too: nothing that hangs holds
        // the give back.
        self.captures.hurry.fetch_add(1, Ordering::SeqCst);
        let book = Arc::new(Book::new(self, run, set));
        let (tell, told) = std::sync::mpsc::channel();
        {
            let (core, book) = (Arc::clone(self), Arc::clone(&book));
            thread::spawn(move || {
                book.folder();
                match core.capture_job(&book.run.path, &wanted, started + BEFORE_LAST).and_then(|job| Ok((core.captures.lens.get().ok_or(Why::Failed)?, job))) {
                    Ok((lens, job)) => lens.take(&job, &*book),
                    Err(why) => book.write(|pair| pair.before.missed = Some(why.clone())),
                }
                if let Some(set) = book.close() {
                    core.capture_publish(&book.run, set);
                }
                let _ = tell.send(());
            });
        }
        let _ = told.recv_timeout(BEFORE_WITHIN.saturating_sub(started.elapsed()));
        self.captures.hurry.fetch_sub(1, Ordering::SeqCst);
        // Out of time: closed here and now, before the agent changes anything.
        if let Some(set) = book.close() {
            thread::spawn(move || book.core.capture_publish(&book.run, set));
        }
        true
    }

    /// The agent of `card` is about to change `pages`: they are taken as they are now, beside the ones
    /// the card has. What each gave, the ones the card had already left out; it waits until they
    /// are taken, `NAMED_WITHIN` at most, since the agent edits next. With no lock held.
    pub(super) fn captures_named(self: &Arc<Self>, card: &Card, pages: Vec<String>) -> Result<Vec<CaptureTry>, Unnamed> {
        let started = Instant::now();
        let mut wanted = self.capture_wanted(&card.path).filter(|_| is_card(&card.id)).ok_or(Unnamed::Off)?;
        // The ones taken as it was given may still be put away.
        while self.captures.held().runs.contains_key(&card.id) {
            if started.elapsed() > BEFORE_WITHIN {
                return Err(Unnamed::Busy);
            }
            thread::sleep(Duration::from_millis(100));
        }
        let had = self.captures.held().sets.get(&card.id).filter(|set| set.path == card.path).map(|set| set.pairs.clone()).unwrap_or_default();
        wanted.pages = pages.into_iter().filter(|page| !had.iter().any(|pair| pair.page == *page)).collect();
        if wanted.pages.is_empty() {
            return Ok(Vec::new());
        }
        let named: HashSet<&str> = had.iter().filter(|pair| pair.named).map(|pair| pair.page.as_str()).collect();
        if named.len() + wanted.pages.len() > NAMED_MOST {
            return Err(Unnamed::Full);
        }
        // Asked of Git first: what the agent changes from here on isn't in the pictures.
        let late = self.eye_moved(&card.id, &card.path);
        let now = now_ms();
        let first = had.iter().map(|pair| pair.n + 1).max().unwrap_or(0);
        let pairs = wanted.pages.iter().flat_map(|page| wanted.widths.iter().map(move |width| (page, width))).enumerate();
        let pairs = pairs.map(|(n, (page, width))| Pair {
            n: first + n,
            page: page.clone(),
            width: *width,
            named: true,
            before_at: Some(now),
            late,
            before: Side { size: None, missed: Some(Why::Slow) },
            after: None,
            changed: None,
        });
        let set = CaptureSet { card: card.id.clone(), path: card.path.clone(), before_at: now, after_at: None, others: false, pairs: pairs.collect() };
        let run = {
            let mut held = self.captures.held();
            if held.runs.contains_key(&card.id) {
                return Err(Unnamed::Busy);
            }
            Run { adds: true, ..self.captures.begin(&mut held, card, Which::Before) }
        };

        self.captures.hurry.fetch_add(1, Ordering::SeqCst);
        let book = Arc::new(Book::new(self, run, set));
        let (tell, told) = std::sync::mpsc::channel();
        {
            let (core, book, wanted) = (Arc::clone(self), Arc::clone(&book), wanted.clone());
            thread::spawn(move || {
                book.folder();
                match core.capture_job(&book.run.path, &wanted, started + NAMED_LAST).and_then(|job| Ok((core.captures.lens.get().ok_or(Why::Failed)?, job))) {
                    Ok((lens, job)) => lens.take(&job, &*book),
                    Err(why) => book.write(|pair| pair.before.missed = Some(why.clone())),
                }
                let _ = tell.send(());
            });
        }
        let _ = told.recv_timeout(NAMED_WITHIN.saturating_sub(started.elapsed()));
        self.captures.hurry.fetch_sub(1, Ordering::SeqCst);
        let set = book.close().ok_or(Unnamed::Busy)?;
        let gave = wanted.pages.iter().filter_map(|page| {
            let pair = set.pairs.iter().find(|pair| pair.page == *page)?;
            Some(CaptureTry { page: page.clone(), status: None, missed: pair.before.missed.clone() })
        });
        let gave = gave.collect();
        self.capture_publish(&book.run, set);
        Ok(gave)
    }

    /// Gives `run`'s card what it took, `set`, in the window and on the disk: only while the run is
    /// the card's latest and stands (`capture_goes_on`), and of it only the pages the project still
    /// lists. Its switch turned off meanwhile, a card whose later pictures were never taken loses the
    /// earlier ones too. Not with the core or the board locked.
    fn capture_publish(&self, run: &Run, mut set: CaptureSet) {
        let wanted = self.capture_wanted(&run.path);
        set.pairs.retain(|pair| wanted.as_ref().is_some_and(|wanted| pair.named || wanted.pages.contains(&pair.page)));
        let over = set.pairs.is_empty();
        let goes_on = !over && self.capture_goes_on(run);
        {
            let _files = self.captures.files.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
            // Beside what the card has by now.
            if run.adds {
                if let Some(mut own) = self.captures.held().sets.get(&run.card).filter(|own| own.path == run.path).cloned() {
                    own.pairs.append(&mut set.pairs);
                    set = own;
                }
            }
            let settled = goes_on && self.captures.current(run) && self.captures.settle(run, &set);
            let gone = {
                let mut held = self.captures.held();
                let current = held.runs.get(&run.card) == Some(&run.id);
                if current {
                    held.runs.remove(&run.card);
                    held.taking.remove(&run.card);
                }
                if current && settled {
                    held.sets.insert(run.card.clone(), set);
                }
                let lost = (run.which == Which::Before && !run.adds) || (over && held.sets.get(&run.card).is_some_and(|set| set.after_at.is_none()));
                current && !settled && lost && held.sets.remove(&run.card).is_some()
            };
            if gone {
                let _ = fs::remove_dir_all(self.captures.folder(&run.card));
            }
            let _ = fs::remove_dir_all(&run.folder);
        }
        self.captures_told();
    }

    /// Lets go of card `id`'s pictures, and of the ones being taken of it. False: it had none. The
    /// windows are told by who calls (`captures_told`).
    fn captures_drop(&self, id: &str) -> bool {
        let had = |held: &Held| held.sets.contains_key(id) || held.runs.contains_key(id);
        if !had(&self.captures.held()) {
            return false;
        }
        let _files = self.captures.files.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        {
            let mut held = self.captures.held();
            held.waiting.remove(id);
            held.taking.remove(id);
            held.runs.remove(id);
            held.sets.remove(id);
        }
        if is_card(id) {
            let _ = fs::remove_dir_all(self.captures.folder(id));
        }
        true
    }

    /// The pictures of cards that are done, deleted, in another project or too old go: with the board as it is on the
    /// disk, and nothing read for it while there are none.
    pub(super) fn captures_sweep(&self, cards: &[Card], now: u64) {
        let over: Vec<String> = {
            let held = self.captures.held();
            let stays = |set: &CaptureSet| now.saturating_sub(set.before_at) < KEPT_MS && cards.iter().any(|card| card.id == set.card && card.path == set.path && card.column != Column::Done);
            held.sets.values().filter(|set| !stays(set)).map(|set| set.card.clone()).collect()
        };
        if over.is_empty() {
            return;
        }
        for id in &over {
            self.captures_drop(id);
        }
        self.captures_told();
    }

    /// Card `id` reached review: its pages are taken again once its turn is over.
    pub(super) fn captures_after(&self, id: &str) {
        let due = {
            let mut held = self.captures.held();
            held.sets.contains_key(id) && held.waiting.insert(id.to_string())
        };
        if due {
            self.captures_told();
        }
    }

    /// The user asks for card `id`'s later pictures once more.
    pub fn capture_again(&self, id: &str) {
        self.captures_after(id);
    }

    /// Whether the cards due now are given on a thread of their own, or are being given there:
    /// one of a project that takes pictures would hold the core's second back.
    pub(super) fn captures_hold_due(self: &Arc<Self>) -> bool {
        if self.captures.due_busy.load(Ordering::SeqCst) {
            return true;
        }
        let now = now_ms();
        let mut board = self.board();
        // One that waits its turn in a held line is given nothing now.
        if !board.gives_now(now) {
            return false;
        }
        let due: Vec<String> = board.cards.iter().filter(|card| card.schedule.is_some_and(|schedule| schedule.at <= now)).map(|card| card.path.clone()).collect();
        drop(board);
        if !due.iter().any(|path| self.capture_wanted(path).is_some_and(|wanted| !wanted.pages.is_empty())) || self.captures.due_busy.swap(true, Ordering::SeqCst) {
            return false;
        }
        let core = Arc::clone(self);
        thread::spawn(move || {
            let _down = Down(&core.captures.due_busy);
            core.board_give_due();
        });
        true
    }

    /// Every second: the later pictures of a card in review whose turn is over are taken, one card
    /// at a time, on a thread of their own.
    pub(super) fn captures_tick(self: &Arc<Self>) {
        self.captures_look_after();
        let waiting: Vec<String> = {
            let held = self.captures.held();
            // One whose earlier pictures are still being put away comes after them.
            held.waiting.iter().filter(|id| !held.taking.contains_key(*id)).cloned().collect()
        };
        if waiting.is_empty() {
            return;
        }
        if self.captures.busy.load(Ordering::SeqCst) {
            return;
        }
        // Each one's path once it is ready; the ones that left review are let go.
        let (ready, left) = {
            let board = self.board();
            let mut ready = None;
            let mut left = Vec::new();
            for id in waiting {
                match board.cards.iter().find(|card| card.id == id) {
                    Some(card) if card.column == Column::Review => {
                        if ready.is_none() && (card.rested || card.session.is_none()) {
                            ready = Some(card.clone());
                        }
                    }
                    _ => left.push(id),
                }
            }
            (ready, left)
        };
        if !left.is_empty() {
            let mut held = self.captures.held();
            left.iter().for_each(|id| {
                held.waiting.remove(id);
            });
        }
        let Some(card) = ready.filter(|_| !self.captures.busy.swap(true, Ordering::SeqCst)) else {
            return;
        };
        let core = Arc::clone(self);
        thread::spawn(move || {
            let _down = Down(&core.captures.busy);
            core.capture_after_now(&card);
        });
    }

    /// Takes `card`'s pages as they are now, and tells what changed.
    fn capture_after_now(self: &Arc<Self>, card: &Card) {
        let begun = {
            let mut held = self.captures.held();
            held.waiting.remove(&card.id);
            let set = held.sets.get(&card.id).filter(|set| set.path == card.path).cloned();
            set.map(|set| (self.captures.begin(&mut held, card, Which::After), set))
        };
        let Some((run, set)) = begun else {
            return;
        };
        self.captures_told();

        // A page is opened once for all its widths, which stand side by side.
        let mut pages: Vec<(String, Vec<u32>)> = Vec::new();
        for pair in &set.pairs {
            match pages.last_mut().filter(|(page, _)| *page == pair.page) {
                Some((_, widths)) => widths.push(pair.width),
                None => pages.push((pair.page.clone(), vec![pair.width])),
            }
        }
        let book = Book::new(self, run, set);
        book.folder();
        for (page, widths) in pages {
            while self.captures.hurry.load(Ordering::SeqCst) > 0 {
                thread::sleep(Duration::from_millis(200));
            }
            // The page it was given with, while the project still lists it, as its settings are now.
            let Some(wanted) = self.capture_wanted(&book.run.path).filter(|_| book.wants(&page)) else {
                continue;
            };
            let one = ProjectCapture { pages: vec![page.clone()], widths, ..wanted };
            match self.capture_job(&book.run.path, &one, Instant::now() + PAGE_WITHIN).and_then(|job| Ok((self.captures.lens.get().ok_or(Why::Failed)?, job))) {
                Ok((lens, job)) => lens.take(&job, &book),
                Err(why) => book.write(|pair| {
                    if pair.page == page {
                        (pair.after, pair.changed) = (Some(Side { size: None, missed: Some(why.clone()) }), None);
                    }
                }),
            }
        }
        let Some(mut set) = book.close() else {
            return;
        };
        set.after_at = Some(now_ms());
        set.others = self.board().cards.iter().any(|other| {
            other.id != card.id && other.path == card.path && other.given_at.is_some() && (other.column == Column::Claude || (other.column != Column::Queued && other.moved_at >= set.before_at))
        });
        self.capture_publish(&book.run, set);
    }

    /// What is to be opened for the project at `path`, or why nothing can be. The project's server
    /// has to run, here or in a VS Code window; its address is the one the browser button opens.
    fn capture_job(&self, path: &str, wanted: &ProjectCapture, until: Instant) -> Result<Job, Why> {
        let address = self.capture_address(path)?;
        let sign_in = Some(self.captures.sign_in_of(path)).filter(|sign_in| capture::signs_in() && sign_in.stands());
        Ok(Job { address, pages: wanted.pages.clone(), widths: wanted.widths.clone(), wait: Duration::from_secs(u64::from(wanted.wait)), sign_in, until })
    }

    fn capture_address(&self, path: &str) -> Result<Url, Why> {
        let projects = self.snapshot().projects;
        let project = projects.iter().find(|project| project.path == path).filter(|project| project.status == "running").ok_or(Why::Stopped)?;
        let url = self.resolve_url(path, project.url.clone()).and_then(|url| crate::links::normalize(&url)).ok_or(Why::NoAddress)?;
        let mut url = Url::parse(&url).map_err(|_| Why::NoAddress)?;
        if matches!(url.host_str(), Some("0.0.0.0" | "[::]")) {
            url.set_host(Some("localhost")).map_err(|_| Why::NoAddress)?;
        }
        // Another computer's port is nothing of a project's here.
        if let Some(port) = url.port_or_known_default().filter(|_| capture::this_computers(&url)) {
            let named = url.host_str().is_some_and(|host| host != "localhost" && host.trim_matches(['[', ']']).parse::<std::net::IpAddr>().is_err());
            let told: Vec<(&str, u16)> = projects.iter().filter(|other| other.path != path && other.status == "running").filter_map(|other| Some((other.path.as_str(), other.port?))).collect();
            if let Some(theirs) = others_server(path, port, named, &self.port_holders(port, &projects), &told) {
                let name = projects.iter().find(|other| other.path == theirs).map(|other| other.name.clone());
                return Err(Why::OtherServer { project: name.unwrap_or_default() });
            }
        }
        Ok(url)
    }

    /// The project of each process that listens on `port` here: the one whose server Pitwall started
    /// it for, else the innermost one that holds the folder it works in. None: neither.
    fn port_holders(&self, port: u16, projects: &[ProjectView]) -> Vec<Option<String>> {
        let pids = crate::ports::listeners(port).unwrap_or_default();
        if pids.is_empty() {
            return Vec::new();
        }
        let servers: HashMap<u32, String> = self.lock().runs.iter().map(|(path, run)| (run.pid, path.clone())).collect();
        let table = if servers.is_empty() { HashMap::new() } else { process::process_table().unwrap_or_default() };
        let real = |path: &str| fs::canonicalize(path).ok();
        let folders: Vec<(PathBuf, &String)> = projects.iter().filter_map(|project| Some((real(&project.path)?, &project.path))).collect();
        let holder = |pid: u32| {
            let line = std::iter::successors(Some(pid), |pid| table.get(pid).map(|info| info.parent).filter(|parent| *parent > 1)).take(32);
            line.filter_map(|pid| servers.get(&pid).cloned()).next().or_else(|| {
                let folder = fs::canonicalize(process::folder_of(pid)?).ok()?;
                folders.iter().filter(|(own, _)| folder.starts_with(own)).max_by_key(|(own, _)| own.components().count()).map(|(_, path)| (*path).clone())
            })
        };
        pids.into_iter().map(holder).collect()
    }

    /// Opens each of `wanted`'s pages once, at its first width, keeping nothing. Blocking.
    pub fn capture_try(&self, path: &str, wanted: ProjectCapture) -> Vec<CaptureTry> {
        let mut wanted = wanted.checked();
        wanted.widths.truncate(1);
        let row = |page: String, taken: Result<u16, Why>| CaptureTry { page, status: taken.as_ref().ok().copied(), missed: taken.err() };
        let taken = self.capture_job(path, &wanted, Instant::now() + PAGE_WITHIN * wanted.pages.len().max(1) as u32).and_then(|job| {
            let tried = Tried::default();
            self.captures.lens.get().ok_or(Why::Failed)?.take(&job, &tried);
            Ok(tried.0.into_inner().unwrap_or_else(|poisoned| poisoned.into_inner()))
        });
        match taken {
            Ok(shots) => shots.into_iter().map(|Shot { page, taken, .. }| row(page, taken.map(|picture| picture.status))).collect(),
            Err(why) => wanted.pages.into_iter().map(|page| row(page, Err(why.clone()))).collect(),
        }
    }

    pub fn capture_means(&self, path: &str) -> CaptureMeans {
        let (supported, signs_in) = (capture::supported(), capture::signs_in());
        CaptureMeans { supported, signs_in, signed_in: signs_in && self.captures.sign_in_of(path).stands() }
    }

    /// Opens the window the user signs in at, on `page` of the project at `path`, and waits until
    /// they close it. Blocking.
    pub fn capture_sign_in(&self, path: &str, page: &str) -> Result<(), Why> {
        let address = self.capture_address(path)?;
        let lens = self.captures.lens.get().filter(|_| capture::signs_in()).ok_or(Why::Failed)?;
        let address = address.join(page).ok().filter(|to| capture::same_origin(to, &address)).unwrap_or(address);
        let store = self.captures.sign_in_of(path);
        // The one before it goes first.
        if store.marker().exists() && !self.capture_forget_store(&store) {
            return Err(Why::Failed);
        }
        let had = store.folder.is_dir();
        if !private_dir(&self.captures.logins) || !private_dir(&store.folder) {
            return Err(Why::Failed);
        }
        let title = t!("beforeAfter.signInTitle", project = folder_name(path));
        let done = lens.sign_in(&address, store.clone(), &title);
        if !had {
            match &done {
                Ok(()) => {}
                // It was open at an address that may no longer be shown.
                Err(Why::NotLocal { .. } | Why::Certificate { .. }) => {
                    self.capture_forget_store(&store);
                }
                Err(_) => {
                    let _ = fs::remove_dir(&store.folder);
                }
            }
        }
        done
    }

    /// Deletes the sign-in of the project at `path`. Blocking. False: it isn't sure to be gone; it is
    /// used no more, and tried again at the next start.
    pub fn capture_forget(&self, path: &str) -> bool {
        let store = self.captures.sign_in_of(path);
        !(store.folder.exists() || store.marker().exists()) || self.capture_forget_store(&store)
    }

    /// The project at `path` was taken out of Pitwall: the sign-in of its captures goes with it, off
    /// this thread, though a server or a VS Code window of its may still show it.
    pub fn capture_let_go(self: &Arc<Self>, path: &str) {
        let (core, path) = (Arc::clone(self), path.to_string());
        thread::spawn(move || core.capture_forget(&path));
    }

    fn capture_forget_store(&self, store: &SignIn) -> bool {
        // First, so that one cut off half way is known.
        let marked = private_dir(&self.captures.logins) && write_bytes(&store.marker(), b"").is_ok();
        let gone = self.captures.lens.get().is_some_and(|lens| lens.forget(store));
        if gone && marked {
            let _ = fs::remove_file(store.marker());
        }
        gone
    }

    /// One picture, as a `data:` address the page draws; none of a card's whose time is over.
    pub fn capture_picture(&self, card: &str, at: usize, which: Which) -> Option<String> {
        let n = self.captures.held().sets.get(card).filter(|set| now_ms().saturating_sub(set.before_at) < KEPT_MS).and_then(|set| set.pairs.get(at)).map(|pair| pair.n)?;
        let png = self.captures.picture(card, n, which)?;
        Some(format!("data:image/png;base64,{}", BASE64.encode(png)))
    }

    /// Opens `card`'s page `at` in the browser.
    pub fn capture_open(self: &Arc<Self>, card: &str, at: usize) -> Result<(), Why> {
        let page = self.captures.held().sets.get(card).and_then(|set| set.pairs.get(at)).map(|pair| pair.page.clone()).ok_or(Why::Failed)?;
        let path = self.board().cards.iter().find(|held| held.id == card).map(|card| card.path.clone()).ok_or(Why::Failed)?;
        let address = self.capture_address(&path)?;
        let url = address.join(&page).ok().filter(|to| capture::same_origin(to, &address)).ok_or(Why::Failed)?;
        self.open_url(url.as_str()).map_err(|_| Why::Failed)
    }

    /// Gives the session that worked on `card` the marked picture `image` (a `data:` address) and
    /// what the user wrote on it: a chat inside its message, a terminal's agent as a file. Never a
    /// shell, nor an agent that shows a dialog (`send_picture`). Blocking.
    pub fn capture_send(self: &Arc<Self>, card: &str, at: usize, image: &str, note: &str) -> Result<CaptureSent, String> {
        let pair = self.captures.held().sets.get(card).and_then(|set| set.pairs.get(at)).cloned().ok_or_else(|| t!("beforeAfter.sendGone"))?;
        let (agent, session) = {
            let board = self.board();
            let card = board.cards.iter().find(|held| held.id == card).ok_or_else(|| t!("beforeAfter.sendGone"))?;
            (card.agent(), card.session.clone())
        };
        let tab = {
            let inner = self.lock();
            session.as_deref().and_then(|session| canvas::tab_of(&inner, agent, session))
        };
        // To that very session: one the card doesn't name can't be told from another in its tab.
        let (Some(tab), Some(session)) = (tab, session) else {
            return Ok(CaptureSent { skipped: Some(SendSkip::Gone), typed: false });
        };
        let about = t!("beforeAfter.sendAbout", page = pair.page, width = pair.width);
        let text = if note.trim().is_empty() { about } else { format!("{}\n\n{about}", note.trim()) };
        let until = Instant::now() + WAKE_WITHIN;
        let mut woken = false;
        loop {
            let SendResult { skipped, pasted: typed, .. } = self.send_picture(tab, (agent, &session), &text, image, || self.reads_now())?;
            let sent = Ok(CaptureSent { skipped, typed });
            match skipped {
                Some(SendSkip::Resting) if self.wake_rest(tab) => woken = true,
                // Its agent is only coming up.
                Some(SendSkip::Starting | SendSkip::Unknown | SendSkip::Unhooked | SendSkip::Ended) if woken && !typed => {}
                _ => return sent,
            }
            if Instant::now() >= until {
                return sent;
            }
            thread::sleep(Duration::from_millis(500));
        }
    }
}

/// The project, not the one at `path`, whose server answers on `port` here. `holders`: whose the
/// processes that listen there are, as far as it can be told (`port_holders`); `told`: the ports the
/// other running projects say they have, which counts when no holder is known: a server may print
/// another's address before its own, so a port two projects say they have is nobody's for sure.
/// `named`: the address is a name's, for which a web server in front of the projects (Herd's,
/// Valet's, nginx) answers on 80 and 443.
fn others_server(path: &str, port: u16, named: bool, holders: &[Option<String>], told: &[(&str, u16)]) -> Option<String> {
    if let Some(theirs) = holders.iter().flatten().find(|held| !same_path(held, path)) {
        return Some(theirs.clone());
    }
    if holders.iter().any(Option::is_some) || (named && matches!(port, 80 | 443)) {
        return None;
    }
    told.iter().find(|(_, theirs)| *theirs == port).map(|(theirs, _)| theirs.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capture::Picture;

    /// Takes nothing: a picture in the shade it is set to, and notes what it was asked for.
    #[derive(Default)]
    struct Fake {
        jobs: Mutex<Vec<Job>>,
        shade: std::sync::atomic::AtomicU8,
        /// Held by a test, a page waits at it once it was asked for.
        gate: Mutex<()>,
        /// The system won't let go of a sign-in.
        stuck: AtomicBool,
    }

    impl Lens for Fake {
        fn take(&self, job: &Job, sink: &dyn Sink) {
            self.jobs.lock().unwrap().push(job.clone());
            let shade = self.shade.load(Ordering::SeqCst);
            for page in job.pages.iter().filter(|page| sink.wants(page)) {
                drop(self.gate.lock().unwrap());
                for width in &job.widths {
                    let mut png = Vec::new();
                    let mut pack = png::Encoder::new(&mut png, 40, 40);
                    pack.set_color(png::ColorType::Rgba);
                    let rows: Vec<u8> = (0..1600u32).flat_map(|at| if at % 40 < 20 { [255, 255, 255, 255] } else { [shade, 0, 0, 255] }).collect();
                    pack.write_header().unwrap().write_image_data(&rows).unwrap();
                    sink.took(Shot { page: page.clone(), width: *width, taken: Ok(Picture { png, status: 200 }) });
                }
            }
        }

        fn sign_in(&self, _: &Url, _: SignIn, _: &str) -> Result<(), Why> {
            Ok(())
        }

        fn forget(&self, store: &SignIn) -> bool {
            !self.stuck.load(Ordering::SeqCst) && fs::remove_dir_all(&store.folder).is_ok()
        }
    }

    fn wait_for(mut done: impl FnMut() -> bool) -> bool {
        let deadline = Instant::now() + Duration::from_secs(20);
        while Instant::now() < deadline {
            if done() {
                return true;
            }
            thread::sleep(Duration::from_millis(20));
        }
        false
    }

    /// A project listed in `core`, its server running in a VS Code window, its captures on.
    fn project(core: &Arc<Core>, tmp: &Path, name: &str, port: u16) -> String {
        let folder = tmp.join(name);
        fs::create_dir_all(&folder).unwrap();
        let path = folder.to_string_lossy().into_owned();
        core.add_project(&path).unwrap();
        let record = serde_json::json!({ "windowId": name, "title": name, "updatedAt": now_ms(), "roots": [path],
            "projects": [{ "folderPath": path, "name": name, "running": true, "port": port, "url": format!("http://localhost:{port}/") }] });
        fs::write(tmp.join("registry").join("windows").join(format!("{name}.json")), record.to_string()).unwrap();
        core.heartbeat();
        let capture = ProjectCapture { on: true, pages: vec!["/".into()], widths: vec![1280], wait: 1 };
        core.set_project_settings(&path, crate::settings::ProjectSettings { capture: Some(capture), ..Default::default() });
        path
    }

    fn core_in(tmp: &Path) -> (Arc<Core>, Arc<Fake>) {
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
        let lens = Arc::new(Fake::default());
        core.captures_lens(lens.clone());
        (core, lens)
    }

    /// A card's pictures are its own: taken before and after its work and told apart, they go with
    /// that card when it is deleted or done, and another card's stay. Deleted with the wrong card
    /// they can't be taken again, the page being another by then.
    #[test]
    fn pictures_go_with_their_own_card_alone() {
        if !capture::supported() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let (core, lens) = core_in(tmp.path());
        let path = project(&core, tmp.path(), "paddock", 5991);
        let cards: Vec<Card> = ["one", "two", "three"].map(|title| core.board_add(&path, title, "", &[]).unwrap()).into();
        let kept = |at: usize| tmp.path().join("config").join(DIR).join(&cards[at].id).join("0-before.png").exists();
        for card in &cards {
            assert!(core.captures_before(card));
        }
        assert_eq!([kept(0), kept(1), kept(2)], [true; 3]);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let folder = tmp.path().join("config").join(DIR).join(&cards[0].id);
            let mode = |file: &Path| fs::metadata(file).unwrap().permissions().mode() & 0o777;
            assert_eq!([mode(&folder), mode(&folder.join("0-before.png")), mode(&folder.join(INDEX))], [0o700, 0o600, 0o600]);
        }

        // The page changed, and the first card's work is over.
        lens.shade.store(200, Ordering::SeqCst);
        core.board_move(&cards[0].id, "review", 0).unwrap();
        core.captures_tick();
        let set = || core.captures().into_iter().find(|view| view.set.card == cards[0].id).unwrap().set;
        assert!(wait_for(|| set().after_at.is_some()), "the later pictures were never taken");
        assert_eq!(set().pairs[0].changed.as_ref().map(Vec::len), Some(1), "{:?}", set().pairs);

        core.board_delete(&cards[1].id);
        assert_eq!([kept(0), kept(1), kept(2)], [true, false, true]);
        core.board_move(&cards[0].id, "done", 0).unwrap();
        assert_eq!([kept(0), kept(1), kept(2)], [false, false, true]);
        assert_eq!(core.captures().len(), 1);

        // Done while its later pictures are taken: what comes then is nobody's, and none of it stays.
        let asked = lens.jobs.lock().unwrap().len();
        let gate = lens.gate.lock().unwrap();
        core.board_move(&cards[2].id, "review", 0).unwrap();
        core.captures_tick();
        assert!(wait_for(|| lens.jobs.lock().unwrap().len() > asked), "the later pictures were never asked for");
        core.board_move(&cards[2].id, "done", 0).unwrap();
        drop(gate);
        let left = || fs::read_dir(tmp.path().join("config").join(DIR)).unwrap().count();
        assert!(wait_for(|| !core.captures.busy.load(Ordering::SeqCst) && left() == 0), "{} left", left());
        assert_eq!(core.captures().len(), 0);

        // Nor is a page taken once the project's switch is off.
        let card = core.board_add(&path, "four", "", &[]).unwrap();
        assert!(core.captures_before(&card));
        core.set_project_settings(&path, crate::settings::ProjectSettings::default());
        let asked = lens.jobs.lock().unwrap().len();
        core.board_move(&card.id, "review", 0).unwrap();
        core.captures_tick();
        assert!(wait_for(|| core.captures().is_empty() && left() == 0), "they stayed");
        assert_eq!(lens.jobs.lock().unwrap().len(), asked);
        core.dispose();
    }

    /// The pages a card's agent names join that card's set alone, and never over a picture it has:
    /// an earlier picture written over shows the work as it was before it, unseen. Off, none is taken.
    #[test]
    fn named_pages_join_their_own_card_and_replace_nothing() {
        if !capture::supported() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let (core, lens) = core_in(tmp.path());
        let path = project(&core, tmp.path(), "paddock", 5996);
        let [one, two] = ["one", "two"].map(|title| core.board_add(&path, title, "", &[]).unwrap());
        assert!(core.captures_before(&one) && core.captures_before(&two));
        let file = |card: &Card, n: usize| tmp.path().join("config").join(DIR).join(&card.id).join(format!("{n}-before.png"));
        let first = fs::read(file(&one, 0)).unwrap();

        // The page looks otherwise by now: `/`, taken as the card was given, stays as it was.
        lens.shade.store(200, Ordering::SeqCst);
        let gave = core.captures_named(&one, vec!["/".into(), "/laps".into()]).unwrap();
        assert_eq!(gave.iter().map(|page| (page.page.as_str(), page.missed.is_none())).collect::<Vec<_>>(), [("/laps", true)]);
        assert_eq!(fs::read(file(&one, 0)).unwrap(), first);
        assert!(file(&one, 1).exists() && !file(&two, 1).exists());
        let pages = |card: &Card| core.captures().into_iter().find(|view| view.set.card == card.id).unwrap().set.pairs.into_iter().map(|pair| (pair.page, pair.named)).collect::<Vec<_>>();
        assert_eq!(pages(&one), [("/".to_string(), false), ("/laps".to_string(), true)]);
        assert_eq!(pages(&two), [("/".to_string(), false)]);

        // Named again, once its work changed it: the earlier picture stays.
        let kept = fs::read(file(&one, 1)).unwrap();
        lens.shade.store(90, Ordering::SeqCst);
        assert_eq!(core.captures_named(&one, vec!["/laps".into()]).unwrap().len(), 0);
        assert_eq!(fs::read(file(&one, 1)).unwrap(), kept);

        // Both are taken again once it is done, the project listing only one.
        core.board_move(&one.id, "review", 0).unwrap();
        core.captures_tick();
        let after = || core.captures().into_iter().find(|view| view.set.card == one.id).unwrap().set.pairs.iter().filter(|pair| pair.after.as_ref().is_some_and(|side| side.size.is_some())).count();
        assert!(wait_for(|| after() == 2), "{} taken", after());

        // A project that lists none still takes the ones its agents name; one that is off, none.
        let settings = |on: bool| crate::settings::ProjectSettings { capture: Some(ProjectCapture { on, pages: Vec::new(), widths: vec![1280], wait: 1 }), ..Default::default() };
        core.set_project_settings(&path, settings(true));
        let three = core.board_add(&path, "three", "", &[]).unwrap();
        assert!(!core.captures_before(&three));
        assert_eq!(core.captures_named(&three, vec!["/laps".into()]).unwrap().len(), 1);
        assert_eq!(pages(&three), [("/laps".to_string(), true)]);
        core.set_project_settings(&path, settings(false));
        let asked = lens.jobs.lock().unwrap().len();
        assert_eq!(core.captures_named(&three, vec!["/".into()]).err(), Some(Unnamed::Off));
        assert_eq!(lens.jobs.lock().unwrap().len(), asked);
        core.dispose();
    }

    /// One project's sign-in is given to that project's captures alone, and goes when it leaves
    /// Pitwall. Mixed up, a page would be taken with another project's session, unseen.
    #[test]
    fn a_sign_in_is_its_own_projects_alone() {
        if !capture::supported() || !capture::signs_in() {
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let (core, lens) = core_in(tmp.path());
        let (pits, paddock) = (project(&core, tmp.path(), "pits", 5992), project(&core, tmp.path(), "paddock", 5993));
        core.capture_sign_in(&pits, "/panel").unwrap();
        assert_eq!([&pits, &paddock].map(|path| core.capture_means(path).signed_in), [true, false]);

        let page = ProjectCapture { on: true, pages: vec!["/panel".into()], widths: vec![1280], wait: 1 };
        for path in [&pits, &paddock] {
            assert_eq!(core.capture_try(path, page.clone())[0].missed, None);
        }
        let given: Vec<(Option<u16>, Option<String>)> = lens.jobs.lock().unwrap().iter().map(|job| (job.address.port(), job.sign_in.as_ref().map(|store| store.id.clone()))).collect();
        assert_eq!(given, [(Some(5992), Some(core.captures.sign_in_of(&pits).id)), (Some(5993), None)]);

        // It is taken out of Pitwall, its VS Code window still open, and the system won't let go of
        // its sign-in: that is used no more, and gone after the next start.
        let store = core.captures.sign_in_of(&pits);
        lens.stuck.store(true, Ordering::SeqCst);
        core.remove_project(&pits);
        assert!(wait_for(|| store.marker().exists()), "nothing says it is to go");
        assert_eq!((core.capture_means(&pits).signed_in, core.capture_forget(&pits), store.folder.is_dir()), (false, false, true));
        lens.stuck.store(false, Ordering::SeqCst);
        core.captures_tick();
        assert!(wait_for(|| !store.folder.exists() && !store.marker().exists()), "its sign-in stayed");
        core.dispose();
    }

    /// Another project's server on the port this one's address names is told, never taken as this
    /// one's page, whatever port this one says it has: it would be given this one's sign-in.
    #[test]
    fn another_projects_server_is_not_this_ones() {
        let told = [("/pits", 5173)];
        let [ours, theirs] = ["/paddock", "/pits"].map(|path| Some(path.to_string()));
        for (port, named, holders, found) in [
            (5173, false, vec![theirs.clone()], true),
            (5173, true, vec![theirs.clone()], true),
            (443, true, vec![theirs.clone()], true),
            (3000, false, vec![ours.clone(), theirs.clone()], true),
            // Nobody known listens: the port another says it has is not taken.
            (5173, false, vec![None], true),
            (5173, true, vec![], true),
            // This one's own, whatever another says; a web server in front; a port nobody else has.
            (5173, false, vec![ours.clone()], false),
            (443, true, vec![None], false),
            (3000, false, vec![], false),
        ] {
            assert_eq!(others_server("/paddock", port, named, &holders, &told).is_some(), found, "{port} {named} {holders:?}");
        }
    }
}
