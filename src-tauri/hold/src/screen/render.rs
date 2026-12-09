//! Cells as escape sequences: a screen to be drawn on a fresh terminal, and the scrollback's rows
//! as logical lines with their colours.

use std::fmt::Write as _;

use alacritty_terminal::grid::{Dimensions, Grid};
use alacritty_terminal::index::{Column, Line};
use alacritty_terminal::term::cell::{Cell, Flags, Hyperlink};
use alacritty_terminal::vte::ansi::{Color, NamedColor};

const STYLE: Flags = Flags::BOLD
    .union(Flags::DIM)
    .union(Flags::ITALIC)
    .union(Flags::ALL_UNDERLINES)
    .union(Flags::INVERSE)
    .union(Flags::HIDDEN)
    .union(Flags::STRIKEOUT);

/// A cell's look, as SGR sets it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Look {
    fg: Color,
    bg: Color,
    flags: Flags,
    underline: Option<Color>,
}

impl Default for Look {
    fn default() -> Self {
        Look {
            fg: Color::Named(NamedColor::Foreground),
            bg: Color::Named(NamedColor::Background),
            flags: Flags::empty(),
            underline: None,
        }
    }
}

impl Look {
    pub fn of(cell: &Cell) -> Look {
        Look { fg: cell.fg, bg: cell.bg, flags: cell.flags & STYLE, underline: cell.underline_color() }
    }

    pub fn is_default(&self) -> bool {
        *self == Look::default()
    }

    /// Whether a blank cell of this look shows on a fresh terminal.
    fn shows_when_blank(&self) -> bool {
        !matches!(self.bg, Color::Named(NamedColor::Background))
            || self.flags.intersects(Flags::INVERSE | Flags::ALL_UNDERLINES | Flags::STRIKEOUT)
    }

    fn color(out: &mut String, color: Color, base: u8, bright: u8, extended: u8) {
        match color {
            Color::Named(named) => {
                let n = named as usize;
                if n < 8 {
                    let _ = write!(out, ";{}", base as usize + n);
                } else if n < 16 {
                    let _ = write!(out, ";{}", bright as usize + n - 8);
                }
            }
            Color::Indexed(i) => {
                let _ = write!(out, ";{extended};5;{i}");
            }
            Color::Spec(rgb) => {
                let _ = write!(out, ";{extended};2;{};{};{}", rgb.r, rgb.g, rgb.b);
            }
        }
    }

    /// The SGR that sets this look from any other.
    pub fn sgr(&self, out: &mut String) {
        out.push_str("\x1b[0");
        let f = self.flags;
        if f.contains(Flags::BOLD) {
            out.push_str(";1");
        }
        if f.contains(Flags::DIM) {
            out.push_str(";2");
        }
        if f.contains(Flags::ITALIC) {
            out.push_str(";3");
        }
        if f.contains(Flags::DOUBLE_UNDERLINE) {
            out.push_str(";4:2");
        } else if f.contains(Flags::UNDERCURL) {
            out.push_str(";4:3");
        } else if f.contains(Flags::DOTTED_UNDERLINE) {
            out.push_str(";4:4");
        } else if f.contains(Flags::DASHED_UNDERLINE) {
            out.push_str(";4:5");
        } else if f.contains(Flags::UNDERLINE) {
            out.push_str(";4");
        }
        if f.contains(Flags::INVERSE) {
            out.push_str(";7");
        }
        if f.contains(Flags::HIDDEN) {
            out.push_str(";8");
        }
        if f.contains(Flags::STRIKEOUT) {
            out.push_str(";9");
        }
        Look::color(out, self.fg, 30, 90, 38);
        Look::color(out, self.bg, 40, 100, 48);
        if let Some(color) = self.underline {
            Look::color(out, color, 30, 90, 58);
        }
        out.push('m');
    }
}

/// What has been written so far: the look and link in force, to write only changes.
#[derive(Default)]
pub struct Pen {
    look: Look,
    link: Option<Hyperlink>,
}

impl Pen {
    pub fn to(&mut self, out: &mut String, look: &Look, link: Option<Hyperlink>) {
        if *look != self.look {
            look.sgr(out);
            self.look = look.clone();
        }
        if link != self.link {
            match &link {
                Some(link) => {
                    // An id alacritty made up for a link that had none is not the link's.
                    let id = Some(link.id()).filter(|id| !id.ends_with("_alacritty"));
                    let id = id.map(|id| format!("id={id}")).unwrap_or_default();
                    let _ = write!(out, "\x1b]8;{id};{}\x1b\\", link.uri());
                }
                None => out.push_str("\x1b]8;;\x1b\\"),
            }
            self.link = link;
        }
    }

    /// Back to the plain look with no link open.
    pub fn plain(&mut self, out: &mut String) {
        self.to(out, &Look::default(), None);
    }
}

/// Whether a row goes on in the next one.
pub fn wrapped(grid: &Grid<Cell>, line: Line) -> bool {
    let cols = grid.columns();
    cols > 0 && grid[line][Column(cols - 1)].flags.contains(Flags::WRAPLINE)
}

/// A cell's character as a terminal shows it: alacritty keeps a tab's `\t` in the cell it
/// started from, which xterm.js leaves empty.
pub(crate) fn shown(cell: &Cell) -> char {
    match cell.c {
        '\0' | '\t' => ' ',
        c => c,
    }
}

fn blank(cell: &Cell) -> bool {
    shown(cell) == ' '
        && cell.extra.is_none()
        && !Look::of(cell).shows_when_blank()
}

/// Writes a row's cells: all of them when `whole` (a row that wraps on keeps its trailing blanks),
/// else up to its last cell that shows.
pub fn row(out: &mut String, pen: &mut Pen, grid: &Grid<Cell>, line: Line, whole: bool) {
    let cols = grid.columns();
    let cells = &grid[line];
    let end = if whole {
        cols
    } else {
        (0..cols).rev().find(|&x| !blank(&cells[Column(x)])).map_or(0, |x| x + 1)
    };
    for x in 0..end {
        let cell = &cells[Column(x)];
        if cell.flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
            continue;
        }
        pen.to(out, &Look::of(cell), cell.hyperlink());
        out.push(shown(cell));
        if let Some(marks) = cell.zerowidth() {
            out.extend(marks.iter());
        }
    }
}

/// The screen's rows from the top, for a fresh terminal of the grid's size with its cursor at the
/// top left: each row placed by CUP but for a row that goes on from the one above, which the
/// terminal's own wrap reaches, so that it keeps the two joined.
pub fn screen(out: &mut String, pen: &mut Pen, grid: &Grid<Cell>) {
    let lines = grid.screen_lines();
    let mut joined = false;
    for y in 0..lines {
        let line = Line(y as i32);
        let wraps = wrapped(grid, line) && y + 1 < lines;
        if !joined {
            let _ = write!(out, "\x1b[{};1H", y + 1);
        }
        row(out, pen, grid, line, wraps);
        joined = wraps;
    }
}

/// One cell written again where it is, which puts a terminal's cursor in its pending wrap after
/// the last column (the cursor is placed on the cell first).
pub fn cell_again(out: &mut String, pen: &mut Pen, cell: &Cell) {
    pen.to(out, &Look::of(cell), cell.hyperlink());
    out.push(shown(cell));
    if let Some(marks) = cell.zerowidth() {
        out.extend(marks.iter());
    }
}
