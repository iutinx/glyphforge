//! Text snapshots: a cell buffer as text.
//!
//! Because the product *is* a grid of characters, a buffer can be written
//! out as text and compared with a golden file, with no GPU and no image
//! (docs/architecture.md 15.2). The colours are a second snapshot, as a
//! compact grid of palette letters.

use std::collections::BTreeMap;

use crate::atlas::GlyphTable;
use crate::buffer::CellBuffer;
use crate::cell::{Cell, CellFlags};
use crate::color::Rgba8;

/// The buffer as text, one character per cell.
///
/// A cell whose glyph the table does not know is written as a question mark,
/// so that a missing glyph is visible in the snapshot.
#[must_use]
pub fn to_text(buffer: &CellBuffer, table: &GlyphTable) -> String {
    let reverse = reverse_table(table);
    let mut text = String::with_capacity((buffer.width() * buffer.height()) as usize);
    for y in 0..buffer.height() {
        for x in 0..buffer.width() {
            let Some(cell) = buffer.get(x, y) else {
                text.push(' ');
                continue;
            };
            let glyph = cell.glyph;
            text.push(
                reverse
                    .get(&glyph)
                    .copied()
                    .unwrap_or(if glyph == 0 { ' ' } else { '?' }),
            );
        }
        if y + 1 < buffer.height() {
            text.push('\n');
        }
    }
    text
}

/// The buffer as a grid of palette letters.
///
/// Every distinct pair of colours gets a letter, so the snapshot shows
/// where the colours change without carrying the colours themselves.
#[must_use]
pub fn to_colour_text(buffer: &CellBuffer) -> String {
    let mut palette: BTreeMap<(u32, u32), char> = BTreeMap::new();
    let mut text = String::with_capacity((buffer.width() * buffer.height()) as usize);

    for y in 0..buffer.height() {
        for x in 0..buffer.width() {
            let Some(cell) = buffer.get(x, y) else {
                text.push(' ');
                continue;
            };
            let cell = Cell::from_gpu(cell);
            let (background, foreground) = if cell.flags.contains(CellFlags::INVERT) {
                (cell.fg, cell.bg)
            } else {
                (cell.bg, cell.fg)
            };
            let key = (background.pack(), foreground.pack());
            let next = palette.len();
            let letter = *palette.entry(key).or_insert_with(|| palette_letter(next));
            text.push(letter);
        }
        if y + 1 < buffer.height() {
            text.push('\n');
        }
    }
    text
}

/// The letter for a palette entry.
///
/// The first entries get the letters and digits, so that a snapshot reads
/// like a picture.
fn palette_letter(index: usize) -> char {
    const ALPHABET: &[u8] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    ALPHABET.get(index).copied().map_or('#', char::from)
}

/// The glyph index to character map, the other way round.
fn reverse_table(table: &GlyphTable) -> BTreeMap<u32, char> {
    table.iter().map(|(ch, entry)| (entry.index, ch)).collect()
}

/// The colour of a cell, for the snapshots.
#[must_use]
pub fn cell_colours(buffer: &CellBuffer, x: u32, y: u32) -> Option<(Rgba8, Rgba8)> {
    let cell = buffer.get(x, y)?;
    let cell = Cell::from_gpu(cell);
    Some((cell.bg, cell.fg))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cell::Cell;

    #[test]
    fn a_buffer_is_written_out_as_text() {
        let mut buffer = CellBuffer::new(3, 2);
        let mut table = GlyphTable::new();
        table.insert('a', crate::atlas::GlyphEntry { index: 1, cells: 1 });
        table.insert('b', crate::atlas::GlyphEntry { index: 2, cells: 1 });

        buffer.set_cell(
            0,
            0,
            Cell {
                glyph: 1,
                ..Cell::default()
            },
        );
        buffer.set_cell(
            1,
            0,
            Cell {
                glyph: 2,
                ..Cell::default()
            },
        );
        buffer.set_cell(
            2,
            0,
            Cell {
                glyph: 1,
                ..Cell::default()
            },
        );
        buffer.set_cell(
            0,
            1,
            Cell {
                glyph: 2,
                ..Cell::default()
            },
        );
        buffer.set_cell(
            1,
            1,
            Cell {
                glyph: 1,
                ..Cell::default()
            },
        );
        buffer.set_cell(
            2,
            1,
            Cell {
                glyph: 2,
                ..Cell::default()
            },
        );

        assert_eq!(to_text(&buffer, &table), "aba\nbab");
    }

    #[test]
    fn a_glyph_the_table_does_not_know_is_visible() {
        let mut buffer = CellBuffer::new(2, 1);
        buffer.set_cell(
            0,
            0,
            Cell {
                glyph: 5,
                ..Cell::default()
            },
        );
        buffer.set_cell(
            1,
            0,
            Cell {
                glyph: 0,
                ..Cell::default()
            },
        );

        assert_eq!(to_text(&buffer, &GlyphTable::new()), "? ");
    }

    #[test]
    fn the_colour_snapshot_is_a_grid_of_letters() {
        let mut buffer = CellBuffer::new(2, 2);
        buffer.set_cell(
            0,
            0,
            Cell {
                bg: Rgba8::new(1, 1, 1, 255),
                fg: Rgba8::new(2, 2, 2, 255),
                ..Cell::default()
            },
        );
        buffer.set_cell(
            1,
            0,
            Cell {
                bg: Rgba8::new(3, 3, 3, 255),
                fg: Rgba8::new(4, 4, 4, 255),
                ..Cell::default()
            },
        );
        buffer.set_cell(
            0,
            1,
            Cell {
                bg: Rgba8::new(1, 1, 1, 255),
                fg: Rgba8::new(2, 2, 2, 255),
                ..Cell::default()
            },
        );
        buffer.set_cell(
            1,
            1,
            Cell {
                bg: Rgba8::new(1, 1, 1, 255),
                fg: Rgba8::new(2, 2, 2, 255),
                ..Cell::default()
            },
        );

        assert_eq!(to_colour_text(&buffer), "01\n00");
    }
}
