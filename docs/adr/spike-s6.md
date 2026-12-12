# Spike S6 — Cross-platform determinism of a 10,000-tick simulation

- **Status:** Done (macOS arm64 pinned; cross-OS CI verification runs on push/PR)
- **Date:** 2026-12-12

## Question

> Is a 10,000-tick toy simulation using fixed-point `Vec2Fx`, `gf_core::dmath` (`libm`), and `SimRng` named streams bit-identical across runs and CI platforms?

## What was built

`crates/gf_testing/tests/spike_s6_determinism.rs`: a 10,000-tick headless simulation with three `OrbitActor` entities using:
- Fixed-point `Vec2Fx` positions and `i32` height arithmetic
- `gf_core::dmath` pure-Rust `libm` transcendentals (`sinf`, `cosf`, `atan2f`) and IEEE `f32::sqrt`
- `SimRng::from_seed(...).stream(name)` per-entity RNG streams
- `gf_world::state_hash` canonical entity-sorted FNV-1a hashing

## Verdict

- Two independent 10,000-tick headless runs produce bit-identical `StateHash` sequences (40 ms total in debug).
- Checkpoints are pinned in the test (`t1000 = 6811814793964795928`, `t5000 = 15604152201611803911`, `t10000 = 4033462018286523523`) so Ubuntu x64 and Windows x64 CI runners will fail immediately if any platform divergence occurs.
