//! The terminal's model: alacritty_terminal's grid fed every byte the child writes, beside it
//! xterm's own state (`xstate`) and the sequence tracker, the scrollback as logical lines, and
//! the answers to the queries xterm.js answers (CONTRACT.md §10).

pub mod render;
pub mod tracker;
pub mod xstate;

use std::collections::VecDeque;
use std::fmt::Write as _;

use alacritty_terminal::event::{Event, EventListener};
use alacritty_terminal::grid::{Dimensions, Grid};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell, Flags};
use alacritty_terminal::term::{Config, Term, TermMode};
use alacritty_terminal::vte::ansi::{Processor, StdSyncHandler, Timeout};
use base64::Engine as _;

use crate::proto::Screen;
use render::{Look, Pen};
use tracker::{Ev, Tracker};
use xstate::XState;

/// Rows the model keeps above its screen before they move into the ring.
const DRAIN_AT: usize = 64;
/// Rows the model may hold above its screen between two drains: one read can scroll this far.
const MODEL_HISTORY: usize = 4096;
/// The most fed to the model at once, so that one read can't scroll past `MODEL_HISTORY`.
const FEED_STEP: usize = 2048;
/// The scrollback kept, in bytes of its lines.
pub const RING_BYTES: usize = 1 << 20;
/// A logical line longer than this is cut there: what went on without a newline counts as lines.
const OPEN_CAP: usize = 256 << 10;

#[derive(Clone, Copy)]
struct Quiet;

impl EventListener for Quiet {
    // Alacritty's own answers and events are dropped: xterm's answers are the holder's.
    fn send_event(&self, _: Event) {}
}

struct Size {
    cols: usize,
    rows: usize,
}

impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.rows
    }
    fn screen_lines(&self) -> usize {
        self.rows
    }
    fn columns(&self) -> usize {
        self.cols
    }
}

/// What a line of the scrollback weighs against `RING_BYTES`: its text and the room it takes
/// itself, so that empty lines count too.
fn weight(line: &str) -> usize {
    line.len() + std::mem::size_of::<String>()
}

/// The scrollback: logical lines with their colours, oldest first, bounded in bytes.
#[derive(Default)]
pub struct Ring {
    lines: VecDeque<String>,
    bytes: usize,
    /// The index of `lines[0]` since the terminal started.
    first: u64,
    /// The start of a logical line whose rest is still above or on the screen.
    open: String,
}

impl Ring {
    fn push(&mut self, text: String, goes_on: bool) {
        self.open.push_str(&text);
        if goes_on && self.open.len() < OPEN_CAP {
            return;
        }
        let line = std::mem::take(&mut self.open);
        self.bytes += weight(&line);
        self.lines.push_back(line);
        while self.bytes > RING_BYTES {
            let Some(old) = self.lines.pop_front() else {
                break;
            };
            self.bytes -= weight(&old);
            self.first += 1;
        }
    }

    fn clear(&mut self) {
        self.first += self.lines.len() as u64;
        self.lines.clear();
        self.bytes = 0;
        self.open.clear();
    }

    pub fn len(&self) -> usize {
        self.lines.len() + !self.open.is_empty() as usize
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Lines older than `before` (all when `None`), newest last, at most `max` of them and about
    /// `max_bytes`; with the index of the first one returned.
    pub fn page(&self, before: Option<u64>, max: usize, max_bytes: usize) -> (u64, Vec<String>) {
        let mut all: Vec<&String> = self.lines.iter().collect();
        if !self.open.is_empty() {
            all.push(&self.open);
        }
        let end_index = self.first + all.len() as u64;
        let end = before.map_or(end_index, |b| b.clamp(self.first, end_index));
        let end_at = (end - self.first) as usize;
        let mut start_at = end_at;
        let mut bytes = 0;
        while start_at > 0 && end_at - start_at < max {
            let next = all[start_at - 1].len();
            if bytes + next > max_bytes && start_at < end_at {
                break;
            }
            bytes += next;
            start_at -= 1;
        }
        (self.first + start_at as u64, all[start_at..end_at].iter().map(|s| (*s).clone()).collect())
    }
}

pub struct Model {
    term: Term<Quiet>,
    parser: Processor<StdSyncHandler>,
    tracker: Tracker,
    x: XState,
    /// The primary screen while the alternate one shows (alacritty keeps its own out of reach).
    primary: Option<Grid<Cell>>,
    ring: Ring,
    seq: u64,
    /// A snapshot went out without the bytes of a sequence too long to hand on.
    resync: bool,
    /// alacritty's character sets were last set otherwise than the stream set them
    /// (`sync_charsets`).
    skewed: bool,
}

/// What the child's output asked for besides the screen: answers to write back to it, and
/// whether a resync is due.
#[derive(Default)]
pub struct Fed {
    pub replies: Vec<u8>,
    pub resync: bool,
}

impl Model {
    pub fn new(cols: u16, rows: u16) -> Model {
        let (cols, rows) = (cols.max(1), rows.max(1));
        let size = Size { cols: cols as usize, rows: rows as usize };
        let config = Config { scrolling_history: MODEL_HISTORY, ..Config::default() };
        Model {
            term: Term::new(config, &size, Quiet),
            parser: Processor::new(),
            tracker: Tracker::default(),
            x: XState::new(cols, rows),
            primary: None,
            ring: Ring::default(),
            seq: 0,
            resync: false,
            skewed: false,
        }
    }

