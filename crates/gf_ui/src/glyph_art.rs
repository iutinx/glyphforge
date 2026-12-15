//! Authored static glyph-art blocks (`*.glyphart.ron`).

use std::any::Any;
use std::path::Path;

use gf_assets::{AssetError, AssetLoader, FileSource, Migration, Versioned, read_versioned};
use gf_cellgrid::Rgba8;
use serde::{Deserialize, Serialize};

use crate::text::text_display_width;

/// Current version of the `*.glyphart.ron` format.
pub const GLYPH_ART_FILE_VERSION: u32 = 1;

/// On-disk RON representation of an authored glyph art block.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GlyphArtFile {
    /// Format version.
    pub version: u32,
    /// Lines of UTF-8 glyphs.
    pub lines: Vec<String>,
    /// Optional foreground tint.
    pub fg: Option<Rgba8>,
    /// Optional background color.
    pub bg: Option<Rgba8>,
}

impl Versioned for GlyphArtFile {
    const VERSION: u32 = GLYPH_ART_FILE_VERSION;
}

/// Runtime static glyph art block.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GlyphArt {
    /// Lines of UTF-8 glyphs.
    pub lines: Vec<String>,
    /// Optional foreground tint.
    pub fg: Option<Rgba8>,
    /// Optional background color.
    pub bg: Option<Rgba8>,
}

impl GlyphArt {
    /// Creates a [`GlyphArt`] from raw lines.
    #[must_use]
    pub fn from_lines<I, S>(lines: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            lines: lines.into_iter().map(Into::into).collect(),
            fg: None,
            bg: None,
        }
    }

    /// Creates a [`GlyphArt`] from its parsed file representation.
    #[must_use]
    pub fn from_file(file: GlyphArtFile) -> Self {
        Self {
            lines: file.lines,
            fg: file.fg,
            bg: file.bg,
        }
    }

    /// Intrinsic `(width, height)` in cells.
    #[must_use]
    pub fn dimensions(&self) -> (u16, u16) {
        let w = self
            .lines
            .iter()
            .map(|l| text_display_width(l))
            .max()
            .unwrap_or(0);
        let h = u16::try_from(self.lines.len()).unwrap_or(u16::MAX);
        (w, h)
    }
}

/// Asset loader for `*.glyphart.ron` files.
#[derive(Debug, Default)]
pub struct GlyphArtLoader;

impl GlyphArtLoader {
    /// Migration chain for glyph art files (empty at v1).
    #[must_use]
    pub fn migrations() -> &'static [Migration] {
        &[]
    }
}

impl AssetLoader for GlyphArtLoader {
    fn extension(&self) -> &'static str {
        "ron"
    }

    fn load(
        &self,
        bytes: &[u8],
        path: &Path,
        files: &dyn FileSource,
    ) -> Result<Box<dyn Any>, AssetError> {
        let file: GlyphArtFile = read_versioned(
            bytes,
            path,
            Self::migrations(),
            files.is_strict(),
            &["lines"],
        )?;
        Ok(Box::new(GlyphArt::from_file(file)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyph_art_round_trips_through_read_versioned() {
        let file = GlyphArtFile {
            version: GLYPH_ART_FILE_VERSION,
            lines: vec![" /\\ ".to_owned(), "/__\\".to_owned()],
            fg: Some(Rgba8::WHITE),
            bg: None,
        };
        let encoded =
            ron::ser::to_string_pretty(&file, ron::ser::PrettyConfig::default()).expect("encode");
        let decoded: GlyphArtFile = read_versioned(
            encoded.as_bytes(),
            Path::new("logo.glyphart.ron"),
            GlyphArtLoader::migrations(),
            true,
            &[],
        )
        .expect("decode");
        assert_eq!(file, decoded);
        assert_eq!(GlyphArt::from_file(decoded).dimensions(), (4, 2));
    }
}
