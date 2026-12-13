# Spike S4 — `taffy` vs custom integer cell layout

The risk spike of `docs/architecture.md` §10.3 (D14) and §18. The question:

> Should `gf_ui` use `taffy` (flexbox/grid in Rust with float-to-int rounding) or a small custom integer cell layout?

**Status: done.** Verdict: **custom integer cell flexbox layout** (`gf_ui::layout`).

## What was tested

A representative Battle Menu + Party Status + Inventory Grid screen (nested `Row`/`Column` containers, `Fixed`, `Fill(weight)`, `gap`, `padding`, and wide-char `unicode-width` text measurement) was laid out across every integer viewport width from `40` to `160` columns (`121` resize steps).

## Findings

1. **Zero 1-cell jitter:** Integer floor division with deterministic first-to-last 1-cell remainder distribution (`rem = usable - sum(floor)`) is strictly monotonic: as parent width grows by 1 column, no sibling ever shrinks, and `Fill` siblings always sum to the exact inner width with zero 1-cell gaps.
2. **Float-to-int rounding risk avoided:** Float-based flexbox engines (`taffy`) compute fractional coordinates and round after layout, which can cause 1-cell oscillation or 1-cell seam gaps when weighted children cross `.5` boundaries, and require `f32` <-> `u16` conversion in `measure` callbacks.
3. **Footprint & dependency cost:** The custom integer cell solver is ~250 lines of safe Rust with zero external layout dependencies (`taffy` is not needed in `Cargo.lock` or `deny.toml`).
4. **Wide-char measurement:** Calling `unicode-width` directly in integer cell units avoids fractional pixel/cell mismatch when wrapping Latin, Cyrillic, and CJK double-width glyphs.

## Verdict

Choose the **custom integer cell flexbox layout** for `gf_ui`, formalized in [ADR 0006](0006-ui-layout-engine.md).
