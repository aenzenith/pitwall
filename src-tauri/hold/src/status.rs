//! OSC 7501, the program status protocol (CONTRACT.md §10, "Program status"): a program in the
//! terminal asks whether the terminal speaks it (`ESC ] 7501 ; ?`) and, once answered, tells where
//! it stands (`ESC ] 7501 ; state=working:app=claude-code BEL`). Claude Code asks and waits for the
//! answer before the answer to its device query (DA1), which the holder's model gives: so the
//! question is cut out of the PTY's output here, before the model sees a byte of it, and answered
//! first. Codex reports without asking.
//!
//! Every such sequence is cut out of the output: neither the model, the history, the controller
//! nor the window sees one. Of a report only `state`, `kind`, `id` and `app` are read; `msg` and
//! `title` (a command, a path, the conversation's topic) and every other field are skipped as they
//! stream past, never stored or decoded. A report is unsigned and any program in the terminal can
//! write one, so what comes of it is a display alone.

/// What a report's sequence begins with.
const LEAD: &[u8] = b"\x1b]7501;";
/// The answer to the question: the terminal speaks it.
pub const ANSWER: &[u8] = b"\x1b]7501;?\x1b\\";
/// A report longer than this is swallowed and taken for none (Claude's `msg` is 2048 base64
/// characters at most, its `title` 192).
const BODY_CAP: usize = 4096;
/// A field's name and the values kept are no longer than these.
const KEY_CAP: usize = 8;
const VALUE_CAP: usize = 32;

const ESC: u8 = 0x1b;
const BEL: u8 = 0x07;
const CAN: u8 = 0x18;
const SUB: u8 = 0x1a;

/// Where a program stands, as it said.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Idle,
    Working,
    Blocked,
    Done,
    /// It takes back what it said (it is ending).
    Clear,
}

impl State {
    fn parse(value: &[u8]) -> Option<State> {
        Some(match value {
            b"idle" => State::Idle,
            b"working" => State::Working,
            b"blocked" => State::Blocked,
            b"done" => State::Done,
            b"clear" => State::Clear,
            _ => return None,
        })
    }

    pub fn word(self) -> &'static str {
        match self {
            State::Idle => "idle",
            State::Working => "working",
            State::Blocked => "blocked",
            State::Done => "done",
            State::Clear => "clear",
        }
    }
}

/// What a blocked program waits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Wait {
    Permission,
    Question,
}

impl Wait {
    fn parse(value: &[u8]) -> Option<Wait> {
        match value {
            b"permission" => Some(Wait::Permission),
            b"question" => Some(Wait::Question),
            _ => None,
        }
    }

    pub fn word(self) -> &'static str {
        match self {
            Wait::Permission => "permission",
            Wait::Question => "question",
        }
    }
}

/// A report of the program's own state (one of a background task, with an `id`, is none).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub state: State,
    /// With `Blocked` alone.
    pub wait: Option<Wait>,
    /// The name it gives itself (`claude-code`, `codex`), lower-case letters, digits and `-`.
    pub app: Option<String>,
}

