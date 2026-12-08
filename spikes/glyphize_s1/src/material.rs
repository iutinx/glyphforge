//! The materials of the world, and how the glyphize draws them.
//!
//! The rows of architecture.md 9.5 are data, not code: each material is
//! one entry of this table, and the glyphize reads the table.

use bytemuck::{Pod, Zeroable};
use gf_cellgrid::atlas::GlyphTable;

/// The id of a material, which is what the G-buffer holds.
pub type MaterialId = u32;

/// The sky.
pub const SKY: MaterialId = 0;

/// The grass.
pub const GRASS: MaterialId = 1;

/// The stone.
pub const STONE: MaterialId = 2;

/// The water.
pub const WATER: MaterialId = 3;

/// The wall.
pub const WALL: MaterialId = 4;

/// The lit windows.
pub const LIGHT: MaterialId = 5;

/// A material, and how the glyphize draws it.
#[derive(Clone, Copy, Debug)]
pub struct Material {
    /// The id of it, which is what the G-buffer holds.
    pub id: MaterialId,
    /// The name of it, for the log.
    pub name: &'static str,
    /// The ramp of it: the characters, from the empty one to the densest.
    pub ramp: &'static str,
    /// The edge glyphs of it: the characters of the four orientations, in
    /// the order the shader buckets them.
    pub edge: &'static str,
    /// How much brighter the glyph is than the scene.
    pub fg_boost: f32,
    /// How much darker the background is than the scene.
    pub bg_darken: f32,
    /// How much of the colour of the scene the glyph keeps.
    pub saturate: f32,
}

/// A material, as the shader sees it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct MaterialGpu {
    /// Where the ramp of the material starts in the ramp buffer.
    pub ramp_offset: u32,
    /// How many glyphs the ramp holds.
    pub ramp_length: u32,
    /// Where the edge glyphs of the material start in the ramp buffer.
    pub edge_offset: u32,
    /// How many edge glyphs the material has.
    pub edge_length: u32,
    /// How much darker the background is than the scene.
    pub bg_darken: f32,
    /// How much brighter the glyph is than the scene.
    pub fg_boost: f32,
    /// How much of the colour of the scene the glyph keeps.
    pub saturate: f32,
    /// How much the material glows. Not used yet.
    pub glow: f32,
    /// How steady the material is. Not used yet.
    pub stability: f32,
    _padding: u32,
}

/// The materials of the spike's scene.
///
/// The ids are the ones the scene shader writes into the G-buffer.
#[must_use]
pub fn table() -> Vec<Material> {
    vec![
        Material {
            id: SKY,
            name: "sky",
            // Sparse and light, the way the reference has it (9.5).
            ramp: " .",
            edge: "",
            fg_boost: 1.0,
            bg_darken: 0.55,
            saturate: 0.6,
        },
        Material {
            id: GRASS,
            name: "grass",
            // Dense fine glyphs, low contrast (9.5).
            ramp: " .:;=+",
            edge: "",
            fg_boost: 1.15,
            bg_darken: 0.30,
            saturate: 0.85,
        },
        Material {
            id: STONE,
            name: "stone",
            // Block glyphs, or a dense ramp of them (9.5).
            ramp: " .:-=+*#",
            edge: "|/-\\",
            fg_boost: 1.0,
            bg_darken: 0.22,
            saturate: 0.45,
        },
        Material {
            id: WATER,
            name: "water",
            // Rings and sparkles (9.5).
            ramp: " .~*",
            edge: "",
            fg_boost: 1.25,
            bg_darken: 0.35,
            saturate: 1.0,
        },
        Material {
            id: WALL,
            name: "wall",
            // Pixel blocks (9.5).
            ramp: " .:-=+",
            edge: "|/-\\",
            fg_boost: 1.0,
            bg_darken: 0.25,
            saturate: 0.7,
        },
        Material {
            id: LIGHT,
            name: "light",
            // Sparkles, driven by what glows (9.5).
            ramp: " *+#%@",
            edge: "",
            fg_boost: 1.3,
            bg_darken: 0.18,
            saturate: 1.0,
        },
    ]
}

/// The materials, as the shader sees them, and the ramps of them.
pub struct Packed {
    /// The materials, one after the other.
    pub materials: Vec<MaterialGpu>,
    /// The glyphs of every ramp, one after the other.
    pub ramps: Vec<u32>,
}

/// Packs the materials for the GPU.
///
/// The ramps are the glyphs of the atlas that the characters of the ramp
/// name, so that the shader can index them.
#[must_use]
pub fn pack(table: &[Material], atlas: &GlyphTable) -> Packed {
    let mut materials = Vec::with_capacity(table.len());
    let mut ramps = Vec::new();

    for (index, material) in table.iter().enumerate() {
        // The ids are what the scene writes into the G-buffer, and they
        // are the order of the table.
        assert_eq!(
            usize::try_from(material.id).unwrap_or(usize::MAX),
            index,
            "the material {} has the wrong id",
            material.name
        );
        let offset = u32::try_from(ramps.len()).unwrap_or(0);
        for ch in material.ramp.chars() {
            let index = atlas.lookup_or_fallback(ch).map_or(0, |entry| entry.index);
            ramps.push(index);
        }
        let edge_offset = u32::try_from(ramps.len()).unwrap_or(0);
        for ch in material.edge.chars() {
            let index = atlas.lookup_or_fallback(ch).map_or(0, |entry| entry.index);
            ramps.push(index);
        }
        materials.push(MaterialGpu {
            ramp_offset: offset,
            ramp_length: u32::try_from(material.ramp.chars().count()).unwrap_or(1),
            edge_offset,
            edge_length: u32::try_from(material.edge.chars().count()).unwrap_or(0),
            bg_darken: material.bg_darken,
            fg_boost: material.fg_boost,
            saturate: material.saturate,
            glow: 0.0,
            stability: 1.0,
            _padding: 0,
        });
    }

    Packed { materials, ramps }
}
