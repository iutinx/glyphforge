//! Font atlases: what was baked, and how to find a glyph in it.
//!
//! The atlas is baked offline by `gf_fontbake` (docs/architecture.md 9.9)
//! and loaded at runtime. This module owns the types the bake produces and
//! the lookup from a character to its glyph.
//!
//! The atlas is three files: the description, the image of the coverage
//! and the blob of the shape features. The [`AtlasLoader`] reads them
//! through the asset layer, so that a change to any of them is noticed
//! while the game runs (docs/architecture.md 11.2, 11.6).

use std::any::Any;
use std::collections::BTreeMap;
use std::path::Path;

use gf_assets::{AssetError, AssetLoader, FileSource, Versioned, read_versioned};
use gf_core::glam::UVec2;
use serde::{Deserialize, Serialize};

use crate::desc::GlyphDesc;
use crate::raster::GlyphCoverage;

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

/// The atlas as the app holds it: the description, the coverage and the
/// shape features of the glyphs.
///
/// This is the asset of the atlas. The renderer takes it and uploads the
/// coverage to the GPU; the rasteriser takes it and draws with it.
#[derive(Clone, Debug)]
pub struct AtlasAsset {
    /// What the atlas file says.
    pub file: AtlasFile,
    /// The coverage of every pixel of the atlas image.
    coverage: Vec<u8>,
    /// The shape features of the glyphs.
    pub descriptors: Vec<GlyphDesc>,
}

impl AtlasAsset {
    /// The characters of the atlas.
    #[must_use]
    pub fn table(&self) -> &GlyphTable {
        &self.file.table
    }

    /// The coverage of the atlas image, one byte per pixel.
    #[must_use]
    pub fn coverage(&self) -> &[u8] {
        &self.coverage
    }
}

impl GlyphCoverage for AtlasAsset {
    fn cell_px(&self) -> UVec2 {
        self.file.cell_px
    }

    fn coverage_at(&self, glyph: u32, x: u32, y: u32) -> Option<u8> {
        let cell = self.file.cell_px;
        if x >= cell.x || y >= cell.y {
            return None;
        }
        let position = self.file.atlas.position(glyph)?;
        // The atlas is a grid of cells, so the pixels of a glyph are a
        // row apart: the row of the atlas is the stride.
        let stride = self.file.atlas.size_px.x;
        let index = (position.y + y) * stride + position.x + x;
        self.coverage.get(usize::try_from(index).ok()?).copied()
    }
}

impl Versioned for AtlasFile {
    const VERSION: u32 = ATLAS_FILE_VERSION;
}

/// The loader of a baked atlas.
///
/// The loader reads the description of the atlas, and then the two files
/// that go with it through the source, so that the asset layer is the one
/// that knows the files and watches them.
#[derive(Clone, Copy, Debug, Default)]
pub struct AtlasLoader;

impl AssetLoader for AtlasLoader {
    fn extension(&self) -> &'static str {
        "ron"
    }

    fn load(
        &self,
        bytes: &[u8],
        path: &Path,
        files: &dyn FileSource,
    ) -> Result<Box<dyn Any>, AssetError> {
        let file: AtlasFile = read_versioned(
            bytes,
            path,
            &[],
            files.is_strict(),
            &["atlas", "cell_px", "table", "image", "descriptors"],
        )?;
        let directory = path.parent().unwrap_or(path);

        let image_path = directory.join(&file.image);
        let coverage = read_image(&files.read(&image_path)?, file.atlas.size_px, &image_path)?;

        let descriptor_path = directory.join(&file.descriptors);
        let descriptors = read_descriptors(&files.read(&descriptor_path)?, &descriptor_path)?;

        Ok(Box::new(AtlasAsset {
            file,
            coverage,
            descriptors,
        }))
    }
}

/// Reads the atlas image: one byte of coverage per pixel.
fn read_image(bytes: &[u8], size_px: UVec2, path: &Path) -> Result<Vec<u8>, AssetError> {
    let decoder = png::Decoder::new(std::io::Cursor::new(bytes));
    let mut reader = decoder.read_info().map_err(|error| AssetError::Parse {
        path: path.to_path_buf(),
        message: error.to_string(),
    })?;
    let mut buffer = vec![0_u8; reader.output_buffer_size().unwrap_or(0)];
    let info = reader
        .next_frame(&mut buffer)
        .map_err(|error| AssetError::Parse {
            path: path.to_path_buf(),
            message: error.to_string(),
        })?;

    if info.color_type != png::ColorType::Grayscale || info.bit_depth != png::BitDepth::Eight {
        return Err(AssetError::Parse {
            path: path.to_path_buf(),
            message: "the atlas image is not eight bits of grey".to_owned(),
        });
    }

    let expected = usize::try_from(size_px.x * size_px.y).unwrap_or(0);
    buffer.truncate(expected);
    Ok(buffer)
}

