# Architecture decision records

An ADR is required for anything that changes a decision in architecture.md
section 2, the layer table in section 4.3, or the crate boundaries. One file
per decision: `NNNN-short-title.md`.

## Index

| ADR | Title | Status |
|-----|-------|--------|
| [0001](0001-toolchain-and-edition.md) | Toolchain pin and Rust edition | Accepted |
| [0002](0002-reserved-crate-layers.md) | Layer assignment for reserved crates | Accepted |
| [0003](0003-fonts-and-bitmap-atlas.md) | The fonts, and the bitmap atlas | Accepted |
| [0004](0004-glyph-material.md) | Glyph material lives in `gf_cellgrid` | Accepted |
| [0005](0005-glyphize-gpu-layout-and-stability.md) | Glyphize GPU layout, tie-break, and temporal stability | Accepted |
| [0006](0006-ui-layout-engine.md) | Custom integer cell flexbox layout for `gf_ui` | Accepted |
| [0007](0007-editor-wgpu-hosting.md) | In-tree `wgpu 31` `egui` painter and `sandbox -> gf_editor` L6 exception | Accepted |
| [0008](0008-engine-reflection.md) | Engine-owned reflection (`gf_reflect` L2 + `gf_world::reflect` L3) | Accepted |
| [0009](0009-fixed-angle-meshes.md) | Fixed-angle meshes (and the water/visibility look of `games/fisch`) | Accepted |

## Spikes

The verdicts of the risk spikes of architecture.md §18. A spike takes no
number: its file is `spike-<id>.md`, and what survives of the spike is the
verdict. The code is throwaway and lives on a branch of its own.

| Spike | Question | Verdict |
|-------|----------|---------|
| [S1](spike-s1.md) | Does the glyphize look good from 2.5D layers? | Done — shape matching and edges together; the edge overlay is a switch of its own; the normal is `Rgba8Unorm`; supersample one |
| [S2](spike-s2.md) | Does the glyphize fit its budget? | Done — not as it stood; the block is read every third texel |
| [S3](spike-s3.md) | Does the UI text stay readable over a busy world? | Done — only with a backplate of about three quarters |
| [S4](spike-s4.md) | `taffy` vs custom layout for integer cells | Done — custom integer cell flexbox (zero 1-cell jitter, no `taffy` dependency) |
| [S5](spike-s5.md) | Does `egui` share a `wgpu` device with the engine? | Done — in-tree `wgpu 31` `EguiWgpuRenderer` shares `GpuContext` zero-copy (ADR 0007) |
| [S6](spike-s6.md) | Is a toy sim bit-identical across platforms? | Done — 10k-tick `Vec2Fx` + `dmath` + `SimRng` hashes pinned in `gf_testing` |
| [S7](spike-s7.md) | Does the toolchain and packaging work end to end? | Done — `gf_cli package` bundles macOS `.app`/`.zip` + Windows `.zip` with `assets.gfpack` |
| [S8](spike-s8.md) | The camera against the shimmer | Done — a quarter-of-a-cell snap and a hysteresis of 0.15 |

## Template

```markdown
# ADR NNNN: <title>
- Status: Proposed | Accepted | Superseded by ADR XXXX
- Date: YYYY-MM-DD
## Context
What problem, what constraints, what options were considered.
## Decision
What we chose, precisely.
## Consequences
Positive, negative, follow-up work, what to revisit and when.
```
