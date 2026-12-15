# Dependency ledger

Rule (architecture.md 19.4): **no new dependency without a note** — name,
version, license, why, alternatives considered. Add the row in the same PR
that adds the dependency.

Versions below were verified against crates.io on 2026-12-09. Re-verify when
bumping: check the current stable version, maintenance status and license
rather than trusting this table.

## Added

| Crate | Version | License | Used by | Why | Alternatives considered |
|-------|---------|---------|---------|-----|-------------------------|
| `cargo_metadata` | 0.23.1 | MIT OR Apache-2.0 | `tools/gf_cli` | Reads the workspace dependency graph (names, kinds, renames) so the layer rules can be enforced mechanically (architecture.md 4.4) | Hand-parsing `Cargo.toml` (misses renames and dependency kinds); scraping `cargo tree` text (brittle) |
| `anyhow` | 1.0.105 | MIT OR Apache-2.0 | `tools/gf_cli` (binary only) | Ergonomic error handling in binaries and tools, per the convention in architecture.md 4.5 | `thiserror` for a CLI (unnecessary ceremony) |
| `glam` | 0.34.3 | MIT OR Apache-2.0 | `gf_core` | Vector and matrix types, re-exported through `gf_core` (architecture.md 4.2). The `libm` feature is enabled so its transcendental functions prefer the pure-Rust library over std, which keeps them deterministic; the `serde` feature lets the vector types travel in the asset files | `nalgebra` (much heavier); hand-rolled vector types (wasted effort) |
| `libm` | 0.2.16 | MIT | `gf_core` | Pure-Rust transcendental functions, reached only through `gf_core::dmath`, so sim results agree across platforms (architecture.md 6.2) | Platform libm via `f64::sin` and friends (not portable); fixed-point everywhere (too restrictive for 2.5D math) |
| `serde` | 1.0.230 | MIT OR Apache-2.0 | `gf_core` | Derives on ID, tick and RNG types so they can appear in RON assets, saves and replays | Hand-written impls for each type |
| `thiserror` | 2.0.21 | MIT OR Apache-2.0 | `gf_core` | The engine's base error type (architecture.md 4.5: `thiserror` in libraries) | Manual `Display` and `Error` impls |
| `tracing` | 0.1.44 | MIT | `gf_core` | Logging facade used across the engine (architecture.md 4.5) | `log` (no spans, which the frame and pass profiling needs) |
| `tracing-subscriber` | 0.3.23 | MIT | `gf_core` | Installs the global subscriber in `gf_core::logging` | Rolling our own formatter |
| `uuid` | 1.29.3 | Apache-2.0 OR MIT | `gf_core` | Backs `AssetId`, so asset references survive renames and moves (architecture.md 11.1). The `v5` feature is on: the id of an asset is the UUIDv5 of the canonical path of its file, which is what makes the id reproducible across builds and machines; `v4` is kept for the random ids of assets that have no file | 128-bit integers without formatting (no standard textual form) |
| `proptest` | 1.12.0 | MIT OR Apache-2.0 | `gf_core` (dev only) | Property tests for RNG streams, tick arithmetic and range invariants | `quickcheck` (less expressive); example-based tests only |
| `winit` | 0.30.13 | Apache-2.0 | `gf_platform` | The window and the event loop. The standard Rust windowing crate, and the one whose raw-window-handle integration matches what the GPU layer needs | `tao` (winit's predecessor); `sdl2` (a C library); writing a backend per platform |
| `directories` | 6.0.0 | MIT OR Apache-2.0 | `gf_platform` | Resolves user directories the way each platform expects (architecture.md 12.3) | Hand-rolled per-OS paths; `dirs-next` (older) |
| `raw-window-handle` | 0.6.2 | MIT OR Apache-2.0 OR Zlib | `gf_platform`, `gf_gpu` | The window and display handle traits, which is how the window crosses the layer boundary without dragging a windowing library upward | The GPU library's own handle trait, which would tie the platform layer to the GPU |
| `wgpu` | 31.0.1 | MIT OR Apache-2.0 | `gf_gpu` | The GPU API: instance, adapter, device, queue, surfaces, pipelines. One codebase for Metal, DX12 and Vulkan (architecture.md 4.2) | `gfx-hal` (lower level, much more work); a native API per platform |
| `naga` | 31.0.1 | MIT OR Apache-2.0 | `gf_gpu` | Validates WGSL before a pipeline is built, so a bad shader fails with a message instead of a wrong picture (architecture.md 8.9) | Relying only on the error from pipeline creation, which arrives later and less specifically; `wgpu`'s own `naga` re-export, which the crate does not depend on |
| `wgpu-naga-bridge` | 31.0.1 | MIT OR Apache-2.0 | `gf_gpu` | The mapping from the GPU library's features to naga's capabilities, so that a shader this engine accepts is a shader the device accepts | Copying the mapping into the engine, where it would drift from the one the GPU library uses |
| `bytemuck` | 1.25.2 | MIT OR Apache-2.0 | `gf_cellgrid` | Pod casting, so a cell is uploaded to the GPU as it is, with no conversion step and no chance of the two drifting apart | Writing the bytes out by hand for every field (easy to get wrong and slow to review) |
| `pollster` | 1.0.3 | MIT OR Apache-2.0 | `gf_gpu` | Blocks on the asynchronous adapter and device requests from the main thread, where the event loop lives | An async runtime, which the windowing and GPU layers do not want |
| `bevy_ecs` | 0.20.1 | MIT OR Apache-2.0 | `gf_world` | The ECS behind the facade of `gf_world`, so that a swap of it stays local (architecture.md 4.2, decision D6). The open question O4 is answered with it, which is the default of the document | `hecs` (no schedules and no events, so more of the engine would be ours); a hand-written ECS (the most code to own and to test) |
| `postcard` | 1.1.1 | MIT OR Apache-2.0 | `gf_sim` | The binary format of the replays and of the saves (architecture.md 11.4). It is small, exact and built on serde, so the types of the engine travel in it without a second set of derives | `bincode` (a second set of derives, and its format is not as stable); `rkyv` (faster, but it needs zero-copy reading and unsafe); RON for the replays (readable, but a long replay becomes a large file) |
| `notify` | 9.0.0 | MIT OR Apache-2.0 | `gf_assets` | Watches the files of the assets, so that a change to one is noticed while the game runs (architecture.md 11.6). It runs on a thread of its own, as the file watching always does | `inotify`/`FSEvents` by hand (a backend per platform, and the macOS one is not small); polling the modification times of the files (a busy wait, and it misses the files that are written and renamed) |
| `ab_glyph` | 0.2.32 | MIT OR Apache-2.0 | `gf_fontbake` | Rasterises the outlines of a font into the coverage of a cell, offline (architecture.md 9.9). The same library the editor uses for its own text | `fontdue` (architecture.md 9.9 names it as the alternative; it rasterises with its own parser and is less used); `rusttype` (does not rasterise); writing a scanline rasteriser (a month of work for no gain) |
| `ron` | 0.12.3 | MIT OR Apache-2.0 | `gf_fontbake`, `gf_assets`, `gf_app`, `gf_cellgrid` (dev), `sandbox` | The format of the data files (architecture.md 19.3). The atlas file is RON, the asset layer of milestone 2 reads RON, and the user's settings file is RON too | `toml` (no binary literals, and the format of the data files is already decided); `serde_json` (not the house format) |
| `png` | 0.18.1 | MIT OR Apache-2.0 | `gf_fontbake`, `gf_cellgrid`, `gf_render`, `sandbox` | Reads and writes the images: the atlas of the glyphs, the image of a sprite sheet, and the screenshots (architecture.md 14.1). The crate does the compression, so the engine does not carry an image library | `image` (much heavier, and pulls in decoders the engine does not need); writing a PNG encoder by hand (deflate by hand) |
| `unicode-width` | 0.2.3 | MIT OR Apache-2.0 | `gf_ui` | Unicode East Asian Width cell measurement (1 vs 2 cells) for text layout and wide-glyph placement (architecture.md 10.3) | Hand-rolled codepoint tables (error-prone across Unicode updates) |
| `unicode-segmentation` | 1.13.3 | MIT OR Apache-2.0 | `gf_ui` | Extended grapheme cluster and word-boundary iteration for cell text wrapping and typewriter reveal (architecture.md 10.3) | Splitting on `char` (breaks combining marks and multi-codepoint graphemes) |
| `egui` | 0.38.0 | MIT OR Apache-2.0 | `gf_editor` | Immediate-mode modern UI for the editor panels and widgets (architecture.md 13.1, ADR 0007) | Custom retained UI (way too much effort for tools); `iced` (heavier async runtime) |
| `egui-winit` | 0.38.0 | MIT OR Apache-2.0 | `gf_editor` | Bridges `winit 0.30` events, DPI, and clipboard into `egui::Context` (ADR 0007) | Hand-rolling winit-to-egui event translation |
| `egui_dock` | 0.23.0 | MIT | `gf_editor` | Unity-like dockable split/tabbed editor workspace layout with RON persistence (architecture.md 13.4) | `egui_tiles` (less tab-drag polish out of the box); fixed panels |
| `gilrs` | 0.11.2 | Apache-2.0 OR MIT | `gf_platform` | Gamepad polling and hot-plug across macOS, Windows, and Linux (architecture.md 12.1) | Platform-specific HID/XInput backends by hand (much more code) |
| `kira` | 0.12.6 | MIT OR Apache-2.0 | `gf_audio` | Game audio engine: mixer tracks, music crossfades, and sound playback on `cpal` (architecture.md 12.2) | Raw `cpal` (much more mixing/resampling code to own); `rodio` (fewer game-audio primitives) |
| `criterion` | 0.8.2 | MIT OR Apache-2.0 | `gf_cellgrid` (dev), `games/vertical_slice` (dev) | The perf harness of the testing strategy (architecture.md 15.1): tracks the CPU reference glyphize and the sim tick cost run to run, so a regression shows before a player feels it | `divan` (younger, less proven); `gungraun` (Linux perf only, needs kernel tooling); hand-timed tests (no statistics) |

`wgpu` is used with **default features off** (`std`, `metal`, `dx12`,
`vulkan`, `wgsl`, `naga-ir`): the defaults pull in the webgpu backend and
`wasm-bindgen`, which a native-only engine should not compile. It must be
upgraded together with the editor crates (see "Version-locked sets" below).

`etagere`, the packer architecture.md 9.9 mentions, is not used: the atlas is
a grid of cells of a single size, because that is how the GPU reads it
(appendix B), so there is nothing to pack. A packer would matter only if
glyphs of different sizes shared one image.

Transitive licences worth knowing: `directories` pulls `dirs-sys` and
`option-ext`, the latter under MPL-2.0. That is OSI-approved and file-level
copyleft, and it covers only the files of the crate that carries it, which the
engine does not modify, so `deny.toml` allows it explicitly. `notify` pulls
`xxhash-rust`, under BSL-1.0 (the Boost Software License 1.0): it hashes the
paths of the watched files. It is OSI-approved and permissive, and
`deny.toml` allows it explicitly.

`bevy_ecs` brings its own `glam` (0.33) and the engine's is 0.34.3, so
there are two of them in the tree. They are different types, and the two
sets never meet: the engine's world types are its own (`Vec2Fx` is fixed
point and not a `glam` type at all), and the ECS types stay behind the
facade of `gf_world`. `cargo deny check` says "multiple versions" for it,
which is a warning and not an error.

