//! The bake itself: the fonts, the cells and what comes out.
//!
//! One bake is one cell size and one weight. It draws every character of
//! the manifest, puts the drawings in a grid of cells, and writes down
//! where each character is (docs/architecture.md 8.4, 9.9).

use std::path::PathBuf;

use gf_cellgrid::GlyphDesc;
use gf_cellgrid::atlas::{ATLAS_FILE_VERSION, AtlasDesc, AtlasFile, GlyphEntry, GlyphTable};
use gf_core::glam::UVec2;
use tracing::{info, warn};

use crate::descriptor;
use crate::font::LoadedFont;

/// The character drawn for the ones no font has.
pub const FALLBACK_GLYPH: char = '?';

/// What went wrong in a bake.
#[derive(Debug)]
pub enum BakeError {
    /// A file could not be read.
    Read {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        source: std::io::Error,
    },
    /// A file could not be written.
    Write {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        source: std::io::Error,
    },
    /// The file is not a font.
    Font {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        source: ab_glyph::InvalidFont,
    },
    /// The font has no size.
    NoEm {
        /// The file.
        path: PathBuf,
    },
    /// The image could not be written.
    Image {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        source: png::EncodingError,
    },
    /// The image could not be read.
    Decode {
        /// The file.
        path: PathBuf,
        /// What went wrong.
        source: png::DecodingError,
    },
    /// The file could not be written as RON.
    Format {
        /// What went wrong.
        source: ron::Error,
    },
    /// The file is not what it should be.
    Unexpected {
        /// The file.
        path: PathBuf,
        /// What was wrong with it.
        message: String,
    },
}

impl std::fmt::Display for BakeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Read { path, source } => write!(f, "cannot read {}: {source}", path.display()),
            Self::Write { path, source } => {
                write!(f, "cannot write {}: {source}", path.display())
            }
            Self::Font { path, source } => {
                write!(f, "{} is not a font: {source}", path.display())
            }
            Self::NoEm { path } => write!(f, "{} has no size", path.display()),
            Self::Image { path, source } => {
                write!(f, "cannot write the image {}: {source}", path.display())
            }
            Self::Decode { path, source } => {
                write!(f, "cannot read the image {}: {source}", path.display())
            }
            Self::Format { source } => write!(f, "cannot write the file: {source}"),
            Self::Unexpected { path, message } => {
                write!(f, "{} is not what it should be: {message}", path.display())
            }
        }
    }
}

impl std::error::Error for BakeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Read { source, .. } | Self::Write { source, .. } => Some(source),
            Self::Font { source, .. } => Some(source),
            Self::Image { source, .. } => Some(source),
            Self::Decode { source, .. } => Some(source),
            Self::Format { source } => Some(source),
            Self::Unexpected { .. } | Self::NoEm { .. } => None,
        }
    }
}

impl From<std::io::Error> for BakeError {
    fn from(source: std::io::Error) -> Self {
        Self::Write {
            path: PathBuf::new(),
            source,
        }
    }
}

/// A font, and the font behind it for the characters it does not have.
pub struct FontChain {
    /// The name of the weight: `regular` or `bold`.
    pub weight: String,
    /// The font the glyphs come from.
    pub primary: LoadedFont,
    /// The font for the characters the primary does not have.
    pub fallback: LoadedFont,
}

/// What a bake produces.
pub struct Baked {
    /// What goes into the atlas file.
    pub file: AtlasFile,
    /// The atlas image: one byte of coverage per pixel.
    pub image: Vec<u8>,
    /// The shape features of the glyphs, in atlas order.
    pub descriptors: Vec<GlyphDesc>,
}

