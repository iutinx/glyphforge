//! The renderer: the passes that turn cells into pixels.
//!
//! Layer L4 (docs/architecture.md section 4.3). It sits above the GPU
//! layer and the cell grid, and it owns:
//!
//! - the **extract**: the state of the simulation becomes the state of
//!   the renderer, as plain owned data, sorted and culled
//!   (architecture.md 8.10),
//! - the **present pass**: one layer of cells, drawn over the whole
//!   window in a single draw (architecture.md 8.6),
//! - the **upload** of the cell buffers and of the glyph atlases (the
//!   atlas itself is loaded by the asset layer, and the renderer is
//!   given it),
//! - the **offscreen** rendering and the readback, which is how the
//!   golden images and the screenshots are made (8.10).
//!
//! Must not: mutate sim state. Data flows one way — sim, then extract,
//! then render.

pub mod error;
pub mod extract;
pub mod offscreen;
pub mod present;
pub mod uniforms;
pub mod upload;

#[cfg(test)]
mod device_tests;

pub use error::RenderError;
pub use extract::{
    ExtractCtx, ExtractedCamera, ExtractedLight, ExtractedSprite, ExtractedTileLayer, RenderWorld,
    extract,
};
pub use offscreen::Offscreen;
pub use present::{Layer, PresentPass};
pub use uniforms::LayerUniforms;
pub use upload::AtlasTexture;