A version that was yanked upstream is a version to move away from: `serde`
1.0.229 was yanked, and the pin is now 1.0.230. `cargo deny check` is what
says so, and it runs in CI.

Conventions that constrain future additions (architecture.md 4.5):

- Library crates use `thiserror`; `anyhow` is for binaries and tools only.
- Versions live in `[workspace.dependencies]` in the root `Cargo.toml`.

## Deliberately not taken

| Area | Candidate | Decision |
|------|-----------|----------|
| RNG | `rand_xoshiro`, `rand_pcg` | **Implemented in-tree** as `gf_core::random`: xoshiro256\*\* seeded through SplitMix64. The algorithm is small, and the simulation's determinism should not depend on a third-party crate's release cadence or on `rand_core`'s API churn. Correctness is pinned by golden vectors generated from the reference implementations, not from our own code. |
| Editor GPU backend | `eframe`, `egui-wgpu` | **Implemented in-tree** as `gf_editor::renderer::EguiWgpuRenderer` (ADR 0007): `egui-wgpu 0.38.0` pins `wgpu ^30.0` while the workspace is on `wgpu 31.0.1`. Maintaining a ~300-line `wgpu 31` `egui` painter avoids downgrading `wgpu` and breaks the `egui`/`wgpu` version lock. |

## Planned, not yet added

