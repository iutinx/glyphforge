//! The CPU rasteriser: a cell buffer drawn to pixels.
//!
//! This is the reference the GPU present pass is compared against
//! (docs/architecture.md 9.7, 15.2), and it is what the screenshots and
//! the golden images are made of. It blends the glyph coverage over the
//! background in linear light, exactly as the shaders will
//! (docs/architecture.md 8.9).
//!
//! The atlas is behind a trait, so the baked atlas of `gf_fontbake` and
//! the synthetic atlas of the tests are both welcome here.

use gf_core::glam::UVec2;

use crate::buffer::CellBuffer;
use crate::cell::CellFlags;
use crate::color::Rgba8;

/// Where the rasteriser gets the coverage of a glyph.
pub trait GlyphCoverage {
    /// The size of one cell, in pixels.
    fn cell_px(&self) -> UVec2;

    /// The coverage of one pixel of a glyph.
    ///
    /// The pixels of a glyph are not together in a baked atlas: the
    /// atlas is a grid of cells, because that is how the GPU reads it
    /// (docs/architecture.md appendix B), so the pixels of a glyph are
    /// a row apart. The rasteriser asks for them one at a time.
    ///
    /// `None` when the atlas has no such glyph, which is drawn as nothing.
    fn coverage_at(&self, glyph: u32, x: u32, y: u32) -> Option<u8>;
}

/// An image of RGBA8 pixels.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RgbaImage {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
}

impl RgbaImage {
    /// An image of that size, filled with transparent black.
    #[must_use]
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            pixels: vec![0; (width as usize) * (height as usize) * 4],
        }
    }

    /// The width, in pixels.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// The height, in pixels.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// The pixels, four bytes each, in red, green, blue, alpha order.
    #[must_use]
    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    /// The colour of a pixel.
    #[must_use]
    pub fn pixel(&self, x: u32, y: u32) -> Option<Rgba8> {
        if x >= self.width || y >= self.height {
            return None;
        }
        let start = ((y as usize) * (self.width as usize) + x as usize) * 4;
        let bytes = self.pixels.get(start..start + 4)?;
        Some(Rgba8::new(bytes[0], bytes[1], bytes[2], bytes[3]))
    }

    /// Puts a colour at a pixel.
    pub fn set_pixel(&mut self, x: u32, y: u32, colour: Rgba8) {
        if x >= self.width || y >= self.height {
            return;
        }
        let start = ((y as usize) * (self.width as usize) + x as usize) * 4;
        let bytes = colour.pack().to_le_bytes();
        if let Some(pixel) = self.pixels.get_mut(start..start + 4) {
            pixel.copy_from_slice(&bytes);
        }
    }
}

