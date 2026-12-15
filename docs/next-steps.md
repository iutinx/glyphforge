---
title: Next steps
aliases: [roadmap, plan]
tags:
  - glyphforge
  - plan
status: active
milestone: M10
updated: 2026-12-15
---

# Next steps

> [!abstract] What this note is
> The forward look: what is left, in what order, and what each step has to
> prove. [[progress]] is the log of what happened; this is what happens next.
> The design is [[architecture]]; the open questions are its §20.

> [!note] CI verified on macOS, Ubuntu and Windows
> The whole milestone stack **M0–M9 is merged into `main`** (`65f9037`: PRs
> #7–#14, plus the `974f277` empty-instances draw guard and the `dcc727b`
> CI fix). fmt/clippy, cargo-deny, the layer rules, asset validation and the
> test matrix run on all three operating systems.

---

## 1. Where the project stands

On `main`, with **605 passing tests**.

| Milestone | State | Where |
|---|---|---|
| **M0** foundations | done | `main` |
| **M1** window, GPU, cell grid | done | `main` (`m1-platform`) |
| **M2** app model, sim, assets | done | `main` (`m2-app-sim`) |
| **M3** 2.5D scene to G-buffer, lighting | done **except painted layers** (deferred by author) | `main` (`m3-scene`) |
| **M4** glyphize v1 | done (`M4a–M4i`) | `main` (`m4-glyphize`) |
| **M5** effects | done (`S6 + M5a–M5h`) | `main` (`m5-effects`) |
| **M6** game UI toolkit | done (`S4 + M6a–M6i`) | `main` (`m6-ui`) |
| **M7** editor E1 + E2 | done (`S5 + M7a–M7i`) | `main` (`m7-editor`) |
| **M8** vertical slice & packaging | done (`Pre-M8 + S7 + M8.0–M8.5`) | `main` (`m8-vertical-slice`) |
| **M9** editor E3 + play-in-editor | done (`M9a–M9d`) | `main` (`m9-authoring`) |
| **M10** ship-the-slice polish | done | `main` (`m10-polish`) |
| **M11** the content model, the last editor stage, and the promises | **in progress** | `m11` (to be cut) |

What the tree provides:

- **Rendering & effects (`gf_render`, `gf_gpu`, `gf_cellgrid`):** full 2.5D
  scene pass, 5-target G-buffer (`albedo`, `normal`, `depth`, `material`,
  `emissive`), lighting pass, GPU `GlyphizePass` (Modes A/B/C, edge overlay,
  colour rules, palette quantization, temporal ping-pong, shimmer),
  `CellFxPass`, `GlowPass` HDR bloom, `FreeGlyphPass` particles,
  `PostFinalPass` (CRT/vignette/fog), `PresentPass` multi-layer compositor,
  `ViewPass` debug G-buffer viewer, and `FrameTimer` GPU timestamp queries.
- **Game UI (`gf_ui`, `gf_input`, `gf_app`):** integer cell flexbox layout
  (ADR 0006), `UiCanvas` with `PROTECTED` flag, `ThemeLoader` (`neon`,
  `high_contrast`), `StringTable`, `PromptTable`, spatial `FocusGraph`,
  `UiAnimState` + `reduce_motion`, and `check_ui_readability` (WCAG contrast).
- **World & simulation (`gf_world`, `gf_sim`, `gf_core`):** `bevy_ecs` facade,
  `Transform25` (`Vec2Fx` fixed-point), `Camera25`, `Projection25`,
  `GraphicsSettings`, `SimRng` + `RenderRng`, `state_hash`, and versioned
  `postcard` save/replay snapshots.
- **Editor (`gf_editor`):** E1 docked shell + 8 panels, E2 look authoring
  (undo/redo `CommandStack`, Tuner, Material Editor, Glyph Picker, Cell
  Inspector + `inspect_cell` oracle, Readability, Console, Profiler), E3
  authoring (entity lifecycle commands, move gizmo, tile brush/eraser, light
  placement, `File -> Save Scene`), and play-in-editor (`WorldSnapshot`
  Play/Pause/Step/Stop + `ReplayPanel` scrubber).