Candidates from architecture.md appendix A. **Verify version, maintenance
status and license at the time of adding**; several are flagged [VERIFY] in
the architecture document.

| Area | Crate(s) | Notes |
|------|----------|-------|
| Ordered maps | `indexmap` | deterministic iteration in sim code |
| Reflection | `bevy_reflect` | behind a `gf_world` facade (open question O6) |
| Window / gamepad | `winit`, `gilrs` | main thread only on macOS |
| GPU | `wgpu`, `naga` | pinned together with the editor crates |
| Pod casting | `bytemuck` | GPU struct casting |
| Editor UI | `egui`, `eframe`, `egui_wgpu`, `egui_dock` | version-locked with `wgpu` |
| Compression | `zstd` | optional, for packed assets |
| Font baking | `fontdue` or `ab_glyph`, `etagere` | offline tooling only |
| Text | `unicode-width`, `unicode-segmentation` | cell text layout |
| UI layout | `taffy` | decision D14, resolved by spike S4 |
| Audio | `kira` (on `cpal`) | |
| Dirs | `directories` | user paths, never next to the executable |
| Testing | `insta` | snapshots (`criterion` has since been added for the benches) |
| Tooling | `cargo-deny`, `cargo-packager` or `cargo-bundle` | |
| Steam (optional) | `steamworks` | feature-gated |

