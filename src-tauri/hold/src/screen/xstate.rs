//! What xterm.js 6 keeps of a terminal beside its cells, kept by xterm.js's own rules
//! (`common/InputHandler.ts`, `common/buffer/Buffer.ts`): modes, the mouse, the cursor's style,
//! character sets and, per buffer, tab stops and the scrolling region. A snapshot puts these back
//! and the holder's answers to queries read them, so they follow xterm, not the model.

use std::collections::BTreeSet;

pub const TAB_WIDTH: u16 = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mouse {
    #[default]
    None,
    X10,
    Vt200,
    Drag,
    Any,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Encoding {
    #[default]
    Default,
    Sgr,
    SgrPixels,
}

/// One of xterm's two buffers' own state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Buf {
    pub tabs: BTreeSet<u16>,
    pub top: u16,
    pub bottom: u16,
}

impl Buf {
    pub fn new(cols: u16, rows: u16) -> Buf {
        let mut buf = Buf { tabs: BTreeSet::new(), top: 0, bottom: rows.saturating_sub(1) };
        buf.setup_tabs(None, cols);
        buf
    }

    /// `Buffer.setupTabStops`: from scratch, or on from the stop before `from`.
    fn setup_tabs(&mut self, from: Option<u16>, cols: u16) {
        let mut i = match from {
            Some(i) if self.tabs.contains(&i) => i,
            Some(i) => self.prev_stop(i, cols),
            None => {
                self.tabs.clear();
                0
            }
        };
        while i < cols {
            self.tabs.insert(i);
            i = i.saturating_add(TAB_WIDTH);
        }
    }

    fn prev_stop(&self, x: u16, cols: u16) -> u16 {
        let x = self.tabs.range(..x).next_back().copied().unwrap_or(0);
        x.min(cols.saturating_sub(1))
    }

    pub fn is_default(&self, cols: u16, rows: u16) -> bool {
        *self == Buf::new(cols, rows)
    }