/// Bakes the atlas of one cell size and weight.
///
/// The first glyph of the atlas is the blank one, which the space uses
/// (docs/architecture.md 8.4, appendix B). The glyphs follow in the
/// order of `characters`.
#[must_use]
pub fn bake(chain: &FontChain, cell_px: UVec2, characters: &[char]) -> Baked {
    check_metrics(&chain.primary, cell_px);

    let mut table = GlyphTable::new().with_fallback(FALLBACK_GLYPH);
    let mut tiles: Vec<Vec<u8>> = Vec::with_capacity(characters.len());
    let mut descriptors: Vec<GlyphDesc> = Vec::with_capacity(characters.len());
    let mut fallback_glyphs = 0_u32;
    let mut fallback_characters: Vec<char> = Vec::new();

    // The first tile is the blank one.
    let blank = vec![0_u8; cell_pixels(cell_px)];
    tiles.push(blank.clone());
    descriptors.push(descriptor::describe(&blank, cell_px));

    for &ch in characters {
        if ch == ' ' {
            table.insert(ch, GlyphEntry { index: 0, cells: 1 });
            continue;
        }

        // A character no font has is drawn with the fallback glyph, and
        // the mistake is logged. The bake carries on, because a missing
        // glyph is not a reason to stop the engine from having an atlas.
        let (coverage, from_fallback) = if let Some(drawn) = draw(chain, ch, cell_px) {
            drawn
        } else {
            warn!(character = %ch, "no font has this character");
            draw(chain, FALLBACK_GLYPH, cell_px).map_or_else(
                || (vec![0_u8; cell_pixels(cell_px)], true),
                |(coverage, _)| (coverage, true),
            )
        };
        if from_fallback {
            fallback_glyphs += 1;
            fallback_characters.push(ch);
        }

        let index = u32::try_from(tiles.len()).unwrap_or(u32::MAX);
        table.insert(ch, GlyphEntry { index, cells: 1 });
        descriptors.push(descriptor::describe(&coverage, cell_px));
        tiles.push(coverage);
    }

    if !fallback_characters.is_empty() {
        info!(
            characters = ?fallback_characters,
            "these characters came from the fallback font"
        );
    }

    let glyph_count = u32::try_from(tiles.len()).unwrap_or(u32::MAX);
    let (cols, size_px) = layout(glyph_count, cell_px);
    let image = pack(&tiles, cols, cell_px);

    let file = AtlasFile {
        version: ATLAS_FILE_VERSION,
        cell_px,
        weight: chain.weight.clone(),
        atlas: AtlasDesc::grid(cell_px, size_px, glyph_count),
        table,
        image: format!("atlas_{}.png", chain.weight),
        descriptors: format!("desc_{}.bin", chain.weight),
        fallback_glyphs,
    };

    Baked {
        file,
        image,
        descriptors,
    }
}

/// Draws the character with the first font that has it.
///
/// The flag says whether the glyph came from the fallback font.
fn draw(chain: &FontChain, ch: char, cell_px: UVec2) -> Option<(Vec<u8>, bool)> {
    for (index, font) in [&chain.primary, &chain.fallback].into_iter().enumerate() {
        if !font.has_glyph(ch) {
            continue;
        }
        if let Some(coverage) = font.coverage(ch, cell_px) {
            return Some((coverage, index == 1));
        }
    }
    None
}

/// How many glyphs fit in a row, and how big the atlas is.
fn layout(glyph_count: u32, cell_px: UVec2) -> (u32, UVec2) {
    let count = glyph_count.max(1);
    let cols = count.isqrt().max(1);
    let cols = if cols * cols >= count { cols } else { cols + 1 };
    let rows = count.div_ceil(cols);
    let size = UVec2::new(cols * cell_px.x, rows * cell_px.y);
    (cols, size)
}

/// Puts the glyphs into the grid of the atlas.
fn pack(tiles: &[Vec<u8>], cols: u32, cell_px: UVec2) -> Vec<u8> {
    let rows = u32::try_from(tiles.len())
        .unwrap_or(u32::MAX)
        .div_ceil(cols.max(1));
    let mut image = vec![0_u8; cell_pixels(UVec2::new(cols * cell_px.x, rows * cell_px.y))];

    for (index, tile) in tiles.iter().enumerate() {
        let index = u32::try_from(index).unwrap_or(u32::MAX);
        let column = index % cols;
        let row = index / cols;
        let origin_x = column * cell_px.x;
        let origin_y = row * cell_px.y;
        for y in 0..cell_px.y {
            for x in 0..cell_px.x {
                let source = usize::try_from(y * cell_px.x + x).unwrap_or(0);
                let Some(value) = tile.get(source) else {
                    continue;
                };
                let target_x = origin_x + x;
                let target_y = origin_y + y;
                let target =
                    usize::try_from(target_y * image_width(cell_px, cols) + target_x).unwrap_or(0);
                if let Some(slot) = image.get_mut(target) {
                    *slot = *value;
                }
            }
        }
    }
    image
}

