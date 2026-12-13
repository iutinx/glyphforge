---
title: Next steps
aliases: [roadmap, plan]
tags:
  - glyphforge
  - plan
status: active
milestone: M7
updated: 2026-12-13
---

# Next steps

> [!abstract] What this note is
> The forward look: what is left, in what order, and what each step has to
> prove. [[progress]] is the log of what happened; this is what happens next.
> The design is [[architecture]]; the open questions are its §20.

> [!note] CI verified on macOS, Ubuntu and Windows
> The M0–M3 stack was merged into `main` (`a3e9994`), and CI passed on all
> three operating systems (fmt/clippy, cargo-deny, layer rules, and tests).

---

## 1. Where the project stands

Branch `m7-editor`, off `m6-ui` (`e869d9b`), with **M0–M6 complete** and **559
passing tests**.

| Milestone | State | Where |
|---|---|---|
| **M0** foundations | done | `main` (`m0-workspace-skeleton` + `m0-gf-core`) |
| **M1** window, GPU, cell grid | done | `main` (`m1-platform`) |
| **M2** app model, sim, assets | done **except `gilrs` gamepad polling** | `main` (`m2-app-sim`) |
| **M3** 2.5D scene to G-buffer, lighting | done **except painted layers** (deferred by author) | `main` (`m3-scene`) |
| **M4** glyphize v1 | done (`M4a–M4i`) | `m4-glyphize` |
| **M5** effects | done (`M5a–M5h`) | `m5-effects` |
| **M6** game UI toolkit | done (`S4 + M6a–M6i`) | `m6-ui` |
| **M7** editor E1 + E2 | **done** (`S5 + M7a–M7i`) | `m7-editor` |
| **M8** vertical slice & packaging | **done** (`Pre-M8` + `S7` + `M8.0–M8.5`) | `m8-vertical-slice` |

What the tree provides as M7 begins:

- **Rendering & Effects (`gf_render`, `gf_gpu`, `gf_cellgrid`):** full 2.5D scene
  pass, 5-target G-buffer (`albedo`, `normal`, `depth`, `material`, `emissive`),
  lighting pass, GPU `GlyphizePass` (Modes A/B/C, edge overlay, colour rules,
  palette quantization, temporal ping-pong, shimmer), `CellFxPass`, `GlowPass`
  HDR bloom, `FreeGlyphPass` particles, `PostFinalPass` (CRT/vignette/fog),
  `PresentPass` multi-layer compositor, `ViewPass` debug G-buffer viewer, and
  `FrameTimer` GPU timestamp queries.
- **Game UI (`gf_ui`, `gf_input`, `gf_app`):** integer cell flexbox layout
  (`ADR 0006`), `UiCanvas` with `PROTECTED` flag, `ThemeLoader` (`neon`,
  `high_contrast`), `StringTable`, `PromptTable`, spatial `FocusGraph`,
  `UiAnimState` + `reduce_motion`, and `check_ui_readability` (WCAG contrast).
- **World & Simulation (`gf_world`, `gf_sim`, `gf_core`):** `bevy_ecs` facade,
  `Transform25` (`Vec2Fx` fixed-point), `Camera25`, `Projection25`,
  `GraphicsSettings`, `SimRng` + `RenderRng`, and `state_hash`.

---

## 2. Remaining pre-M8 items

1. **The gamepad half of the input layer (`gilrs`).** `gf_platform` defines
   `GamepadButton` and `GamepadAxis` (added in M6) and `gf_input` handles
   `RawInputEvent::Gamepad*`, but `gf_platform` does not yet poll physical
   controllers via `gilrs` (`0.11.2`). Needed before M8.
2. **`tools/gf_assetc` CLI.** Currently an 8-line stub. Needs `validate`,
   `build`, `bake-fonts`, and `clean` (§11.5), plus enabling the
   `assets-validate` job in `.github/workflows/ci.yml`. Needed before M8.
3. **Scene/Prefab RON loaders & Save/Restore snapshots.** `gf_world` needs
   versioned `Scene` / `Prefab` RON assets and `gf_sim` needs the versioned
   `postcard` save/replay header container (§11.4). Needed before M8.

---

## 3. Milestone 7 — Editor Stages E1 + E2 (`gf_editor`)

[[architecture]] §13 & §17 define **E1 (Viewer)** and **E2 (Inspectors & Look
Authoring)** as the v1 editor target.

