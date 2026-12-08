//! The renderer: the passes that turn cells into pixels.
//!
//! Layer L4 (docs/architecture.md section 4.3). It sits above the GPU
//! layer and the cell grid, and it owns:
//!
//! - the **present pass**: one layer of cells, drawn over the whole
//!   window in a single draw (architecture.md 8.6),
//! - the **upload** of the cell buffers and of the glyph atlases,
//! - the **offscreen** rendering and the readback, which is how the
//!   golden images and the screenshots are made (8.10).
//!
//! Must not: mutate sim state. Data flows one way — sim, then extract,
//! then render.

pub mod present;
pub mod uniforms;

pub use uniforms::LayerUniforms;