- **Vertical slice (`games/vertical_slice`):** *Ruins Outpost* — explore →
  NPC dialog → turn-based battle (attack, runic strike, potion, guard, flee),
  deterministic save/load round-trip, `.gfpack` bundle, replay and headless
  acceptance tests, packaged by the CI release job.

---

## 2. What is next — Milestone 10: ship-the-slice polish

The architecture's post-slice phase ([[architecture]] §17: "polish"). The
slice is a demo that runs; the gaps between it and "a stranger installs and
plays 10 minutes" are all spec-mandated and not built yet.

| Slice | Crates (dep direction all downward) | What lands | Done when |
|---|---|---|---|
| **M10a** user config + in-game settings | `gf_platform` → `gf_app` → `gf_ui` → `games/vertical_slice` | §12.4 precedence (engine defaults < project < **user config** < CLI flags); user settings persisted in the config dir via the existing `PlatformFs`/`directories` path; a controller-navigable ASCII settings screen with the §8.8 / appendix-F controls — glow strength, effect intensity, CRT on/off, reduce motion, high-contrast UI, minimum cell size, vsync, fullscreen — hot-applied through `GraphicsSettings` | settings change live with a gamepad, survive a restart; snapshot + focus + persistence round-trip tests pass |
| **M10b** crash handling | `gf_core` (reuse the M7c `LogBuffer`) + `gf_app` | §12.3 panic hook at runner start: writes `Logs/crash-*.log` (tracing tail + last frame info) to the user dir, exits cleanly; the fail-soft paths untouched | a forced panic (debug `--crash-test` flag) writes the log and exits non-zero |
| **M10c** real packaging | `gf_cli` + docs | macOS: codesign + `notarytool` + `stapler` wired into `gf_cli package`, credentials through env (**author runs it: needs the Developer ID**); a Windows real-machine playtest checklist (DX12, per-monitor DPI, gamepad hot-plug, SmartScreen) — **the author executes it once**; decide O10 (default: Steam stays deferred, no code) | one command produces a notarized `.dmg`; the Windows checklist has been run once on real hardware |
| **M10d** perf harness (optional) | `gf_testing` | criterion benches: CPU reference glyphize, sim tick cost (GPU timings already exist via `FrameTimer`); tracked, non-blocking in CI | `cargo bench` runs and the numbers are comparable run to run |

Status: **all four slices landed** (2026-12-15, branch `m10-polish`):

- **M10a** — `gf_ui::UiEvent::MenuMoved` + `NodeBuilder::selected` (a tree
  rebuilt every frame keeps its menu cursor — the battle menu could not
  move past its first item before this); `PlatformWindow::set_fullscreen`;
  `gf_app::user_config` (`read_user_settings`/`save_user_settings`/
  `read_settings_file`) and `App::request_fullscreen` applied by the
  runner; the slice's `Settings` sim mode under Pause and its settings
  screen (glow, effects, CRT, reduce motion, high contrast, text size,
  VSync, fullscreen), saved to the user's config on every change. The UI
  atlas of a text size is picked by cell size, which also fixes the
  atlas/cell mismatch of the UI layer at 2x DPI.
- **M10b** — `gf_app::install_crash_hook`; the slice installs it at
  startup and `--crash-test` (debug) proves the log end to end.
- **M10c** — `gf_cli package` notarizes (`notarytool submit --wait`) and
  staples when a real identity signed the bundle and the credentials are
  in the environment; the runbook and the Windows real-machine checklist
  are `docs/packaging.md`. O10 stays deferred. **The author's parts: the
  Apple Developer ID run, and the Windows checklist on real hardware.**