    pub fn seq(&self) -> u64 {
        self.seq
    }

    pub fn size(&self) -> (u16, u16) {
        (self.x.cols, self.x.rows)
    }

    pub fn xstate(&self) -> &XState {
        &self.x
    }

    fn advance(&mut self, bytes: &[u8]) {
        for step in bytes.chunks(FEED_STEP) {
            self.parser.advance(&mut self.term, step);
            // The model draws no frames: a synchronized update is let through at once, so that
            // it never waits for an end that may not come.
            if self.parser.sync_timeout().pending_timeout() {
                self.parser.stop_sync(&mut self.term);
            }
            self.drain(DRAIN_AT);
        }
    }

    /// Gives back what the grid keeps for scrolling, once the output is quiet: the rows above the
    /// screen go into the ring, and the rows alacritty keeps ready for the next scroll (a
    /// thousand, whatever the history) are dropped. Not while the alternate screen is up: the
    /// primary's copy holds its own.
    pub fn trim(&mut self) {
        if self.x.alt || self.primary.is_some() {
            return;
        }
        self.drain(1);
        self.term.grid_mut().truncate();
    }

    /// Moves the rows above the primary screen into the ring once there are `at` of them.
    fn drain(&mut self, at: usize) {
        if self.x.alt || self.primary.is_some() {
            return;
        }
        let grid = self.term.grid();
        let held = grid.history_size();
        if held == 0 || held < at {
            return;
        }
        let mut lines = Vec::with_capacity(held);
        let room = grid.columns() + 32;
        for i in (1..=held).rev() {
            let line = Line(-(i as i32));
            let mut text = String::with_capacity(room);
            let mut pen = Pen::default();
            let goes_on = render::wrapped(grid, line);
            render::row(&mut text, &mut pen, grid, line, goes_on);
            pen.plain(&mut text);
            lines.push((text, goes_on));
        }
        self.term.grid_mut().clear_history();
        for (text, goes_on) in lines {
            self.ring.push(text, goes_on);
        }
    }

    /// The cursor as xterm.js holds it: its column one past the last while a wrap is pending.
    fn xterm_cursor(&self) -> (usize, usize) {
        let cursor = &self.term.grid().cursor;
        let x = cursor.point.column.0 + cursor.input_needs_wrap as usize;
        (cursor.point.line.0.max(0) as usize, x)
    }

    /// Feeds the child's output: the model, xterm's state and the answers, in the stream's order.
    pub fn feed(&mut self, bytes: &[u8]) -> Fed {
        let mut events = Vec::new();
        self.tracker.scan(bytes, |at, ev| events.push((at, ev)));
        let mut fed = Fed::default();
        let mut done = 0;
        for (at, ev) in events {
            // Entering the alternate screen: the primary is copied before the model swaps it out.
            if let Ev::Csi { prefix: b'?', inter: 0, fin: b'h', ref params, count, .. } = ev {
                let params = &params[..count];
                if !self.x.alt && params.iter().any(|p| matches!(p, 47 | 1047 | 1049)) {
                    self.advance(&bytes[done..at]);
                    done = at;
                    self.drain(1);
                    // The copy takes the rows kept ready for scrolling too, unless they go first.
                    self.term.grid_mut().truncate();
                    let mut primary = self.term.grid().clone();
                    // 1049 saves the cursor first (xterm.js `saveCursor`); 47 and 1047 keep the
                    // one saved before.
                    if params.contains(&1049) {
                        primary.saved_cursor = primary.cursor.clone();
                    }
                    self.primary = Some(primary);
                }
            }
            self.advance(&bytes[done..=at]);
            done = at + 1;
            self.apply(ev, &mut fed);
        }
        self.advance(&bytes[done..]);
        self.tracker.sgr = self.x.protected;
        self.seq += bytes.len() as u64;
        if self.resync && self.tracker.in_ground() {
            self.resync = false;
            fed.resync = true;
        }
        fed
    }

    fn apply(&mut self, ev: Ev, fed: &mut Fed) {
        // What moves the character sets: always followed for a restored cursor and the resets
        // alacritty doesn't share, else only while alacritty's are skewed or would be.
        let charsets = match &ev {
            Ev::Esc { inter: 0, fin: b'8' } => Some(true),
            Ev::Csi { prefix: 0, inter: 0, fin: b'u', .. } | Ev::Csi { prefix: 0, inter: b'!', fin: b'p', .. } => Some(true),
            Ev::Csi { prefix: b'?', inter: 0, fin: b'h' | b'l', params, count, .. } => {
                params[..*count].iter().any(|p| matches!(p, 2 | 1048 | 1049)).then_some(true)
            }
            Ev::Shift(_) | Ev::Esc { inter: 0, fin: b'n' | b'o' } => Some(false),
            Ev::Esc { inter, .. } if *inter != 0 => Some(false),
            _ => None,
        };
        self.apply_ev(ev, fed);
        if let Some(always) = charsets {
            let x = &self.x;
            if always || self.skewed || x.charset != x.charsets[x.gl as usize] || x.gl >= 2 {
                self.sync_charsets();
            }
        }
    }

