//! The demo picture: a cell buffer drawn with the baked glyphs.
//!
//! The picture is the proof that the whole path works: the font was
//! rasterised into an atlas, the atlas was written to disk, and now the
//! cells are drawn with the glyphs that came out of it.
//!
//! The world can be bigger than the window. The world is the whole
//! buffer of cells, and the window shows the top left corner of it, so a
//! world of sixty-five thousand cells can be held and uploaded while the
//! screen shows the part of it that fits (docs/architecture.md 8.7).

use gf_cellgrid::atlas::GlyphTable;
use gf_cellgrid::buffer::CellBuffer;
use gf_cellgrid::cell::{Cell, CellFlags};
use gf_cellgrid::color::Rgba8;
use gf_core::glam::UVec2;

use crate::look::Look;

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

/// Builds the picture for a world, with the frame in the middle of the
/// part the window shows, and the reading of the frame at the top.
///
/// The world is the whole buffer of cells; the visible part is the top
/// left corner of it, which is what the window shows.
///
/// The picture moves: the spark walks along the bottom of the frame, so
/// the buffer is different in every frame, which is what the acceptance
/// of milestone 1 asks for (docs/architecture.md 17).
#[must_use]
pub fn demo(
    table: &GlyphTable,
    look: &Look,
    world: UVec2,
    visible: UVec2,
    frame: u32,
    reading: &str,
) -> CellBuffer {
    let mut buffer = CellBuffer::new(world.x, world.y);
    fill(&mut buffer, table, look.background);

    // The reading of the frame, at the top of the visible part.
    write(
        &mut buffer,
        table,
        1,
        0,
        reading,
        look.foreground,
        look.background,
    );

    // The picture, in the middle of the visible part.
    let lines = lines();
    let height = u32::try_from(lines.len()).unwrap_or(0);
    let top = visible.y.saturating_sub(height) / 2;
    let left = visible.x.saturating_sub(u32::try_from(WIDTH).unwrap_or(0)) / 2;

    for (row, line) in lines.iter().enumerate() {
        let y = top + u32::try_from(row).unwrap_or(0);
        write(
            &mut buffer,
            table,
            left,
            y,
            line,
            look.frame,
            look.background,
        );
    }

    // The spark, walking along the bottom of the frame.
    let spark_x = left + 1 + frame % u32::try_from(WIDTH - 2).unwrap_or(1);
    let spark_y = top + height.saturating_sub(1);
    write(
        &mut buffer,
        table,
        spark_x,
        spark_y,
        "█",
        look.spark,
        look.background,
    );

    buffer
}

/// Builds the buffer of a view of the world: the reading at the top,
/// and nothing else.
///
/// The window shows a target of the G-buffer, and the cells sit over it
/// as the reading of the frame. Every cell of the buffer but the
/// reading's row is empty, and an empty cell lets what is under it show
/// through (docs/architecture.md 8.6).
#[must_use]
pub fn reading_only(table: &GlyphTable, look: &Look, world: UVec2, reading: &str) -> CellBuffer {
    let mut buffer = CellBuffer::new(world.x, world.y);
    write(
        &mut buffer,
        table,
        1,
        0,
        reading,
        look.foreground,
        look.background,
    );
    buffer
}

/// Fills the whole buffer with one colour.
fn fill(buffer: &mut CellBuffer, table: &GlyphTable, colour: Rgba8) {
    let glyph = table.lookup(' ').map_or(0, |entry| entry.index);
    for y in 0..buffer.height() {
        for x in 0..buffer.width() {
            buffer.set_cell(
                x,
                y,
                Cell {
                    glyph,
                    fg: colour,
                    bg: colour,
                    flags: CellFlags::default(),
                },
            );
        }
    }
}

/// Writes a line of text into the buffer.
fn write(
    buffer: &mut CellBuffer,
    table: &GlyphTable,
    x: u32,
    y: u32,
    text: &str,
    foreground: Rgba8,
    background: Rgba8,
) {
    for (column, ch) in text.chars().enumerate() {
        let column = x + u32::try_from(column).unwrap_or(0);
        if column >= buffer.width() {
            break;
        }
        // The table maps a character to its glyph; the cell holds the
        // index of that glyph.
        let glyph = table.lookup_or_fallback(ch).map_or(0, |entry| entry.index);
        buffer.set_cell(
            column,
            y,
            Cell {
                glyph,
                fg: foreground,
                bg: background,
                flags: CellFlags::default(),
            },
        );
    }
}