### 3.1 Acceptance (§17)

| Acceptance | How it is measured |
|---|---|
| Host engine inside modern `egui` docked shell | `sandbox --features editor` and `gf_editor_app` render live offscreen Scene View at 60 fps; resizing viewport resizes offscreen target cleanly |
| G-buffer viewer, profiler, console, hot reload | Cycle all 9 view modes; live CPU/GPU pass timings; `tracing` logs + console commands; external RON edits hot-reload |
| Inspect & edit components with undo/redo | Hierarchy + reflected Inspector (`gf_reflect` / `gf_world::reflect`) edits `Transform25`/`Light25`/`Sprite` with coalesced undo/redo |
| Tune look & save back to assets without leaving editor | `GlyphizeTuner` + `GlyphMaterialEditor` + `GlyphPicker` + `CellInspector` + `ReadabilityChecker` save valid LF-normalized RON (`version: N`) back to disk |
| `wgpu`/`egui` matrix documented; zero editor leak | `docs/deps.md` records tested versions; `cargo tree -p sandbox` (default features) contains zero `egui` crates |

### 3.2 Slices

| Slice | Crates | What lands | Done when |
|---|---|---|---|
| **M7.0** | docs, git | Commit `m6-ui`, branch `m7-editor`, refresh `docs/next-steps.md` | M6 clean on `m6-ui`; `next-steps.md` current |
| **M7a (S5)** | `gf_editor`, `gf_render`, `gf_cli`, docs | Spike S5 + **ADR 0007**: in-tree `EguiWgpuRenderer` on `wgpu 31.0.1` + `egui 0.38` + `egui-winit 0.38` + `egui_dock 0.23`; `Offscreen::new_sampled`; `("sandbox", "gf_editor")` L6 exception | headless GPU test renders offscreen texture inside `egui` panel and resizes cleanly |
| **M7b** | `gf_reflect`, `gf_world`, `gf_app`, docs | **ADR 0008**: engine-owned `gf_reflect` (L2) + `gf_world::reflect::TypeRegistry` + `App::register_component` | core components inspect/apply fields with `FieldAttrs` and unit tests |
| **M7c** | `gf_core`, `gf_editor` | `LogBuffer` tracing tee in `gf_core::logging`; `CommandStack` (coalescing + transactions); `ConsoleRegistry` + `ConsolePanel` | undo/redo + drag-coalesce + console command tests pass |
| **M7d** | `gf_editor`, `sandbox` | E1 docked shell (`EditorApp`, `EditorSceneHost`), `SceneViewportPanel`, G-buffer view switcher, `ProfilerPanel`, `sandbox --features editor` | `sandbox --features editor` compiles & runs; `cargo tree -p sandbox` has no `egui` |
| **M7e** | `gf_editor` | `HierarchyPanel` (`sorted_by_identity`) + reflected `InspectorPanel` + Scene View selection gizmo | entity edits mutate `World` via `CommandStack` and undo cleanly |
| **M7f** | `gf_editor`, docs | `GlyphizeTunerPanel` (`GlyphizeSettings` + `GraphicsSettings`) + `GlyphizePresetFile` (`docs/formats/glyphize_preset.md`) | tuner edits update live view and save/load RON cleanly |
| **M7g** | `gf_editor` | `GlyphPickerPanel` + `GlyphMaterialEditorPanel` (live `reference_glyphize` test-strip + atomic `.glyphmat.ron` save-back) | material edits preview live, update Scene View, and round-trip on disk |
| **M7h** | `gf_cellgrid`, `gf_editor` | `gf_cellgrid::glyphize::inspect_cell` CPU oracle; `CellInspectorPanel` (4×8 grids + candidate scores); `ReadabilityPanel` | `inspect_cell` matches `reference_glyphize`; UI contrast report renders |
| **M7i** | `gf_editor`, docs | `gf_editor_app` standalone binary (`--headless-smoke`), `editor_acceptance` integration tests, `progress.md`/`architecture.md` close-out | all M7 acceptance tests pass; 5 workspace checks green |

### 3.3 Decisions M7 settles

