//! The renderer: the passes that turn cells into pixels.
//!
//! Layer L4 (docs/architecture.md section 4.3). It sits above the GPU
//! layer and the cell grid, and it owns:
//!
//! - the **extract**: the state of the simulation becomes the state of
//!   the renderer, as plain owned data, sorted and culled
//!   (architecture.md 8.10),
//! - the **scene pass**: the tile layers of the extract drawn into the
//!   G-buffer, the six targets the lighting and the glyphize read
//!   (architecture.md 8.1, 8.3),
//! - the **meshes**: the fixed-angle models of the extract, drawn into the
//!   same G-buffer with depth testing (ADR 0009),
//! - the **lighting pass**: the G-buffer lit in one fullscreen draw, with
//!   the ambient light and the point lights, into the HDR `lit` target
//!   (architecture.md 8.1, 8.3),
//! - the **present pass**: one layer of cells, drawn over the whole
//!   window in a single draw (architecture.md 8.6),
//! - the **debug view**: one target of the G-buffer, put on the screen
//!   as it is stored, which is how the picture is seen before the
//!   glyphize is there (architecture.md 17),
//! - the **upload** of the cell buffers and of the glyph atlases (the
//!   atlas itself is loaded by the asset layer, and the renderer is
//!   given it),
//! - the **offscreen** rendering and the readback, which is how the
//!   golden images and the screenshots are made (8.10).
//!
//! Must not: mutate sim state. Data flows one way — sim, then extract,
//! then render.

pub mod cell_fx;
pub mod error;
pub mod extract;
pub mod gbuffer;
pub mod glow;
pub mod glyphize;
pub mod lighting;
pub mod material;
pub mod mesh;
pub mod mesh_pass;
pub mod offscreen;
pub mod particles;
pub mod phase;
pub mod pipeline;
pub mod post_final;
pub mod present;
pub mod scene;
pub mod shake;
pub mod sheet;
pub mod texture_set;
pub mod tileset;
pub mod uniforms;
pub mod upload;
pub mod viewer;
pub mod water;

#[cfg(test)]
mod device_tests;

pub use cell_fx::{CellFxParams, CellFxPass, CellFxRecordCtx, CellFxUniforms};
pub use error::RenderError;
pub use extract::{
    ExtractCtx, ExtractedCamera, ExtractedLight, ExtractedSprite, ExtractedTileLayer, RenderWorld,
    extract,
};
pub use gbuffer::{DepthBuffer, GBuffer, GBufferTarget, HARDWARE_DEPTH_FORMAT};
pub use glow::{GlowPass, GlowRecordCtx, WORLD_HDR_FORMAT, WorldColorTarget};
pub use glyphize::{GlyphizePass, GlyphizeRecordCtx, GlyphizeUniforms, WorldCellBuffers};
pub use lighting::{
    FrameLights, GpuLight, LIT_FORMAT, LightingPass, LightingUniforms, LitTarget, MAX_LIGHTS,
    gpu_lights, shade,
};
pub use material::{
    GpuMaterial, MAX_CANDIDATES, MAX_EDGE_GLYPHS, MAX_MATERIALS, MAX_RAMP_LEN, MaterialRegistry,
    MaterialTable, PLACEHOLDER_MATERIAL_ID,
};
pub use mesh::{
    MESH_FILE_VERSION, MESH_VERTEX_SIZE, MeshAsset, MeshBuffers, MeshFile, MeshLayout, MeshLoader,
    MeshRange, MeshVec3, MeshVertex, MeshVertexGpu, Meshes, build_layout, unit_cube, validate,
};
pub use mesh_pass::{
    FRAME_UNIFORM_SIZE, INSTANCE_SIZE, MESH_SHADER_NAME, MeshDraw, MeshFrameUniform,
    MeshInstanceGpu, MeshPass, SEED_SHADER_NAME, far_plane,
};
pub use offscreen::Offscreen;
pub use particles::{FreeGlyph, FreeGlyphPass, GpuFreeGlyph, MAX_FREE_GLYPHS, ParticleSystem};
pub use phase::{PassResources, PassSchedule, RenderPhase, ScheduleError};
pub use pipeline::{PipelineViewMode, UiOverlay, WorldPipeline};
pub use post_final::{PostFinalParams, PostFinalPass, PostFinalRecordCtx};
pub use present::{Layer, PresentPass, present_policy_for};
pub use scene::{SceneFrame, ScenePass, SceneUniforms, TileInstance, build_scene};
pub use shake::ScreenShake;
pub use sheet::{SheetAsset, SheetFile, SheetLoader, SheetTexture, Sheets};
pub use texture_set::{
    TEXTURE_SET_FILE_VERSION, TextureSetAsset, TextureSetFile, TextureSetLoader, TextureSetMaps,
    TextureSetTexture, TextureSets,
};
pub use tileset::{SurfaceNormal, TileDef, TilesetAsset, TilesetFile, TilesetLoader, Tilesets};
pub use uniforms::LayerUniforms;
pub use upload::{AtlasTexture, GlyphDescBuffer};
pub use viewer::{ViewMode, ViewPass, ViewUniforms};
pub use water::{
    NO_EXEMPT_MATERIAL, VisibilityTarget, WATER_SHADER_NAME, WATER_UNIFORM_SIZE,
    WATER_VISIBILITY_FORMAT, WaterMask, WaterPass, WaterUniforms, water_path, water_terms,
};
