# Graphics settings files (`*.gfx.ron`)

A graphics settings file stores runtime presentation and accessibility
options (`gf_world::settings::GraphicsSettings`, docs/architecture.md
appendix F). It is versioned RON read through `gf_assets::read_versioned`
by `GraphicsSettingsLoader` in `gf_world`.

`GraphicsSettings` is presentation state only and never participates in
deterministic simulation or `gf_world::state_hash`.

## Fields (version 1)

| Field | Type | Default | Description |
|---|---|---|---|
| `version` | `u32` | `1` | Format version (`1`). |
| `world_cell_px` | `(u32, u32)` | `(6, 12)` | World cell size in logical pixels. |
| `ui_cell_px` | `(u32, u32)` | `(10, 20)` | UI cell size in logical pixels. |
| `glyphize_mode` | `Option<GlyphMode>` | `None` | Global glyphize mode override (`None` = per-material). |
| `supersample` | `u8` | `1` | G-buffer supersample factor (Spike S1). |
| `hysteresis` | `f32` | `0.15` | Score hysteresis threshold (Spike S8). |
| `dither` | `DitherMode` | `WorldAnchored` | `None`, `Ordered`, or `WorldAnchored`. |
| `palette_quant` | `Option<String>` | `None` | Optional global palette ID. |
| `camera_snap` | `CameraSnap` | `ToQuarter` | `None`, `ToCell`, `ToPixel`, or `ToQuarter`. |
| `glow_strength` | `f32` | `0.6` | Bloom/glow multiplier (`0.0..=2.0`). |
| `effects_intensity` | `f32` | `1.0` | Global multiplier for all optional effects (`0.0..=1.0`). |
| `crt` | `bool` | `false` | Optional CRT post-processing (scanlines, curvature, aberration). |
| `reduce_motion` | `bool` | `false` | Disables screen shake, cell wave, particle motion, and shimmer. |
| `high_contrast_ui` | `bool` | `false` | High-contrast UI theme toggle. |
| `vsync` | `VsyncMode` | `Fifo` | `Fifo`, `Mailbox`, or `Immediate`. |
| `fullscreen` | `FullscreenMode` | `Borderless` | `Windowed`, `Borderless`, or `Exclusive`. |

## Changelog

- **Version 1:** initial format (`GraphicsSettings`, empty migration chain).
