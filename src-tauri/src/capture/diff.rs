//! What changed between two pictures of a page: a few boxes around it, in the later picture's
//! pixels. Text drawn a hair apart is no change, and a page that grew is told by what was put in,
//! not by all that moved down under it.

use serde::{Deserialize, Serialize};

/// A colour is another one past this, of 255.
const APART: u8 = 28;
/// The squares changed pixels are counted in.
const CELL: usize = 16;
/// A square with fewer than this is noise.
const ENOUGH: u32 = 4;
/// Two boxes closer than this many squares are one.
const NEAR: usize = 2;
/// The most boxes told: past it the nearest ones join.
const MOST: usize = 8;

/// A picture's pixels, four bytes each.
pub struct Pixels {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Region {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Pixels {
    pub fn from_png(png: &[u8]) -> Option<Self> {
        let mut decoder = png::Decoder::new(std::io::Cursor::new(png));
        decoder.set_transformations(png::Transformations::normalize_to_color8() | png::Transformations::ALPHA);
        let mut reader = decoder.read_info().ok()?;
        let mut bytes = vec![0; reader.output_buffer_size()?];
        let info = reader.next_frame(&mut bytes).ok()?;
        let (width, height) = (info.width as usize, info.height as usize);
        let rgba = match info.color_type {
            png::ColorType::Rgba => bytes,
            png::ColorType::GrayscaleAlpha => bytes.as_chunks::<2>().0.iter().flat_map(|pixel| [pixel[0], pixel[0], pixel[0], pixel[1]]).collect(),
            _ => return None,
        };
        (rgba.len() >= width * height * 4).then_some(Self { width, height, rgba })
    }

    fn row(&self, y: usize) -> &[u8] {
        &self.rgba[y * self.width * 4..(y + 1) * self.width * 4]
    }

