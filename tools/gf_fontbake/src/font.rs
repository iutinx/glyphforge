//! The fonts the bake reads, and the drawing of a glyph into a cell.
//!
//! The rasterising is done by `ab_glyph`, which walks the outlines of the
//! font and reports the coverage of every pixel it covers. The coverage
//! of a cell is one byte per pixel, which is what the atlas holds
//! (docs/architecture.md 8.4, 8.9).

use std::path::Path;

use ab_glyph::{Font, FontVec, Glyph, GlyphId, Point, PxScale};
use gf_core::glam::UVec2;

use crate::bake::BakeError;

/// A font, ready to be drawn into cells.
pub struct LoadedFont {
    /// The name of the font, for the logs and the licences.
    pub name: String,
    font: FontVec,
    units_per_em: f32,
    ascent: f32,
    descent: f32,
    /// The height of the font's line box: the ascender and the
    /// descender together.
    height: f32,
    /// The width of a glyph of the font, in font units.
    advance: f32,
}

impl LoadedFont {
    /// Reads a font from a file.
    ///
    /// The font is read whole and kept: the bake draws from it many
    /// times, and a font is a few megabytes.
    ///
    /// # Errors
    ///
    /// Returns an error when the file cannot be read, when it is not a
    /// font, or when the font has no size.
    pub fn load(name: &str, path: &Path) -> Result<Self, BakeError> {
        let data = std::fs::read(path).map_err(|source| BakeError::Read {
            path: path.to_path_buf(),
            source,
        })?;
        let font = FontVec::try_from_vec(data).map_err(|source| BakeError::Font {
            path: path.to_path_buf(),
            source,
        })?;
        let units_per_em = font.units_per_em().ok_or_else(|| BakeError::NoEm {
            path: path.to_path_buf(),
        })?;

        let ascent = font.ascent_unscaled();
        let descent = font.descent_unscaled();
        let height = font.height_unscaled();
        // The width of a glyph is the same for every glyph of a
        // monospaced font, and the 'M' is the one that is always there.
        let advance = font.h_advance_unscaled(font.glyph_id('M'));

        Ok(Self {
            name: name.to_owned(),
            font,
            units_per_em,
            ascent,
            descent,
            height,
            advance,
        })
    }

    /// Whether the font has a glyph for the character.
    ///
    /// The first glyph of a font is the one for a character it does not
    /// have, so a character with that glyph is missing.
    #[must_use]
    pub fn has_glyph(&self, ch: char) -> bool {
        self.font.glyph_id(ch) != GlyphId(0)
    }

    /// The size of the em, in font units.
    #[must_use]
    pub fn units_per_em(&self) -> f32 {
        self.units_per_em
    }

    /// The height of the ascender, in font units.
    #[must_use]
    pub fn ascent(&self) -> f32 {
        self.ascent
    }

    /// The depth of the descender, in font units, as a positive number.
    #[must_use]
    pub fn descent(&self) -> f32 {
        self.descent.abs()
    }

    /// The width of the character's glyph, in pixels, in a cell of that
    /// size.
    ///
    /// The engine draws one glyph per cell, so a width that is not the
    /// width of the cell means the font and the cell disagree; the bake
    /// logs that.
    #[must_use]
    pub fn advance_px(&self, ch: char, cell_px: UVec2) -> Option<f32> {
        let id = self.font.glyph_id(ch);
        Some(self.font.h_advance_unscaled(id) * self.px_per_unit(cell_px))
    }

    /// The pixels per font unit, for a cell of that size.
    ///
    /// The glyphs fill the width of the cell: the advance of the font is
    /// the width of the cell, so the glyphs tile without a gap and
    /// without overlapping.
    fn px_per_unit(&self, cell_px: UVec2) -> f32 {
        if self.advance <= 0.0 {
            return 0.0;
        }
        cell_width(cell_px) / self.advance
    }

    /// The scale the library draws the glyphs with.
    ///
    /// The library reads the horizontal scale as pixels per em and the
    /// vertical scale as pixels per height of the font, which are two
    /// different things. Both are worked out here from one scale in
    /// pixels per font unit, so that the glyphs are not squashed.
    fn scale(&self, cell_px: UVec2) -> PxScale {
        let per_unit = self.px_per_unit(cell_px);
        PxScale {
            x: per_unit * self.units_per_em,
            y: per_unit * self.height,
        }
    }