/// The width of the atlas image, in pixels.
fn image_width(cell_px: UVec2, cols: u32) -> u32 {
    cols * cell_px.x
}

/// How many pixels a cell holds.
fn cell_pixels(cell_px: UVec2) -> usize {
    usize::try_from(cell_px.x)
        .ok()
        .and_then(|width| usize::try_from(cell_px.y).ok().map(|height| width * height))
        .unwrap_or(0)
}

/// Warns when the font and the cell do not agree.
fn check_metrics(font: &LoadedFont, cell_px: UVec2) {
    let height = f32::from(u16::try_from(cell_px.y).unwrap_or(u16::MAX));
    let width = f32::from(u16::try_from(cell_px.x).unwrap_or(u16::MAX));
    let units = font.units_per_em();
    if units <= 0.0 {
        return;
    }
    let per_unit = height / units;
    let ascent = font.ascent() * per_unit;
    let descent = font.descent() * per_unit;
    let line_box = ascent + descent;
    let baseline = font.baseline(cell_px);

    info!(
        font = %font.name,
        units = font.units_per_em(),
        ascent,
        descent,
        baseline,
        "the metrics of the font"
    );

    if line_box > height {
        warn!(
            font = %font.name,
            line_box,
            height,
            cut = (line_box - height) / 2.0,
            "the font is taller than the cell, the tops and the bottoms of the glyphs are cut off"
        );
    }
    if let Some(advance) = font.advance_px('M', cell_px)
        && (advance - width).abs() > 0.01
    {
        warn!(
            font = %font.name,
            advance,
            width,
            "the glyphs of the font are not as wide as the cell"
        );
    }
}

#[cfg(test)]
mod tests {
    use std::fmt::Write;

    use super::*;

    fn fonts_dir() -> PathBuf {
        let mut path = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        path.pop();
        path.pop();
        path.join("assets/fonts")
    }

    fn chain(weight: &str) -> FontChain {
        let dir = fonts_dir();
        FontChain {
            weight: weight.to_owned(),
            primary: LoadedFont::load("iosevka_term", &dir.join("iosevka_term_regular.ttf"))
                .expect("the font is there"),
            fallback: LoadedFont::load("unifont", &dir.join("unifont_18.0.02.otf"))
                .expect("the font is there"),
        }
    }

    fn default_characters() -> Vec<char> {
        crate::manifest::characters(&fonts_dir().join(crate::manifest::DEFAULT_GLYPH_SET))
            .expect("the default glyph set loads")
    }

    #[test]
    fn the_atlas_holds_every_character_of_the_manifest() {
        let chain = chain("regular");
        let characters = default_characters();
        let baked = bake(&chain, UVec2::new(6, 12), &characters);
        assert_eq!(
            baked.file.table.len(),
            characters.len(),
            "every character has a glyph"
        );
        assert_eq!(
            baked.file.atlas.glyph_count,
            u32::try_from(characters.len()).unwrap_or(0)
        );
    }

    #[test]
    fn the_first_glyph_is_the_blank_one() {
        let chain = chain("regular");
        let baked = bake(&chain, UVec2::new(6, 12), &default_characters());
        let space = baked.file.table.lookup(' ').expect("the space is there");
        assert_eq!(space.index, 0);
        assert_eq!(baked.descriptors[0].mean, 0, "the blank glyph has no ink");
    }

    #[test]
    fn the_image_is_as_big_as_the_layout_says() {
        let chain = chain("regular");
        let cell = UVec2::new(6, 12);
        let baked = bake(&chain, cell, &default_characters());
        assert_eq!(
            baked.image.len(),
            (baked.file.atlas.size_px.x * baked.file.atlas.size_px.y) as usize
        );
        assert_eq!(baked.file.atlas.cell_px, cell);
    }

    #[test]
    fn every_glyph_is_inside_the_atlas() {
        let chain = chain("regular");
        let baked = bake(&chain, UVec2::new(6, 12), &default_characters());
        let last = baked.file.atlas.glyph_count - 1;
        assert!(baked.file.atlas.position(last).is_some());
        assert!(baked.file.atlas.position(last + 1).is_none());
    }

    #[test]
    fn the_bake_is_the_same_every_time() {
        let chain = chain("regular");
        let characters = default_characters();
        let first = bake(&chain, UVec2::new(10, 20), &characters);
        let second = bake(&chain, UVec2::new(10, 20), &characters);
        assert_eq!(first.image, second.image);
        assert_eq!(first.descriptors, second.descriptors);
        assert_eq!(first.file, second.file);
    }