    fn at(&self, x: usize, y: usize) -> [u8; 3] {
        let at = (y * self.width + x) * 4;
        [self.rgba[at], self.rgba[at + 1], self.rgba[at + 2]]
    }
}

fn alike(a: [u8; 3], b: [u8; 3]) -> bool {
    a.iter().zip(b).all(|(a, b)| a.abs_diff(b) <= APART)
}

/// Whether `colour` is somewhere in the nine pixels around (x, y): an edge drawn a hair apart has
/// its colour next door.
fn around(pixels: &Pixels, x: usize, y: usize, colour: [u8; 3]) -> bool {
    (y.saturating_sub(1)..=(y + 1).min(pixels.height - 1)).any(|y| (x.saturating_sub(1)..=(x + 1).min(pixels.width - 1)).any(|x| alike(pixels.at(x, y), colour)))
}

fn rows_alike(a: &Pixels, ay: usize, b: &Pixels, by: usize) -> bool {
    let (a, b) = (a.row(ay), b.row(by));
    a == b || a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0).all(|(a, b)| alike([a[0], a[1], a[2]], [b[0], b[1], b[2]]))
}

/// The boxes around what `after` has other than `before`. None: the two can't be laid over each
/// other, being of different widths.
pub fn changes(before: &Pixels, after: &Pixels) -> Option<Vec<Region>> {
    if before.width != after.width || after.width == 0 {
        return None;
    }
    // Of two heights, what is alike from the foot up only moved.
    let foot = if before.height == after.height {
        0
    } else {
        let least = before.height.min(after.height);
        let head = (0..least).take_while(|y| rows_alike(before, *y, after, *y)).count();
        (0..least - head).take_while(|up| rows_alike(before, before.height - 1 - up, after, after.height - 1 - up)).count()
    };
    let end = after.height - foot;
    let before_end = before.height - foot;

    let columns = after.width.div_ceil(CELL);
    let rows = after.height.div_ceil(CELL);
    let mut counts = vec![0u32; columns * rows];
    for y in 0..end {
        let stood = y < before_end;
        if stood && before.row(y) == after.row(y) {
            continue;
        }
        for x in 0..after.width {
            let other = !stood || {
                let (was, is) = (before.at(x, y), after.at(x, y));
                !alike(was, is) && (!around(before, x, y, is) || !around(after, x, y, was))
            };
            if other {
                counts[(y / CELL) * columns + x / CELL] += 1;
            }
        }
    }
    // What was taken out leaves nothing to frame but where it stood.
    if before_end > end && counts.iter().all(|count| *count < ENOUGH) {
        let y = end.min(after.height.saturating_sub(1));
        counts[(y / CELL) * columns..(y / CELL + 1) * columns].fill(ENOUGH);
    }

    // Boxes in squares: left, top, right and bottom, the last two included.
    let mut boxes: Vec<[usize; 4]> = Vec::new();
    let mut seen = vec![false; counts.len()];
    for start in 0..counts.len() {
        if seen[start] || counts[start] < ENOUGH {
            continue;
        }
        let mut found = [start % columns, start / columns, start % columns, start / columns];
        let mut next = vec![start];
        seen[start] = true;
        while let Some(cell) = next.pop() {
            let (x, y) = (cell % columns, cell / columns);
            found = [found[0].min(x), found[1].min(y), found[2].max(x), found[3].max(y)];
            for y in y.saturating_sub(NEAR)..=(y + NEAR).min(rows - 1) {
                for x in x.saturating_sub(NEAR)..=(x + NEAR).min(columns - 1) {
                    let cell = y * columns + x;
                    if !seen[cell] && counts[cell] >= ENOUGH {
                        seen[cell] = true;
                        next.push(cell);
                    }
                }
            }
        }
        boxes.push(found);
    }
    join(&mut boxes);

    let (cell, width, height) = (CELL as u32, after.width as u32, after.height as u32);
    let mut found: Vec<Region> = boxes
        .into_iter()
        .map(|[left, top, right, bottom]| {
            let (x, y) = (left as u32 * cell, top as u32 * cell);
            Region { x, y, w: ((right as u32 + 1) * cell).min(width) - x, h: ((bottom as u32 + 1) * cell).min(height) - y }
        })
        .collect();
    found.sort_by_key(|region| (region.y, region.x));
    Some(found)
}

/// Joins the boxes that lie over each other, then the nearest ones until `MOST` are left.
fn join(boxes: &mut Vec<[usize; 4]>) {
    let gap = |a: &[usize; 4], b: &[usize; 4]| {
        let across = a[0].max(b[0]).saturating_sub(a[2].min(b[2]));
        let down = a[1].max(b[1]).saturating_sub(a[3].min(b[3]));
        across + down
    };
    loop {
        // Far too many to weigh each pair of: the whole of it changed.
        if boxes.len() > 400 {
            let all = boxes.iter().fold(boxes[0], |all, one| [all[0].min(one[0]), all[1].min(one[1]), all[2].max(one[2]), all[3].max(one[3])]);
            *boxes = vec![all];
        }
        let nearest = (0..boxes.len()).flat_map(|a| (a + 1..boxes.len()).map(move |b| (a, b))).min_by_key(|(a, b)| gap(&boxes[*a], &boxes[*b]));
        let Some((a, b)) = nearest.filter(|(a, b)| boxes.len() > MOST || gap(&boxes[*a], &boxes[*b]) == 0) else {
            return;
        };
        let other = boxes.swap_remove(b);
        let one = &mut boxes[a];
        *one = [one[0].min(other[0]), one[1].min(other[1]), one[2].max(other[2]), one[3].max(other[3])];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(height: usize, blocks: &[(usize, usize, usize, usize)]) -> Pixels {
        let mut rgba = vec![255; 320 * height * 4];
        for (left, top, width, tall) in blocks {
            for y in *top..top + tall {
                for x in *left..left + width {
                    rgba[(y * 320 + x) * 4..(y * 320 + x) * 4 + 3].copy_from_slice(&[20, 60, 160]);
                }
            }
        }
        Pixels { width: 320, height, rgba }
    }

    // A comparison that misses a change, or cries at every page, is believed all the same.
    #[test]
    fn frames_what_changed_and_not_what_moved_down() {
        let before = page(400, &[(16, 16, 64, 32), (16, 300, 64, 32)]);
        assert_eq!(changes(&before, &before), Some(Vec::new()));
        // An edge a pixel off is the same page.
        assert_eq!(changes(&before, &page(400, &[(16, 16, 65, 32), (16, 300, 64, 32)])), Some(Vec::new()));
        // One more block.
        let more = changes(&before, &page(400, &[(16, 16, 64, 32), (160, 160, 32, 32), (16, 300, 64, 32)]));
        assert_eq!(more, Some(vec![Region { x: 160, y: 160, w: 32, h: 32 }]));
        // Eighty rows put in: the block under them moved, and isn't framed.
        let grown = changes(&before, &page(480, &[(16, 16, 64, 32), (16, 100, 64, 48), (16, 380, 64, 32)])).expect("same width");
        assert!(!grown.is_empty() && grown.iter().all(|found| found.y + found.h <= 380), "{grown:?}");
    }
}
