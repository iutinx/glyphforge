//! Glyph materials: how a material ID turns into glyphs and colours.
//!
//! Each material in the world (water, grass, stone, highlights) has a
//! `GlyphMaterial` file describing its selection mode, ramp, edge glyphs,
//! shape-matching candidates, colour rules and glow
//! (docs/architecture.md 9.3–9.5, `docs/formats/glyph_material.md`).
//!
//! The file holds authored **characters**; [`GlyphMaterialAsset::resolve`]
//! turns them into atlas indices against a [`GlyphTable`], falling back to
//! the table's fallback glyph (with a warning) for any missing character.

use std::any::Any;
use std::path::Path;

use gf_assets::{AssetError, AssetLoader, FileSource, Versioned, read_versioned};
use serde::{Deserialize, Serialize};

use crate::atlas::GlyphTable;
use crate::color::Rgba8;

/// The version of the glyph material file format.
pub const GLYPH_MATERIAL_FILE_VERSION: u32 = 2;

/// Which algorithm selects a cell's glyph for a material
/// (docs/architecture.md 9.3).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GlyphMode {
    /// Mode A: pick from the ordered ramp by cell brightness.
    #[default]
    Ramp,
    /// Mode B: pick an edge glyph on depth/material boundaries, else use the ramp.
    EdgeRamp,
    /// Mode C: match the cell's brightness grid against baked glyph descriptors.
    ShapeMatch,
}

/// How the foreground colour of a cell is derived from the lit scene
/// (docs/architecture.md 9.4).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum FgRule {
    /// Multiply and saturate the lit scene colour.
    FromScene {
        /// Brightness multiplier applied to the scene colour.
        boost: f32,
        /// Saturation multiplier (`1.0` keeps the scene saturation).
        saturate: f32,
    },
    /// A fixed sRGB colour.
    Flat(Rgba8),
}

impl Default for FgRule {
    fn default() -> Self {
        Self::FromScene {
            boost: 1.0,
            saturate: 1.0,
        }
    }
}

/// How the background colour of a cell is derived from the lit scene
/// (docs/architecture.md 9.4).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum BgRule {
    /// Darken the scene colour by a factor (`0.0` = black, `1.0` = scene).
    Darken(f32),
    /// A fixed sRGB colour.
    Flat(Rgba8),
    /// Transparent background, showing the layer beneath.
    Transparent,
}

impl Default for BgRule {
    fn default() -> Self {
        Self::Darken(0.15)
    }
}

/// Foreground, background and optional palette quantisation rules for a material.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ColorRule {
    /// How the foreground colour is computed.
    pub fg: FgRule,
    /// How the background colour is computed.
    pub bg: BgRule,
    /// Optional palette name for quantisation.
    ///
    /// Reserved as a seam for M5; must remain `None` in M4.
    #[serde(default)]
    pub palette: Option<String>,
}

/// Per-term weights for mode C shape matching (docs/architecture.md 9.3).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Weights {
    /// Weight of the mean-coverage difference term.
    pub mean: f32,
    /// Weight of the 4x8 shape-grid squared error term.
    pub shape: f32,
    /// Weight of the edge-orientation term.
    pub edge: f32,
}

impl Default for Weights {
    fn default() -> Self {
        Self {
            mean: 1.0,
            shape: 0.6,
            edge: 0.8,
        }
    }
}

/// Per-material animation and temporal stability settings (added in v2).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct MaterialAnimation {
    /// Temporal shimmer frequency in radians/sec (`0.0` = static).
    pub shimmer_speed: f32,
    /// Luma perturbation amplitude before glyph selection (`0.0` = none).
    pub shimmer_amplitude: f32,
    /// Temporal stability multiplier on hysteresis (`1.0` = steady, `0.0` = free boil).
    pub stability: f32,
}

impl Default for MaterialAnimation {
    fn default() -> Self {
        Self {
            shimmer_speed: 0.0,
            shimmer_amplitude: 0.0,
            stability: 1.0,
        }
    }
}