1. **ADR 0007 (Spike S5 — Editor `wgpu` hosting & L6 exception):** `egui-wgpu 0.38.0` pins `wgpu ^30.0` while the engine uses `wgpu 31.0.1`. `gf_editor` keeps `wgpu 31.0.1` with an in-tree `EguiWgpuRenderer` over `egui 0.38` + `egui-winit 0.38` + `egui_dock 0.23`, eliminating third-party `wgpu`/`egui` version lock. Linking `gf_editor` into `sandbox --features editor` (D11) adds the explicit `("sandbox", "gf_editor")` exception in `gf_cli::layering`.
2. **ADR 0008 (Decision D16 / O6 — Engine-owned Reflection):** Implement reserved `gf_reflect` (L2, ADR 0002) with `Reflect` + `FieldAttrs` + `gf_world::reflect::TypeRegistry` instead of `bevy_reflect`, keeping fixed-point `Vec2Fx`, `AssetId`, `SimId`, and `Rgba8` first-class without proc-macro coupling.

---

## 4. Remaining spikes

| Spike | Question | Due before | Status |
|---|---|---|---|
| **S4** | taffy vs custom integer layout (§10.3, D14) | M6 | **Done (`docs/adr/spike-s4.md`, ADR 0006)** |
| **S5** | does `egui` share a `wgpu` device with the engine? | M7 | **Done (`docs/adr/spike-s5.md`, ADR 0007)** |
| **S6** | is a toy sim bit-identical across the three OSes? | CI | **Done (`docs/adr/spike-s6.md`)** |
| **S7** | does the toolchain and packaging work end to end? | **M8** | **Done (`docs/adr/spike-s7.md`, `gf_cli package`)** |

---

## 5. Milestone 8, in outline

| Milestone | What | Crates | Acceptance (§17) | Blocked by |
|---|---|---|---|---|
| **M8** vertical slice | `gf_audio` (`kira 0.12.6`), `gilrs` gamepad polling, `gf_assetc` CLI, `Scene`/`Prefab`/save snapshots, one explorable 2.5D scene + NPC dialog + menu + turn-based battle, macOS + Windows packaging (**S7**) | `gf_audio`, `gf_platform`, `gf_assetc`, `games/vertical_slice` (`gf_net`/`gf_script` stay reserved) | a stranger installs and plays 10 minutes on either OS; CI produces release artifacts; readability checker passes on all UI | M7, **S7**, Pre-M8 items (§2) |

---

## 6. The rules that do not change

- The layer table of [[architecture]] §4.3 is enforced mechanically (`cargo run -p gf_cli -- layers`).
- `gf_sim`, `gf_world`, `gf_cellgrid`, `gf_ui`, and `gf_reflect` never depend on `wgpu`, `winit`, `egui`, or any GPU/window crate.
- The simulation is deterministic: no wall-clock, no `HashMap` iteration order, no `thread_rng`, `libm` through `gf_core::dmath`, `SimRng` streams.
- Editor-only code (`egui*`, `gf_editor`) never leaks into runtime crates or default game builds.
- No `unsafe` without an ADR.
- Every data file is UTF-8, LF, lowercase `snake_case`, with a `version` field and a migration path.
- Every shader or asset failure fails soft: a placeholder and a logged error, never a panic.
- A new dependency needs a row in [[deps]]: name, version, licence, why, alternatives.

### The definition of done, per slice

1. It compiles on macOS, Linux, and Windows CI.
2. `cargo fmt --all --check` and `cargo clippy --workspace --all-targets --all-features -- -D warnings` are clean.
3. Tests added or updated; goldens reviewed.
4. `cargo run -p gf_cli -- layers` and `cargo deny check` pass.
5. Docs updated: public items documented, relevant section of [[architecture]] updated if design changed, [[progress]] updated with slice and test counts.
6. No new dependency without a note in [[deps]].

---

## 7. The log

One line per slice, newest at the top.

