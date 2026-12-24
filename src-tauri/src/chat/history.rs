//! A session's earlier turns (O1), for a chat that opens a session with a log: `--resume`
//! replays nothing, so the core reads the log when the tab opens and hands the window its latest
//! turns as frames of the shapes the process itself writes (`user`, `assistant`). Only those lines
//! are read: never the `api-request*` lines (they can be large), the meta lines, a subagent's
//! (`isSidechain`) or a compaction's summary; images and documents go without their data, and an
//! assistant line without its thinking. The turns before those are given a page at a time as the
//! window asks for them (`Older::page`), read again from the log where the first read found them:
//! the tab keeps only where each such line is, never what it holds. What is read is held in the
//! tab's memory only, as the stream is. A message's pictures are read from the log as the window
//! draws it (`pictures`), and kept nowhere here.

use std::collections::{HashMap, VecDeque};
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use super::wire::{drop_media, images_in, trim_tool_result, OutImage};

/// The most frames a page holds, its latest.
pub const FRAMES_MAX: usize = 2_000;
/// The most a page's frames weigh, as the window is given them (a log line weighs far more: a
/// Read's whole file, a picture's data, which the frame goes without).
pub const BYTES_MAX: usize = 8 * 1024 * 1024;
/// The most of the user's turns a page holds: as many as the window draws at a time (`PAGE` in
/// `src/window/chat/ChatView.vue`).
pub const PAGE_TURNS: usize = 40;
/// A log line longer than this isn't read.
const LINE_MAX: usize = 8 * 1024 * 1024;

/// A session's earlier turns as a chat opens on it: the latest page, and where the rest is.
#[derive(Default)]
pub struct Past {
    pub frames: Vec<Value>,
    /// What comes before `frames`; none when they begin the session.
    pub older: Option<Older>,
}

/// Where a frame's line is in the log, and what it is.
#[derive(Debug, Clone, Copy)]
struct Spot {
    at: u64,
    len: u32,
    /// What the frame weighs as the window is given it.
    weight: u32,
    /// A message the user wrote: a turn of the conversation begins with it (`prompt_of`).
    prompt: bool,
    /// Tools' results, which go with the calls before them.
    result: bool,
}

/// The frames of a log before those a chat was given first, by where their lines are: what the
/// window is given a page at a time, from the latest back (`page`).
#[derive(Debug)]
pub struct Older {
    file: PathBuf,
    /// How long the log was when it was read: one shorter now was written again, and the places
    /// no longer hold those lines.
    size: u64,
    spots: Vec<Spot>,
}

/// A page of the earlier turns: its frames, oldest first, and what is still before them.
#[derive(Debug)]
pub struct Page {
    pub frames: Vec<Value>,
    /// What to ask for next (`Older::page`); 0 once the page begins the log.
    pub before: usize,
    /// The user's turns still before the page.
    pub turns: usize,
}

impl Older {
    /// Where the first page of what is before the frames given begins: the frames' count.
    pub fn cursor(&self) -> usize {
        self.spots.len()
    }

    /// The user's turns before the frames given.
    pub fn turns(&self) -> usize {
        turns_in(&self.spots)
    }

    /// The page of frames that ends before frame `before` (a cursor this gave), read again from the
    /// log; none when `before` is no such place or the log no longer holds the lines where they
    /// were.
    pub fn page(&self, before: usize) -> Option<Page> {
        let spots = self.spots.get(..before).filter(|spots| !spots.is_empty())?;
        let start = page_start(spots);
        let mut file = File::open(&self.file).ok()?;
        if file.metadata().ok()?.len() < self.size {
            return None;
        }
        let mut frames = Vec::with_capacity(spots.len() - start);
        let mut line = Vec::new();
        for spot in &spots[start..] {
            line.resize(spot.len as usize, 0);
            file.seek(SeekFrom::Start(spot.at)).ok()?;
            file.read_exact(&mut line).ok()?;
            frames.push(frame_of(&line)?);
        }
        Some(Page { frames, before: start, turns: turns_in(&spots[..start]) })
    }
}