    /// The height of the baseline, measured down from the top of the
    /// cell.
    ///
    /// The font's line box (the ascender and the descender together) is
    /// centred in the cell. When it is taller than the cell, what does
    /// not fit is cut off equally at the top and at the bottom.
    #[must_use]
    pub fn baseline(&self, cell_px: UVec2) -> f32 {
        let per_unit = self.px_per_unit(cell_px);
        let ascent = self.ascent() * per_unit;
        let descent = self.descent() * per_unit;
        let height = cell_height(cell_px);
        ((height - (ascent + descent)) / 2.0 + ascent).max(0.0)
    }

    /// The coverage of the character's glyph in a cell, one byte per
    /// pixel of the cell.
    ///
    /// The glyphs fill the width of the cell: the advance of the font is
    /// the width of the cell, so they tile without a gap. The font's
    /// line box is then centred in the cell, so that what does not fit
    /// is cut off equally at the top and at the bottom, because a font
    /// whose line box is taller than its em has to lose something, and
    /// losing the top of the ascenders and the bottom of the descenders
    /// is fairer than losing one of them entirely.
    #[must_use]
    pub fn coverage(&self, ch: char, cell_px: UVec2) -> Option<Vec<u8>> {
        let id = self.font.glyph_id(ch);
        let outline = self.font.outline(id)?;
        let ink = outline.bounds;
        let per_unit = self.px_per_unit(cell_px);

        // The library draws the glyph in its own box, so the box is put
        // in the cell here. The bounds of the outline are already
        // turned the right way up: the smallest y is the top of the ink,
        // and the baseline of the font is at the height zero.
        let baseline_from_top = self.baseline(cell_px);
        let top_row = baseline_from_top - ink.min.y * per_unit;
        let left = ink.min.x * per_unit;

        let height = cell_height(cell_px);
        let width = cell_px.x;
        let mut coverage = vec![0_u8; cell_pixels(cell_px)];

        let outlined = self.font.outline_glyph(Glyph {
            id,
            scale: self.scale(cell_px),
            position: Point { x: 0.0, y: 0.0 },
        })?;

        outlined.draw(|x, y, amount| {
            let column = pixel_of(left + to_f32(x), cell_width(cell_px));
            let row = pixel_of(top_row + to_f32(y), height);
            let (Some(column), Some(row)) = (column, row) else {
                return;
            };
            let index = usize::try_from(row)
                .ok()
                .zip(usize::try_from(column).ok())
                .and_then(|(row, column)| {
                    usize::try_from(width)
                        .ok()
                        .map(|width| row * width + column)
                });
            if let Some(slot) = index.and_then(|index| coverage.get_mut(index)) {
                *slot = coverage_byte(amount);
            }
        });

        Some(coverage)
    }
}

/// The height of the cell, as a number the scaling can use.
fn cell_height(cell_px: UVec2) -> f32 {
    f32::from(u16::try_from(cell_px.y).unwrap_or(u16::MAX))
}

/// The width of the cell, as a number the clipping can use.
fn cell_width(cell_px: UVec2) -> f32 {
    f32::from(u16::try_from(cell_px.x).unwrap_or(u16::MAX))
}

/// How many pixels a cell holds.
fn cell_pixels(cell_px: UVec2) -> usize {
    usize::try_from(cell_px.x)
        .ok()
        .and_then(|width| usize::try_from(cell_px.y).ok().map(|height| width * height))
        .unwrap_or(0)
}

/// A number of pixels as a float.
fn to_f32(value: u32) -> f32 {
    f32::from(u16::try_from(value).unwrap_or(u16::MAX))
}

/// The pixel a coordinate falls in, if it is inside the cell.
fn pixel_of(value: f32, limit: f32) -> Option<u32> {
    if !value.is_finite() || value < 0.0 || value >= limit {
        return None;
    }
    // The value is inside the cell, so it is a pixel index and not a
    // fraction of one.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Some(value.floor() as u32)
}