- **M10d** — criterion benches of the CPU reference glyphize (1080p, the
  three modes) and the slice sim (600 ticks idle/walking); recorded in
  [[deps]].

Notes:

- M10a needed **no new dependencies**. M10d added `criterion` 0.8.2 — the
  row is in [[deps]].
- Author-action dependencies: an Apple Developer ID (M10c), a real Windows
  machine (M10c). O12 (the engine's licence) is still open and blocks any
  public release.

---

## 2.1 Milestone 11: the content model, and the last of the editor

The milestone the plan of the session before this one asked for: everything
the engine had promised and not built. The slices landed, in this order:

| Slice | What landed | Test count |
|---|---|---|
| **M11.1** asset identity | `AssetId` is the UUIDv5 of the canonical path of the file, so the same file has the same id in two runs, in the pack and on every machine; a data file names its asset by the **path** or by the id, and both read as the same asset; the archive's index is the id of the path; the name-patching of the slice's scene is gone; `gf_cli id <path>` prints the id | 640 |
| **M11.0** the project model | `gf_assets::project::ProjectFile` (`project.ron`), read through the versioned reader, written by `gf_cli new <name>`, which scaffolds a project: the manifest, a starter scene with a tileset, the font bake and the materials of the engine, and a game crate that loads the scene and draws it; `gf_assetc validate` reads it and checks the startup scene | 646 |
| **M11.2** painted layers | the third layer type of [[architecture]] §7.3: `TextureSetFile` (albedo, normal, depth, material, emissive, shadow) and its loader; `PaintedLayer`; the scene format v2 with a v1→v2 migration; the extract; the scene pass writes every pixel of the picture into the G-buffer (the colour, the normal, the depth — the plane of the layer plus what the map says — the material and the glow), one draw call, the painter's order shared with the tiles and the sprites | 656 |
| **M11.3** the art pipeline | `gf_assetc derive-maps` (the normal and the depth of a set from a height map, a pure function of the map), `tools/blender/export_painted_layer.py` (the five passes of a rendered scene as a set), `tools/blender/make_demo_painted_layer.py` (the demo set of the sandbox, which is a wall of rock with moss at its foot), `docs/formats/texture_set.md` | 663 |
| **M11.4** shadows | baked shadows in the painted layers: the shadow map of a set is a sixth target of the G-buffer, and the lighting pass multiplies the light of a pixel by it; a tile says nothing about its shadow, and the target is one for it | 664 |
| **M11.5 + M11.8** the project panel | the editor reads, edits and writes `project.ron`, says when the project was made with another engine, and builds the assets (`gf_assetc build`) and the bundle (`gf_cli package`) with the commands the CI runs | 667 |
| **M11.6** the assets browser | the files of `assets/` with the id of each (the id of its path), a filter, and the import of a dropped file: a picture is copied into `assets/imported/` and gets a sheet descriptor beside it | 671 |
| **M11.7** prefab editing | a `*.prefab.ron` is read, placed in the scene as an undoable command, and the selected entity is written back as a prefab — the last item of the editor's stage E4 | 674 |
| **M11.10** rebinding | `gf_input::rebind::RebindSession` (the next key or button becomes the binding, escape cancels), the file of the user beside the file of its settings, `merged(project, user)`, the raw event on the app, and a Controls row in the settings screen of the slice | 681 |

**What M11 still keeps: §8.5, the procedural scene materials** (the hook a
plugin registers a snippet with, for animated water and fire). It is the one
slice the milestone did not land: it is a change to the composition of the
scene shader, and the design is written in [[architecture]] §8.5, where the
status says what it takes. Everything else of the plan is built.

## 3. Parked (do not start without the author's go)

- **M12 — the procedural scene materials** ([[architecture]] §8.5): the
  hook a plugin registers an animated material with. The design and the
  fail-soft path are written where the status says so; it is the one slice
  of M11 that did not land.
- **M12 — the height-field shadows of the tile layers** (§7.4): the baked
  shadow of the painted layers is in; the marching of the height field of
  the tiles needs the height field in the lighting pass.
- **The `.meta` sidecar of an asset** (§11.1): the id of a file is the id of
  its path, so a rename breaks the references to it. A sidecar that
  outlives a rename is the missing piece, and the asset browser is where a
  rename would be caught.
- **The networking study** (`gf_net` stays reserved), and Steam (O10,
  deferred).

---

## 4. The rules that do not change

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

## 5. The log

One line per slice, newest at the top.

| Date | Slice | What landed | Test count |
|---|---|---|---|
| 2026-12-15 | M10.5 | The slice had been running with **no world and no strings** since M8: `ThemeFile` is fully `#[serde(default)]`, so `ThemeLoader` parsed any `.ron` file and, being registered before the string/scene loaders, the registry returned it — and the server refused the result instead of trying the next loader. `LoaderRegistry::load` now takes the wanted `TypeId` and skips a loader that read the file as another kind; every loader declares its `required` fields so a foreign file is refused with "not of this kind" (`docs/architecture.md` §11.3); the slice's sources map is keyed by `(kind, path)`. Tests: dispatch-by-kind (gf_assets), the theme loader refusing a scene file, and the slice's scene + strings through the **full** registry. | 623 |
| 2026-12-15 | M10a–M10d | Ship-the-slice polish (`m10-polish`): `gf_ui` `UiEvent::MenuMoved` + menu `.selected()` (per-frame-rebuilt trees keep their cursor — the battle menu could not move before this) and `PlatformWindow::set_fullscreen`; `gf_app` `user_config` (§12.4 user layer + `--gfx-settings`) and the §12.3 crash hook (`Logs/crash-*.log`, `--crash-test` proof); the slice's `Settings` sim mode + settings screen (glow/effects/CRT/reduce-motion/high-contrast/text-size/VSync/fullscreen), atlas-of-the-text-size picked by cell size (fixes the UI atlas at 2x DPI); `gf_cli package` notarize + staple; criterion benches (reference glyphize 1080p, slice sim ticks); `docs/packaging.md` runbook + Windows checklist; criterion 0.8.2 in [[deps]]. | 619 |
| 2026-12-15 | M9 close-out | Local checkout reconciled onto `main` (the stray `App::set_assets` removal reverted — it broke `vertical_slice`; the scene-rs empty-instances edit was already upstream as `974f277`); 19 byte-identical `… 2` duplicate files deleted; a regression test added for the empty-instances draw guard (`an_empty_scene_frame_draws_without_a_validation_error`); docs refreshed for the post-M9 era. | 606 |
| 2026-12-14 | M9a–M9d | Milestone 9 Editor Stage E3 + Play-in-Editor (`m9-authoring`): `CreateEntityCmd`/`DeleteEntityCmd`/`MoveEntityCmd`/`PaintTilesCmd` (`gf_editor::command`); `HierarchyPanel` create/duplicate/delete + `File -> Save Scene` (`SceneFile::from_world`); `SceneViewportPanel` picking, 2.5D move gizmo, grid snap, `TileBrush`/`TileEraser` stroke painting, & `PlaceLight`; Play/Pause/Step/Stop `WorldSnapshot` PIE loop + `ReplayPanel` scrubber. | 580+ |
| 2026-12-14 | M8.0–M8.5 | Completed Milestone 8 (`m8-vertical-slice`): `Name` component (`gf_world`) + Hierarchy display; `AssetServer::from_bundle_or_dirs` + `DiskRootsFileSource`/`CompositeFileSource` (`gf_assets`); reusable `WorldPipeline` (`gf_render`) with offscreen + protected UI; *Ruins Outpost* 2.5D tileset, 4 sprite sheets/PNGs, rune/golem materials, & `gf_audio::synth` WAV clips; `VerticalSlicePlugin` (`gf_app` + `WorldPipeline` + `--features editor` host); standalone `.gfpack` bundle, replay, and headless `App` acceptance tests. | 577+ |
| 2026-12-13 | S5 + M7a–M7i | Spike S5 + ADR 0007 (in-tree `EguiWgpuRenderer` on `wgpu 31.0.1` + `egui 0.38` + `egui-winit 0.38` + `egui_dock 0.23`, `Offscreen::new_sampled`, `("sandbox", "gf_editor")` L6 exception); ADR 0008 (`gf_reflect` + `gf_world::reflect::TypeRegistry` + `App::register_component`); `LogBuffer` (`gf_core`), `CommandStack` & `ConsoleRegistry` (`gf_editor`); `EditorApp` + 8 dockable panels (Scene Viewport, Hierarchy, Inspector, Tuner, Glyph Picker, Material Editor, Cell Inspector + `gf_cellgrid::glyphize::inspect_cell` oracle, Readability, Console, Profiler); `GlyphizePresetFile`; `gf_editor_app --headless-smoke`, `sandbox --features editor`, and M7 acceptance tests. | 573 |
| 2026-12-12 | S4 + M6a–M6i | Spike S4 + ADR 0006 (custom integer cell flexbox); `GamepadButton`/`GamepadAxis` (`gf_platform`); `ActiveDevice` + `PromptTable` (`gf_input`); `gf_ui` (text shaping/wrapping/wide-chars, `StringTable`, `UiCanvas` + `PROTECTED`, `ThemeLoader` + `neon`/`high_contrast`, integer flexbox, core v1 widgets, spatial `FocusGraph`, `UiAnimState` + `reduce_motion`, WCAG contrast checker, controller-only battle+dialog acceptance test); `gf_app::UiPlugin`; `sandbox` Battle Menu + Dialog demo (`u`/`h`). | 559 |
| 2026-12-12 | M5a–M5h | `RenderRng` (`gf_core`); `GraphicsSettings` + `vsync` mapping (`gf_world`/`gf_render`); `RenderPhase`/`PassSchedule`; `CellFxPass` (`cell_fx.wgsl`); `WorldColorTarget` + `GlowPass` 4-mip bloom; `FreeGlyphPass` + `ParticleSystem`; `ScreenShake` + `PostFinalPass` (CRT/vignette/fog) + protected UI isolation test; `PaletteFile` + `GlyphMaterialFile` v1→v2 migration & shimmer; `sandbox` live M5 pipeline + hotkeys (`g`/`f`/`c`/`k`/`m`/`p`). | 539 |
| 2026-12-12 | S6 | `crates/gf_testing/tests/spike_s6_determinism.rs`: 10,000-tick `Vec2Fx` + `dmath` + `SimRng` cross-OS determinism proof (`docs/adr/spike-s6.md`). | 519 |
| 2026-12-12 | M4b–M4i | `gf_cellgrid::reference_glyphize` (Modes A/B/C, color rules, hysteresis, motion gating); `gf_render` `MaterialRegistry`/`MaterialTable`, `GlyphizePass` + `glyphize.wgsl`, `GlyphDescBuffer`, `GBufferTarget::Emissive`, `WorldCellBuffers` ping-pong, `PresentPass::create_external_layer`; `gf_gpu::shader` `#include` preprocessor; `assets/materials/*.glyphmat.ron` + `sandbox` live glyphized world; CPU/GPU 100% parity test, 10-frame flicker test, 30k-cell perf test, ADR 0005. | 518 |
| 2026-12-12 | M4a | `GlyphMaterialFile`/`Asset`/`Loader`/`resolve` in `gf_cellgrid` (ADR 0004); `GlyphSet` preserves authored order + `GlyphSetFile`/`Loader` + `default.glyphset.ron`; `gf_fontbake` reads the file with `--glyph-set` and matches the bake on disk byte-for-byte; format pages and docs updated. | 495 |
