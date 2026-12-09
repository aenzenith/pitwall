//! Frames between a holder and its client (CONTRACT.md §7): `len: u32 LE` (of what follows),
//! `kind: u8`, `flags: u8`, body. A message larger than one frame goes as parts (`MORE`), sent
//! back to back and joined up to `JOIN_CAP`.

use std::io::{self, ErrorKind, Read};

/// The most a frame's body holds.
pub const MAX_BODY: usize = 1 << 20;
/// The most a message of parts holds once joined.
pub const JOIN_CAP: usize = 64 << 20;
/// The most a line's own bytes hold, so that a line, its note and its envelope fit `JOIN_CAP`.
pub const LINE_CAP: usize = 62 << 20;
/// The most a note holds.
pub const NOTE_CAP: usize = 1 << 20;

pub const OUTPUT: u8 = 0x01;
pub const INPUT: u8 = 0x02;
pub const LINE: u8 = 0x03;
pub const CONTROL: u8 = 0x10;

/// Flags: another part of this message follows.
pub const MORE: u8 = 1;
/// Flags of an Input frame: a note follows the line.
pub const NOTE: u8 = 2;

/// Line flags: cut at `LINE_CAP`; no newline at the stream's end.
pub const LINE_CUT: u8 = 1;
pub const LINE_EOF: u8 = 2;

/// A chat log's direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Dir {
    Stdout = 0,
    Stderr = 1,
    Written = 2,
}