    /// Gives alacritty xterm.js's character sets. alacritty has no set in use apart from its
    /// G0–G3: xterm.js's (another than G`gl`'s after a restored cursor, and G2 or G3 by LS2 and
    /// LS3, which alacritty doesn't take) stands in G0 or G1, the one alacritty is shifted to.
    fn sync_charsets(&mut self) {
        let x = &self.x;
        let slot = if x.gl == 1 { 1 } else { 0 };
        let mut seq = String::from(if slot == 1 { "\x0e" } else { "\x0f" });
        for (g, inter) in ['(', ')', '*', '+'].into_iter().enumerate() {
            let fin = if g == slot { x.charset } else { x.charsets[g] };
            let _ = write!(seq, "\x1b{inter}{}", fin as char);
        }
        self.skewed = x.charset != x.charsets[x.gl as usize] || x.gl >= 2;
        self.synthetic(seq.as_bytes());
    }

    fn apply_ev(&mut self, ev: Ev, fed: &mut Fed) {
        match ev {
            Ev::Shift(0x0e) => self.x.shift(1),
            Ev::Shift(_) => self.x.shift(0),
            Ev::Esc { inter: 0, fin } => match fin {
                b'c' => {
                    self.x.full_reset();
                    self.primary = None;
                    self.ring.clear();
                    self.skewed = false;
                }
                b'7' => self.x.save_cursor(),
                b'8' => self.x.restore_cursor(),
                b'H' => {
                    let (_, x) = self.xterm_cursor();
                    self.x.tab_set(x.min(self.x.cols as usize - 1) as u16);
                }
                b'=' => self.x.app_keypad = true,
                b'>' => self.x.app_keypad = false,
                b'n' => self.x.shift(2),
                b'o' => self.x.shift(3),
                _ => {}
            },
            Ev::Esc { inter, fin } => self.x.designate(inter, fin),
            Ev::Csi { prefix, inter, fin, params, count, subs } => {
                let first = params.first().copied().unwrap_or(0);
                match (prefix, inter, fin) {
                    (0, 0, b'n') => match first {
                        5 => fed.replies.extend_from_slice(b"\x1b[0n"),
                        6 => {
                            let (y, x) = self.xterm_cursor();
                            let _ = write_bytes(&mut fed.replies, format_args!("\x1b[{};{}R", y + 1, x + 1));
                        }
                        _ => {}
                    },
                    (b'?', 0, b'n') if first == 6 => {
                        let (y, x) = self.xterm_cursor();
                        let _ = write_bytes(&mut fed.replies, format_args!("\x1b[?{};{}R", y + 1, x + 1));
                    }
                    (0, 0, b'c') if first == 0 => fed.replies.extend_from_slice(b"\x1b[?1;2c"),
                    (b'>', 0, b'c') if first == 0 => fed.replies.extend_from_slice(b"\x1b[>0;276;0c"),
                    (b'?', 0, b'h' | b'l') => {
                        let on = fin == b'h';
                        for &mode in &params[..count] {
                            self.private_mode(mode, on);
                        }
                    }
                    (0, 0, b'h' | b'l') => {
                        for &mode in &params[..count] {
                            self.x.set_ansi(mode, fin == b'h');
                        }
                    }
                    (0, 0, b'r') => {
                        self.x.set_region(&params, count);
                    }
                    (0, 0, b'g') => {
                        let (_, x) = self.xterm_cursor();
                        self.x.tab_clear(first, x.min(self.x.cols as usize - 1) as u16);
                    }
                    (0, 0, b'J') if first == 3 => self.ring.clear(),
                    (0, 0, b's') => self.x.save_cursor(),
                    (0, 0, b'u') => self.x.restore_cursor(),
                    (0, 0, b'm') if sgr_resets(&params[..count], subs) => self.x.protected = false,
                    (0, b' ', b'q') => self.x.cursor_style(if count == 0 { 1 } else { first }),
                    (0, b'"', b'q') => self.x.select_protected(first),
                    (0, b'!', b'p') => self.x.soft_reset(),
                    (b'?', b'$', b'p') => fed.replies.extend_from_slice(self.x.request_mode(first, false).as_bytes()),
                    (0, b'$', b'p') => fed.replies.extend_from_slice(self.x.request_mode(first, true).as_bytes()),
                    _ => {}
                }
            }
            Ev::Dcs { inter: b'$', fin: b'q', data } => {
                fed.replies.extend_from_slice(self.x.request_status(&data).as_bytes());
            }
            Ev::Dcs { .. } => {}
        }
    }

    /// Bytes the model is given that the child didn't write: what alacritty doesn't do of a
    /// mode xterm.js has, done by a sequence it does.
    fn synthetic(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.term, bytes);
        if self.parser.sync_timeout().pending_timeout() {
            self.parser.stop_sync(&mut self.term);
        }
    }

