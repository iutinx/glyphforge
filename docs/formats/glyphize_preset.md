# Glyphize preset (`*.glyphpreset.ron`)

Versioned RON preset storing tunable [`GlyphizeSettings`] parameters authored
or exported from the **Glyphize Tuner** panel in `gf_editor`.

## Schema (v1)

| Field | Type | Default | Meaning |
|---|---|---|---|
| `version` | `u32` | `1` | Format version (`GLYPHIZE_PRESET_VERSION`) |
| `default_mode` | `GlyphMode` | `Ramp` | Fallback mode (`Ramp`, `EdgeRamp`, `ShapeMatch`) |
| `global_edge_overlay` | `bool` | `false` | Global depth/material edge overlay toggle |
| `luma_curve` | `f32` | `1.0` | Power curve applied to cell luma before ramp indexing |
| `sample_stride` | `u32` | `1` | Block sampling stride (`1` = dense, `3` = sparse S2) |
| `edge_threshold` | `f32` | `0.08` | Edge strength threshold for edge glyph override |
| `edge_weight_luma` | `f32` | `1.0` | Luma gradient weight |
| `edge_weight_material` | `f32` | `0.35` | Material boundary weight |
| `edge_weight_depth` | `f32` | `0.6` | Depth discontinuity weight |
| `hysteresis` | `f32` | `0.15` | Score hysteresis margin (Spike S8) |
| `motion_luma_threshold` | `f32` | `0.002` | Motion gating luma delta |
| `motion_depth_threshold` | `f32` | `0.001` | Motion gating depth delta |
| `dither_strength` | `f32` | `0.0` | World-anchored Bayer dithering amplitude |

## Example

```ron
(
    version: 1,
    default_mode: ShapeMatch,
    global_edge_overlay: false,
    luma_curve: 1.0,
    sample_stride: 3,
    edge_threshold: 0.08,
    edge_weight_luma: 1.0,
    edge_weight_material: 0.35,
    edge_weight_depth: 0.6,
    hysteresis: 0.15,
    motion_luma_threshold: 0.002,
    motion_depth_threshold: 0.001,
    dither_strength: 0.02,
)
```

## Changelog

- **v1 (2026-12-13):** Initial preset schema for M7f Glyphize Tuner.
