# Dependency ledger

Rule (architecture.md 19.4): **no new dependency without a note** — name,
version, license, why, alternatives considered. Add the row in the same PR
that adds the dependency.

Versions below were verified against crates.io on 2026-12-06. Re-verify when
bumping: check the current stable version, maintenance status and license
rather than trusting this table.

## Added

| Crate | Version | License | Used by | Why | Alternatives considered |
|-------|---------|---------|---------|-----|-------------------------|
| `cargo_metadata` | 0.23.1 | MIT OR Apache-2.0 | `tools/gf_cli` | Reads the workspace dependency graph (names, kinds, renames) so the layer rules can be enforced mechanically (architecture.md 4.4) | Hand-parsing `Cargo.toml` (misses renames and dependency kinds); scraping `cargo tree` text (brittle) |
| `anyhow` | 1.0.105 | MIT OR Apache-2.0 | `tools/gf_cli` (binary only) | Ergonomic error handling in binaries and tools, per the convention in architecture.md 4.5 | `thiserror` for a CLI (unnecessary ceremony) |

Conventions that constrain future additions (architecture.md 4.5):

- Library crates use `thiserror`; `anyhow` is for binaries and tools only.
- Versions live in `[workspace.dependencies]` in the root `Cargo.toml`.

## Planned, not yet added

Candidates from architecture.md appendix A. **Verify version, maintenance
status and license at the time of adding**; several are flagged [VERIFY] in
the architecture document.

| Area | Crate(s) | Notes |
|------|----------|-------|
| Math | `glam` | `libm` feature for deterministic paths |
| Deterministic math | `libm` | sim code reaches it only through `gf_core::dmath` |
| RNG | `rand_xoshiro` or `rand_pcg` | stable, versioned algorithm |
| Ordered maps | `indexmap` | deterministic iteration in sim code |
| ECS | `bevy_ecs` (standalone) | pinned; `hecs` is the alternative (open question O4) |
| Reflection | `bevy_reflect` | behind a `gf_world` facade (open question O6) |
| Window / gamepad | `winit`, `gilrs` | main thread only on macOS |
| GPU | `wgpu`, `naga` | pinned together with the editor crates |
| Pod casting | `bytemuck` | GPU struct casting |
| Editor UI | `egui`, `eframe`, `egui_wgpu`, `egui_dock` | version-locked with `wgpu` |
| Serialization | `serde`, `ron`, one binary format | choose `postcard` / `bincode` / `rkyv` at M2 |
| Compression | `zstd` | optional, for packed assets |
| File watching | `notify` | hot reload, debounced |
| Font baking | `fontdue` or `ab_glyph`, `etagere` | offline tooling only |
| Text | `unicode-width`, `unicode-segmentation` | cell text layout |
| UI layout | `taffy` | decision D14, resolved by spike S4 |
| Audio | `kira` (on `cpal`) | |
| Dirs | `directories` | user paths, never next to the executable |
| Logging | `tracing`, `tracing-subscriber` | |
| Errors | `thiserror` | library crates |
| Testing | `insta`, `proptest`, `criterion` | |
| Tooling | `cargo-deny`, `cargo-packager` or `cargo-bundle` | |
| Steam (optional) | `steamworks` | feature-gated |

## Version-locked sets

- **`wgpu` + `egui` + `eframe` + `egui_wgpu`** must be upgraded as one set.
  A mismatched `wgpu` version makes `egui_wgpu`'s types incompatible with the
  engine's (architecture.md 13.3). Record the tested matrix here when the
  editor lands (milestone 7).

## Policy enforcement

`deny.toml` enforces licenses (allowlist), advisories, sources and the
GPU/window/editor crate bans. `cargo deny check` runs in CI.