    fn model_alt(&self) -> bool {
        self.term.mode().contains(TermMode::ALT_SCREEN)
    }

    fn private_mode(&mut self, mode: u16, on: bool) {
        let was_alt = self.x.alt;
        match (mode, on) {
            // alacritty swaps screens for 1049 alone: 47 and 1047 are swapped as 1049 is.
            (47 | 1047, true) if !self.model_alt() => self.synthetic(b"\x1b[?1049h"),
            (47 | 1047, false) if self.model_alt() => {
                // xterm.js puts the normal buffer's cursor where the alternate one's is, and its
                // pen is the terminal's, not a buffer's.
                let cursor = self.term.grid().cursor.clone();
                self.synthetic(b"\x1b[?1049l");
                let grid = self.term.grid_mut();
                grid.cursor = cursor;
                if let Some(primary) = self.primary.as_ref() {
                    grid.saved_cursor = primary.saved_cursor.clone();
                }
            }
            (1048, true) => self.synthetic(b"\x1b7"),
            (1048, false) => self.synthetic(b"\x1b8"),
            _ => {}
        }
        if !on && matches!(mode, 47 | 1047 | 1049) {
            self.primary = None;
        }
        self.x.set_private(mode, on);
        if self.x.alt != was_alt {
            self.sync_buffer();
        }
    }

    /// alacritty keeps one set of tab stops and one scrolling region for both screens, where
    /// xterm.js keeps them per buffer: after a switch the model is given the active buffer's,
    /// its cursor left where it was.
    fn sync_buffer(&mut self) {
        let cursor = self.term.grid().cursor.clone();
        let buf = self.x.active_ref();
        let mut seq = String::from("\x1b[3g");
        for &tab in buf.tabs.iter().filter(|&&t| t < self.x.cols) {
            let _ = write!(seq, "\x1b[{}G\x1bH", tab + 1);
        }
        let _ = write!(seq, "\x1b[{};{}r", buf.top + 1, buf.bottom + 1);
        self.synthetic(seq.as_bytes());
        self.term.grid_mut().cursor = cursor;
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        let (cols, rows) = (cols.max(1), rows.max(1));
        if (cols, rows) == (self.x.cols, self.x.rows) {
            return;
        }
        self.drain(1);
        self.term.resize(Size { cols: cols as usize, rows: rows as usize });
        // As alacritty resizes its inactive grid: the primary, reflowed.
        if let Some(primary) = self.primary.as_mut() {
            primary.resize::<alacritty_terminal::vte::ansi::Color>(true, rows as usize, cols as usize);
        }
        self.x.resize(cols, rows);
    }