/// Reads the descriptor blob: the plain bytes of every glyph.
fn read_descriptors(bytes: &[u8], path: &Path) -> Result<Vec<GlyphDesc>, AssetError> {
    let size = std::mem::size_of::<GlyphDesc>();
    if !bytes.len().is_multiple_of(size) {
        return Err(AssetError::Parse {
            path: path.to_path_buf(),
            message: "the descriptor blob is not a whole number of descriptors".to_owned(),
        });
    }

    let count = bytes.len() / size;
    let mut descriptors = Vec::with_capacity(count);
    for index in 0..count {
        let start = index * size;
        let slice = bytes
            .get(start..start + size)
            .ok_or_else(|| AssetError::Parse {
                path: path.to_path_buf(),
                message: "the blob ends in the middle of a descriptor".to_owned(),
            })?;
        // The bytes come from a file, so they are read one at a time and
        // without assuming they are lined up.
        descriptors.push(bytemuck::pod_read_unaligned::<GlyphDesc>(slice));
    }
    Ok(descriptors)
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

    /// The directory of the files of a test.
    fn test_directory(name: &str) -> std::path::PathBuf {
        let directory =
            std::env::temp_dir().join(format!("gf_cellgrid_atlas_{}_{name}", std::process::id()));
        std::fs::create_dir_all(&directory).expect("the directory is made");
        directory
    }

    #[test]
    fn an_atlas_is_loaded_through_the_asset_layer() {
        let directory = test_directory("an_atlas_is_loaded_through_the_asset_layer");
        let cell_px = UVec2::new(6, 12);
        let size_px = UVec2::new(6, 12);

        // The three files of an atlas: the description, the image of the
        // coverage and the blob of the shape features.
        let file = AtlasFile {
            version: ATLAS_FILE_VERSION,
            cell_px,
            weight: "regular".to_owned(),
            atlas: AtlasDesc::grid(cell_px, size_px, 1),
            table: GlyphTable::new(),
            image: "atlas.png".to_owned(),
            descriptors: "desc.bin".to_owned(),
            fallback_glyphs: 0,
        };
        std::fs::write(
            directory.join("glyphs_regular.ron"),
            ron::to_string(&file).expect("the description is written"),
        )
        .expect("the description is written");

        let image = std::fs::File::create(directory.join("atlas.png")).expect("the image is made");
        let mut encoder = png::Encoder::new(image, size_px.x, size_px.y);
        encoder.set_color(png::ColorType::Grayscale);
        encoder.set_depth(png::BitDepth::Eight);
        {
            // The writer is dropped at the end of the block, so that the
            // image is whole before it is read.
            let mut writer = encoder.write_header().expect("the header is written");
            writer
                .write_image_data(&[128_u8; 72])
                .expect("the pixels are written");
        }

        std::fs::write(
            directory.join("desc.bin"),
            vec![0_u8; std::mem::size_of::<GlyphDesc>()],
        )
        .expect("the blob is written");

        let mut server = gf_assets::AssetServer::new();
        server.add_loader(Box::new(AtlasLoader));
        let handle = server.load::<AtlasAsset>(&directory.join("glyphs_regular.ron"));

        let events = server.drain_events();
        let atlas = server
            .get(&handle)
            .unwrap_or_else(|| panic!("the atlas is loaded: {events:?}"));
        assert_eq!(atlas.file.cell_px, cell_px);
        assert_eq!(atlas.coverage().len(), 72);
        assert_eq!(atlas.descriptors.len(), 1);
        assert_eq!(atlas.coverage_at(0, 0, 0), Some(128));

        let _ = std::fs::remove_dir_all(&directory);
    }

    #[test]
    fn an_atlas_of_a_version_the_engine_does_not_know_is_refused() {
        let directory = test_directory("an_atlas_of_a_version_the_engine_does_not_know_is_refused");
        std::fs::write(
            directory.join("glyphs_regular.ron"),
            "(version: 99, cell_px: (6, 12), weight: \"regular\")",
        )
        .expect("the description is written");

        let mut server = gf_assets::AssetServer::new();
        server.add_loader(Box::new(AtlasLoader));
        let handle = server.load::<AtlasAsset>(&directory.join("glyphs_regular.ron"));

        assert!(server.get(&handle).is_none(), "the atlas is not loaded");
        assert!(matches!(
            server.drain_events().first(),
            Some(gf_assets::AssetEvent::Failed { .. })
        ));

        let _ = std::fs::remove_dir_all(&directory);
    }
}
