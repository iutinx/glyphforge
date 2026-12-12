//! GPU glyph material table and registry (docs/architecture.md 9.3–9.5).
//!
//! `gf_cellgrid` owns the material asset types and character-to-index
//! resolution (ADR 0004). `gf_render` owns the runtime registry, deterministic
//! slot assignment (`MAX_MATERIALS`), and GPU storage buffer upload.

use std::collections::{BTreeMap, HashSet};
use std::num::NonZeroU64;

use bytemuck::{Pod, Zeroable};
use gf_cellgrid::{BgRule, ColorRule, FgRule, GlyphMode, ResolvedGlyphMaterial, Rgba8, Weights};
use wgpu::{Buffer, BufferDescriptor, BufferUsages, Device, Queue};

/// Maximum number of materials in the GPU material table.
pub const MAX_MATERIALS: usize = 256;

/// Maximum number of glyphs in a material's brightness ramp.
pub const MAX_RAMP_LEN: usize = 32;

/// Maximum number of edge glyphs per material.
pub const MAX_EDGE_GLYPHS: usize = 8;

/// Maximum number of `ShapeMatch` candidates per material.
pub const MAX_CANDIDATES: usize = 64;

/// Reserved slot 0: built-in magenta `?` placeholder for missing materials
/// (docs/architecture.md 11.7).
pub const PLACEHOLDER_MATERIAL_ID: u16 = 0;

/// GPU representation of a [`ResolvedGlyphMaterial`], 16-byte aligned.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub struct GpuMaterial {
    /// Atlas indices for the brightness ramp (`0..ramp_len`).
    pub ramp: [u32; MAX_RAMP_LEN],
    /// Atlas indices for edge glyphs (`0..edge_len`).
    pub edge_glyphs: [u32; MAX_EDGE_GLYPHS],
    /// Atlas indices for Mode C candidates (`0..candidate_len`).
    pub candidates: [u32; MAX_CANDIDATES],
    /// Number of valid entries in `ramp`.
    pub ramp_len: u32,
    /// Number of valid entries in `edge_glyphs`.
    pub edge_len: u32,
    /// Number of valid entries in `candidates`.
    pub candidate_len: u32,
    /// Selection mode: `0` = Ramp, `1` = `EdgeRamp`, `2` = `ShapeMatch`.
    pub mode: u32,
    /// `1` if the depth/material edge overlay is enabled, `0` otherwise.
    pub edge_overlay: u32,
    /// Foreground rule kind: `0` = `FromScene`, `1` = Flat.
    pub fg_kind: u32,
    /// Background rule kind: `0` = Darken, `1` = Flat, `2` = Transparent.
    pub bg_kind: u32,
    /// Emissive glow strength (`0.0..1.0`).
    pub glow: f32,
    /// Foreground rule parameters:
    /// - `FromScene`: `[boost, saturate, 0.0, 0.0]`
    /// - Flat: `[r, g, b, a]` in `0.0..=1.0` sRGB
    pub fg_param: [f32; 4],
    /// Background rule parameters:
    /// - Darken: `[factor, 0.0, 0.0, 0.0]`
    /// - Flat: `[r, g, b, a]` in `0.0..=1.0` sRGB
    /// - Transparent: `[0.0; 4]`
    pub bg_param: [f32; 4],
    /// Mode C weights: `[mean, shape, edge, 0.0]`.
    pub weights: [f32; 4],
    /// Material animation & temporal stability: `[shimmer_speed, shimmer_amplitude, stability, 0.0]`.
    pub animation: [f32; 4],
}

impl Default for GpuMaterial {
    fn default() -> Self {
        Self::zeroed()
    }
}

/// CPU-side registry assigning deterministic `u16` material IDs and building
/// the bounded [`GpuMaterial`] table.
#[derive(Debug)]
pub struct MaterialRegistry {
    materials: Vec<ResolvedGlyphMaterial>,
    id_to_slot: BTreeMap<String, u16>,
    warned: HashSet<String>,
}

impl MaterialRegistry {
    /// Creates a new registry with slot `0` populated by the magenta `?`
    /// placeholder material (`placeholder_glyph` is the atlas index of `?`).
    #[must_use]
    pub fn new(placeholder_glyph: u32) -> Self {
        let placeholder = ResolvedGlyphMaterial {
            id: "__placeholder__".to_owned(),
            mode: GlyphMode::Ramp,
            ramp: vec![placeholder_glyph],
            edge_glyphs: Vec::new(),
            candidates: Vec::new(),
            edge_overlay: false,
            color: ColorRule {
                fg: FgRule::Flat(Rgba8::new(255, 0, 255, 255)),
                bg: BgRule::Flat(Rgba8::BLACK),
                palette: None,
            },
            glow: 0.0,
            weights: Weights::default(),
            animation: gf_cellgrid::MaterialAnimation::default(),
        };
        let mut id_to_slot = BTreeMap::new();
        id_to_slot.insert(placeholder.id.clone(), PLACEHOLDER_MATERIAL_ID);
        Self {
            materials: vec![placeholder],
            id_to_slot,
            warned: HashSet::new(),
        }
    }