    /// The screen shown now (the alternate one while it shows) as plain text, a row each from the
    /// top, without trailing blanks: what the phone door reads a dialog from (`core/phone/screen.rs`).
    /// Never written anywhere by the holder itself.
    pub fn text_rows(&mut self) -> Vec<String> {
        self.drain(1);
        let grid = self.term.grid();
        let cols = grid.columns();
        (0..grid.screen_lines())
            .map(|y| {
                let cells = &grid[Line(y as i32)];
                let mut row = String::with_capacity(cols);
                for x in 0..cols {
                    let cell = &cells[Column(x)];
                    if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                        continue;
                    }
                    row.push(render::shown(cell));
                }
                row.truncate(row.trim_end().len());
                row
            })
            .collect()
    }

    /// The screen as escape sequences, at the current seq (CONTRACT.md §10).
    pub fn snapshot(&mut self) -> Screen {
        self.drain(1);
        let mut out = String::with_capacity(16 * 1024);
        let mut pen = Pen::default();
        let x = self.x.clone();
        let cols = x.cols;
        if let (true, Some(primary)) = (x.alt, self.primary.as_ref()) {
            render::screen(&mut out, &mut pen, primary);
            buffer_state(&mut out, &x.normal, cols, x.rows);
            let saved = &primary.saved_cursor;
            if matches!(x.alt_by, 47 | 1047) {
                // Leaving puts the cursor where the alternate one is: only DECSC's is kept.
                save_cursor(&mut out, &mut pen, saved, x.saved_charset[0], x.saved_protected[0]);
                let cursor = &primary.cursor;
                let _ = write!(out, "\x1b[{};{}H", cursor.point.line.0.max(0) + 1, cursor.point.column.0 + 1);
                pen.to(&mut out, &Look::of(&cursor.template), None);
                let _ = write!(out, "\x1b[?{}h", x.alt_by);
            } else {
                // The cursor 1049 saved, which leaving the alternate screen puts back.
                let _ = write!(out, "\x1b[{};{}H", saved.point.line.0.max(0) + 1, saved.point.column.0 + 1);
                pen.to(&mut out, &Look::of(&saved.template), None);
                saved_extras(&mut out, x.saved_charset[0], x.saved_protected[0], "\x1b[?1049h");
            }
            pen = Pen::default();
            out.push_str("\x1b[0m");
        }
        let grid = self.term.grid();
        render::screen(&mut out, &mut pen, grid);
        buffer_state(&mut out, x.active_ref(), cols, x.rows);
        let buffer = x.alt as usize;
        // A set in use that no G-set names (a restore put it back) is put back the same way below,
        // from this buffer's saved cursor: when another buffer's restore put it back, the saved
        // cursor here holds it in place of its own, which only a later restore here would show.
        let slot = if x.charset != x.charsets[x.gl as usize] { x.charset } else { x.saved_charset[buffer] };
        save_cursor(&mut out, &mut pen, &grid.saved_cursor, slot, x.saved_protected[buffer]);
        modes(&mut out, &x);
        // The cursor, with its pending wrap, and the pen: before the character sets, so that the
        // cell written again is drawn as it is.
        cursor_and_pen(&mut out, &mut pen, grid, &x);
        // Character sets, then the one in use.
        for (g, &fin) in x.charsets.iter().enumerate() {
            if fin != b'B' {
                let _ = write!(out, "\x1b{}{}", ['(', ')', '*', '+'][g], fin as char);
            }
        }
        match x.gl {
            1 => out.push('\x0e'),
            2 => out.push_str("\x1bn"),
            3 => out.push_str("\x1bo"),
            _ => {}
        }
        if x.charset != x.charsets[x.gl as usize] {
            // A restored cursor put back another set than G`gl`'s: restoring the saved one, which
            // holds it (`slot`), puts it back again, then the cursor and the pen are set anew.
            out.push_str("\x1b8\x1b[0m");
            pen = Pen::default();
            cursor_and_pen(&mut out, &mut pen, grid, &x);
        }
        // Last, what would bend the drawing above.
        if x.insert {
            out.push_str("\x1b[4h");
        }
        if !x.wrap {
            out.push_str("\x1b[?7l");
        }
        if x.sync {
            out.push_str("\x1b[?2026h");
        }
        let (pending, cut) = self.tracker.pending();
        if cut {
            self.resync = true;
        }
        Screen {
            seq: self.seq,
            cols,
            rows: x.rows,
            alt: x.alt,
            data: out,
            pending: base64::engine::general_purpose::STANDARD.encode(pending),
            history_end: Some(self.ring.first + self.ring.lines.len() as u64),
            history_open: (!self.ring.open.is_empty()).then(|| self.ring.open.clone()),
        }
    }

    /// The scrollback's lines older than `before`, newest last (CONTRACT.md §10).
    pub fn history(&mut self, before: Option<u64>, max: usize) -> (u64, Vec<String>) {
        self.drain(1);
        self.ring.page(before, max, 4 << 20)
    }
}

/// The cursor DECSC saved, where it isn't a fresh terminal's: its place and pen, the character
/// set in use and the pen's protection as they were.
fn save_cursor(out: &mut String, pen: &mut Pen, saved: &alacritty_terminal::grid::Cursor<Cell>, charset: u8, protected: bool) {
    let look = Look::of(&saved.template);
    if saved.point.line.0 != 0 || saved.point.column.0 != 0 || !look.is_default() || charset != b'B' || protected {
        let _ = write!(out, "\x1b[{};{}H", saved.point.line.0.max(0) + 1, saved.point.column.0 + 1);
        pen.to(out, &look, None);
        saved_extras(out, charset, protected, "\x1b7");
    }
}

/// `save` (a DECSC, or `?1049h`, which saves the cursor) with the character set in use and the
/// pen's protection as given, both put back as a fresh terminal's after. G0 stands for the set:
/// nothing has shifted away from it yet where a snapshot saves a cursor.
fn saved_extras(out: &mut String, charset: u8, protected: bool, save: &str) {
    if charset != b'B' {
        let _ = write!(out, "\x1b({}", charset as char);
    }
    if protected {
        out.push_str("\x1b[1\"q");
    }
    out.push_str(save);
    if charset != b'B' {
        out.push_str("\x1b(B");
    }
    if protected {
        out.push_str("\x1b[0\"q");
    }
}

/// The cursor, with its pending wrap (the last cell written again puts the terminal in it), then
/// the pen and its protection.
fn cursor_and_pen(out: &mut String, pen: &mut Pen, grid: &Grid<Cell>, x: &XState) {
    let cols = x.cols;
    let cursor = &grid.cursor;
    let line = cursor.point.line.0.max(0) as usize;
    let origin_top = if x.origin { x.active_ref().top as usize } else { 0 };
    let row = line.saturating_sub(origin_top) + 1;
    // xterm.js holds its cursor one past the last column after writing there, with or without
    // wraparound; `?7l` comes after this.
    if cursor.input_needs_wrap {
        let last = cols as usize - 1;
        let cells = &grid[Line(line as i32)];
        let at = if last > 0 && cells[Column(last)].flags.contains(Flags::WIDE_CHAR_SPACER) { last - 1 } else { last };
        let _ = write!(out, "\x1b[{row};{}H", at + 1);
        render::cell_again(out, pen, &cells[Column(at)]);
    } else {
        let _ = write!(out, "\x1b[{row};{}H", cursor.point.column.0 + 1);
    }
    pen.to(out, &Look::of(&cursor.template), cursor.template.hyperlink());
    if x.protected {
        out.push_str("\x1b[1\"q");
    }
}

