# Glyph material files (`*.glyphmat.ron`)

A glyph material file describes how a material ID in the G-buffer is
turned into glyphs and colours by the glyphize pass (docs/architecture.md
9.3–9.5). The format is versioned RON
(`gf_cellgrid::material::GlyphMaterialFile`), read through
`gf_assets::read_versioned` by `GlyphMaterialLoader` in `gf_cellgrid`
(ADR 0004).

## Resolving characters to atlas indices

Ramps, edge glyphs and shape-matching candidates are authored as
**strings of characters**, one character per glyph. When the renderer
builds its GPU material table, `GlyphMaterialAsset::resolve(&table)` turns
each character into an atlas index via `GlyphTable`:

- Any character missing from the atlas is replaced with the table's
  fallback glyph index (keeping the list length unchanged) and produces
  one `MaterialWarning` naming the material `id`, field and character.

## Fields (version 1)

| Field | Type | Required | Description |
|---|---|---|---|
| `version` | `u32` | yes | Format version (`2`; `1` is migrated automatically). |
| `id` | `String` | yes | Unique material identifier (e.g. `"water"`, `"stone"`). |
| `mode` | `GlyphMode` | yes | `Ramp` (Mode A), `EdgeRamp` (Mode B), or `ShapeMatch` (Mode C). |
| `ramp` | `String` | yes | Ordered ramp of glyphs, darkest first. |
| `edge_glyphs` | `String` | no | Edge glyphs in orientation-bucket order (`"\|/-\\"`). |
| `candidates` | `String` | no | Bounded candidate list for Mode C shape matching. |
| `edge_overlay` | `bool` | no | Enables the depth/material boundary edge overlay (spike S1). |
| `color` | `ColorRule` | no | Foreground rule (`FromScene(boost, saturate)` or `Flat(Rgba8)`), background rule (`Darken(f32)`, `Flat(Rgba8)` or `Transparent`), and `palette: Option<String>`. |
| `glow` | `f32` | no | Emissive glow strength (`0.0`..`1.0`). |
| `weights` | `Weights` | no | Mode C squared-error weights `(mean, shape, edge)`. |
| `animation` | `MaterialAnimation` | no | `(shimmer_speed, shimmer_amplitude, stability)` for animated materials (v2+). |

### Seams

- `color.palette` is supported via `PaletteFile` (`docs/formats/palette.md`) and global `GraphicsSettings.palette_quant`.

## Example

```ron
(
    version: 1,
    id: "water",
    mode: ShapeMatch,
    ramp: " .:~oO@",
    edge_glyphs: "|/-\\",
    candidates: "oO0|'.~:*✦",
    edge_overlay: true,
    color: (
        fg: FromScene(boost: 1.1, saturate: 1.0),
        bg: Darken(0.15),
        palette: None,
    ),
    glow: 0.4,
    weights: (mean: 1.0, shape: 0.6, edge: 0.8),
)
```

## Changelog

- **Version 1:** initial format (`version`, `id`, `mode`, `ramp`, `edge_glyphs`, `candidates`, `edge_overlay`, `color`, `glow`, `weights`).
- **Version 2 (M5g):** added optional `animation: MaterialAnimation` (`shimmer_speed`, `shimmer_amplitude`, `stability`) with `v1 -> v2` migration.