    /// The coverage of a glyph, as the bytes of its tile.
    ///
    /// The atlas is a grid of cells, so the pixels of a glyph are a row
    /// apart: the row of the atlas is the stride.
    fn tile(baked: &Baked, glyph: u32) -> Vec<u8> {
        let atlas = baked.file.atlas;
        let position = atlas.position(glyph).expect("the glyph is in the atlas");
        let stride = atlas.size_px.x;
        let cell = atlas.cell_px;
        let mut bytes = Vec::with_capacity((cell.x * cell.y) as usize);
        for y in 0..cell.y {
            for x in 0..cell.x {
                let index = (position.y + y) * stride + position.x + x;
                let value = baked
                    .image
                    .get(usize::try_from(index).unwrap_or(0))
                    .copied()
                    .unwrap_or(0);
                bytes.push(value);
            }
        }
        bytes
    }

    /// The coverage of a glyph, as text.
    fn hex(bytes: &[u8]) -> String {
        let mut text = String::with_capacity(bytes.len() * 2);
        for byte in bytes {
            let _ = write!(text, "{byte:02x}");
        }
        text
    }

    #[test]
    fn the_glyphs_are_the_same_as_the_goldens() {
        // The goldens are the coverage of the glyphs as they were baked.
        // A change of the font, of the rasteriser or of the placement
        // shows up here.
        let chain = chain("regular");
        let baked = bake(&chain, UVec2::new(6, 12), &default_characters());

        for (ch, expected) in [
            (
                '@',
                "00010c00000005bdcd960000497300a51700614853cd2e006247b88b2f006247ab7a2f006247ab7a2f006247ad812b00604999bd05003e8a00000000019cd7b60000000000000000",
            ),
            (
                '\u{2551}',
                "008776540000008776540000008776540000008776540000008776540000008776540000008776540000008776540000008776540000008776540000008776540000008776540000",
            ),
            (
                '\u{2593}',
                "6c7584926b00928d7d6e5a00706f7f8e79008b9284745000776c7889810085938b7a48007d6e728285007e909080460085746d7b8400798893864a008a7a6c7580007281908d5200",
            ),
            (
                '\u{0416}',
                "00000000000088098d315f007739ab6c4400426eaba011000fa1abb0000000d2ebac000009a8abb100003977aba70a006e43ab763b00a10fab417000000000000000000000000000",
            ),
        ] {
            let entry = baked.file.table.lookup(ch).expect("the character is there");
            let coverage = tile(&baked, entry.index);
            assert_eq!(hex(&coverage), expected, "the glyph of {ch:?} changed");
        }
    }

    #[test]
    fn the_characters_of_the_fallback_font_are_used() {
        // The braille patterns are in Unifont, and the bake says so.
        let chain = chain("regular");
        let baked = bake(&chain, UVec2::new(6, 12), &default_characters());
        assert!(
            baked.file.fallback_glyphs > 0,
            "some characters came from the fallback font"
        );
    }

    #[test]
    fn the_bake_matches_the_files_on_disk() {
        let chain = chain("regular");
        let baked = bake(&chain, UVec2::new(6, 12), &default_characters());
        let dir = fonts_dir().join("bake/6x12");

        let disk_image =
            crate::output::read_image(&dir.join(&baked.file.image), baked.file.atlas.size_px)
                .expect("the baked image is on disk");
        assert_eq!(baked.image, disk_image, "6x12 regular image matches disk");

        let disk_ron =
            std::fs::read(dir.join("glyphs_regular.ron")).expect("the baked RON is on disk");
        let config = ron::ser::PrettyConfig::new().new_line("\n");
        let expected_ron =
            ron::ser::to_string_pretty(&baked.file, config).expect("the baked file serialises");
        assert_eq!(
            expected_ron.as_bytes(),
            disk_ron.as_slice(),
            "6x12 regular RON matches disk"
        );

        let disk_desc =
            std::fs::read(dir.join(&baked.file.descriptors)).expect("the descriptors are on disk");
        assert_eq!(
            bytemuck::cast_slice::<GlyphDesc, u8>(&baked.descriptors),
            disk_desc.as_slice(),
            "6x12 regular descriptors match disk"
        );
    }
}
