//! The font baker: glyph atlases, glyph tables and glyph descriptors.
//!
//! The bake happens offline, once for every font and cell size
//! (docs/architecture.md 9.9). The runtime never rasterises a font: it
//! loads what this wrote.
//!
//! ```text
//! cargo run -p gf_fontbake -- --cell 6x12
//! ```
//!
//! The output of one cell size and weight is three files:
//!
//! - the atlas image, a grid of cells, one byte of coverage per pixel,
//! - the atlas file, in RON: the layout, the characters and where they
//!   are, and the names of the other two files,
//! - the descriptor blob, the shape features of every glyph, as the
//!   plain bytes the GPU uploads.

pub mod bake;
pub mod descriptor;
pub mod font;
pub mod manifest;
pub mod output;
