//! What the bake draws: reading the glyph set file for the font baker.
//!
//! The character list lives in a versioned RON file
//! (`assets/fonts/glyph_sets/default.glyphset.ron` by default), so the
//! runtime and the baker share one source of truth (docs/architecture.md 9.9).

use std::path::Path;

use anyhow::Context as _;
use gf_cellgrid::glyph_set::{GlyphSet, GlyphSetFile, GlyphSetId};

/// The default glyph set, relative to the fonts directory.
pub const DEFAULT_GLYPH_SET: &str = "glyph_sets/default.glyphset.ron";

/// Loads a glyph set file in strict mode.
///
/// # Errors
///
/// Returns an error if the file cannot be read, cannot be parsed, has an
/// unknown version, or contains unknown fields.
pub fn load(path: &Path) -> anyhow::Result<GlyphSet> {
    let bytes =
        std::fs::read(path).with_context(|| format!("cannot read glyph set {}", path.display()))?;
    let file = GlyphSetFile::read(&bytes, path, true)
        .with_context(|| format!("invalid glyph set {}", path.display()))?;
    Ok(file.to_set(GlyphSetId::default()))
}

/// The characters of a glyph set file, in bake order (the space first).
///
/// # Errors
///
/// Returns an error if the glyph set file cannot be loaded.
pub fn characters(path: &Path) -> anyhow::Result<Vec<char>> {
    let set = load(path)?;
    Ok(set.characters().to_vec())
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn default_set_path() -> PathBuf {
        let mut path = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        path.pop();
        path.pop();
        path.push("assets/fonts");
        path.push(DEFAULT_GLYPH_SET);
        path
    }

    #[test]
    fn the_manifest_starts_with_the_space() {
        // The space is the blank glyph, and it has the first tile.
        let characters = characters(&default_set_path()).expect("default glyph set loads");
        assert_eq!(characters.first(), Some(&' '));
    }

    #[test]
    fn the_manifest_has_no_character_twice() {
        let characters = characters(&default_set_path()).expect("default glyph set loads");
        let mut seen = std::collections::BTreeSet::new();
        for ch in characters {
            assert!(seen.insert(ch), "the character appears twice: {ch:?}");
        }
    }

    #[test]
    fn the_manifest_covers_what_the_engine_draws() {
        let characters = characters(&default_set_path()).expect("default glyph set loads");
        assert!(characters.contains(&'@'), "ascii");
        assert!(characters.contains(&'\u{2554}'), "box drawing");
        assert!(characters.contains(&'\u{2593}'), "block elements");
        assert!(characters.contains(&'\u{2801}'), "braille");
        assert!(characters.contains(&'\u{0416}'), "cyrillic");
        assert!(characters.contains(&'\u{0451}'), "the cyrillic yo");
    }

    #[test]
    fn cyrillic_comes_after_braille() {
        let characters = characters(&default_set_path()).expect("default glyph set loads");
        let braille_end = characters
            .iter()
            .position(|&ch| ch == '\u{28ff}')
            .expect("braille end");
        let cyrillic_start = characters
            .iter()
            .position(|&ch| ch == '\u{0401}')
            .expect("cyrillic start");
        assert!(
            cyrillic_start > braille_end,
            "the bake order puts cyrillic after braille"
        );
    }
}
