//! The cell grid: cells, layers, glyph sets and font atlases.
//!
//! Layer L2. Pure data and CPU algorithms: no GPU, no window, no assets
//! (docs/architecture.md 4.2). Everything here can be tested on a machine
//! with no graphics card, which is what makes the golden and snapshot tests
//! possible (docs/architecture.md 15.2).
//!
//! # The cell layout
//!
//! The layout of a cell is written down **once**, in [`cell::CELL_FIELDS`],
//! and the WGSL mirror is generated from it. The layout test checks that
//! the Rust struct and the WGSL agree, so the two cannot drift apart
//! (docs/architecture.md 8.4).
//!
//! # Colours
//!
//! Cell colours are packed sRGB RGBA8, with red in the low byte, which is
//! what the WGSL side unpacks (docs/architecture.md 8.4, 9.4). Blending
//! happens in linear light (docs/architecture.md 8.9), through the
//! deterministic functions in `gf_core::dmath`.

pub mod atlas;
pub mod buffer;
pub mod cell;
pub mod color;
pub mod desc;
pub mod glyph_set;
pub mod glyphize;
pub mod layer;
pub mod material;
pub mod palette;
pub mod raster;
pub mod snapshot;
pub mod tables;

pub use atlas::{ATLAS_FILE_VERSION, AtlasDesc, AtlasFile, GlyphEntry, GlyphTable};
pub use buffer::CellBuffer;
pub use cell::{CELL_FIELDS, Cell, CellFlags, GpuCell};
pub use color::Rgba8;
pub use desc::GlyphDesc;
pub use glyph_set::{
    CodePointRange, GLYPH_SET_FILE_VERSION, GlyphRamp, GlyphSet, GlyphSetEntry, GlyphSetFile,
    GlyphSetId, GlyphSetLoader, GlyphTag,
};
pub use glyphize::{
    CellHistory, GlyphizeInputs, GlyphizeSettings, reference_glyphize,
    reference_glyphize_with_history,
};
pub use layer::{CellLayerDesc, GridSizing, LayerBlend, LayerFxMask, grid_dimensions, grid_origin};
pub use material::{
    BgRule, ColorRule, FgRule, GLYPH_MATERIAL_FILE_VERSION, GlyphMaterialAsset, GlyphMaterialFile,
    GlyphMaterialLoader, GlyphMode, MaterialAnimation, MaterialWarning, ResolvedGlyphMaterial,
    Weights,
};
pub use palette::{
    MAX_PALETTE_COLORS, PALETTE_FILE_VERSION, PaletteAsset, PaletteFile, PaletteLoader,
    quantize_linear,
};
pub use raster::{GlyphCoverage, RgbaImage, rasterize};
pub use snapshot::{to_colour_text, to_text};
pub use tables::{BoxStyle, box_style, is_block_element, is_box_drawing};
