# ADR 0006: Custom integer cell flexbox layout for `gf_ui`

- Status: Accepted
- Date: 2026-12-12

## Context

`docs/architecture.md` §10.3 (Decision D14, Open Question O5) left the choice of `gf_ui` layout engine between `taffy` and a custom integer cell layout to Spike S4.
`gf_ui` operates exclusively in integer cell coordinates `(col, row, w, h)` (`u16`), never pixels, and requires:
- Zero 1-cell jitter when resizing across integer column/row counts.
- Exact remainder distribution across `Fill(weight)` children so panels align flush with borders.
- Direct integer `unicode-width` text measurement and wrapping.

## Decision

`gf_ui` implements its own **integer cell flexbox layout** (`crates/gf_ui/src/layout.rs`) supporting `Row`/`Column`, `SizeMode::{Fixed, Fill, Content, Percent}`, `min`/`max` bounds, `gap`, `padding`, `Align`, and `Justify`, with deterministic integer remainder distribution. `taffy` is not added as a dependency.

## Alternatives considered

- **`taffy` with `round_layout`:** Full CSS flexbox/grid in `f32`, which is overkill for terminal cell grids, introduces external dependency weight, and risks 1-cell rounding seams/jitter on weighted splits. Rejected per [Spike S4](spike-s4.md).

## Consequences

- `gf_ui` stays lightweight with only `unicode-width` and `unicode-segmentation` as text-shaping dependencies.
- All layout math is integer-only (`u16`/`u32`), deterministic, and trivially unit-tested across resize sweeps (`40..=160` cols).
- Open Question O5 (`docs/architecture.md` §20) is resolved.