    pub fn tabs_default(&self, cols: u16) -> bool {
        let mut fresh = Buf::new(cols, 1);
        fresh.top = self.top;
        fresh.bottom = self.bottom;
        self.tabs.iter().filter(|&&t| t < cols).eq(fresh.tabs.iter())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XState {
    pub cols: u16,
    pub rows: u16,
    pub app_cursor: bool,
    pub origin: bool,
    pub wrap: bool,
    pub reverse_wrap: bool,
    /// The page's `cursorBlink` option, which `?12` changes.
    pub blink_option: bool,
    pub cursor_hidden: bool,
    pub app_keypad: bool,
    pub insert: bool,
    /// The page's `convertEol` option, which LNM changes.
    pub convert_eol: bool,
    pub send_focus: bool,
    pub bracketed: bool,
    pub sync: bool,
    pub mouse: Mouse,
    pub encoding: Encoding,
    /// DECSCUSR: the style and whether it blinks; `None` for the page's own.
    pub cursor_style: Option<(u8, bool)>,
    /// The page's `cursorStyle` option: 2 block, 4 underline, 6 bar.
    pub style_option: u8,
    pub alt: bool,
    /// The mode the alternate buffer was entered by (47, 1047 or 1049).
    pub alt_by: u16,
    /// G0–G3 as their designating final byte (`B` ASCII, `0` DEC graphics, …).
    pub charsets: [u8; 4],
    pub gl: u8,
    /// The character set in use (`CharsetService.charset`): G`gl`'s, but for one a restored
    /// cursor put back, which xterm.js keeps until the next shift or designation of G`gl`.
    pub charset: u8,
    /// DECSCA's protection of the pen (`BgFlags.PROTECTED`).
    pub protected: bool,
    /// What DECSC saved of the two, per buffer: the normal one's, then the alternate one's.
    pub saved_charset: [u8; 2],
    pub saved_protected: [bool; 2],
    pub normal: Buf,
    pub alt_buf: Buf,
}

impl XState {
    pub fn new(cols: u16, rows: u16) -> XState {
        XState {
            cols,
            rows,
            app_cursor: false,
            origin: false,
            wrap: true,
            reverse_wrap: false,
            blink_option: true,
            cursor_hidden: false,
            app_keypad: false,
            insert: false,
            convert_eol: false,
            send_focus: false,
            bracketed: false,
            sync: false,
            mouse: Mouse::None,
            encoding: Encoding::Default,
            cursor_style: None,
            style_option: 2,
            alt: false,
            alt_by: 0,
            charsets: [b'B'; 4],
            gl: 0,
            charset: b'B',
            protected: false,
            saved_charset: [b'B'; 2],
            saved_protected: [false; 2],
            normal: Buf::new(cols, rows),
            alt_buf: Buf::new(cols, rows),
        }
    }

    pub fn active(&mut self) -> &mut Buf {
        if self.alt {
            &mut self.alt_buf
        } else {
            &mut self.normal
        }
    }

    pub fn active_ref(&self) -> &Buf {
        if self.alt {
            &self.alt_buf
        } else {
            &self.normal
        }
    }

    /// RIS: `Terminal.reset` makes everything anew, but for the page's options it doesn't touch.
    pub fn full_reset(&mut self) {
        let (blink, eol, style) = (self.blink_option, self.convert_eol, self.style_option);
        *self = XState::new(self.cols, self.rows);
        self.blink_option = blink;
        self.convert_eol = eol;
        self.style_option = style;
    }

    /// DECSTR: `InputHandler.softReset`.
    pub fn soft_reset(&mut self) {
        self.cursor_hidden = false;
        let rows = self.rows;
        let buf = self.active();
        buf.top = 0;
        buf.bottom = rows.saturating_sub(1);
        // `CoreService.reset`: the DEC private modes and the insert mode.
        self.app_cursor = false;
        self.app_keypad = false;
        self.origin = false;
        self.reverse_wrap = false;
        self.wrap = true;
        self.bracketed = false;
        self.send_focus = false;
        self.sync = false;
        self.cursor_style = None;
        self.insert = false;
        // `CharsetService.reset`, the pen anew, and what DECSC saved with them.
        self.charsets = [b'B'; 4];
        self.gl = 0;
        self.charset = b'B';
        self.protected = false;
        let buffer = self.alt as usize;
        self.saved_charset[buffer] = b'B';
        self.saved_protected[buffer] = false;
    }

    /// DECSC (`InputHandler.saveCursor`), of what this state holds: the character set in use and
    /// the pen's protection, into the active buffer.
    pub fn save_cursor(&mut self) {
        let buffer = self.alt as usize;
        self.saved_charset[buffer] = self.charset;
        self.saved_protected[buffer] = self.protected;
    }

    /// DECRC (`InputHandler.restoreCursor`).
    pub fn restore_cursor(&mut self) {
        let buffer = self.alt as usize;
        self.charset = self.saved_charset[buffer];
        self.protected = self.saved_protected[buffer];
    }

    /// SI, SO, LS2, LS3: `CharsetService.setgLevel`.
    pub fn shift(&mut self, g: u8) {
        self.gl = g;
        self.charset = self.charsets[g as usize];
    }

    /// DECSCA.
    pub fn select_protected(&mut self, param: u16) {
        match param {
            1 => self.protected = true,
            0 | 2 => self.protected = false,
            _ => {}
        }
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        for buf in [&mut self.normal, &mut self.alt_buf] {
            buf.top = 0;
            buf.bottom = rows.saturating_sub(1);
        }
        self.cols = cols;
        self.rows = rows;
        self.normal.setup_tabs(Some(cols), cols);
        self.alt_buf.setup_tabs(Some(cols), cols);
    }

    /// The alternate buffer is entered: it starts clear, with its own tabs and region anew
    /// (`BufferSet.activateNormalBuffer` cleared it when it was last left).
    pub fn enter_alt(&mut self, by: u16) {
        if !self.alt {
            // What DECSC saved in it stays from its last use, as `Buffer.clear` leaves it.
            self.alt_buf = Buf::new(self.cols, self.rows);
            self.alt = true;
            self.alt_by = by;
        }
    }

    pub fn leave_alt(&mut self) {
        self.alt = false;
        self.alt_by = 0;
    }

    pub fn set_private(&mut self, mode: u16, on: bool) {
        match (mode, on) {
            (1, _) => self.app_cursor = on,
            (2, true) => {
                self.charsets = [b'B'; 4];
                self.charset = b'B';
            }
            (6, _) => self.origin = on,
            (7, _) => self.wrap = on,
            (12, _) => self.blink_option = on,
            (25, _) => self.cursor_hidden = !on,
            (45, _) => self.reverse_wrap = on,
            (66, _) => self.app_keypad = on,
            (9, true) => self.mouse = Mouse::X10,
            (1000, true) => self.mouse = Mouse::Vt200,
            (1002, true) => self.mouse = Mouse::Drag,
            (1003, true) => self.mouse = Mouse::Any,
            (9 | 1000 | 1002 | 1003, false) => self.mouse = Mouse::None,
            (1004, _) => self.send_focus = on,
            (1006, true) => self.encoding = Encoding::Sgr,
            (1016, true) => self.encoding = Encoding::SgrPixels,
            (1006 | 1016, false) => self.encoding = Encoding::Default,
            (1048, true) => self.save_cursor(),
            (1048, false) => self.restore_cursor(),
            (1049, true) => {
                self.save_cursor();
                self.enter_alt(mode);
            }
            (1049, false) => {
                self.leave_alt();
                self.restore_cursor();
            }
            (47 | 1047, true) => self.enter_alt(mode),
            (47 | 1047, false) => self.leave_alt(),
            (2004, _) => self.bracketed = on,
            (2026, _) => self.sync = on,
            _ => {}
        }
    }

    pub fn set_ansi(&mut self, mode: u16, on: bool) {
        match mode {
            4 => self.insert = on,
            20 => self.convert_eol = on,
            _ => {}
        }
    }

    /// DECSTBM: `InputHandler.setScrollRegion`; whether it took (the cursor then goes home).
    pub fn set_region(&mut self, params: &[u16], count: usize) -> bool {
        let rows = self.rows;
        let top = match params.first() {
            Some(&t) if t > 0 => t,
            _ => 1,
        };
        let mut bottom = params.get(1).copied().unwrap_or(0);
        if count < 2 || bottom > rows || bottom == 0 {
            bottom = rows;
        }
        if bottom > top {
            let buf = self.active();
            buf.top = top - 1;
            buf.bottom = bottom - 1;
            true
        } else {
            false
        }
    }

    pub fn tab_set(&mut self, x: u16) {
        self.active().tabs.insert(x);
    }

    pub fn tab_clear(&mut self, param: u16, x: u16) {
        match param {
            0 => {
                self.active().tabs.remove(&x);
            }
            3 => self.active().tabs.clear(),
            _ => {}
        }
    }

    /// SCS: `InputHandler.selectCharset` (`/` is let be, as there).
    pub fn designate(&mut self, inter: u8, fin: u8) {
        let g = match inter {
            b'(' => 0,
            b')' | b'-' => 1,
            b'*' | b'.' => 2,
            b'+' => 3,
            _ => return,
        };
        self.charsets[g] = fin;
        if g == self.gl as usize {
            self.charset = fin;
        }
    }

    pub fn cursor_style(&mut self, param: u16) {
        self.cursor_style = match param {
            0 => None,
            1 | 2 => Some((2, param % 2 == 1)),
            3 | 4 => Some((4, param % 2 == 1)),
            5 | 6 => Some((6, param % 2 == 1)),
            _ => self.cursor_style,
        };
    }

    /// DECRQM, as `InputHandler.requestMode` answers it.
    pub fn request_mode(&self, mode: u16, ansi: bool) -> String {
        const NOT: u8 = 0;
        const SET: u8 = 1;
        const RESET: u8 = 2;
        const PERM_SET: u8 = 3;
        const PERM_RESET: u8 = 4;
        let b = |on: bool| if on { SET } else { RESET };
        let value = if ansi {
            match mode {
                2 => PERM_RESET,
                4 => b(self.insert),
                12 => PERM_SET,
                20 => b(self.convert_eol),
                _ => NOT,
            }
        } else {
            match mode {
                1 => b(self.app_cursor),
                6 => b(self.origin),
                7 => b(self.wrap),
                8 => PERM_SET,
                9 => b(self.mouse == Mouse::X10),
                12 => b(self.blink_option),
                25 => b(!self.cursor_hidden),
                45 => b(self.reverse_wrap),
                66 => b(self.app_keypad),
                67 => PERM_RESET,
                1000 => b(self.mouse == Mouse::Vt200),
                1002 => b(self.mouse == Mouse::Drag),
                1003 => b(self.mouse == Mouse::Any),
                1004 => b(self.send_focus),
                1005 | 1015 => PERM_RESET,
                1006 => b(self.encoding == Encoding::Sgr),
                1016 => b(self.encoding == Encoding::SgrPixels),
                1048 => SET,
                47 | 1047 | 1049 => b(self.alt),
                2004 => b(self.bracketed),
                2026 => b(self.sync),
                _ => NOT,
            }
        };
        format!("\x1b[{}{mode};{value}$y", if ansi { "" } else { "?" })
    }

    /// DECRQSS, as `InputHandler.requestStatusString` answers it.
    pub fn request_status(&self, data: &[u8]) -> String {
        let body = match data {
            b"\"q" => format!("P1$r{}\"q", self.protected as u8),
            b"\"p" => "P1$r61;1\"p".to_string(),
            b"r" => {
                let buf = self.active_ref();
                format!("P1$r{};{}r", buf.top + 1, buf.bottom + 1)
            }
            b"m" => "P1$r0m".to_string(),
            b" q" => format!("P1$r{} q", self.style_option - self.blink_option as u8),
            _ => "P0$r".to_string(),
        };
        format!("\x1b{body}\x1b\\")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Tab stops set up for the widest size a u16 names must end: a wrap of the step looped for ever.
    #[test]
    fn tab_stops_end_at_any_width() {
        let buf = Buf::new(u16::MAX, 1);
        assert_eq!(buf.tabs.last(), Some(&(u16::MAX - u16::MAX % TAB_WIDTH)));
    }
}
