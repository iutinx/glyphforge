//! Cells, cell buffers, glyph sets, font atlas data, CPU reference.
//!
//! Layer L2 (docs/architecture.md section 4.3).
//!
//! Owns: `Cell`, `CellBuffer`, cell layer descriptors, glyph set and ramp
//! data, font atlas data and runtime lookup, glyph descriptors, box-drawing
//! and block glyph tables, the CPU reference rasteriser of a cell buffer to
//! RGBA, and text-snapshot serialisation.
//!
//! Exposes: pure data and CPU algorithms.
//!
//! Must not: use wgpu directly. GPU upload lives in `gf_render`, which keeps
//! this crate testable without a GPU.