fn turns_in(spots: &[Spot]) -> usize {
    spots.iter().filter(|spot| spot.prompt).count()
}

/// Where the page that ends with the last of `spots` begins: `PAGE_TURNS` of the user's turns, at
/// one's first frame, unless `FRAMES_MAX` or `BYTES_MAX` cuts it sooner (one frame at least), and
/// then never between a call and its result: the results go with the page before.
fn page_start(spots: &[Spot]) -> usize {
    let (mut start, mut weight, mut turns) = (spots.len(), 0usize, 0usize);
    while let Some(spot) = start.checked_sub(1).map(|at| spots[at]) {
        let taken = spots.len() - start;
        if taken >= FRAMES_MAX || (taken > 0 && weight + spot.weight as usize > BYTES_MAX) {
            break;
        }
        start -= 1;
        weight += spot.weight as usize;
        if spot.prompt {
            turns += 1;
            if turns >= PAGE_TURNS {
                break;
            }
        }
    }
    while start + 1 < spots.len() && spots[start].result {
        start += 1;
    }
    start
}

/// The latest page of the log at `file` and where the rest is; nothing when it can't be read. With
/// `at` (the entry a fork is cut after), up to and with that entry: the page before it, however far
/// back in the log it is; nothing when the log holds no such entry, rather than turns the fork
/// doesn't have.
pub fn read(file: &Path, at: Option<&str>) -> Past {
    let Ok(opened) = File::open(file) else {
        return Past::default();
    };
    let mut reader = BufReader::new(opened);
    let mut spots: Vec<Spot> = Vec::new();
    // The latest frames, as many as a page can hold at most: the first page is of them.
    let mut latest: VecDeque<(Value, usize)> = VecDeque::new();
    let mut weight = 0usize;
    let mut line: Vec<u8> = Vec::new();
    let mut read = 0u64;
    let mut found = at.is_none();
    loop {
        line.clear();
        let begun = read;
        match read_line(&mut reader, &mut line, &mut read) {
            Ok(false) => break,
            Ok(true) => {}
            Err(()) => continue,
        }
        let Some(frame) = frame_of(&line) else {
            continue;
        };
        let cut = at.is_some_and(|at| frame.get("uuid").and_then(Value::as_str) == Some(at));
        let size = weight_of(&frame);
        spots.push(Spot { at: begun, len: u32::try_from(line.len()).unwrap_or(u32::MAX), weight: u32::try_from(size).unwrap_or(u32::MAX), prompt: prompt_of(&frame), result: result_of(&frame) });
        weight += size;
        latest.push_back((frame, size));
        while latest.len() > FRAMES_MAX || (weight > BYTES_MAX && latest.len() > 1) {
            if let Some((_, size)) = latest.pop_front() {
                weight -= size;
            }
        }
        if cut {
            found = true;
            break;
        }
    }
    if !found {
        return Past::default();
    }
    let start = page_start(&spots);
    let skip = latest.len().saturating_sub(spots.len() - start);
    let frames = latest.into_iter().skip(skip).map(|(frame, _)| frame).collect();
    spots.truncate(start);
    let older = (!spots.is_empty()).then(|| Older { file: file.to_path_buf(), size: read, spots });
    Past { frames, older }
}