| Date | Slice | What landed | Test count |
|---|---|---|---|
| 2026-12-14 | M9a–M9d | Milestone 9 Editor Stage E3 + Play-in-Editor (`m9-authoring`): `CreateEntityCmd`/`DeleteEntityCmd`/`MoveEntityCmd`/`PaintTilesCmd` (`gf_editor::command`); `HierarchyPanel` create/duplicate/delete + `File -> Save Scene` (`SceneFile::from_world`); `SceneViewportPanel` picking, 2.5D move gizmo, grid snap, `TileBrush`/`TileEraser` stroke painting, & `PlaceLight`; Play/Pause/Step/Stop `WorldSnapshot` PIE loop + `ReplayPanel` scrubber. | 580+ |
| 2026-12-14 | M8.0–M8.5 | Completed Milestone 8 (`m8-vertical-slice`): `Name` component (`gf_world`) + Hierarchy display; `AssetServer::from_bundle_or_dirs` + `DiskRootsFileSource`/`CompositeFileSource` (`gf_assets`); reusable `WorldPipeline` (`gf_render`) with offscreen + protected UI; *Ruins Outpost* 2.5D tileset, 4 sprite sheets/PNGs, rune/golem materials, & `gf_audio::synth` WAV clips; `VerticalSlicePlugin` (`gf_app` + `WorldPipeline` + `--features editor` host); standalone `.gfpack` bundle, replay, and headless `App` acceptance tests. | 577+ |
| 2026-12-13 | S5 + M7a–M7i | Spike S5 + ADR 0007 (in-tree `EguiWgpuRenderer` on `wgpu 31.0.1` + `egui 0.38` + `egui-winit 0.38` + `egui_dock 0.23`, `Offscreen::new_sampled`, `("sandbox", "gf_editor")` L6 exception); ADR 0008 (`gf_reflect` + `gf_world::reflect::TypeRegistry` + `App::register_component`); `LogBuffer` (`gf_core`), `CommandStack` & `ConsoleRegistry` (`gf_editor`); `EditorApp` + 8 dockable panels (Scene Viewport, Hierarchy, Inspector, Tuner, Glyph Picker, Material Editor, Cell Inspector + `gf_cellgrid::glyphize::inspect_cell` oracle, Readability, Console, Profiler); `GlyphizePresetFile`; `gf_editor_app --headless-smoke`, `sandbox --features editor`, and M7 acceptance tests. | 573 |
| 2026-12-12 | S4 + M6a–M6i | Spike S4 + ADR 0006 (custom integer cell flexbox); `GamepadButton`/`GamepadAxis` (`gf_platform`); `ActiveDevice` + `PromptTable` (`gf_input`); `gf_ui` (text shaping/wrapping/wide-chars, `StringTable`, `UiCanvas` + `PROTECTED`, `ThemeLoader` + `neon`/`high_contrast`, integer flexbox, core v1 widgets, spatial `FocusGraph`, `UiAnimState` + `reduce_motion`, WCAG contrast checker, controller-only battle+dialog acceptance test); `gf_app::UiPlugin`; `sandbox` Battle Menu + Dialog demo (`u`/`h`). | 559 |
| 2026-12-12 | M5a–M5h | `RenderRng` (`gf_core`); `GraphicsSettings` + `vsync` mapping (`gf_world`/`gf_render`); `RenderPhase`/`PassSchedule`; `CellFxPass` (`cell_fx.wgsl`); `WorldColorTarget` + `GlowPass` 4-mip bloom; `FreeGlyphPass` + `ParticleSystem`; `ScreenShake` + `PostFinalPass` (CRT/vignette/fog) + protected UI isolation test; `PaletteFile` + `GlyphMaterialFile` v1→v2 migration & shimmer; `sandbox` live M5 pipeline + hotkeys (`g`/`f`/`c`/`k`/`m`/`p`). | 539 |
| 2026-12-12 | S6 | `crates/gf_testing/tests/spike_s6_determinism.rs`: 10,000-tick `Vec2Fx` + `dmath` + `SimRng` cross-OS determinism proof (`docs/adr/spike-s6.md`). | 519 |
| 2026-12-12 | M4b–M4i | `gf_cellgrid::reference_glyphize` (Modes A/B/C, color rules, hysteresis, motion gating); `gf_render` `MaterialRegistry`/`MaterialTable`, `GlyphizePass` + `glyphize.wgsl`, `GlyphDescBuffer`, `GBufferTarget::Emissive`, `WorldCellBuffers` ping-pong, `PresentPass::create_external_layer`; `gf_gpu::shader` `#include` preprocessor; `assets/materials/*.glyphmat.ron` + `sandbox` live glyphized world; CPU/GPU 100% parity test, 10-frame flicker test, 30k-cell perf test, ADR 0005. | 518 |
| 2026-12-12 | M4a | `GlyphMaterialFile`/`Asset`/`Loader`/`resolve` in `gf_cellgrid` (ADR 0004); `GlyphSet` preserves authored order + `GlyphSetFile`/`Loader` + `default.glyphset.ron`; `gf_fontbake` reads the file with `--glyph-set` and matches the bake on disk byte-for-byte; format pages and docs updated. | 495 |