/// A glyph material as it is written to disk.
///
/// The file starts with `version: 1` (`docs/formats/glyph_material.md`).
/// Ramps, edge glyphs and candidate lists are authored as strings of
/// characters, one character per glyph.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GlyphMaterialFile {
    /// The version of the format.
    pub version: u32,
    /// Unique identifier of the material (e.g. `"water"`, `"stone"`).
    pub id: String,
    /// Selection mode for this material.
    pub mode: GlyphMode,
    /// Ordered ramp of glyphs, darkest first (Mode A and fallback for Mode B).
    pub ramp: String,
    /// Edge glyphs in orientation-bucket order (`| / - \`).
    #[serde(default)]
    pub edge_glyphs: String,
    /// Bounded candidate list for Mode C shape matching.
    #[serde(default)]
    pub candidates: String,
    /// Whether the depth/material edge overlay is enabled for this material
    /// (spike S1).
    #[serde(default)]
    pub edge_overlay: bool,
    /// Foreground and background colour rules.
    #[serde(default)]
    pub color: ColorRule,
    /// Emissive glow strength (`0.0`..`1.0`).
    #[serde(default)]
    pub glow: f32,
    /// Weights for Mode C shape matching.
    #[serde(default)]
    pub weights: Weights,
    /// Per-material shimmer animation and temporal stability (v2+).
    #[serde(default)]
    pub animation: MaterialAnimation,
}

impl Default for GlyphMaterialFile {
    fn default() -> Self {
        Self {
            version: GLYPH_MATERIAL_FILE_VERSION,
            id: String::new(),
            mode: GlyphMode::default(),
            ramp: " .:-=+*#%@".to_owned(),
            edge_glyphs: "|/-\\".to_owned(),
            candidates: String::new(),
            edge_overlay: false,
            color: ColorRule::default(),
            glow: 0.0,
            weights: Weights::default(),
            animation: MaterialAnimation::default(),
        }
    }
}

impl Versioned for GlyphMaterialFile {
    const VERSION: u32 = GLYPH_MATERIAL_FILE_VERSION;
}

/// A loaded glyph material asset. The glyph lists still hold authored
/// characters; call [`GlyphMaterialAsset::resolve`] to turn them into atlas
/// indices.
#[derive(Clone, Debug, PartialEq)]
pub struct GlyphMaterialAsset {
    /// The parsed material definition.
    pub file: GlyphMaterialFile,
}

/// A warning produced while resolving a [`GlyphMaterialAsset`] against a
/// [`GlyphTable`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MaterialWarning {
    /// The material's `id`.
    pub material_id: String,
    /// Which field contained the missing character (`"ramp"`, `"edge_glyphs"`, `"candidates"`).
    pub field: &'static str,
    /// The character that was not in the atlas table.
    pub character: char,
    /// The fallback glyph index substituted for it (`None` if the table itself
    /// has no fallback).
    pub fallback_index: Option<u32>,
}

/// A glyph material with every character resolved to an atlas index.
///
/// Built by [`GlyphMaterialAsset::resolve`] and consumed by the renderer's
/// material table upload (M4c).
#[derive(Clone, Debug, PartialEq)]
pub struct ResolvedGlyphMaterial {
    /// Unique identifier of the material.
    pub id: String,
    /// Selection mode.
    pub mode: GlyphMode,
    /// Atlas indices for the ramp, darkest first.
    pub ramp: Vec<u32>,
    /// Atlas indices for the edge glyphs, by orientation bucket.
    pub edge_glyphs: Vec<u32>,
    /// Atlas indices for Mode C candidates.
    pub candidates: Vec<u32>,
    /// Whether the edge overlay is enabled.
    pub edge_overlay: bool,
    /// Colour rules.
    pub color: ColorRule,
    /// Glow strength.
    pub glow: f32,
    /// Shape-matching weights.
    pub weights: Weights,
    /// Per-material shimmer animation and temporal stability.
    pub animation: MaterialAnimation,
}