## Version-locked sets

- **`wgpu` + `egui` + `egui-winit` + `egui_dock`** (tested M7 matrix, ADR 0007):
  `wgpu 31.0.1` + `winit 0.30.13` + `egui 0.38.0` + `egui-winit 0.38.0` + `egui_dock 0.23.0`.
  Because `gf_editor` uses its own in-tree `EguiWgpuRenderer` on `wgpu 31.0.1` rather than `egui-wgpu`, `egui` upgrades only need to agree on `winit` (`0.30`) with `egui-winit`.

- **`wgpu` + `naga` + `raw-window-handle`** must agree on their versions.
  `wgpu` 31.0.1 uses `raw-window-handle` 0.6.2 and `naga` 31.0.1. The handle
  traits have to be the *same* traits on both sides of the boundary: if
  `gf_platform` and `gf_gpu` resolved different `raw-window-handle` versions,
  the window handle would satisfy no trait `wgpu` knows about and no surface
  could be created. The version is checked by the compiler, not at runtime,
  but a mismatch is still a build failure to diagnose — so upgrade the set
  together. `wgpu-naga-bridge` joins the set: it converts between the two
  types, so it has to be the version that matches `wgpu` and `naga`.

## Policy enforcement

`deny.toml` enforces licenses (allowlist), advisories, sources and the
GPU/window/editor crate bans. `cargo deny check` runs in CI.
