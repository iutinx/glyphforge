//! The golden helpers.
//!
//! The cells of a picture are compared as text, so that a difference is
//! a difference in the file and can be read (docs/architecture.md 15.2).

use std::fmt::Write;

use gf_cellgrid::atlas::GlyphTable;
use gf_cellgrid::buffer::CellBuffer;
use gf_cellgrid::snapshot::to_text;

/// The text of a cell buffer: the picture as characters.
///
/// This is the golden form of a picture: the characters of the cells,
/// one after the other.
#[must_use]
pub fn cells_text(buffer: &CellBuffer, table: &GlyphTable) -> String {
    to_text(buffer, table)
}

/// Whether two cell buffers hold the same cells.
#[must_use]
pub fn same_cells(one: &CellBuffer, other: &CellBuffer, table: &GlyphTable) -> bool {
    cells_text(one, table) == cells_text(other, table)
}

/// The difference between two cell buffers, as text.
///
/// The difference is the first line that is not the same, with the two
/// lines beside it — enough to see what went wrong.
#[must_use]
pub fn difference(one: &CellBuffer, other: &CellBuffer, table: &GlyphTable) -> Option<String> {
    let one = cells_text(one, table);
    let other = cells_text(other, table);
    if one == other {
        return None;
    }

    let mut report = String::new();
    for (number, (left, right)) in one.lines().zip(other.lines()).enumerate() {
        if left != right {
            let _ = writeln!(report, "line {number}:\n  {left}\n  {right}");
            break;
        }
    }
    Some(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    use gf_cellgrid::cell::{Cell, CellFlags};
    use gf_cellgrid::color::Rgba8;

    /// A buffer with one cell in it.
    fn buffer(glyph: u32) -> CellBuffer {
        let mut buffer = CellBuffer::new(2, 1);
        buffer.set_cell(
            0,
            0,
            Cell {
                glyph,
                fg: Rgba8::new(255, 255, 255, 255),
                bg: Rgba8::new(0, 0, 0, 255),
                flags: CellFlags::default(),
            },
        );
        buffer
    }

    /// A table with two characters.
    fn table() -> GlyphTable {
        let mut table = GlyphTable::new();
        table.insert('a', gf_cellgrid::atlas::GlyphEntry { index: 1, cells: 1 });
        table.insert('b', gf_cellgrid::atlas::GlyphEntry { index: 2, cells: 1 });
        table
    }

    #[test]
    fn the_same_cells_are_the_same_text() {
        let table = table();
        assert!(same_cells(&buffer(1), &buffer(1), &table));
        assert!(difference(&buffer(1), &buffer(1), &table).is_none());
    }

    #[test]
    fn the_difference_says_where_it_is() {
        let table = table();
        let difference = difference(&buffer(1), &buffer(2), &table).expect("there is one");
        assert!(difference.contains("line 0"));
    }
}