/// A part of what was read, in its order.
#[derive(Debug, PartialEq, Eq)]
pub enum Piece<'a> {
    /// Output as it came, less the sequences cut out: for the model and everything after it.
    Out(&'a [u8]),
    /// The question: answer it before any output after it is handled.
    Asked,
    Report(Status),
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
enum Field {
    #[default]
    Other,
    State,
    Kind,
    Id,
    App,
}

/// A sequence's body as it streams past: only what may be kept.
#[derive(Default)]
struct Body {
    len: usize,
    asked: bool,
    key: [u8; KEY_CAP],
    key_len: usize,
    /// The name ran past `KEY_CAP`: no field of ours.
    key_long: bool,
    in_value: bool,
    field: Field,
    value: [u8; VALUE_CAP],
    value_len: usize,
    value_long: bool,
    state: Option<State>,
    /// A `state` that was none of the five.
    state_bad: bool,
    wait: Option<Wait>,
    id: bool,
    app: Option<String>,
}

impl Body {
    fn take(&mut self, byte: u8) {
        self.len = self.len.saturating_add(1);
        if self.len == 1 && byte == b'?' {
            self.asked = true;
        }
        if self.asked || self.len > BODY_CAP {
            return;
        }
        if !self.in_value {
            match byte {
                b'=' => {
                    self.in_value = true;
                    self.field = if self.key_long {
                        Field::Other
                    } else {
                        match &self.key[..self.key_len] {
                            b"state" => Field::State,
                            b"kind" => Field::Kind,
                            b"id" => Field::Id,
                            b"app" => Field::App,
                            _ => Field::Other,
                        }
                    };
                }
                b':' => self.next_field(),
                _ if self.key_len < KEY_CAP => {
                    self.key[self.key_len] = byte;
                    self.key_len += 1;
                }
                _ => self.key_long = true,
            }
            return;
        }
        if byte == b':' {
            self.end_field();
            return;
        }
        // `msg`, `title` and the rest stream past unkept.
        if self.field == Field::Other {
            return;
        }
        if self.value_len < VALUE_CAP {
            self.value[self.value_len] = byte;
            self.value_len += 1;
        } else {
            self.value_long = true;
        }
    }

    fn end_field(&mut self) {
        if self.in_value {
            let value = &self.value[..self.value_len];
            match self.field {
                // A field said twice: its last word holds.
                Field::State => {
                    self.state = if self.value_long { None } else { State::parse(value) };
                    self.state_bad = self.state.is_none();
                }
                Field::Kind => self.wait = if self.value_long { None } else { Wait::parse(value) },
                Field::Id => self.id = true,
                Field::App => {
                    let named = !self.value_long && !value.is_empty() && value.iter().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'-');
                    self.app = named.then(|| String::from_utf8_lossy(value).into_owned());
                }
                Field::Other => {}
            }
        }
        self.next_field();
    }

    fn next_field(&mut self) {
        self.key_len = 0;
        self.key_long = false;
        self.in_value = false;
        self.field = Field::Other;
        self.value_len = 0;
        self.value_long = false;
    }

    /// What the sequence said, once it ended.
    fn end(mut self) -> Option<Piece<'static>> {
        if self.asked {
            return Some(Piece::Asked);
        }
        if self.len > BODY_CAP {
            return None;
        }
        self.end_field();
        // A background task's report (its `id`), a clear of one too, is none of the program's own.
        if self.id || self.state_bad {
            return None;
        }
        let state = self.state?;
        let wait = if state == State::Blocked { self.wait } else { None };
        Some(Piece::Report(Status { state, wait, app: self.app }))
    }
}

#[derive(Default)]
enum Mode {
    #[default]
    Ground,
    /// `LEAD[..n]` was seen; `held` of those bytes came in an earlier read and wait here.
    Lead { n: usize, held: usize },
    Body(Body),
    /// An ESC inside the body: `\` ends the sequence, anything else begins another. `held`: the
    /// ESC came in an earlier read.
    BodyEsc { body: Body, held: bool },
}

/// Cuts OSC 7501 out of a stream of output read in pieces. One per terminal, fed every read in
/// order; a sequence cut between two reads is carried over, and the bytes that might begin one at
/// the end of a read wait for the next (`flush` at the end of the stream).
#[derive(Default)]
pub struct Scanner {
    mode: Mode,
}

