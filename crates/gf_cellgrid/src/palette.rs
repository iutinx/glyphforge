//! Palette quantization assets (`*.palette.ron`).
//!
//! Used by `gf_cellgrid::reference_glyphize` and the GPU glyphize pass
//! when palette quantization is enabled.

use std::any::Any;
use std::path::Path;

use gf_assets::{AssetError, AssetLoader, FileSource, Migration, Versioned, read_versioned};
use serde::{Deserialize, Serialize};

use crate::color::Rgba8;

/// Current version of `*.palette.ron`.
pub const PALETTE_FILE_VERSION: u32 = 1;

/// Maximum number of colors in a GPU-quantized palette.
pub const MAX_PALETTE_COLORS: usize = 32;

/// Versioned RON palette file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaletteFile {
    /// Format version (`1`).
    pub version: u32,
    /// Unique palette identifier.
    pub id: String,
    /// Palette colors in sRGB RGBA8.
    pub colors: Vec<Rgba8>,
}

impl Default for PaletteFile {
    fn default() -> Self {
        Self {
            version: PALETTE_FILE_VERSION,
            id: String::new(),
            colors: Vec::new(),
        }
    }
}

impl Versioned for PaletteFile {
    const VERSION: u32 = PALETTE_FILE_VERSION;
}

/// Loaded palette asset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaletteAsset {
    /// Parsed file.
    pub file: PaletteFile,
}

/// Asset loader for `*.palette.ron`.
#[derive(Clone, Copy, Debug, Default)]
pub struct PaletteLoader;

impl PaletteLoader {
    /// Migration chain for palette files (empty at v1).
    #[must_use]
    pub const fn migrations() -> &'static [Migration] {
        &[]
    }
}

impl AssetLoader for PaletteLoader {
    fn extension(&self) -> &'static str {
        "ron"
    }

    fn load(
        &self,
        bytes: &[u8],
        path: &Path,
        files: &dyn FileSource,
    ) -> Result<Box<dyn Any>, AssetError> {
        let file: PaletteFile = read_versioned(
            bytes,
            path,
            Self::migrations(),
            files.is_strict(),
            &["id", "colors"],
        )?;
        Ok(Box::new(PaletteAsset { file }))
    }
}

/// Returns the nearest color in `palette_linear` (squared Euclidean distance
/// in linear RGB; ties break toward lower index).
#[must_use]
pub fn quantize_linear(rgb: [f32; 3], palette_linear: &[[f32; 3]]) -> [f32; 3] {
    let Some(&first) = palette_linear.first() else {
        return rgb;
    };
    let mut best = first;
    let mut best_d2 = dist2(rgb, first);
    for &cand in palette_linear.iter().skip(1) {
        let d2 = dist2(rgb, cand);
        if d2 < best_d2 {
            best_d2 = d2;
            best = cand;
        }
    }
    best
}

fn dist2(a: [f32; 3], b: [f32; 3]) -> f32 {
    let dr = a[0] - b[0];
    let dg = a[1] - b[1];
    let db = a[2] - b[2];
    dr * dr + dg * dg + db * db
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantize_picks_nearest_and_breaks_ties_to_lower_index() {
        let pal = [[0.0, 0.0, 0.0], [1.0, 1.0, 1.0]];
        assert_eq!(quantize_linear([0.2, 0.2, 0.2], &pal), [0.0, 0.0, 0.0]);
        assert_eq!(quantize_linear([0.8, 0.8, 0.8], &pal), [1.0, 1.0, 1.0]);
        // Exact tie -> index 0 wins.
        assert_eq!(quantize_linear([0.5, 0.5, 0.5], &pal), [0.0, 0.0, 0.0]);
    }
}
