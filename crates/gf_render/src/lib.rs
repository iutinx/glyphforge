//! Render world, phases, passes, glyphize, compositing, present.
//!
//! Layer L4 (docs/architecture.md section 4.3).
//!
//! Owns: render world types, extract systems, render phases and the pass
//! registry, G-buffer management, the scene and lighting passes, the
//! glyphize pass, cell effects, glow, layer compositing, the present pass,
//! the picking pass, GPU upload of cell buffers and atlases, and screenshot
//! readback.
//!
//! Exposes: `RenderPlugin`, `RenderPass`, `RenderPhase`, `Layers`,
//! `GlyphizeSettings`.
//!
//! Must not: mutate sim state. Data flows one way: sim, then extract, then
//! render.