/// The pictures of the messages `uuids` as the log at `file` holds them: a message's own line, or
/// the one of a message the CLI took into a turn under way (`attachment`, by its `source_uuid`).
/// Only the lines that name one of them are parsed, and `most` bytes of base64 are given back at
/// most, the messages named first coming first.
pub fn pictures(file: &Path, uuids: &[String], most: usize) -> HashMap<String, Vec<OutImage>> {
    let mut found: HashMap<String, Vec<OutImage>> = HashMap::new();
    let Ok(opened) = File::open(file) else {
        return found;
    };
    let mut reader = BufReader::new(opened);
    let (mut line, mut read) = (Vec::new(), 0u64);
    while found.len() < uuids.len() {
        line.clear();
        match read_line(&mut reader, &mut line, &mut read) {
            Ok(false) => break,
            Ok(true) => {}
            Err(()) => continue,
        }
        if line.starts_with(b"{\"type\":\"api-request") {
            continue;
        }
        let Ok(text) = std::str::from_utf8(&line) else {
            continue;
        };
        if !text.contains("\"image\"") || !uuids.iter().any(|uuid| text.contains(uuid.as_str())) {
            continue;
        }
        let Ok(value) = serde_json::from_str::<Value>(text) else {
            continue;
        };
        let (uuid, content) = match value.get("type").and_then(Value::as_str) {
            Some("user") => (value.get("uuid"), value.pointer("/message/content")),
            Some("attachment") => (value.pointer("/attachment/source_uuid"), value.pointer("/attachment/prompt")),
            _ => continue,
        };
        let Some(uuid) = uuid.and_then(Value::as_str).filter(|uuid| uuids.iter().any(|asked| asked == uuid)) else {
            continue;
        };
        let images = content.map(images_in).unwrap_or_default();
        if !images.is_empty() {
            found.insert(uuid.to_string(), images);
        }
    }
    let mut left = most;
    for uuid in uuids {
        let weight = found.get(uuid).map_or(0, |images| images.iter().map(|image| image.data.len()).sum());
        if weight > left {
            found.remove(uuid);
        } else {
            left -= weight;
        }
    }
    found
}