/// Whether an SGR resets the pen (and so its protection), as xterm.js's `charAttributes` reads
/// it: a 0, or no parameter, among its own, not one of a colour's (`38;5;0`, `48;2;0;0;0`).
/// Whether an SGR resets the pen, as xterm.js reads it: a colour in the semicolon form takes the
/// parameters after it, one in the colon form (`subs`) only its own subparameters.
fn sgr_resets(params: &[u16], subs: u32) -> bool {
    if params.is_empty() {
        return true;
    }
    let mut i = 0;
    while i < params.len() {
        match params[i] {
            0 => return true,
            38 | 48 | 58 if subs & (1 << i) == 0 => {
                i += match params.get(i + 1) {
                    Some(5) => 2,
                    Some(2) => 4,
                    _ => 0,
                }
            }
            _ => {}
        }
        i += 1;
    }
    false
}

fn write_bytes(out: &mut Vec<u8>, args: std::fmt::Arguments<'_>) -> std::io::Result<()> {
    use std::io::Write as _;
    out.write_fmt(args)
}

/// A buffer's tab stops and scrolling region, where they aren't a fresh terminal's.
fn buffer_state(out: &mut String, buf: &xstate::Buf, cols: u16, rows: u16) {
    if !buf.tabs_default(cols) {
        out.push_str("\x1b[3g");
        for &tab in buf.tabs.iter().filter(|&&t| t < cols) {
            let _ = write!(out, "\x1b[{}G\x1bH", tab + 1);
        }
    }
    if buf.top != 0 || buf.bottom != rows.saturating_sub(1) {
        let _ = write!(out, "\x1b[{};{}r", buf.top + 1, buf.bottom + 1);
    }
}