impl Scanner {
    /// `bytes` in pieces, their order kept: the output less what was cut, the question where it
    /// was asked, the reports.
    pub fn scan<'a>(&mut self, bytes: &'a [u8], pieces: &mut Vec<Piece<'a>>) {
        // What a read ended in is held from here on.
        match &mut self.mode {
            Mode::Lead { n, held } => *held = *n,
            Mode::BodyEsc { held, .. } => *held = true,
            _ => {}
        }
        let mut run = 0;
        let mut at = 0;
        while at < bytes.len() {
            let byte = bytes[at];
            match std::mem::take(&mut self.mode) {
                Mode::Ground => match bytes[at..].iter().position(|&b| b == ESC) {
                    None => at = bytes.len(),
                    Some(skip) => {
                        at += skip + 1;
                        self.mode = Mode::Lead { n: 1, held: 0 };
                    }
                },
                Mode::Lead { n, held } => {
                    if byte != LEAD[n] {
                        // No sequence of ours: what was held goes first, then this byte again.
                        if held > 0 {
                            pieces.push(Piece::Out(&LEAD[..held]));
                        }
                        continue;
                    }
                    at += 1;
                    if n + 1 < LEAD.len() {
                        self.mode = Mode::Lead { n: n + 1, held };
                        continue;
                    }
                    let start = at - (LEAD.len() - held);
                    if start > run {
                        pieces.push(Piece::Out(&bytes[run..start]));
                    }
                    run = at;
                    self.mode = Mode::Body(Body::default());
                }
                Mode::Body(mut body) => {
                    at += 1;
                    match byte {
                        BEL => {
                            pieces.extend(body.end());
                            run = at;
                        }
                        ESC => self.mode = Mode::BodyEsc { body, held: false },
                        // Cancelled: nothing of it is acted on, nor goes on.
                        CAN | SUB => run = at,
                        // Other controls inside it are skipped, as a terminal skips them, but
                        // count to its length.
                        0x00..=0x1f => {
                            body.len = body.len.saturating_add(1);
                            self.mode = Mode::Body(body);
                        }
                        _ => {
                            body.take(byte);
                            self.mode = Mode::Body(body);
                        }
                    }
                }
                Mode::BodyEsc { body, held } => {
                    if byte == b'\\' {
                        at += 1;
                        pieces.extend(body.end());
                        run = at;
                        continue;
                    }
                    // Not ended: it is dropped, and its ESC begins whatever comes next.
                    run = if held { at } else { at - 1 };
                    self.mode = Mode::Lead { n: 1, held: usize::from(held) };
                }
            }
        }
        let end = match &self.mode {
            Mode::Ground => bytes.len(),
            // The lead's bytes of this read wait with the earlier ones.
            Mode::Lead { n, held } => bytes.len() - (n - held),
            // The body is swallowed as it comes.
            Mode::Body(_) | Mode::BodyEsc { .. } => run,
        };
        if end > run {
            pieces.push(Piece::Out(&bytes[run..end]));
        }
    }

    /// The end of the stream: what waited for the next read goes out (a sequence half read is
    /// dropped).
    pub fn flush(&mut self) -> &'static [u8] {
        match std::mem::take(&mut self.mode) {
            Mode::Lead { n, .. } => &LEAD[..n],
            _ => &[],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `input` scanned in reads cut at `cuts`: the output it lets through, and the rest in order
    /// (`?` for the question, the report's state otherwise, `!` where output came after them).
    fn run(input: &[u8], cuts: &[usize]) -> (Vec<u8>, Vec<Piece<'static>>) {
        let mut scanner = Scanner::default();
        let mut out = Vec::new();
        let mut rest = Vec::new();
        let mut from = 0;
        for &cut in cuts.iter().chain(std::iter::once(&input.len())) {
            let mut pieces = Vec::new();
            scanner.scan(&input[from..cut], &mut pieces);
            for piece in pieces {
                match piece {
                    Piece::Out(bytes) => out.extend_from_slice(bytes),
                    Piece::Asked => rest.push(Piece::Asked),
                    Piece::Report(status) => rest.push(Piece::Report(status)),
                }
            }
            from = cut;
        }
        out.extend_from_slice(scanner.flush());
        (out, rest)
    }

    fn status(state: State, wait: Option<Wait>, app: Option<&str>) -> Piece<'static> {
        Piece::Report(Status { state, wait, app: app.map(str::to_owned) })
    }

    /// Every way the stream can be cut in two and in three gives what one read gives.
    fn every_cut(input: &[u8]) -> (Vec<u8>, Vec<Piece<'static>>) {
        let whole = run(input, &[]);
        for a in 0..=input.len() {
            assert_eq!(run(input, &[a]), whole, "cut at {a}");
            for b in a..=input.len() {
                assert_eq!(run(input, &[a, b]), whole, "cut at {a}, {b}");
            }
        }
        whole
    }

    #[test]
    fn a_report_is_cut_out_wherever_the_reads_end_and_its_message_never_kept() {
        let input = b"a\x1b[1mb\x1b]7501;state=blocked:app=claude-code:kind=permission:msg=YXBwcm92ZSBXcml0ZQ==\x07c\x1b]0;title\x07d\x1b]7501;state=working:app=codex\x1b\\e";
        let (out, rest) = every_cut(input);
        assert_eq!(out, b"a\x1b[1mbc\x1b]0;title\x07de");
        assert_eq!(rest, vec![status(State::Blocked, Some(Wait::Permission), Some("claude-code")), status(State::Working, None, Some("codex"))]);
    }

    #[test]
    fn the_question_comes_before_the_device_query_after_it_in_one_read_or_many() {
        let input = b"\x1b]0;\xe2\x9c\xb3 Claude Code\x07\x1b]7501;?\x07\x1b[>0q\x1b[?u\x1b[c";
        let mut scanner = Scanner::default();
        let mut pieces = Vec::new();
        scanner.scan(input, &mut pieces);
        assert_eq!(pieces, vec![Piece::Out(b"\x1b]0;\xe2\x9c\xb3 Claude Code\x07"), Piece::Asked, Piece::Out(b"\x1b[>0q\x1b[?u\x1b[c")]);
        let (out, rest) = every_cut(input);
        assert_eq!(out, b"\x1b]0;\xe2\x9c\xb3 Claude Code\x07\x1b[>0q\x1b[?u\x1b[c");
        assert_eq!(rest, vec![Piece::Asked]);
    }

    #[test]
    fn what_only_looks_like_one_goes_on_whole() {
        // Another OSC, a lone ESC, a lead cut short and an ESC that begins a CSI.
        let inputs: [&[u8]; 5] = [b"\x1b]7500;x\x07\x1b]75\x1b[0m", b"x\x1b", b"\x1b]750", b"\x1b\x1b]7501", b"\x1b]7501x;"];
        for input in inputs {
            let (out, rest) = every_cut(input);
            assert_eq!(out, input, "{input:?}");
            assert!(rest.is_empty());
        }
    }

    #[test]
    fn a_report_of_a_task_a_wrong_state_or_one_too_long_comes_to_nothing() {
        let long = format!("\x1b]7501;state=idle:msg={}\x07ok", "A".repeat(BODY_CAP));
        // Long with controls alone, which are skipped but count.
        let padded = format!("\x1b]7501;state=working:app=codex{}\x07ok", "\0".repeat(BODY_CAP));
        let inputs: [&[u8]; 8] = [
            b"\x1b]7501;state=working:id=task1:title=eA==\x07ok",
            b"\x1b]7501;state=clear:id=task1\x07ok",
            b"\x1b]7501;state=sleeping\x07ok",
            b"\x1b]7501;state=workingworkingworkingworkingworking\x07ok",
            b"\x1b]7501;app=codex\x07ok",
            long.as_bytes(),
            padded.as_bytes(),
            // Cancelled, and one an ESC broke off.
            b"\x1b]7501;state=idle\x18ok",
        ];
        for input in inputs {
            let (out, rest) = run(input, &[]);
            assert_eq!(out, b"ok", "{:?}", String::from_utf8_lossy(input));
            assert!(rest.is_empty(), "{:?}", String::from_utf8_lossy(input));
        }
        let (out, rest) = every_cut(b"\x1b]7501;state=idle\x1b[0mok");
        assert_eq!(out, b"\x1b[0mok");
        assert!(rest.is_empty());
        // An ESC that broke one off may begin the next.
        let (out, rest) = every_cut(b"\x1b]7501;state=idle\x1b]7501;state=done\x07ok");
        assert_eq!(out, b"ok");
        assert_eq!(rest, vec![status(State::Done, None, None)]);
    }

    #[test]
    fn a_kind_counts_with_blocked_alone_and_a_clear_is_a_report() {
        let (_, rest) = run(b"\x1b]7501;state=idle:kind=permission\x07\x1b]7501;state=blocked:kind=question\x07\x1b]7501;state=blocked:kind=other\x07\x1b]7501;state=clear\x07\x1b]7501;state=done:app=Claude\x07", &[]);
        assert_eq!(
            rest,
            vec![
                status(State::Idle, None, None),
                status(State::Blocked, Some(Wait::Question), None),
                status(State::Blocked, None, None),
                status(State::Clear, None, None),
                status(State::Done, None, None),
            ]
        );
    }
}
