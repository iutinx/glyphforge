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

/// How the glyphize picks the glyph of a cell (architecture.md 9.3).
///
/// The mode is chosen per material, and the global default is the
/// fallback for the materials that have no opinion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// The material follows the global default.
    Follow,
    /// The ramp of the material.
    Ramp,
    /// The edge-aware ramp.
    Edge,
    /// The shape matching.
    Shape,
}

impl Mode {
    /// The mode, as the shader sees it.
    ///
    /// The numbers are the ones of the shader, and they must not drift
    /// apart.
    #[must_use]
    pub const fn as_u32(self) -> u32 {
        match self {
            Self::Follow => 0,
            Self::Ramp => 1,
            Self::Edge => 2,
            Self::Shape => 3,
        }
    }

    /// The mode of a name, for the command line.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "a" | "ramp" => Some(Self::Ramp),
            "b" | "edge" => Some(Self::Edge),
            "c" | "shape" => Some(Self::Shape),
            _ => None,
        }
    }
}

/// A material, and how the glyphize draws it.
#[derive(Clone, Copy, Debug)]
pub struct Material {
    /// The id of it, which is what the G-buffer holds.
    pub id: MaterialId,
    /// The name of it, for the log.
    pub name: &'static str,
    /// How the glyph of a cell of this material is picked.
    pub mode: Mode,
    /// The ramp of it: the characters, from the empty one to the densest.
    pub ramp: &'static str,
    /// The edge glyphs of it: the characters of the four orientations, in
    /// the order the shader buckets them.
    pub edge: &'static str,
    /// The glyphs the shape matching chooses between.
    pub candidates: &'static str,
    /// The weights of the shape matching: the mean, the shape, the edge.
    pub weights: [f32; 3],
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
    /// Where the candidates of the material start in the ramp buffer.
    pub candidate_offset: u32,
    /// How many candidates the material has.
    pub candidate_length: u32,
    /// How the glyph of a cell of this material is picked.
    pub mode: u32,
    /// How much the mean of the glyph counts towards the match.
    pub weight_mean: f32,
    /// How much the shape of the glyph counts towards the match.
    pub weight_shape: f32,
    /// How much the edge of the glyph counts towards the match.
    pub weight_edge: f32,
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
            // The sky has no opinion of its own: it takes the default.
            mode: Mode::Follow,
            // Sparse and light, the way the reference has it (9.5).
            ramp: " .",
            edge: "",
            candidates: " .*+",
            weights: [1.0, 0.6, 0.8],
            fg_boost: 1.0,
            bg_darken: 0.55,
            saturate: 0.6,
        },
        Material {
            id: GRASS,
            name: "grass",
            // A field of fine marks: the shape matching finds them.
            mode: Mode::Shape,
            // Dense fine glyphs, low contrast (9.5).
            ramp: " .:;=+",
            edge: "",
            // Text-like marks, the way the reference has grass (9.5).
            candidates: r#" "',.;:="#,
            weights: [1.0, 0.8, 0.4],
            fg_boost: 1.15,
            bg_darken: 0.30,
            saturate: 0.85,
        },
        Material {
            id: STONE,
            name: "stone",
            // A shape: the shape matching finds its silhouette.
            mode: Mode::Shape,
            // Block glyphs, or a dense ramp of them (9.5).
            ramp: " .:-=+*#",
            edge: "|/-\\",
            candidates: " .:-=+*#%@",
            weights: [1.0, 0.8, 0.6],
            fg_boost: 1.0,
            bg_darken: 0.22,
            saturate: 0.45,
        },
        Material {
            id: WATER,
            name: "water",
            // Rings and sparkles: the shape matching finds them (9.5).
            mode: Mode::Shape,
            ramp: " .~*",
            edge: "",
            candidates: " oO0~*.:",
            weights: [1.0, 0.6, 0.4],
            fg_boost: 1.25,
            bg_darken: 0.35,
            saturate: 1.0,
        },
        Material {
            id: WALL,
            name: "wall",
            // Pixel blocks, and the edges of them (9.5).
            mode: Mode::Edge,
            ramp: " .:-=+",
            edge: "|/-\\",
            candidates: " .:-=+*#|/-",
            weights: [1.0, 0.6, 0.8],
            fg_boost: 1.0,
            bg_darken: 0.25,
            saturate: 0.7,
        },
        Material {
            id: LIGHT,
            name: "light",
            // Sparkles, driven by what glows (9.5).
            mode: Mode::Shape,
            ramp: " *+#%@",
            edge: "",
            candidates: " *+#%@",
            weights: [1.0, 0.6, 0.8],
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
        let candidate_offset = u32::try_from(ramps.len()).unwrap_or(0);
        for ch in material.candidates.chars() {
            let index = atlas.lookup_or_fallback(ch).map_or(0, |entry| entry.index);
            ramps.push(index);
        }
        materials.push(MaterialGpu {
            ramp_offset: offset,
            ramp_length: u32::try_from(material.ramp.chars().count()).unwrap_or(1),
            edge_offset,
            edge_length: u32::try_from(material.edge.chars().count()).unwrap_or(0),
            candidate_offset,
            candidate_length: u32::try_from(material.candidates.chars().count()).unwrap_or(0),
            mode: material.mode.as_u32(),
            weight_mean: material.weights[0],
            weight_shape: material.weights[1],
            weight_edge: material.weights[2],
            bg_darken: material.bg_darken,
            fg_boost: material.fg_boost,
            saturate: material.saturate,
            glow: 0.0,
            stability: 1.0,
        });
    }

    Packed { materials, ramps }
}

/// Forces every material into a mode.
///
/// The mode of a material is its own opinion, and this is the way past
/// it: the pictures that put the modes side by side need every material
/// to be in the same one.
pub fn force(materials: &mut [MaterialGpu], mode: Mode) {
    for material in materials {
        material.mode = mode.as_u32();
    }
}

/// Turns the weights of the match, which are the same for every
/// material.
///
/// The weights are a setting of the material (9.5), and the tuning
/// session turns them for all of them at once.
pub fn set_weights(materials: &mut [MaterialGpu], weights: [f32; 3]) {
    for material in materials {
        material.weight_mean = weights[0];
        material.weight_shape = weights[1];
        material.weight_edge = weights[2];
    }
}
