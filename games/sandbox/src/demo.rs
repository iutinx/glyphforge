//! The demo picture: a cell buffer drawn with the baked glyphs.
//!
//! The picture is the proof that the whole path works: the font was
//! rasterised into an atlas, the atlas was written to disk, and now the
//! cells are drawn with the glyphs that came out of it.

use gf_cellgrid::atlas::GlyphTable;
use gf_cellgrid::buffer::CellBuffer;
use gf_cellgrid::cell::{Cell, CellFlags};
use gf_cellgrid::color::Rgba8;

/// The width of the picture, in cells.
const WIDTH: usize = 40;

/// The lines of the picture.
fn lines() -> Vec<String> {
    vec![
        format!("╔{}╗", "═".repeat(WIDTH - 2)),
        format!("║ {:<width$} ║", "Glyphforge cell grid", width = WIDTH - 4),
        format!(
            "║ {:<width$} ║",
            "16 bytes per cell, one glyph",
            width = WIDTH - 4
        ),
        format!(
            "║ {:<width$} ║",
            "Iosevka Term, with Unifont behind it",
            width = WIDTH - 4
        ),
        format!("║ {:<width$} ║", "▀▄█▓▒░ ⠿⠟", width = WIDTH - 4),
        format!("╚{}╝", "═".repeat(WIDTH - 2)),
    ]
}

/// Builds the picture, with the glyphs of the atlas.
#[must_use]
pub fn demo(table: &GlyphTable) -> CellBuffer {
    let lines = lines();
    let width = u32::try_from(
        lines
            .iter()
            .map(|line| line.chars().count())
            .max()
            .unwrap_or(0),
    )
    .unwrap_or(0);
    let height = u32::try_from(lines.len()).unwrap_or(0);

    let mut buffer = CellBuffer::new(width, height);
    for (row, line) in lines.iter().enumerate() {
        for (column, ch) in line.chars().enumerate() {
            let x = u32::try_from(column).unwrap_or(0);
            let y = u32::try_from(row).unwrap_or(0);

            // The table maps a character to its glyph; the cell holds the
            // index of that glyph.
            let glyph = table.lookup_or_fallback(ch).map_or(0, |entry| entry.index);

            buffer.set_cell(
                x,
                y,
                Cell {
                    glyph,
                    fg: Rgba8::new(220, 220, 220, 255),
                    bg: Rgba8::new(20, 20, 30, 255),
                    flags: CellFlags::default(),
                },
            );
        }
    }

    buffer
}
