# ADR 0005: Glyphize GPU layout, tie-break, and temporal stability

- Status: Accepted
- Date: 2026-12-12

## Context

`docs/next-steps.md` §3.4 listed the remaining implementation decisions for Milestone 4 (Glyphize v1):

1. Material ID space and GPU table bounds (`R16Uint` G-buffer target).
2. Per-cell statistics (sparse block reading vs Sobel cost).
3. Mode C candidate tie-break rule for CPU/GPU parity.
4. Score hysteresis, motion gating, and GPU-owned ping-pong cell buffers.
5. Failed/missing material fallback behaviour.

## Decision

1. **Bounded GPU material table:** `MAX_MATERIALS = 256`, `MAX_RAMP_LEN = 32`, `MAX_EDGE_GLYPHS = 8`, `MAX_CANDIDATES = 64` (`GpuMaterial`, 496 bytes, 16-byte aligned). Slot `0` is reserved for the built-in magenta `?` placeholder (`PLACEHOLDER_MATERIAL_ID = 0`). Any missing material ID or oversized list logs a deduplicated warning and falls back / truncates cleanly.
2. **Sparse block statistics + 4×8 grid gradient:** Pixels in each cell are sampled at `sample_stride`, accumulating a 4×8 `grid_luma` and 4×8 `grid_depth` in one pass. Gradients for edge detection and Mode C orientation are computed on the 4×8 downsampled grids (zero extra texture fetches).
3. **Deterministic tie-break:** In Mode C, candidates are scored and compared with `score < best_score || (score == best_score && glyph_idx < best_glyph)`, so the lower atlas index always wins exact ties on both CPU (`gf_cellgrid::reference_glyphize`) and GPU (`glyphize.wgsl`).
4. **Temporal stability:** `WorldCellBuffers` maintains a GPU-owned ping-pong pair (`cells.world` / `cells.world.prev`) plus a 16-byte/cell `CellHistory` buffer (`prev_luma`, `prev_depth`, `prev_material`, `prev_score`). Motion gating preserves `prev_glyph` when `|Δluma| < 0.002`, `|Δdepth| < 0.001`, and `material == prev_material`; score hysteresis (`0.15`) suppresses shimmer under motion. `PresentPass::create_external_layer` binds the GPU-owned buffer directly with zero CPU roundtrip.

## Consequences

- CPU reference and GPU compute pass achieve 100% glyph parity on synthetic G-buffers and 100% byte-identical static frames.
- `palette` quantisation (`Option<String>`) and animated materials remain deferred to M5.
