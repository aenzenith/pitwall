//! A byte-level VT parser that runs beside the model. It doesn't draw anything: it tells where
//! the sequences that matter to xterm's own state end (queries, modes, tab stops, the scrolling
//! region, character sets, saved cursors) so that the model is brought up to that byte before
//! the state is read, and it keeps the bytes of a sequence begun and not finished, which a
//! snapshot hands on (CONTRACT.md §10). Its states follow the DEC parser that both vte and
//! xterm.js implement.

/// The most of an unfinished sequence kept for a snapshot.
pub const PENDING_CAP: usize = 64 * 1024;
const PARAMS_CAP: usize = 32;
const DCS_DATA_CAP: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ev {
    /// A CSI sequence of interest: its private prefix (`?`, `>`, `=`, `<` or 0), its first
    /// intermediate (or 0), its final byte and its first-level parameters (absent ones as 0);
    /// `subs`, a bit for each parameter that had subparameters (`38:2::1:2:3`).
    Csi { prefix: u8, inter: u8, fin: u8, params: Vec<u16>, count: usize, subs: u32 },
    /// An ESC sequence of interest.
    Esc { inter: u8, fin: u8 },
    /// A DCS sequence of interest, at its end: its intermediate, final and data.
    Dcs { inter: u8, fin: u8, data: Vec<u8> },
    /// SO or SI.
    Shift(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum St {
    Ground,
    Utf8(u8),
    Esc,
    EscInt,
    Csi,
    CsiIgnore,
    Osc,
    Dcs,
    DcsPass,
    DcsIgnore,
    Str,
}

pub struct Tracker {
    st: St,
    pending: Vec<u8>,
    /// The unfinished sequence outgrew `PENDING_CAP`.
    cut: bool,
    prefix: u8,
    inter: u8,
    inter_count: u8,
    params: Vec<u16>,
    param: Option<u32>,
    /// A colon seen in the current parameter: what follows are subparameters.
    sub: bool,
    subs: u32,
    dcs_data: Vec<u8>,
    dcs_final: u8,
    /// SGR is worth an event too: while the pen may be protected (DECSCA), which SGR 0 undoes.
    /// The model sets it after each read; a scan sets it on what may protect the pen (DECSCA, a
    /// restored cursor), as events of one read are found before any is applied.
    pub sgr: bool,
}

impl Default for Tracker {
    fn default() -> Self {
        Tracker {
            st: St::Ground,
            pending: Vec::new(),
            cut: false,
            prefix: 0,
            inter: 0,
            inter_count: 0,
            params: Vec::new(),
            param: None,
            sub: false,
            subs: 0,
            dcs_data: Vec::new(),
            dcs_final: 0,
            sgr: false,
        }
    }
}

/// CSI finals worth an event: device status, attributes, modes, scrolling region, tab clear,
/// cursor style (` q`), DECSTR (`!p`) and DECRQM (`$p`), erase (`J`, for the scrollback), and the
/// cursor saved and restored as SCOSC and SCORC.
fn csi_wanted(prefix: u8, inter: u8, fin: u8) -> bool {
    matches!(
        (prefix, inter, fin),
        (0 | b'?', 0, b'n')
            | (0 | b'>' | b'=', 0, b'c')
            | (0 | b'?', 0, b'h' | b'l')
            | (0, 0, b'r' | b'g' | b'J' | b's' | b'u')
            | (0, b' ' | b'"', b'q')
            | (0, b'!', b'p')
            | (0 | b'?', b'$', b'p')
    )
}

fn esc_wanted(inter: u8, fin: u8) -> bool {
    match inter {
        0 => matches!(fin, b'7' | b'8' | b'c' | b'H' | b'=' | b'>' | b'n' | b'o'),
        b'(' | b')' | b'*' | b'+' | b'-' | b'.' | b'/' => true,
        _ => false,
    }
}

impl Tracker {
    /// The bytes of the sequence begun and not finished, less the C0 controls already carried out
    /// within it; empty and `true` when it outgrew the cap.
    pub fn pending(&self) -> (&[u8], bool) {
        if self.cut {
            (&[], true)
        } else {
            (&self.pending, false)
        }
    }

    pub fn in_ground(&self) -> bool {
        self.st == St::Ground
    }

    fn keep(&mut self, byte: u8) {
        if self.cut {
            return;
        }
        if self.pending.len() >= PENDING_CAP {
            self.cut = true;
            self.pending = Vec::new();
            return;
        }
        self.pending.push(byte);
    }

    fn ground(&mut self) {
        self.st = St::Ground;
        self.pending.clear();
        self.cut = false;
    }

    fn begin_escape(&mut self) {
        self.st = St::Esc;
        self.pending.clear();
        self.cut = false;
        self.pending.push(0x1b);
        self.inter = 0;
        self.inter_count = 0;
    }

    fn begin_params(&mut self) {
        self.prefix = 0;
        self.inter = 0;
        self.inter_count = 0;
        self.params.clear();
        self.param = None;
        self.sub = false;
        self.subs = 0;
    }

    fn end_param(&mut self) {
        if self.params.len() < PARAMS_CAP {
            self.params.push(self.param.unwrap_or(0).min(u16::MAX as u32) as u16);
        }
        self.param = None;
        self.sub = false;
    }

    fn param_byte(&mut self, byte: u8) -> bool {
        match byte {
            b'0'..=b'9' => {
                if !self.sub {
                    let digit = (byte - b'0') as u32;
                    self.param = Some(self.param.unwrap_or(0).saturating_mul(10).saturating_add(digit));
                }
                true
            }
            b';' => {
                self.end_param();
                true
            }
            b':' => {
                self.sub = true;
                if self.params.len() < PARAMS_CAP {
                    self.subs |= 1 << self.params.len();
                }
                true
            }
            _ => false,
        }
    }

    fn collect(&mut self, byte: u8) {
        if self.inter_count == 0 {
            self.inter = byte;
        }
        self.inter_count = self.inter_count.saturating_add(1);
    }

    /// Scans `bytes`, calling `seen` with the index of the last byte of every sequence of
    /// interest.
    pub fn scan(&mut self, bytes: &[u8], mut seen: impl FnMut(usize, Ev)) {
        let mut i = 0;
        while i < bytes.len() {
            // The common case: plain text in the ground state.
            if self.st == St::Ground {
                while i < bytes.len() {
                    let b = bytes[i];
                    if b == 0x1b || b == 0x0e || b == 0x0f || b >= 0xc0 {
                        break;
                    }
                    i += 1;
                }
                if i == bytes.len() {
                    break;
                }
            }
            let b = bytes[i];
            self.step(b, i, &mut seen);
            i += 1;
        }
    }

    fn step(&mut self, b: u8, at: usize, seen: &mut impl FnMut(usize, Ev)) {
        // Anywhere: CAN and SUB end a sequence, ESC begins one.
        match (self.st, b) {
            (St::Ground | St::Utf8(_), 0x0e | 0x0f) => {
                if matches!(self.st, St::Utf8(_)) {
                    self.ground();
                }
                seen(at, Ev::Shift(b));
                return;
            }
            (_, 0x18 | 0x1a) => {
                self.ground();
                return;
            }
            (St::DcsPass, 0x1b) => {
                if self.inter == b'$' && self.dcs_final == b'q' {
                    let data = std::mem::take(&mut self.dcs_data);
                    // The event is told at the ESC; the ST that follows is a no-op.
                    seen(at, Ev::Dcs { inter: b'$', fin: b'q', data });
                }
                self.begin_escape();
                return;
            }
            (_, 0x1b) => {
                self.begin_escape();
                return;
            }
            _ => {}
        }
        match self.st {
            St::Ground => {
                if b >= 0xc0 {
                    let need = match b {
                        0xc2..=0xdf => 1,
                        0xe0..=0xef => 2,
                        0xf0..=0xf4 => 3,
                        _ => 0,
                    };
                    if need > 0 {
                        self.st = St::Utf8(need);
                        self.pending.clear();
                        self.cut = false;
                        self.pending.push(b);
                    }
                }
            }
            St::Utf8(need) => {
                if (0x80..=0xbf).contains(&b) {
                    if need == 1 {
                        self.ground();
                    } else {
                        self.st = St::Utf8(need - 1);
                        self.pending.push(b);
                    }
                } else {
                    // A broken character; this byte starts afresh.
                    self.ground();
                    self.step(b, at, seen);
                }
            }
            St::Esc => match b {
                0x00..=0x1f => self.c0(b, at, seen),
                0x20..=0x2f => {
                    self.keep(b);
                    self.collect(b);
                    self.st = St::EscInt;
                }
                b'[' => {
                    self.keep(b);
                    self.begin_params();
                    self.st = St::Csi;
                }
                b']' => {
                    self.keep(b);
                    self.st = St::Osc;
                }
                b'P' => {
                    self.keep(b);
                    self.begin_params();
                    self.dcs_data.clear();
                    self.st = St::Dcs;
                }
                b'X' | b'^' | b'_' => {
                    self.keep(b);
                    self.st = St::Str;
                }
                0x30..=0x7e => {
                    self.ground();
                    if esc_wanted(0, b) {
                        self.sgr |= b == b'8';
                        seen(at, Ev::Esc { inter: 0, fin: b });
                    }
                }
                _ => {}
            },
            St::EscInt => match b {
                0x00..=0x1f => self.c0(b, at, seen),
                0x20..=0x2f => {
                    self.keep(b);
                    self.collect(b);
                }
                0x30..=0x7e => {
                    let inter = self.inter;
                    self.ground();
                    if esc_wanted(inter, b) {
                        seen(at, Ev::Esc { inter, fin: b });
                    }
                }
                _ => {}
            },
            St::Csi => match b {
                0x00..=0x1f => self.c0(b, at, seen),
                b'<'..=b'?' => {
                    self.keep(b);
                    if self.prefix == 0 && self.params.is_empty() && self.param.is_none() && self.inter_count == 0 {
                        self.prefix = b;
                    } else {
                        self.st = St::CsiIgnore;
                    }
                }
                0x30..=0x3b => {
                    self.keep(b);
                    if self.inter_count > 0 {
                        self.st = St::CsiIgnore;
                    } else {
                        self.param_byte(b);
                    }
                }
                0x20..=0x2f => {
                    self.keep(b);
                    self.collect(b);
                }
                0x40..=0x7e => {
                    let (prefix, inter, count) = (self.prefix, self.inter, self.inter_count);
                    let had = self.param.is_some() || !self.params.is_empty();
                    if had {
                        self.end_param();
                    }
                    let params = std::mem::take(&mut self.params);
                    let subs = std::mem::take(&mut self.subs);
                    self.ground();
                    let sgr = self.sgr && (prefix, inter, b) == (0, 0, b'm');
                    if count <= 1 && (sgr || csi_wanted(prefix, inter, b)) {
                        self.sgr |= matches!((prefix, inter, b), (0, b'"', b'q') | (0, 0, b'u') | (b'?', 0, b'l'));
                        let n = params.len();
                        seen(at, Ev::Csi { prefix, inter, fin: b, params, count: n, subs });
                    }
                }
                _ => self.keep(b),
            },
            St::CsiIgnore => match b {
                0x00..=0x1f => self.c0(b, at, seen),
                0x40..=0x7e => self.ground(),
                _ => self.keep(b),
            },
            St::Osc => match b {
                0x07 => self.ground(),
                0x00..=0x1f => {}
                _ => self.keep(b),
            },
            St::Dcs => match b {
                0x00..=0x1f => {}
                b'<'..=b'?' => {
                    self.keep(b);
                    if self.prefix == 0 && self.params.is_empty() && self.param.is_none() {
                        self.prefix = b;
                    } else {
                        self.st = St::DcsIgnore;
                    }
                }
                0x30..=0x3b => {
                    self.keep(b);
                    if self.inter_count > 0 {
                        self.st = St::DcsIgnore;
                    } else {
                        self.param_byte(b);
                    }
                }
                0x20..=0x2f => {
                    self.keep(b);
                    self.collect(b);
                }
                0x40..=0x7e => {
                    self.keep(b);
                    self.dcs_final = b;
                    self.st = if self.inter_count <= 1 { St::DcsPass } else { St::DcsIgnore };
                }
                _ => self.keep(b),
            },
            St::DcsPass => {
                self.keep(b);
                if self.dcs_data.len() < DCS_DATA_CAP && b != 0x7f {
                    self.dcs_data.push(b);
                }
            }
            St::DcsIgnore | St::Str => self.keep(b),
        }
    }

    /// A C0 control inside an escape or CSI sequence: carried out at once by the parsers, so it
    /// is no part of what a snapshot hands on.
    fn c0(&mut self, b: u8, at: usize, seen: &mut impl FnMut(usize, Ev)) {
        if b == 0x0e || b == 0x0f {
            seen(at, Ev::Shift(b));
        }
    }
}