/// The coverage of a pixel, as a byte.
fn coverage_byte(amount: f32) -> u8 {
    let value = (amount.clamp(0.0, 1.0) * 255.0).round();
    // The value is in 0..=255 by now, so the conversion is exact.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let byte = value as u8;
    byte
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The fonts the engine ships, for the tests.
    fn fonts_dir() -> std::path::PathBuf {
        let mut path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        path.pop();
        path.pop();
        path.join("assets/fonts")
    }

    #[test]
    fn the_fonts_are_read() {
        let path = fonts_dir().join("iosevka_term_regular.ttf");
        let font = LoadedFont::load("iosevka_term", &path).expect("the font is there");
        assert!(font.units_per_em() > 0.0);
        assert!(font.ascent() > 0.0);
        assert!(font.descent() > 0.0);
    }

    #[test]
    fn a_font_has_the_characters_it_was_built_with() {
        let path = fonts_dir().join("iosevka_term_regular.ttf");
        let font = LoadedFont::load("iosevka_term", &path).expect("the font is there");
        assert!(font.has_glyph('@'));
        assert!(font.has_glyph('\u{2554}'));
        assert!(font.has_glyph('\u{0416}'));
        assert!(!font.has_glyph('\u{4e00}'), "no chinese in the font");
    }

    #[test]
    fn a_glyph_is_as_wide_as_the_cell() {
        // The engine draws one glyph per cell, so the advance of the font
        // has to be the width of the cell.
        let path = fonts_dir().join("iosevka_term_regular.ttf");
        let font = LoadedFont::load("iosevka_term", &path).expect("the font is there");
        let cell = UVec2::new(6, 12);
        let advance = font.advance_px('@', cell).expect("the glyph is there");
        assert!(
            (advance - f32::from(u16::try_from(cell.x).unwrap_or(u16::MAX))).abs() < 0.01,
            "the advance is {advance}, the cell is {}",
            cell.x
        );
    }

    #[test]
    fn a_glyph_covers_part_of_the_cell() {
        let path = fonts_dir().join("iosevka_term_regular.ttf");
        let font = LoadedFont::load("iosevka_term", &path).expect("the font is there");
        let cell = UVec2::new(12, 24);
        let coverage = font.coverage('@', cell).expect("the glyph is there");
        assert_eq!(coverage.len(), 12 * 24);
        let ink: u32 = coverage.iter().map(|value| u32::from(*value)).sum();
        assert!(ink > 0, "the glyph drew something");
    }

    #[test]
    fn a_glyph_sits_on_the_baseline() {
        // The bottom of the ink of a letter that has no descender is the
        // baseline of the cell.
        let path = fonts_dir().join("iosevka_term_regular.ttf");
        let font = LoadedFont::load("iosevka_term", &path).expect("the font is there");
        let cell = UVec2::new(12, 24);
        let baseline = font.baseline(cell);

        let coverage = font.coverage('x', cell).expect("the glyph is there");
        let last = coverage
            .iter()
            .rposition(|value| *value > 20)
            .map(|index| index / cell.x as usize)
            .expect("the glyph has ink");

        let expected =
            usize::try_from(pixel_of(baseline, cell_height(cell)).unwrap_or(0)).unwrap_or(0);
        assert!(
            last.abs_diff(expected) <= 1,
            "the ink ends at row {last}, the baseline is at {expected}"
        );
    }

    #[test]
    fn a_glyph_is_centred_in_the_cell() {
        // The ink of a glyph is narrower than the cell, because the font
        // leaves a margin on each side, and the margins are the same.
        let path = fonts_dir().join("iosevka_term_regular.ttf");
        let font = LoadedFont::load("iosevka_term", &path).expect("the font is there");
        let cell = UVec2::new(12, 24);
        let coverage = font.coverage('M', cell).expect("the glyph is there");

        let mut columns = vec![false; cell.x as usize];
        for (index, value) in coverage.iter().enumerate() {
            if *value > 20 {
                columns[index % cell.x as usize] = true;
            }
        }
        let first = columns.iter().position(|used| *used).expect("there is ink");
        let last = columns
            .iter()
            .rposition(|used| *used)
            .expect("there is ink");
        assert_eq!(
            first,
            columns.len() - 1 - last,
            "the glyph is centred in the cell: {columns:?}"
        );
    }

    #[test]
    fn the_coverage_of_a_glyph_is_the_same_every_time() {
        // The bake has to be the same on every machine, or the goldens
        // are no good.
        let path = fonts_dir().join("iosevka_term_regular.ttf");
        let font = LoadedFont::load("iosevka_term", &path).expect("the font is there");
        let cell = UVec2::new(10, 20);
        let first = font.coverage('#', cell).expect("the glyph is there");
        let second = font.coverage('#', cell).expect("the glyph is there");
        assert_eq!(first, second);
    }
}