    /// Registers or updates a material by its `id`, returning its assigned slot.
    ///
    /// If the table has reached [`MAX_MATERIALS`], logs a deduplicated warning
    /// and returns [`PLACEHOLDER_MATERIAL_ID`].
    pub fn register(&mut self, mat: ResolvedGlyphMaterial) -> u16 {
        if let Some(&slot) = self.id_to_slot.get(&mat.id) {
            self.materials[usize::from(slot)] = mat;
            return slot;
        }
        if self.materials.len() >= MAX_MATERIALS {
            self.warn_once(
                format!("full:{}", mat.id),
                &format!(
                    "material table full ({MAX_MATERIALS}); '{}' falls back to placeholder",
                    mat.id
                ),
            );
            return PLACEHOLDER_MATERIAL_ID;
        }
        let Ok(slot) = u16::try_from(self.materials.len()) else {
            return PLACEHOLDER_MATERIAL_ID;
        };
        self.id_to_slot.insert(mat.id.clone(), slot);
        self.materials.push(mat);
        slot
    }

    /// Looks up the slot for `id`, returning [`PLACEHOLDER_MATERIAL_ID`] (with
    /// a deduplicated warning) if it has not been registered.
    pub fn slot_of(&mut self, id: &str) -> u16 {
        if let Some(&slot) = self.id_to_slot.get(id) {
            slot
        } else {
            self.warn_once(
                format!("missing:{id}"),
                &format!("unknown glyph material '{id}'; using placeholder"),
            );
            PLACEHOLDER_MATERIAL_ID
        }
    }

    /// Number of materials currently in the registry (including slot 0).
    #[must_use]
    pub fn len(&self) -> usize {
        self.materials.len()
    }

    /// Whether only the placeholder material is present.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.materials.len() <= 1
    }

    /// Returns the resolved materials slice (indexed by slot ID).
    #[must_use]
    pub fn as_slice(&self) -> &[ResolvedGlyphMaterial] {
        &self.materials
    }

    /// Converts the registry into a GPU-ready [`GpuMaterial`] vector,
    /// truncating any oversized lists with a deduplicated warning.
    pub fn to_gpu_table(&mut self) -> Vec<GpuMaterial> {
        let mut out = Vec::with_capacity(self.materials.len());
        let mut warnings = Vec::new();
        for mat in &self.materials {
            out.push(pack_material(mat, &mut warnings));
        }
        for (key, msg) in warnings {
            self.warn_once(key, &msg);
        }
        out
    }

    fn warn_once(&mut self, key: String, msg: &str) {
        if self.warned.insert(key) {
            tracing::warn!("{msg}");
        }
    }
}

fn pack_material(mat: &ResolvedGlyphMaterial, warnings: &mut Vec<(String, String)>) -> GpuMaterial {
    let mut gpu = GpuMaterial::default();

    let ramp_len = copy_bounded(&mat.ramp, &mut gpu.ramp, &mat.id, "ramp", warnings);
    let edge_len = copy_bounded(
        &mat.edge_glyphs,
        &mut gpu.edge_glyphs,
        &mat.id,
        "edge_glyphs",
        warnings,
    );
    let candidate_len = copy_bounded(
        &mat.candidates,
        &mut gpu.candidates,
        &mat.id,
        "candidates",
        warnings,
    );

    gpu.ramp_len = ramp_len;
    gpu.edge_len = edge_len;
    gpu.candidate_len = candidate_len;
    gpu.mode = match mat.mode {
        GlyphMode::Ramp => 0,
        GlyphMode::EdgeRamp => 1,
        GlyphMode::ShapeMatch => 2,
    };
    gpu.edge_overlay = u32::from(mat.edge_overlay);

    match mat.color.fg {
        FgRule::FromScene { boost, saturate } => {
            gpu.fg_kind = 0;
            gpu.fg_param = [boost, saturate, 0.0, 0.0];
        }
        FgRule::Flat(rgba) => {
            gpu.fg_kind = 1;
            gpu.fg_param = rgba_to_f32(rgba);
        }
    }

    match mat.color.bg {
        BgRule::Darken(factor) => {
            gpu.bg_kind = 0;
            gpu.bg_param = [factor, 0.0, 0.0, 0.0];
        }
        BgRule::Flat(rgba) => {
            gpu.bg_kind = 1;
            gpu.bg_param = rgba_to_f32(rgba);
        }
        BgRule::Transparent => {
            gpu.bg_kind = 2;
            gpu.bg_param = [0.0; 4];
        }
    }

    gpu.glow = mat.glow;
    gpu.weights = [mat.weights.mean, mat.weights.shape, mat.weights.edge, 0.0];
    gpu.animation = [
        mat.animation.shimmer_speed,
        mat.animation.shimmer_amplitude,
        mat.animation.stability,
        0.0,
    ];
    gpu
}

