//! Font atlases: what was baked, and how to find a glyph in it.
//!
//! The atlas is baked offline by `gf_fontbake` (docs/architecture.md 9.9)
//! and loaded at runtime. This module owns the types the bake produces and
//! the lookup from a character to its glyph.

use std::collections::BTreeMap;

use gf_core::glam::UVec2;
use serde::{Deserialize, Serialize};

/// The version of the atlas file format.
///
/// The version is in the file, so that a file from an older bake can be
/// recognised and refused rather than misread
/// (docs/architecture.md 19.4).
pub const ATLAS_FILE_VERSION: u32 = 1;

/// The layout of a baked atlas.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AtlasDesc {
    /// The size of one cell, in pixels.
    pub cell_px: UVec2,
    /// The size of the whole atlas, in pixels.
    pub size_px: UVec2,
    /// How many glyphs the atlas holds.
    pub glyph_count: u32,
    /// How many glyphs fit in a row.
    pub cols: u32,
}

impl AtlasDesc {
    /// The atlas of a grid of glyphs.
    ///
    /// The atlas is a grid of cells, so the number of columns follows from
    /// the size and the cell size.
    #[must_use]
    pub fn grid(cell_px: UVec2, size_px: UVec2, glyph_count: u32) -> Self {
        let cols = size_px.x.checked_div(cell_px.x).unwrap_or_default();
        Self {
            cell_px,
            size_px,
            glyph_count,
            cols,
        }
    }

    /// Where a glyph sits in the atlas.
    ///
    /// The glyphs are laid out in rows, in the order they were baked.
    #[must_use]
    pub fn position(&self, glyph: u32) -> Option<UVec2> {
        if glyph >= self.glyph_count || self.cols == 0 {
            return None;
        }
        let index = glyph % self.cols;
        let row = glyph / self.cols;
        Some(UVec2::new(index * self.cell_px.x, row * self.cell_px.y))
    }
}

/// One glyph in the table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlyphEntry {
    /// The index of the glyph in the atlas.
    pub index: u32,
    /// How many cells the glyph takes: one, or two for a wide character.
    pub cells: u8,
}

/// The lookup from a character to its glyph.
///
/// The table is ordered, so that everything built from it is the same on
/// every platform (docs/architecture.md 6.2).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlyphTable {
    entries: BTreeMap<char, GlyphEntry>,
    fallback: Option<char>,
}

impl GlyphTable {
    /// An empty table.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a character.
    ///
    /// Returns whether the character was new.
    pub fn insert(&mut self, ch: char, entry: GlyphEntry) -> bool {
        self.entries.insert(ch, entry).is_none()
    }

    /// The glyph of a character, if the table has it.
    #[must_use]
    pub fn lookup(&self, ch: char) -> Option<&GlyphEntry> {
        self.entries.get(&ch)
    }

    /// The glyph of a character, or the fallback glyph.
    ///
    /// A character the table does not have is drawn with the fallback
    /// glyph, if there is one (docs/architecture.md 9.9).
    #[must_use]
    pub fn lookup_or_fallback(&self, ch: char) -> Option<&GlyphEntry> {
        self.entries.get(&ch).or_else(|| {
            self.fallback
                .and_then(|fallback| self.entries.get(&fallback))
        })
    }

    /// Sets the character drawn for the ones the table does not have.
    #[must_use]
    pub fn with_fallback(mut self, ch: char) -> Self {
        self.fallback = Some(ch);
        self
    }

    /// The character a glyph index holds.
    ///
    /// The table is searched, because the index is the other way round.
    #[must_use]
    pub fn char_for_index(&self, index: u32) -> Option<char> {
        self.entries
            .iter()
            .find(|(_, entry)| entry.index == index)
            .map(|(ch, _)| *ch)
    }

    /// The characters of the table, in order.
    pub fn iter(&self) -> impl Iterator<Item = (char, &GlyphEntry)> {
        self.entries.iter().map(|(ch, entry)| (*ch, entry))
    }

    /// How many characters the table holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Whether the table holds no characters at all.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// An atlas as it is written to disk.
///
/// The file is written by `gf_fontbake` and read by the app layer. It
/// names the image and the descriptor blob that go with it, so that a
/// bundle is the three files and one description.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AtlasFile {
    /// The version of the format.
    pub version: u32,
    /// The size of one cell, in pixels.
    pub cell_px: UVec2,
    /// Which weight the atlas is: `regular` or `bold`.
    pub weight: String,
    /// The layout of the atlas image.
    pub atlas: AtlasDesc,
    /// The characters and where they are in the atlas.
    pub table: GlyphTable,
    /// The image file, next to this one.
    pub image: String,
    /// The descriptor file, next to this one.
    pub descriptors: String,
    /// How many glyphs came from the fallback font.
    pub fallback_glyphs: u32,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glyph_is_found_by_its_character() {
        let mut table = GlyphTable::new();
        table.insert('a', GlyphEntry { index: 1, cells: 1 });
        table.insert('b', GlyphEntry { index: 2, cells: 1 });

        assert_eq!(table.lookup('a').map(|entry| entry.index), Some(1));
        assert!(table.lookup('z').is_none());
        assert_eq!(table.len(), 2);
    }

    #[test]
    fn a_missing_character_falls_back() {
        let mut table = GlyphTable::new();
        table.insert('?', GlyphEntry { index: 0, cells: 1 });
        table = table.with_fallback('?');

        assert_eq!(
            table.lookup_or_fallback('z').map(|entry| entry.index),
            Some(0),
            "the fallback is drawn instead"
        );
    }

    #[test]
    fn without_a_fallback_there_is_nothing_to_draw() {
        let table = GlyphTable::new();
        assert!(table.lookup_or_fallback('z').is_none());
    }

    #[test]
    fn the_index_finds_the_character() {
        let mut table = GlyphTable::new();
        table.insert('x', GlyphEntry { index: 7, cells: 1 });
        assert_eq!(table.char_for_index(7), Some('x'));
        assert_eq!(table.char_for_index(8), None);
    }

    #[test]
    fn a_glyph_sits_in_the_atlas_grid() {
        // An atlas of 16x16 cells, 8 to a row.
        let atlas = AtlasDesc::grid(UVec2::new(16, 16), UVec2::new(128, 128), 12);
        assert_eq!(atlas.cols, 8);
        assert_eq!(atlas.position(0), Some(UVec2::new(0, 0)));
        assert_eq!(
            atlas.position(8),
            Some(UVec2::new(0, 16)),
            "the ninth is on the next row"
        );
        assert_eq!(atlas.position(12), None, "there is no thirteenth glyph");
    }

    #[test]
    fn an_atlas_file_carries_its_version() {
        // The version is what tells an old file from a new one.
        let file = AtlasFile {
            version: ATLAS_FILE_VERSION,
            cell_px: UVec2::new(6, 12),
            weight: "regular".to_owned(),
            atlas: AtlasDesc::grid(UVec2::new(6, 12), UVec2::new(30, 48), 5),
            table: GlyphTable::new(),
            image: "atlas_regular.png".to_owned(),
            descriptors: "desc_regular.bin".to_owned(),
            fallback_glyphs: 0,
        };

        assert_eq!(file.version, ATLAS_FILE_VERSION);
        assert_eq!(file.cell_px, UVec2::new(6, 12));
    }
}
