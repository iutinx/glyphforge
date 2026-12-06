# CLAUDE.md

Project: Glyphforge, a Rust game engine rendering 2.5D worlds as ASCII glyphs. Native macOS + Windows.
Read docs/architecture.md before changing any crate boundary or format.

## Hard rules
- Respect the layer table (architecture.md section 4.3). A layering test enforces it; do not add exceptions without an ADR.
- gf_sim, gf_world, gf_cellgrid, gf_ui must NOT depend on wgpu, winit, egui or any GPU/window crate.
- The simulation is deterministic: no wall-clock, no HashMap iteration order, no thread_rng, use libm via gf_core::dmath, use SimRng streams. See section 6.2.
- Editor-only code (egui) never leaks into runtime crates.
- No `unsafe` without an ADR.
- All data files are UTF-8, LF, lowercase snake_case names, with a `version` field and a migration path.
- Every shader/asset failure must fail soft (placeholder + logged error), never panic.

## Workflow
- Before coding a feature: state which crate(s) it touches and confirm the dependency direction.
- Add tests with the feature (unit + snapshot/golden where relevant).
- Run: cargo fmt, cargo clippy --workspace --all-targets -- -D warnings, cargo test --workspace.
- Prefer small PRs; one milestone task per PR.
- When unsure of a crate API, check the pinned version's docs rather than guessing.

## Commands
- cargo test --workspace
- cargo run -p sandbox
- cargo run -p sandbox --features editor
- cargo run -p gf_assetc -- validate games/sandbox