/// Draws a cell buffer to pixels.
///
/// Every cell covers one cell of the atlas, and the coverage of the glyph
/// is blended over the background colour of the cell.
#[must_use]
pub fn rasterize(buffer: &CellBuffer, atlas: &impl GlyphCoverage) -> RgbaImage {
    let cell_px = atlas.cell_px();
    let mut image = RgbaImage::new(
        buffer.width().saturating_mul(cell_px.x),
        buffer.height().saturating_mul(cell_px.y),
    );

    for y in 0..buffer.height() {
        for x in 0..buffer.width() {
            let Some(cell) = buffer.get(x, y) else {
                continue;
            };
            let cell = crate::cell::Cell::from_gpu(cell);
            let (background, foreground) = if cell.flags.contains(CellFlags::INVERT) {
                (cell.fg, cell.bg)
            } else {
                (cell.bg, cell.fg)
            };

            for local_y in 0..cell_px.y {
                for local_x in 0..cell_px.x {
                    let value = atlas.coverage_at(cell.glyph, local_x, local_y).unwrap_or(0);
                    let alpha = f32::from(value) / 255.0;
                    let colour = Rgba8::blend_over(background, foreground, alpha);
                    image.set_pixel(x * cell_px.x + local_x, y * cell_px.y + local_y, colour);
                }
            }
        }
    }

    image
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cell::Cell;

    /// An atlas with one glyph: a cell covered on three of its four pixels,
    /// one of them half covered.
    struct HalfAtlas;

    impl GlyphCoverage for HalfAtlas {
        fn cell_px(&self) -> UVec2 {
            UVec2::new(2, 2)
        }

        fn coverage_at(&self, glyph: u32, x: u32, y: u32) -> Option<u8> {
            if glyph != 1 {
                return None;
            }
            let bitmap = [0_u8, 255, 128, 255];
            let index = usize::try_from(y * 2 + x).ok()?;
            bitmap.get(index).copied()
        }
    }

    #[test]
    fn an_empty_buffer_draws_nothing() {
        let buffer = CellBuffer::new(2, 2);
        let image = rasterize(&buffer, &HalfAtlas);
        assert_eq!(image.width(), 4);
        assert_eq!(image.height(), 4);
        assert_eq!(image.pixel(0, 0), Some(Rgba8::TRANSPARENT));
    }

    #[test]
    fn a_cell_covers_the_pixels_of_the_atlas_cell() {
        let mut buffer = CellBuffer::new(1, 1);
        buffer.set_cell(
            0,
            0,
            Cell {
                glyph: 1,
                fg: Rgba8::WHITE,
                bg: Rgba8::BLACK,
                flags: crate::cell::CellFlags::default(),
            },
        );

        let image = rasterize(&buffer, &HalfAtlas);
        assert_eq!(image.width(), 2);
        assert_eq!(image.height(), 2);
        assert_eq!(image.pixel(0, 0), Some(Rgba8::BLACK), "the uncovered pixel");
        assert_eq!(image.pixel(1, 0), Some(Rgba8::WHITE), "the covered pixel");
    }

    #[test]
    fn a_glyph_the_atlas_does_not_have_draws_nothing() {
        let mut buffer = CellBuffer::new(1, 1);
        buffer.set_cell(
            0,
            0,
            Cell {
                glyph: 99,
                fg: Rgba8::WHITE,
                bg: Rgba8::BLACK,
                flags: crate::cell::CellFlags::default(),
            },
        );

        let image = rasterize(&buffer, &HalfAtlas);
        assert_eq!(image.pixel(0, 0), Some(Rgba8::BLACK));
        assert_eq!(image.pixel(1, 0), Some(Rgba8::BLACK));
    }

    #[test]
    fn the_inverted_flag_swaps_the_colours() {
        let mut buffer = CellBuffer::new(1, 1);
        buffer.set_cell(
            0,
            0,
            Cell {
                glyph: 1,
                fg: Rgba8::WHITE,
                bg: Rgba8::BLACK,
                flags: crate::cell::CellFlags::INVERT,
            },
        );

        let image = rasterize(&buffer, &HalfAtlas);
        assert_eq!(
            image.pixel(0, 0),
            Some(Rgba8::WHITE),
            "the background is drawn"
        );
        assert_eq!(image.pixel(1, 0), Some(Rgba8::BLACK), "the glyph is not");
    }

    #[test]
    fn the_blend_is_in_linear_light() {
        // Half coverage between black and white is 188, not 128: the linear
        // middle is brighter than the sRGB middle, because the sRGB transfer
        // function lifts the dark end (see color.rs).
        let mut buffer = CellBuffer::new(1, 1);
        buffer.set_cell(
            0,
            0,
            Cell {
                glyph: 1,
                fg: Rgba8::WHITE,
                bg: Rgba8::BLACK,
                flags: crate::cell::CellFlags::default(),
            },
        );

        let image = rasterize(&buffer, &HalfAtlas);
        let half = image.pixel(0, 1).expect("the pixel is there");
        assert_eq!(
            half.r, 188,
            "half coverage in linear light is brighter than the middle of the sRGB range"
        );
    }
}