impl Dir {
    fn from_byte(byte: u8) -> Option<Dir> {
        match byte {
            0 => Some(Dir::Stdout),
            1 => Some(Dir::Stderr),
            2 => Some(Dir::Written),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub seq: u64,
    pub dir: Dir,
    pub flags: u8,
    pub bytes: Vec<u8>,
    /// Of a line written to the child: the note it came with, its op and how many bytes of it
    /// and its newline the child took.
    pub note: Option<Vec<u8>>,
    pub op: u64,
    pub written: u64,
}

/// One whole message, parts joined.
#[derive(Debug, Clone, PartialEq)]
pub enum Msg {
    Output { seq: u64, bytes: Vec<u8> },
    Input { op: u64, bytes: Vec<u8>, note: Option<Vec<u8>> },
    Line(Line),
    Control(Vec<u8>),
    Unknown { kind: u8 },
}

fn bad(what: &str) -> io::Error {
    io::Error::new(ErrorKind::InvalidData, what.to_string())
}

/// Appends one frame.
fn frame(out: &mut Vec<u8>, kind: u8, flags: u8, body: &[&[u8]]) {
    let len: usize = 2 + body.iter().map(|part| part.len()).sum::<usize>();
    out.extend_from_slice(&(len as u32).to_le_bytes());
    out.push(kind);
    out.push(flags);
    for part in body {
        out.extend_from_slice(part);
    }
}

/// Appends a message of any size, as parts when it doesn't fit one frame.
fn message(out: &mut Vec<u8>, kind: u8, flags: u8, body: &[u8]) {
    if body.len() <= MAX_BODY {
        frame(out, kind, flags, &[body]);
        return;
    }
    let mut chunks = body.chunks(MAX_BODY).peekable();
    while let Some(chunk) = chunks.next() {
        let more = if chunks.peek().is_some() { MORE } else { 0 };
        frame(out, kind, flags | more, &[chunk]);
    }
}

/// Output, as whole frames each starting at its own seq; never parts.
pub fn put_output(out: &mut Vec<u8>, seq: u64, bytes: &[u8]) {
    let mut at = seq;
    for chunk in bytes.chunks(MAX_BODY - 8) {
        frame(out, OUTPUT, 0, &[&at.to_le_bytes(), chunk]);
        at += chunk.len() as u64;
    }
}

pub fn put_input(out: &mut Vec<u8>, op: u64, bytes: &[u8], note: Option<&[u8]>) {
    let mut body = Vec::with_capacity(8 + bytes.len() + note.map_or(0, |n| 4 + n.len()));
    body.extend_from_slice(&op.to_le_bytes());
    body.extend_from_slice(bytes);
    let mut flags = 0;
    if let Some(note) = note {
        body.extend_from_slice(note);
        body.extend_from_slice(&(note.len() as u32).to_le_bytes());
        flags |= NOTE;
    }
    message(out, INPUT, flags, &body);
}

pub fn put_line(out: &mut Vec<u8>, line: &Line) {
    let mut body = Vec::with_capacity(10 + line.bytes.len() + line.note.as_ref().map_or(0, |n| 4 + n.len()));
    body.extend_from_slice(&line.seq.to_le_bytes());
    body.push(line.dir as u8);
    body.push(line.flags);
    body.extend_from_slice(&line.bytes);
    if line.dir == Dir::Written {
        let note = line.note.as_deref().unwrap_or_default();
        body.extend_from_slice(note);
        body.extend_from_slice(&(note.len() as u32).to_le_bytes());
        body.extend_from_slice(&line.op.to_le_bytes());
        body.extend_from_slice(&line.written.to_le_bytes());
    }
    message(out, LINE, 0, &body);
}

pub fn put_control(out: &mut Vec<u8>, json: &[u8]) {
    message(out, CONTROL, 0, json);
}

/// A note, kept at the end of a body with its length after it, so that the line before it
/// needs no length of its own.
fn split_note(mut body: Vec<u8>) -> io::Result<(Vec<u8>, Vec<u8>)> {
    if body.len() < 4 {
        return Err(bad("note without its length"));
    }
    let len = u32::from_le_bytes(body[body.len() - 4..].try_into().expect("4 bytes")) as usize;
    body.truncate(body.len() - 4);
    if len > body.len() {
        return Err(bad("note longer than its frame"));
    }
    let note = body.split_off(body.len() - len);
    Ok((body, note))
}

/// Reads whole messages off a stream, joining parts.
pub struct Reader<R> {
    inner: R,
    head: [u8; 6],
    /// The most a message may hold, joined: `JOIN_CAP`, less during a handshake.
    cap: usize,
}

impl<R: Read> Reader<R> {
    pub fn new(inner: R) -> Self {
        Reader { inner, head: [0; 6], cap: JOIN_CAP }
    }

    /// Bounds the messages read from here on (`JOIN_CAP` at most).
    pub fn limit(&mut self, cap: usize) {
        self.cap = cap.min(JOIN_CAP);
    }

    pub fn get_mut(&mut self) -> &mut R {
        &mut self.inner
    }

    /// One frame; `None` at a clean end between frames. A frame cut short is an error.
    fn frame(&mut self) -> io::Result<Option<(u8, u8, Vec<u8>)>> {
        let mut got = 0;
        while got < self.head.len() {
            match self.inner.read(&mut self.head[got..]) {
                Ok(0) if got == 0 => return Ok(None),
                Ok(0) => return Err(ErrorKind::UnexpectedEof.into()),
                Ok(n) => got += n,
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        let len = u32::from_le_bytes(self.head[..4].try_into().expect("4 bytes")) as usize;
        if !(2..=MAX_BODY.min(self.cap) + 2).contains(&len) {
            return Err(bad("frame length out of bounds"));
        }
        let (kind, flags) = (self.head[4], self.head[5]);
        let mut body = vec![0u8; len - 2];
        self.inner.read_exact(&mut body)?;
        Ok(Some((kind, flags, body)))
    }

    /// The next whole message; `None` at a clean end.
    pub fn message(&mut self) -> io::Result<Option<Msg>> {
        let Some((kind, mut flags, mut body)) = self.frame()? else {
            return Ok(None);
        };
        while flags & MORE != 0 {
            if kind == OUTPUT {
                return Err(bad("output in parts"));
            }
            let Some((next_kind, next_flags, next_body)) = self.frame()? else {
                return Err(ErrorKind::UnexpectedEof.into());
            };
            if next_kind != kind {
                return Err(bad("parts of two kinds"));
            }
            if body.len() + next_body.len() > self.cap {
                return Err(bad("message over the join cap"));
            }
            body.extend_from_slice(&next_body);
            flags = next_flags;
        }
        decode(kind, flags, body).map(Some)
    }
}

fn take_u64(body: &mut Vec<u8>) -> io::Result<u64> {
    if body.len() < 8 {
        return Err(bad("frame too short"));
    }
    let value = u64::from_le_bytes(body[..8].try_into().expect("8 bytes"));
    body.drain(..8);
    Ok(value)
}

fn decode(kind: u8, flags: u8, mut body: Vec<u8>) -> io::Result<Msg> {
    Ok(match kind {
        OUTPUT => {
            let seq = take_u64(&mut body)?;
            Msg::Output { seq, bytes: body }
        }
        INPUT => {
            let op = take_u64(&mut body)?;
            if flags & NOTE != 0 {
                let (bytes, note) = split_note(body)?;
                Msg::Input { op, bytes, note: Some(note) }
            } else {
                Msg::Input { op, bytes: body, note: None }
            }
        }
        LINE => {
            let seq = take_u64(&mut body)?;
            if body.len() < 2 {
                return Err(bad("line too short"));
            }
            let dir = Dir::from_byte(body[0]).ok_or_else(|| bad("line direction"))?;
            let line_flags = body[1];
            body.drain(..2);
            if dir == Dir::Written {
                if body.len() < 16 {
                    return Err(bad("written line without its op"));
                }
                let tail = body.split_off(body.len() - 16);
                let op = u64::from_le_bytes(tail[..8].try_into().expect("8 bytes"));
                let written = u64::from_le_bytes(tail[8..].try_into().expect("8 bytes"));
                let (bytes, note) = split_note(body)?;
                Msg::Line(Line { seq, dir, flags: line_flags, bytes, note: Some(note), op, written })
            } else {
                Msg::Line(Line { seq, dir, flags: line_flags, bytes: body, note: None, op: 0, written: 0 })
            }
        }
        CONTROL => Msg::Control(body),
        kind => Msg::Unknown { kind },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(bytes: Vec<u8>) -> Vec<Msg> {
        let mut reader = Reader::new(io::Cursor::new(bytes));
        let mut out = Vec::new();
        while let Some(msg) = reader.message().unwrap() {
            out.push(msg);
        }
        out
    }

    // A message over one frame crosses whole, and output stays in whole frames with exact seqs:
    // a slip here would corrupt a session's stream with nothing to show for it.
    #[test]
    fn parts_join_and_output_keeps_its_seq() {
        let big: Vec<u8> = (0..(MAX_BODY * 2 + 77)).map(|i| (i % 251) as u8).collect();
        let note = vec![7u8; 300];
        let mut out = Vec::new();
        put_output(&mut out, 1000, &big);
        put_input(&mut out, 42, &big, Some(&note));
        let line = Line { seq: 9, dir: Dir::Written, flags: 0, bytes: big.clone(), note: Some(vec![]), op: 77, written: 5 };
        put_line(&mut out, &line);
        put_control(&mut out, br#"{"t":"Status","op":1}"#);
        let msgs = all(out);
        let outputs: Vec<_> = msgs.iter().take_while(|m| matches!(m, Msg::Output { .. })).collect();
        assert_eq!(outputs.len(), 3);
        let mut at = 1000;
        let mut joined = Vec::new();
        for m in &outputs {
            let Msg::Output { seq, bytes } = m else { unreachable!() };
            assert_eq!(*seq, at);
            at += bytes.len() as u64;
            joined.extend_from_slice(bytes);
        }
        assert_eq!(joined, big);
        assert_eq!(msgs[3], Msg::Input { op: 42, bytes: big.clone(), note: Some(note) });
        assert_eq!(msgs[4], Msg::Line(line));
        assert_eq!(msgs[5], Msg::Control(br#"{"t":"Status","op":1}"#.to_vec()));
    }

    #[test]
    fn cut_and_oversized_frames_are_errors() {
        let mut out = Vec::new();
        put_control(&mut out, b"{}");
        out.pop();
        assert!(Reader::new(io::Cursor::new(out)).message().is_err());
        let mut huge = ((MAX_BODY + 3) as u32).to_le_bytes().to_vec();
        huge.extend_from_slice(&[CONTROL, 0]);
        assert!(Reader::new(io::Cursor::new(huge)).message().is_err());
        assert!(Reader::new(io::Cursor::new(Vec::new())).message().unwrap().is_none());
    }
}