/// The modes that aren't a fresh terminal's, but for those written last (insert, wrap, sync).
fn modes(out: &mut String, x: &XState) {
    use xstate::{Encoding, Mouse};
    let mut set = Vec::new();
    let mut reset = Vec::new();
    if x.app_cursor {
        set.push(1);
    }
    if x.origin {
        set.push(6);
    }
    if !x.blink_option {
        reset.push(12);
    }
    if x.cursor_hidden {
        reset.push(25);
    }
    if x.reverse_wrap {
        set.push(45);
    }
    match x.mouse {
        Mouse::None => {}
        Mouse::X10 => set.push(9),
        Mouse::Vt200 => set.push(1000),
        Mouse::Drag => set.push(1002),
        Mouse::Any => set.push(1003),
    }
    if x.send_focus {
        set.push(1004);
    }
    match x.encoding {
        Encoding::Default => {}
        Encoding::Sgr => set.push(1006),
        Encoding::SgrPixels => set.push(1016),
    }
    if x.bracketed {
        set.push(2004);
    }
    for mode in set {
        let _ = write!(out, "\x1b[?{mode}h");
    }
    for mode in reset {
        let _ = write!(out, "\x1b[?{mode}l");
    }
    if x.app_keypad {
        out.push_str("\x1b=");
    }
    if x.convert_eol {
        out.push_str("\x1b[20h");
    }
    if let Some((style, blink)) = x.cursor_style {
        let _ = write!(out, "\x1b[{} q", style - blink as u8);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What a fresh terminal shows of a model: cells as they look, the cursor, xterm's state.
    fn dump(model: &Model) -> String {
        let mut out = String::new();
        let grids: Vec<(&str, &Grid<Cell>)> = match (&model.primary, model.x.alt) {
            (Some(primary), true) => vec![("primary", primary), ("alt", model.term.grid())],
            _ => vec![("screen", model.term.grid())],
        };
        for (name, grid) in grids {
            let _ = writeln!(out, "== {name}");
            for y in 0..grid.screen_lines() {
                let line = Line(y as i32);
                let cells = &grid[line];
                let mut row = String::new();
                for x in 0..grid.columns() {
                    let cell = &cells[Column(x)];
                    let look = Look::of(cell);
                    let c = if cell.c == '\0' || cell.c == '\t' { ' ' } else { cell.c };
                    if c == ' ' && cell.extra.is_none() && look.is_default() {
                        row.push('.');
                        continue;
                    }
                    let spacer = cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER);
                    let _ = write!(row, "[{c}{}{:?}{:?}{:?}{:?}]", if spacer { "~" } else { "" }, look_key(&look).0, look_key(&look).1, look_key(&look).2, cell.hyperlink().map(|l| l.uri().to_string()));
                }
                let _ = writeln!(out, "{y:2} {}{row}", if render::wrapped(grid, line) { "+" } else { " " });
            }
            let c = &grid.cursor;
            let s = &grid.saved_cursor;
            let _ = writeln!(
                out,
                "cursor {:?} wrap={} look={:?} saved {:?} look={:?}",
                c.point,
                c.input_needs_wrap,
                look_key(&Look::of(&c.template)),
                s.point,
                look_key(&Look::of(&s.template)),
            );
        }
        let mut x = model.x.clone();
        if !x.alt {
            x.alt_buf = xstate::Buf::new(x.cols, x.rows);
        }
        if x.alt_by == 1049 {
            x.alt_by = 0;
        }
        let _ = writeln!(out, "{x:?}");
        out
    }

    fn look_key(look: &Look) -> (String, String, String) {
        let mut sgr = String::new();
        look.sgr(&mut sgr);
        (sgr, String::new(), String::new())
    }

    fn rebuilt(model: &mut Model) -> Model {
        let screen = model.snapshot();
        let mut again = Model::new(screen.cols, screen.rows);
        again.feed(screen.data.as_bytes());
        let pending = base64::engine::general_purpose::STANDARD.decode(&screen.pending).unwrap();
        again.feed(&pending);
        again
    }

    fn check(name: &str, cols: u16, rows: u16, input: &[u8]) {
        check_then(name, cols, rows, input, b"\x1b8q\x0eq\x0fq\x1b[?1049lq\r\nmore", false);
    }

    /// `bent`: the rebuilt saved cursor holds the set in use in place of its own (`slot` in
    /// `snapshot`), which the screen is compared with.
    fn check_then(name: &str, cols: u16, rows: u16, input: &[u8], then: &[u8], bent: bool) {
        let mut model = Model::new(cols, rows);
        model.feed(input);
        let mut again = rebuilt(&mut model);
        if bent {
            let buffer = model.x.alt as usize;
            model.x.saved_charset[buffer] = model.x.charset;
        }
        let (want, got) = (dump(&model), dump(&again));
        if want != got {
            let first = want.lines().zip(got.lines()).position(|(a, b)| a != b).unwrap_or(0);
            panic!(
                "{name}: the snapshot doesn't rebuild the screen (line {first})\nwant: {}\n got: {}",
                want.lines().nth(first).unwrap_or(""),
                got.lines().nth(first).unwrap_or("")
            );
        }
        // A snapshot of the rebuilt screen is the same again.
        assert_eq!(dump(&rebuilt(&mut again)), got, "{name}: a second snapshot drifts");
        // And what comes after it draws the same: a restored cursor, the sets shifted, a line.
        model.feed(then);
        again.feed(then);
        assert_eq!(dump(&again), dump(&model), "{name}: the rebuilt screen goes on otherwise");
    }

    /// The screen's text as xterm.js's `translateToString(true)` gives it.
    fn text(model: &Model) -> Vec<String> {
        let grid = model.term.grid();
        (0..grid.screen_lines())
            .map(|y| {
                let cells = &grid[Line(y as i32)];
                let mut row = String::new();
                for x in 0..grid.columns() {
                    let cell = &cells[Column(x)];
                    if !cell.flags.contains(Flags::WIDE_CHAR_SPACER) {
                        row.push(render::shown(cell));
                        row.extend(cell.zerowidth().into_iter().flatten());
                    }
                }
                row.trim_end().to_string()
            })
            .collect()
    }

    /// Cases whose rebuilt saved cursor holds the set in use in place of its own (`slot` in
    /// `snapshot`): what follows them starts without a restore, and the active set is what counts.
    const BENT_SLOT: &[&str] = &["47 charset"];

    // A model that draws otherwise than the window's xterm.js snapshots a screen the tab never
    // had, and answers queries from a cursor that isn't there.
    #[test]
    fn the_model_draws_as_xterm_js_6_does() {
        #[derive(serde::Deserialize)]
        struct Case {
            input: String,
            lines: Vec<String>,
            x: usize,
            y: usize,
            replies: String,
        }
        let cases: std::collections::BTreeMap<String, Case> =
            serde_json::from_str(include_str!("../../tests/fixtures/xterm6-screens.json")).unwrap();
        for (name, case) in cases {
            let mut model = Model::new(20, 6);
            let fed = model.feed(case.input.as_bytes());
            assert_eq!(text(&model), case.lines, "{name}: the screen");
            assert_eq!(model.xterm_cursor(), (case.y, case.x), "{name}: the cursor");
            assert_eq!(String::from_utf8_lossy(&fed.replies), case.replies, "{name}: the answers");
            if BENT_SLOT.contains(&name.as_str()) {
                check_then(&name, 20, 6, case.input.as_bytes(), b"q\x0eq\x0fq\x1b[?1049lq\r\nmore", true);
            } else {
                check(&name, 20, 6, case.input.as_bytes());
            }
        }
    }

    // A line that never ends (a progress bar without newlines, a binary dump) must not grow the
    // holder's memory without bound while no one reads it.
    #[test]
    fn the_scrollback_stays_bounded_without_newlines() {
        let mut model = Model::new(80, 24);
        let chunk = vec![b'a'; 64 * 1024];
        for _ in 0..64 {
            model.feed(&chunk);
        }
        model.drain(1);
        let ring = &model.ring;
        assert!(ring.bytes + ring.open.len() <= RING_BYTES + OPEN_CAP + 4096, "{} + {}", ring.bytes, ring.open.len());
        // Nor with newlines alone: an empty line holds memory too.
        let blank = vec![b'\n'; 64 * 1024];
        for _ in 0..4 {
            model.feed(&blank);
        }
        model.drain(1);
        assert!(model.ring.lines.len() <= RING_BYTES / std::mem::size_of::<String>(), "{} lines", model.ring.lines.len());
    }

    // A snapshot that misses state shows a tab wrongly after a restart, with nothing to tell.
    #[test]
    fn a_snapshot_rebuilds_the_screen() {
        let cases: &[(&str, &[u8])] = &[
            ("plain", b"hello\r\nworld"),
            ("sgr", b"\x1b[1;31mred\x1b[0m \x1b[38;5;200mpink\x1b[48;2;1;2;3m rgb \x1b[4:3mcurly\x1b[58;5;9mx\x1b[0m\x1b[7m inv"),
            ("bce", b"\x1b[44m\x1b[2Kblue line\x1b[0m\r\n\x1b[41m   \x1b[0m"),
            ("wide", "宽字符 and 🙂 emoji\r\nab\u{301}c".as_bytes()),
            ("wrap", b"0123456789012345678901234567890123456789XYZ"),
            ("pending wrap", b"\x1b[1;1H0123456789012345678901234567890123456789"),
            ("pending wrap wide", "\x1b[2;1H012345678901234567890123456789012345678宽".as_bytes()),
            ("region", b"\x1b[3;8r\x1b[5;1Hin region"),
            ("tabs", b"\x1b[3g\x1b[5G\x1bH\x1b[13G\x1bH\r\tA\tB"),
            ("saved", b"\x1b[3;4H\x1b[1;32m\x1b7\x1b[0m\x1b[10;1Hafter"),
            ("origin", b"\x1b[4;10r\x1b[?6h\x1b[2;3Hhere"),
            ("modes", b"\x1b[?1h\x1b=\x1b[?2004h\x1b[?1002h\x1b[?1006h\x1b[?25l\x1b[?12l\x1b[4h\x1b[5 q"),
            ("no wrap", b"\x1b[?7l0123456789012345678901234567890123456789ABC"),
            ("charsets", b"\x1b(0lqk\x1b(B \x1b)0\x0e x \x0f"),
            ("link", b"\x1b]8;id=a;https://example.com\x1b\\link\x1b]8;;\x1b\\ plain"),
            ("alt 1049", b"primary\r\n\x1b[1;33mtext\x1b[?1049h\x1b[Halt screen\x1b[3;3Hx"),
            ("alt 1047", b"primary\x1b7\x1b[2;2H\x1b[?1047h\x1b[Halt"),
            ("alt 47", b"primary\x1b[?47h\x1b[2;5Halt"),
            ("alt region", b"\x1b[2;5r\x1b[?1049h\x1b[3;6r\x1b[4;1Hx"),
            ("scrolled", b"1\r\n2\r\n3\r\n4\r\n5\r\n6\r\n7\r\n8\r\n9\r\n10\r\n11\r\n12\r\n13"),
            ("unfinished", b"text\x1b]0;a title that goes on"),
            ("sync", b"\x1b[?2026hdrawn"),
        ];
        for (name, input) in cases {
            check(name, 40, 10, input);
        }
        // The recordings of real programs, when this machine has them.
        if let Ok(dir) = std::fs::read_dir("/tmp/pitwall-hold-scratch/corpus") {
            for entry in dir.flatten() {
                let path = entry.path();
                if path.extension().is_some_and(|e| e == "bin") {
                    let bytes = std::fs::read(&path).unwrap();
                    check(&path.display().to_string(), 120, 40, &bytes);
                }
            }
        }
    }

    // A query answered otherwise than xterm.js answers it misleads the program that asked.
    #[test]
    fn queries_are_answered_as_xterm_js_6_does() {
        let table: std::collections::BTreeMap<String, String> =
            serde_json::from_str(include_str!("../../tests/fixtures/xterm6-replies.json")).unwrap();
        for (query, want) in table {
            let mut model = Model::new(80, 24);
            model.feed(b"\x1b[5;7H");
            let fed = model.feed(query.as_bytes());
            assert_eq!(String::from_utf8_lossy(&fed.replies), want, "{query:?}");
        }
        // A query cut across two reads is answered once it ends.
        let mut model = Model::new(80, 24);
        assert!(model.feed(b"\x1b[").replies.is_empty());
        assert_eq!(model.feed(b"6n").replies, b"\x1b[1;1R");
    }

    #[test]
    fn history_keeps_logical_lines() {
        let mut model = Model::new(10, 3);
        model.feed(b"\x1b[31mfirst\x1b[0m\r\n0123456789abcdef\r\nthird\r\nfourth\r\nfifth");
        let (first, lines) = model.history(None, 100);
        assert_eq!(first, 0);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines[0].contains("first") && lines[0].contains("\x1b[0;31m"), "{lines:?}");
        assert!(lines[1].starts_with("0123456789abcdef"), "{lines:?}");
        model.feed(b"\x1b[3J");
        assert!(model.history(None, 100).1.is_empty());
    }
}
