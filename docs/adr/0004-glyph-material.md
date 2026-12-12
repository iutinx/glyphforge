# ADR 0004: Glyph material lives in `gf_cellgrid`
- Status: Accepted
- Date: 2026-12-12

## Context

`docs/architecture.md` §11.2 originally listed `gf_render` as the loader
crate for the glyph material asset, while §9.7 specified the CPU reference
algorithm as `gf_cellgrid::reference_glyphize`. Because `gf_cellgrid` is
layer L2 and `gf_render` is layer L4 (architecture.md §4.3), `gf_cellgrid`
cannot depend on `gf_render`.

Precedents in the codebase follow a single rule: an asset format lives
with the crate that owns the concepts it describes.

- The font atlas (`AtlasFile`, `AtlasAsset`, `AtlasLoader`) lives in
  `gf_cellgrid`, because it describes glyph coverage and glyph tables.
- The tileset (`TilesetFile`) and sprite sheet (`SpriteSheetFile`) live
  in `gf_render`, because they describe world geometry and textures
  written by the scene pass.

A glyph material describes glyphs (ramps, edge glyphs, candidate lists),
selection modes and cell colour rules — all cell-grid concepts, and the
direct inputs to `gf_cellgrid::reference_glyphize`.

## Decision

`GlyphMaterialFile`, `GlyphMaterialAsset`, `GlyphMaterialLoader` and
`ResolvedGlyphMaterial` live in `gf_cellgrid` (`crates/gf_cellgrid/src/material.rs`).
`docs/architecture.md` §11.2 is updated so the loader crate for "Glyph
material" is `gf_cellgrid`.

## Alternatives considered

- **Keep §11.2 as `gf_render` and move `reference_glyphize` to `gf_render`.**
  This would keep §11.2 unchanged, but would break §9.7 and pull the pure
  CPU glyphize reference out of the GPU-free L2 crate (`gf_cellgrid`)
  into L4 (`gf_render`). Rejected.

## Consequences

- `gf_cellgrid` owns the material data types, versioned RON loader,
  character-to-index resolution (`GlyphMaterialAsset::resolve`), and
  (in M4b) `reference_glyphize`, all testable without a GPU.
- `gf_render` owns the runtime material registry, ID assignment
  (`MAX_MATERIALS`), GPU table upload, and the compute pass (M4c+).
