//! The UI layer of the spike, and the readability checker.
//!
//! Architecture.md §18 asks the question: does the text of the UI stay
//! readable over a busy world? The world of the spike is busy — the
//! lit windows of the wall glow, and the grass is a field of marks —
//! and the UI of the spike is a panel of text over it.
//!
//! The checker is the number: the contrast between the ink of the text
//! and whatever is behind it, the worst case over the whole panel. It
//! is the number the acceptance of milestone 6 wants ("readability
//! checker passes on all UI"), measured here for the first time.

use gf_cellgrid::atlas::GlyphTable;
use gf_cellgrid::color::Rgba8;
use gf_cellgrid::{Cell, CellBuffer};
use gf_core::glam::{IVec2, UVec2};

/// The size of the panel, in cells of the UI.
pub const GRID: UVec2 = UVec2::new(28, 7);

/// Where the panel sits, in pixels of the picture.
///
/// It is over the wall of the spike, which is the busiest part of it:
/// the lit windows are the brightest thing in the world, and the text of
/// the UI has to be readable over them.
pub const ORIGIN: IVec2 = IVec2::new(250, 400);

/// The text of the panel, in lines.
///
/// The words are the ones a game would have: a title, a number, and a
/// hint.
const LINES: [&str; 5] = [
    " GLYPHFORGE ",
    "",
    " hp 120   orbs 4 ",
    "",
    " [q] quit  [?] help ",
];

/// The colour of the text.
const TEXT: Rgba8 = Rgba8::new(235, 235, 220, 255);

/// The colour of the backplate behind the text.
pub const PLATE: Rgba8 = Rgba8::new(12, 14, 18, 255);

/// The panel of the UI, in the cells of the UI layer.
///
/// With a backplate the text sits on an opaque panel; without one the
/// world shows through, and the text has to be legible against whatever
/// is behind it.
#[must_use]
pub fn panel(table: &GlyphTable, grid: UVec2, backplate: bool) -> CellBuffer {
    let mut buffer = CellBuffer::new(grid.x, grid.y);

    // The backplate: the whole panel, opaque.
    if backplate {
        for y in 0..grid.y {
            for x in 0..grid.x {
                buffer.set_cell(
                    x,
                    y,
                    Cell {
                        glyph: 0,
                        fg: TEXT,
                        bg: PLATE,
                        ..Cell::default()
                    },
                );
            }
        }
    }

    // The text of the panel.
    for (row, line) in LINES.iter().enumerate() {
        let y = u32::try_from(row).unwrap_or(0);
        for (column, ch) in line.chars().enumerate() {
            let x = u32::try_from(column).unwrap_or(0);
            if x >= grid.x || y >= grid.y {
                continue;
            }
            let glyph = table.lookup_or_fallback(ch).map_or(0, |entry| entry.index);
            buffer.set_cell(
                x,
                y,
                Cell {
                    glyph,
                    fg: TEXT,
                    bg: if backplate { PLATE } else { Rgba8::TRANSPARENT },
                    ..Cell::default()
                },
            );
        }
    }

    buffer
}

/// The character of the panel at a cell, if there is one.
#[must_use]
pub fn character_at(x: u32, y: u32) -> Option<char> {
    let line = LINES.get(usize::try_from(y).ok()?)?;
    let index = usize::try_from(x).ok()?;
    line.chars().nth(index)
}

/// The contrast between two colours, the way the checker of the
/// accessibility standards has it.
///
/// The ratio is one when the colours are the same, and it grows with the
/// difference between their brightnesses.
#[must_use]
pub fn contrast(one: Rgba8, other: Rgba8) -> f32 {
    let first = luminance(one);
    let second = luminance(other);
    let lighter = first.max(second);
    let darker = first.min(second);
    (lighter + 0.05) / (darker + 0.05)
}

/// The brightness of a colour, as the accessibility standards have it.
///
/// The channels are in sRGB, so they are taken to linear light first.
#[must_use]
pub fn luminance(colour: Rgba8) -> f32 {
    let channel = |value: u8| {
        let value = f32::from(value) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(colour.r) + 0.7152 * channel(colour.g) + 0.0722 * channel(colour.b)
}

/// Two colours mixed: the second one over the first, with the weight of
/// the second one in eight bits.
///
/// The mixing is whole numbers, so that it is the same everywhere.
#[must_use]
pub fn mix(under: Rgba8, over: Rgba8, alpha: u8) -> Rgba8 {
    let alpha = u32::from(alpha);
    let channel = |a: u8, b: u8| {
        let a = u32::from(a);
        let b = u32::from(b);
        let value = (a * (255 - alpha) + b * alpha + 127) / 255;
        u8::try_from(value).unwrap_or(0)
    };
    Rgba8::new(
        channel(under.r, over.r),
        channel(under.g, over.g),
        channel(under.b, over.b),
        255,
    )
}

/// The colour of a pixel of a picture.
#[must_use]
pub fn pixel(pixels: &[u8], size: UVec2, x: u32, y: u32) -> Option<Rgba8> {
    let index = (usize::try_from(y).unwrap_or(0) * usize::try_from(size.x).unwrap_or(0)
        + usize::try_from(x).unwrap_or(0))
        * 4;
    let slice = pixels.get(index..index + 4)?;
    Some(Rgba8::new(slice[0], slice[1], slice[2], slice[3]))
}