impl GlyphMaterialAsset {
    /// Resolves every character in `ramp`, `edge_glyphs` and `candidates` to
    /// an atlas index via `table`.
    ///
    /// A character missing from `table` is replaced with the table's fallback
    /// glyph index (or `0` if the table has no fallback) and recorded in the
    /// returned warnings. Nothing is dropped silently, so every list keeps
    /// its length.
    #[must_use]
    pub fn resolve(&self, table: &GlyphTable) -> (ResolvedGlyphMaterial, Vec<MaterialWarning>) {
        let mut warnings = Vec::new();
        let ramp = resolve_list(&self.file.id, "ramp", &self.file.ramp, table, &mut warnings);
        let edge_glyphs = resolve_list(
            &self.file.id,
            "edge_glyphs",
            &self.file.edge_glyphs,
            table,
            &mut warnings,
        );
        let candidates = resolve_list(
            &self.file.id,
            "candidates",
            &self.file.candidates,
            table,
            &mut warnings,
        );

        let resolved = ResolvedGlyphMaterial {
            id: self.file.id.clone(),
            mode: self.file.mode,
            ramp,
            edge_glyphs,
            candidates,
            edge_overlay: self.file.edge_overlay,
            color: self.file.color.clone(),
            glow: self.file.glow,
            weights: self.file.weights,
            animation: self.file.animation,
        };
        (resolved, warnings)
    }
}

fn resolve_list(
    material_id: &str,
    field: &'static str,
    chars: &str,
    table: &GlyphTable,
    warnings: &mut Vec<MaterialWarning>,
) -> Vec<u32> {
    let mut indices = Vec::with_capacity(chars.chars().count());
    for ch in chars.chars() {
        if let Some(entry) = table.lookup(ch) {
            indices.push(entry.index);
        } else {
            let fallback_index = table.lookup_or_fallback(ch).map(|entry| entry.index);
            warnings.push(MaterialWarning {
                material_id: material_id.to_owned(),
                field,
                character: ch,
                fallback_index,
            });
            indices.push(fallback_index.unwrap_or(0));
        }
    }
    indices
}

/// The asset-layer loader for glyph material files.
///
/// Reads versioned RON files with an empty migration chain at version 1 (see
/// [`crate::atlas::AtlasLoader`] for the pattern when version 2 arrives).
#[derive(Clone, Copy, Debug, Default)]
pub struct GlyphMaterialLoader;

fn migrate_v1_to_v2(bytes: &[u8]) -> Result<Vec<u8>, AssetError> {
    let text = std::str::from_utf8(bytes).map_err(|error| AssetError::Parse {
        path: std::path::PathBuf::from("material_v1.ron"),
        message: error.to_string(),
    })?;
    let migrated = text.replacen("version: 1", "version: 2", 1);
    Ok(migrated.into_bytes())
}

impl GlyphMaterialLoader {
    /// The migration chain for glyph material files (`v1 -> v2`).
    #[must_use]
    pub const fn migrations() -> &'static [gf_assets::Migration] {
        &[gf_assets::Migration {
            from: 1,
            migrate: migrate_v1_to_v2,
        }]
    }
}