/// What a frame weighs as the window is given it: its JSON's length.
fn weight_of(frame: &Value) -> usize {
    struct Count(usize);
    impl Write for Count {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0 += bytes.len();
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut count = Count(0);
    let _ = serde_json::to_writer(&mut count, frame);
    count.0
}

/// A user frame of tools' results.
fn result_of(frame: &Value) -> bool {
    frame.get("type").and_then(Value::as_str) == Some("user")
        && frame.pointer("/message/content").and_then(Value::as_array).is_some_and(|blocks| blocks.iter().any(|block| block.get("type").and_then(Value::as_str) == Some("tool_result")))
}

/// A message the user wrote, as the window draws one (`user` and `cliLine` in
/// `src/lib/chat/store.ts`): words or an attachment of theirs, a slash command or a `!` line they
/// typed; never a tool's result, the mark of an interrupted request or what the CLI wrote itself
/// (a command's output, a reminder, a task's notification).
fn prompt_of(frame: &Value) -> bool {
    if frame.get("type").and_then(Value::as_str) != Some("user") {
        return false;
    }
    let (text, attached) = match frame.pointer("/message/content") {
        Some(Value::String(text)) => (text.clone(), 0),
        Some(Value::Array(blocks)) => {
            let kind = |block: &Value| block.get("type").and_then(Value::as_str).unwrap_or_default().to_string();
            if blocks.iter().any(|block| kind(block) == "tool_result") {
                return false;
            }
            let text: Vec<&str> = blocks.iter().filter(|block| kind(block) == "text").filter_map(|block| block.get("text").and_then(Value::as_str)).collect();
            (text.join("\n"), blocks.iter().filter(|block| matches!(kind(block).as_str(), "image" | "document")).count())
        }
        _ => return false,
    };
    let text = text.trim();
    if text.is_empty() {
        return attached > 0;
    }
    if text.starts_with("[Request interrupted by user") {
        return false;
    }
    if text.contains("<command-name>") || text.contains("<bash-input>") {
        return true;
    }
    if ["<local-command-stdout>", "<local-command-stderr>", "<bash-stdout>", "<bash-stderr>"].iter().any(|tag| text.contains(tag)) {
        return false;
    }
    !cli_only(text)
}

/// Text made only of tagged blocks (`<a-b>…</a-b>`, one or more): the CLI's, never typed
/// (`cliOnly` in `src/lib/chat/store.ts`).
fn cli_only(text: &str) -> bool {
    let mut rest = text;
    while !rest.is_empty() {
        let Some(open) = rest.strip_prefix('<') else {
            return false;
        };
        let name_len = open.find(|ch: char| !(ch.is_ascii_lowercase() || ch == '-')).unwrap_or(open.len());
        let name = &open[..name_len];
        if name.is_empty() || !name.starts_with(|ch: char| ch.is_ascii_lowercase()) {
            return false;
        }
        let Some(head_end) = open[name_len..].find('>') else {
            return false;
        };
        let after = &open[name_len + head_end + 1..];
        let close = format!("</{name}>");
        let Some(closed) = after.find(&close) else {
            return false;
        };
        rest = after[closed + close.len()..].trim_start();
    }
    true
}

/// One line into `line`, without its break: `Ok(false)` at the end, `Err` for one longer than
/// `LINE_MAX` (skipped to its end, nothing of it held).
fn read_line(reader: &mut impl BufRead, line: &mut Vec<u8>, read: &mut u64) -> Result<bool, ()> {
    let mut long = false;
    let mut any = false;
    loop {
        let (done, used) = match reader.fill_buf() {
            Ok([]) => return if any { if long { Err(()) } else { Ok(true) } } else { Ok(false) },
            Ok(chunk) => {
                any = true;
                let (part, done) = match chunk.iter().position(|byte| *byte == b'\n') {
                    Some(at) => (&chunk[..at], true),
                    None => (chunk, false),
                };
                if !long {
                    if line.len() + part.len() > LINE_MAX {
                        long = true;
                        line.clear();
                    } else {
                        line.extend_from_slice(part);
                    }
                }
                (done, part.len() + usize::from(done))
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return Ok(false),
        };
        reader.consume(used);
        *read += used as u64;
        if done {
            return if long { Err(()) } else { Ok(true) };
        }
    }
}

/// A log line as the frame the process would have written for it; none for every other line.
fn frame_of(line: &[u8]) -> Option<Value> {
    // The large lines of other kinds begin with their type; they are never parsed.
    if line.starts_with(b"{\"type\":\"") && !line.starts_with(b"{\"type\":\"user\"") && !line.starts_with(b"{\"type\":\"assistant\"") {
        return None;
    }
    if !contains(line, b"\"type\":\"user\"") && !contains(line, b"\"type\":\"assistant\"") {
        return None;
    }
    let value: Value = serde_json::from_slice(line).ok()?;
    let fields = value.as_object()?;
    let kind = fields.get("type").and_then(Value::as_str)?;
    if !matches!(kind, "user" | "assistant") {
        return None;
    }
    let flag = |key: &str| fields.get(key).and_then(Value::as_bool) == Some(true);
    if flag("isMeta") || flag("isSidechain") || flag("isCompactSummary") || flag("isVisibleInTranscriptOnly") {
        return None;
    }
    let mut message = fields.get("message")?.clone();
    if let Some(content) = message.get_mut("content") {
        drop_media(content);
        // Thinking stays in the log: never its text, nor its signature.
        if let Some(blocks) = content.as_array_mut().filter(|_| kind == "assistant") {
            blocks.retain(|block| !matches!(block.get("type").and_then(Value::as_str), Some("thinking" | "redacted_thinking")));
        }
    }
    let mut frame = Map::new();
    frame.insert("type".into(), Value::String(kind.into()));
    frame.insert("message".into(), message);
    for (from, to) in [("uuid", "uuid"), ("parentUuid", "parent_uuid"), ("timestamp", "timestamp"), ("sessionId", "session_id"), ("toolUseResult", "tool_use_result")] {
        if let Some(value) = fields.get(from).filter(|value| !value.is_null()) {
            frame.insert(to.into(), value.clone());
        }
    }
    frame.insert("parent_tool_use_id".into(), Value::Null);
    if kind == "user" {
        if let Some(origin) = fields.get("origin") {
            frame.insert("origin".into(), origin.clone());
        }
    }
    let mut frame = Value::Object(frame);
    trim_tool_result(&mut frame);
    Some(frame)
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|window| window == needle)
}