fn copy_bounded(
    src: &[u32],
    dst: &mut [u32],
    mat_id: &str,
    field: &str,
    warnings: &mut Vec<(String, String)>,
) -> u32 {
    let cap = dst.len();
    let count = src.len().min(cap);
    if src.len() > cap {
        warnings.push((
            format!("trunc:{mat_id}:{field}"),
            format!(
                "material '{mat_id}' {field} has {} entries (max {cap}); truncating",
                src.len()
            ),
        ));
    }
    dst[..count].copy_from_slice(&src[..count]);
    u32::try_from(count).unwrap_or(0)
}

fn rgba_to_f32(c: Rgba8) -> [f32; 4] {
    [
        f32::from(c.r) / 255.0,
        f32::from(c.g) / 255.0,
        f32::from(c.b) / 255.0,
        f32::from(c.a) / 255.0,
    ]
}

/// GPU storage buffer holding the [`GpuMaterial`] table.
pub struct MaterialTable {
    buffer: Buffer,
    capacity: usize,
}

impl MaterialTable {
    /// Allocates a material table buffer sized for [`MAX_MATERIALS`].
    #[must_use]
    pub fn new(device: &Device) -> Self {
        let capacity = MAX_MATERIALS;
        let size = u64::try_from(capacity * size_of::<GpuMaterial>()).unwrap_or(16);
        let buffer = device.create_buffer(&BufferDescriptor {
            label: Some("material.table"),
            size: NonZeroU64::new(size).map_or(16, NonZeroU64::get),
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self { buffer, capacity }
    }

    /// Uploads the registry's materials to the GPU buffer.
    pub fn upload(&self, queue: &Queue, registry: &mut MaterialRegistry) {
        let table = registry.to_gpu_table();
        let count = table.len().min(self.capacity);
        if count > 0 {
            queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&table[..count]));
        }
    }

    /// The underlying storage buffer.
    #[must_use]
    pub fn buffer(&self) -> &Buffer {
        &self.buffer
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gpu_material_is_sixteen_byte_aligned_and_offsets_match() {
        assert_eq!(size_of::<GpuMaterial>() % 16, 0);
        assert_eq!(std::mem::offset_of!(GpuMaterial, ramp), 0);
        assert_eq!(std::mem::offset_of!(GpuMaterial, edge_glyphs), 128);
        assert_eq!(std::mem::offset_of!(GpuMaterial, candidates), 160);
        assert_eq!(std::mem::offset_of!(GpuMaterial, ramp_len), 416);
        assert_eq!(std::mem::offset_of!(GpuMaterial, fg_param), 448);
        assert_eq!(std::mem::offset_of!(GpuMaterial, bg_param), 464);
        assert_eq!(std::mem::offset_of!(GpuMaterial, weights), 480);
        assert_eq!(size_of::<GpuMaterial>(), 512);
    }

    #[test]
    fn registry_assigns_deterministic_slots_and_warns_once_on_missing() {
        let mut reg = MaterialRegistry::new(63);
        let stone = ResolvedGlyphMaterial {
            id: "stone".to_owned(),
            mode: GlyphMode::Ramp,
            ramp: vec![1, 2, 3],
            edge_glyphs: Vec::new(),
            candidates: Vec::new(),
            edge_overlay: false,
            color: ColorRule::default(),
            glow: 0.0,
            weights: Weights::default(),
            animation: gf_cellgrid::MaterialAnimation::default(),
        };
        let slot = reg.register(stone);
        assert_eq!(slot, 1);
        assert_eq!(reg.slot_of("stone"), 1);
        assert_eq!(reg.slot_of("nonexistent"), PLACEHOLDER_MATERIAL_ID);
        assert_eq!(reg.slot_of("nonexistent"), PLACEHOLDER_MATERIAL_ID);
        assert_eq!(reg.len(), 2);
    }

    #[test]
    fn oversized_ramp_truncates_cleanly() {
        let mut reg = MaterialRegistry::new(63);
        let huge = ResolvedGlyphMaterial {
            id: "huge".to_owned(),
            mode: GlyphMode::Ramp,
            ramp: (0..100).collect(),
            edge_glyphs: Vec::new(),
            candidates: Vec::new(),
            edge_overlay: false,
            color: ColorRule::default(),
            glow: 0.0,
            weights: Weights::default(),
            animation: gf_cellgrid::MaterialAnimation::default(),
        };
        reg.register(huge);
        let table = reg.to_gpu_table();
        assert_eq!(table[1].ramp_len, u32::try_from(MAX_RAMP_LEN).unwrap());
    }
}
