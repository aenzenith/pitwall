//! The canvases on a paired phone (`crate::core::canvas`): what each asks, its page's bytes and the
//! user's answer. The phone names a canvas by its id and never hears its file's path; what it reads
//! is that file, looked at again as the window's frame looks at it (`crate::canvas::allowed`), and
//! what a page may use beside it (`crate::canvas::beside`), under a word of this connection's own
//! that goes with it. The page never reaches the phone's own web view: it runs in one with no way
//! to the app, under the same policy (the phone app's `plugins/pitcanvas`). Nothing read is kept
//! past the connection, written down or logged.
//!
//! An answer goes the way the window's goes (`canvas_send_seen`), to the asking the phone showed
//! and once: one it was given meanwhile, or a canvas put up again, is `stale`.

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use pitwall_link::view::CanvasRow;
use serde_json::{json, Value};

use super::conn::Conn;
use super::project_key;
use crate::canvas::{self as page, Refusal, ASSET_MAX, PAGE_MAX};
use crate::core::canvas::{Decision, Untaken};
use crate::core::{Core, Snapshot, Stand};

type Answer = Result<Value, (&'static str, String)>;

/// A piece of a file, before it is written as text: several fit in what may wait for a phone.
const PIECE: usize = 512 << 10;
/// Pages a phone has open at once: the one shown, and a few let go of late.
const OPEN_MAX: usize = 4;
/// The past canvases a phone is shown, the newest ones: every view of the Mac carries them.
const PAST_MAX: usize = 40;

/// The pages a connection has open, oldest first.
#[derive(Default)]
pub(super) struct Pages {
    open: Vec<Open>,
}

struct Open {
    word: String,
    file: PathBuf,
    /// The page itself, from its first piece until its last went: a file written meanwhile never
    /// comes half old and half new.
    held: Option<Arc<Vec<u8>>>,
}

fn fail(code: &'static str) -> (&'static str, String) {
    (code, String::new())
}

fn word_of(stand: Stand) -> String {
    serde_json::to_value(stand).ok().and_then(|word| word.as_str().map(str::to_string)).unwrap_or_default()
}

fn over(stand: Stand) -> bool {
    matches!(stand, Stand::Sent | Stand::Closed | Stand::Past)
}

/// The canvases of the listed projects for a phone, newest first.
pub(super) fn rows(snapshot: &Snapshot) -> Vec<CanvasRow> {
    let mut shown: Vec<_> = snapshot.canvases.iter().filter(|canvas| snapshot.projects.iter().any(|project| project.path == canvas.project)).collect();
    shown.sort_by_key(|canvas| std::cmp::Reverse(canvas.at));
    let mut past = 0;
    shown.retain(|canvas| {
        past += usize::from(over(canvas.stand));
        !over(canvas.stand) || past <= PAST_MAX
    });
    let row = |canvas: &crate::core::CanvasView| CanvasRow {
        id: canvas.id.clone(),
        title: canvas.title.clone(),
        project: project_key(&canvas.project),
        project_name: canvas.project_name.clone(),
        agent: canvas.agent.id().to_string(),
        stand: word_of(canvas.stand),
        answered: canvas.answered,
        questions: canvas.questions as u32,
        at: canvas.at,
    };
    shown.into_iter().map(row).collect()
}

/// The canvas a request names, while a phone is shown it.
fn asked(core: &Arc<Core>, args: &Value) -> Result<CanvasRow, (&'static str, String)> {
    let id = args.get("id").and_then(Value::as_str).ok_or_else(|| fail("bad"))?;
    rows(&core.snapshot()).into_iter().find(|row| row.id == id).ok_or_else(|| fail("gone"))
}

/// `canvas.get {id}`: its row, its questions and a word its page is read by, else why there is none.
pub(super) fn get(core: &Arc<Core>, conn: &Conn, args: &Value) -> Answer {
    let row = asked(core, args)?;
    let shows = core.canvas_shows(&row.id).ok_or_else(|| fail("gone"))?;
    let opened = page::allowed(&shows.file).and_then(|file| page::random_id().map(|word| (word, file)).ok_or(Refusal::Gone));
    let mut reply = json!({ "canvas": row, "questions": shows.questions });
    match opened {
        Ok((word, file)) => {
            reply["page"] = json!(word);
            conn.pages(|pages| {
                pages.open.push(Open { word, file, held: None });
                let gone = pages.open.len().saturating_sub(OPEN_MAX);
                pages.open.drain(..gone);
            });
        }
        Err(refusal) => reply["refusal"] = json!(refusal),
    }
    Ok(reply)
}

fn piece(bytes: &[u8], size: u64, kind: &str, stamp: u64) -> Value {
    json!({ "data": pitwall_link::b64(bytes), "size": size, "kind": kind, "stamp": stamp })
}

fn ms(at: Option<SystemTime>) -> u64 {
    at.and_then(|at| at.duration_since(UNIX_EPOCH).ok()).map_or(0, |at| at.as_millis() as u64)
}

/// `canvas.read {page, path, from}`: a piece of the page (`path` empty) or of a file beside it, from
/// byte `from` on. `size` and `stamp` say which file the piece is of: the phone gives up on one that
/// changed between two pieces.
pub(super) fn read(conn: &Conn, args: &Value) -> Answer {
    let word = args.get("page").and_then(Value::as_str).ok_or_else(|| fail("bad"))?;
    let path = args.get("path").and_then(Value::as_str).ok_or_else(|| fail("bad"))?;
    let from = args.get("from").and_then(Value::as_u64).ok_or_else(|| fail("bad"))?;
    let find = |pages: &mut Pages| pages.open.iter().find(|open| open.word == word).map(|open| (open.file.clone(), open.held.clone()));
    let (file, held) = conn.pages(find).ok_or_else(|| fail("gone"))?;
    if !path.is_empty() {
        let (beside, kind) = page::beside(&file, path).ok_or_else(|| fail("gone"))?;
        let (bytes, size, at) = crate::files::read_piece(&beside, ASSET_MAX, from, PIECE as u64).ok_or_else(|| fail("gone"))?;
        return Ok(piece(&bytes, size, kind, ms(at)));
    }
    let held = match held.filter(|_| from > 0) {
        Some(held) => held,
        // Its later pieces come of the one read, never of a file read anew.
        None if from > 0 => return Err(fail("gone")),
        None => {
            // Looked at again: it may have been swapped for something else since it was opened.
            let real = page::allowed(&file).ok().filter(|real| *real == file).ok_or_else(|| fail("gone"))?;
            Arc::new(page::without_hints(crate::files::read_regular(&real, PAGE_MAX).ok_or_else(|| fail("gone"))?))
        }
    };
    let from = usize::try_from(from).ok().filter(|from| *from <= held.len()).ok_or_else(|| fail("bad"))?;
    let to = held.len().min(from + PIECE);
    let reply = piece(&held[from..to], held.len() as u64, "text/html; charset=utf-8", 0);
    let left = (to < held.len()).then_some(held);
    conn.pages(|pages| {
        // One page is held at a time.
        for open in &mut pages.open {
            open.held = if open.word == word { left.clone() } else { None };
        }
    });
    Ok(reply)
}

pub(super) fn close(conn: &Conn, args: &Value) -> Answer {
    let word = args.get("page").and_then(Value::as_str).ok_or_else(|| fail("bad"))?;
    conn.pages(|pages| pages.open.retain(|open| open.word != word));
    Ok(json!({}))
}

/// `canvas.send {id, at, decision}`: the answer to the asking of `at`; where it stands after.
pub(super) fn send(core: &Arc<Core>, args: &Value) -> Answer {
    let row = asked(core, args)?;
    let at = args.get("at").and_then(Value::as_u64).ok_or_else(|| fail("bad"))?;
    let decision: Decision = args.get("decision").cloned().and_then(|given| serde_json::from_value(given).ok()).ok_or_else(|| fail("bad"))?;
    let stand = core.canvas_send_seen(&row.id, at, &decision).map_err(|why| {
        fail(match why {
            Untaken::Nothing => "bad",
            Untaken::Long => "limit",
            Untaken::Gone => "gone",
            Untaken::Stale => "stale",
        })
    })?;
    core.door.shared.dirty.store(true, Ordering::Relaxed);
    Ok(json!({ "stand": word_of(stand) }))
}

/// `canvas.takeBack {id}`: an answer that didn't go yet; `stale` when it went meanwhile.
pub(super) fn take_back(core: &Arc<Core>, args: &Value) -> Answer {
    let row = asked(core, args)?;
    if !core.canvas_let_go(&row.id) {
        return Err(fail("stale"));
    }
    core.door.shared.dirty.store(true, Ordering::Relaxed);
    Ok(json!({}))
}

/// `canvas.resume {id}`: its session that ended is started again and given the answer once it is up.
pub(super) fn resume(core: &Arc<Core>, args: &Value) -> Answer {
    let row = asked(core, args)?;
    if row.stand != word_of(Stand::Ended) {
        return Err(fail("stale"));
    }
    core.canvas_resume(&row.id).map_err(|text| ("refused", text))?;
    core.door.shared.dirty.store(true, Ordering::Relaxed);
    Ok(json!({}))
}

impl Core {
    /// The project of canvas `id`, for the banner of what a phone did to it.
    pub(super) fn phone_canvas_project(&self, id: &str) -> Option<String> {
        self.snapshot().canvases.into_iter().find(|canvas| canvas.id == id).map(|canvas| canvas.project)
    }
}