impl AssetLoader for GlyphMaterialLoader {
    fn extension(&self) -> &'static str {
        "ron"
    }

    fn load(
        &self,
        bytes: &[u8],
        path: &Path,
        files: &dyn FileSource,
    ) -> Result<Box<dyn Any>, AssetError> {
        let file: GlyphMaterialFile = read_versioned(
            bytes,
            path,
            Self::migrations(),
            files.is_strict(),
            &["id", "mode", "ramp"],
        )?;
        Ok(Box::new(GlyphMaterialAsset { file }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::atlas::GlyphEntry;

    fn sample_v1_bytes() -> &'static [u8] {
        include_bytes!("../tests/data/material_v1.ron")
    }

    #[test]
    fn a_material_round_trips_through_read_versioned() {
        let file: GlyphMaterialFile = read_versioned(
            sample_v1_bytes(),
            Path::new("material_v1.ron"),
            GlyphMaterialLoader::migrations(),
            true,
            &["id", "mode", "ramp"],
        )
        .expect("v1 sample loads in strict mode");

        assert_eq!(file.version, GLYPH_MATERIAL_FILE_VERSION);
        assert_eq!(file.id, "water");
        assert_eq!(file.mode, GlyphMode::ShapeMatch);
        assert_eq!(file.ramp, " .:~oO@");
        assert_eq!(file.edge_glyphs, "|/-\\");
        assert_eq!(file.candidates, "oO0|'.~:*✦");
        assert!(file.edge_overlay);

        let re_encoded = ron::ser::to_string_pretty(&file, ron::ser::PrettyConfig::default())
            .expect("material serialises");
        let reparsed: GlyphMaterialFile = read_versioned(
            re_encoded.as_bytes(),
            Path::new("material_v1.ron"),
            GlyphMaterialLoader::migrations(),
            true,
            &["id", "mode", "ramp"],
        )
        .expect("re-encoded material parses back");
        assert_eq!(reparsed, file);
    }

    #[test]
    fn a_material_of_an_unknown_version_is_refused() {
        let ron = r#"(version: 99, id: "future", mode: Ramp, ramp: " .@")"#;
        let err = read_versioned::<GlyphMaterialFile>(
            ron.as_bytes(),
            Path::new("future.glyphmat.ron"),
            GlyphMaterialLoader::migrations(),
            false,
            &["id", "mode", "ramp"],
        )
        .expect_err("version 99 must be refused before reading data");
        assert!(matches!(err, AssetError::Version { found: 99, .. }));
    }

    #[test]
    fn a_material_with_unknown_fields_warns_in_dev_and_errors_in_strict() {
        let ron = r#"(version: 1, id: "stone", mode: Ramp, ramp: " .@", mystery: true)"#;
        assert!(
            read_versioned::<GlyphMaterialFile>(
                ron.as_bytes(),
                Path::new("stone.glyphmat.ron"),
                GlyphMaterialLoader::migrations(),
                false,
                &["id", "mode", "ramp"],
            )
            .is_ok(),
            "dev mode warns and succeeds"
        );
        let err = read_versioned::<GlyphMaterialFile>(
            ron.as_bytes(),
            Path::new("stone.glyphmat.ron"),
            GlyphMaterialLoader::migrations(),
            true,
            &["id", "mode", "ramp"],
        )
        .expect_err("strict mode refuses unknown fields");
        assert!(matches!(err, AssetError::UnknownFields { .. }));
    }

    #[test]
    fn migration_chain_upgrades_v1_to_v2() {
        assert_eq!(GlyphMaterialLoader::migrations().len(), 1);
        let migrated: GlyphMaterialFile = read_versioned(
            sample_v1_bytes(),
            Path::new("material_v1.ron"),
            GlyphMaterialLoader::migrations(),
            true,
            &["id", "mode", "ramp"],
        )
        .expect("v1 sample migrates cleanly to v2");
        assert_eq!(migrated.version, 2);
        assert_eq!(migrated.animation, MaterialAnimation::default());
    }

    #[test]
    fn characters_resolve_to_atlas_indices_with_fallback_warning() {
        let mut table = GlyphTable::new().with_fallback('?');
        table.insert(' ', GlyphEntry { index: 0, cells: 1 });
        table.insert(
            '?',
            GlyphEntry {
                index: 31,
                cells: 1,
            },
        );
        table.insert(
            '.',
            GlyphEntry {
                index: 14,
                cells: 1,
            },
        );
        table.insert(
            '@',
            GlyphEntry {
                index: 32,
                cells: 1,
            },
        );
        table.insert(
            '|',
            GlyphEntry {
                index: 92,
                cells: 1,
            },
        );

        let asset = GlyphMaterialAsset {
            file: GlyphMaterialFile {
                id: "test".to_owned(),
                mode: GlyphMode::EdgeRamp,
                ramp: " .@".to_owned(),
                edge_glyphs: "|".to_owned(),
                candidates: " .✦".to_owned(),
                ..GlyphMaterialFile::default()
            },
        };

        let (resolved, warnings) = asset.resolve(&table);
        assert_eq!(resolved.ramp, vec![0, 14, 32]);
        assert_eq!(resolved.edge_glyphs, vec![92]);
        assert_eq!(
            resolved.candidates,
            vec![0, 14, 31],
            "missing '✦' resolves to the fallback index 31 and keeps list length"
        );
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0].field, "candidates");
        assert_eq!(warnings[0].character, '✦');
        assert_eq!(warnings[0].fallback_index, Some(31));
    }

    #[test]
    fn loader_loads_through_asset_server() {
        let mut path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
        path.push("tests/data/material_v1.ron");

        let mut server = gf_assets::AssetServer::new().strict();
        server.add_loader(Box::new(GlyphMaterialLoader));
        let handle = server.load::<GlyphMaterialAsset>(&path);
        let events = server.drain_events();
        let asset = server
            .get(&handle)
            .unwrap_or_else(|| panic!("material_v1.ron failed to load: {events:?}"));
        assert_eq!(asset.file.id, "water");
    }
}
