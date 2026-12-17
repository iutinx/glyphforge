# Glyphforge — handover and status

Written 2026-12-07, at the end of a session that took the project from an empty
repository to a working platform and GPU layer. Everything below is verified
fact, not intention, except where it says "planned".

Updated 2026-12-10, at the end of the session that closed milestone 2: the
sandbox is a plugin of the app now, and the gamepad half of the input layer
and the scene of milestone 3 are what is left of it.

Updated again the same day: the first slice of milestone 3 is in. The
projection of the world and the extract of it are done (the branch
`m3-scene`); the scene pass that draws the extract is the next slice of
the milestone.

Updated a third time, the same day still: the scene pass is in. The
world is drawn into the G-buffer, the extract stage of the app runs,
and the window shows a view of the G-buffer on a key (the branch
`m3-scene`); the lighting pass, the sprites, and the debug G-buffer
viewer's key are what is left of the milestone — the viewer's key came
with this slice.

Updated a fourth time, the next day: the lighting pass is in, and the
milestone's acceptance is met — the four views were already there, and
now a lamp walks the demo map and the world is lit by it. The sprites
are the next slice of the milestone, and painted layers are deferred
(by the author's decision, recorded in section 7).

Updated a fifth time, the same day: the sprites are in. A sprite sheet
is a file and an image, the sheets share one array texture, and the
tiles and the sprites are painted in one far-first order. With that,
the milestone's own list — the scene pass for the tile layers and the
sprites, the G-buffer, the lighting, the camera and the projection
presets, the depth sorting, the debug viewer — is done, and only the
painted layers are left out of it.

The M1 plan is summarised in section 4 below. The version agreed with the
author also lives at `~/.opencode/plan/glyphforge-m1-plan.md`.

Updated a sixth time, 2026-12-11, in a session that worked in the documents.
The forward look is `docs/next-steps.md` now, and section 7 lost two notes
that M2 and M3 had overtaken. The CI blocker of section 2 was re-read and is
smaller than it was: the workflow file has been on the default branch since
the first commit, and `on: pull_request:` has no branch filter, so a pull
request into **any** base branch runs the jobs — `main` is only the `push`
trigger's. With that, the branches were pushed: `m3-scene` (the two commits
of the documents) and `m2-app-sim` (the five commits of the close-out that
its remote was missing). The first pull request is the step that remains.

Updated a seventh time, 2026-12-15, at the close-out of milestone 9. The
whole stack **M0–M9 is merged into `main`** (`65f9037`, PRs #7–#14) and CI
has run on all three operating systems — section 2 is retired. The local
checkout was reconciled: a stray removal of `App::set_assets` that broke
`vertical_slice` was reverted (it never reached a branch; `set_assets` is
still on `main`), nineteen byte-identical `… 2` duplicate files were
deleted, and a regression test for the empty-instances draw guard
(`974f277`) was added. **606 tests pass.** The forward look is
`docs/next-steps.md`, which now carries the plan for milestone 10.

Updated an eighth time, the same day: milestone 10 is built — the
settings screen with its user config (M10a), the crash hook (M10b), the
notarization of the packager and the release runbook (M10c), and the
criterion benches (M10d). **619 tests pass.** What the author still owes
the milestone is in `docs/packaging.md`: the Apple Developer ID run of
the notarization, and the Windows checklist on real hardware.

Updated a ninth time, the same day, on a bug the author met running the
slice: **the slice had been rendering with no world and no strings since
M8.** `ThemeFile` is `#[serde(default)]` at struct level, so the theme
loader parses *any* `.ron` file, and it is registered before the string
and scene loaders; the registry returned the first loader that parsed,
and the server then refused the result ("the loader gave the wrong kind
of asset") instead of trying the next loader. Fixed in `gf_assets`: the
registry now takes the wanted `TypeId` and skips a loader that read the
file as another kind (§11.3), and every loader declares its `required`
fields so a foreign file is refused with "not of this kind". The slice
loads its scene and strings through the full registry now, and a new
acceptance test pins it. **623 tests pass.**

Updated a tenth time, the same day, and then again: milestone 11 is built
(the branch `m11`, nine slices of it). The plan of the session before was
"everything the engine promised and has not built", and this is what of it
is in the tree now:

- **the third layer type** (§7.3): a painted layer is a picture standing in
  the world whose every pixel says what it is — the colour, the way it
  faces, how deep it is, which material it is, how much of it glows and how
  much of the light reaches it. The maps are a texture set, the set is made
  by `gf_assetc derive-maps` from a height map or by the Blender exporter,
  and the sandbox shows one: a wall of rock with moss at its foot. The
  baked shadow of the picture is in the lighting now.
- **the id of an asset is the id of its path** (§11.1): the same file has
  the same id in two runs, in the pack and on every machine, and a data
  file names its asset by the path or by the id. The slice's scene names
  its tileset and its sheets by path, and the name-patching that was in the
  game is gone.
- **the project file** (§13.10) and `gf_cli new`: a project is a manifest
  and a scaffold, and the editor reads it, writes it and builds it.
- **the editor's stage E4 is done**: the project panel (with the build and
  the package), the assets browser (with the import of a dropped file), and
  the prefab panel (place a prefab, write the selection as one).
- **rebinding** (§12.1): the next key or button of the player becomes the
  binding of an action, and is written to the file of the user.

**What is not in it: §8.5, the procedural scene materials** — the hook a
plugin registers an animated material with. The design is written where the
status says so; it is the one slice of the plan that did not land, and it
is the first thing of M12.

**681 tests pass.**

Updated 2026-12-16, at the start of milestone 13 (the branch `m13-meshes`):
ADR 0009 is accepted, the fisch plan is revised against the post-M11 tree,
and the first engine slices of it are in.

- **M13a** — `docs/adr/0009-fixed-angle-meshes.md`: fixed-angle orthographic
  meshes are allowed, with no free camera and no skeletal animation.
  `docs/architecture.md` §1.3 (the non-goal), §7 (meshes as a fourth source
  type, and the rotation-like pitch preset `k_depth = sin p`, `k_height =
  cos p`, `depth_a = cos p`, `depth_b = −sin p`), §8 (the pipeline lines and
  the `water.visibility` target), the decision log D7 and the §17 status are
  updated. `docs/new-plan.md` carries the revisions: six G-buffer targets,
  the M11 facts, the M13 numbering, the yaw-0 preset numbers, the
  `Rg8Unorm` visibility + glint target, and the answers to its four open
  questions.
- **M13c** — `gf_render::mesh`: `MeshFile` (versioned RON,
  `docs/formats/mesh.md`), `MeshAsset`, `MeshLoader`, `validate` and the
  placeholder cube. Positions are in world units; a mesh that does not
  validate logs one warning and draws the cube.
- **M13d** — `gf_world`: `Mesh25`, `Orientation25` (sub-degree fixed point)
  and `PreviousOrientation`, recorded with the transforms at the boundary of
  the tick. `gf_render::extract`: `ExtractedMesh` and
  `RenderWorld::meshes`, in the order of the identities, with the
  orientation interpolated between the ticks the way the place is.

**699 tests pass.**

Updated the same day: **M13e, the mesh pass**, and the models are drawn.

- **The pitch of the plan is preset data, and it is in.** `Projection25::
  arpg_pitch` builds the rotation of ADR 0009 D2 — `k_depth = sin p`,
  `k_height = cos p`, `depth_a = cos p`, `depth_b = −sin p`, a determinant
  of −1 — and `pitch_52()` is the pitch of the fisch plan. A step forward
  and a step up are the same length on the screen at every angle, which is
  what makes the sort key the true view depth, and the tests pin it.
- **The scene format is v3.** An entity carries a `mesh`, an `orientation`
  and a `water_body` now, and the v2→v3 migration moves the version and
  keeps the data the way v1→v2 did. The body of water is the *data* of the
  water pass of M13f — the level, the region and the tile material that
  marks the water — landed here so that the scene format has one bump in
  M13, as the plan promises. `docs/formats/scene.md` is rewritten for v3
  (it said v1 and did not know the painted layer).
- **The meshes share two buffers.** `gf_render::mesh::Meshes` is the store
  a game fills; `MeshBuffers` is one vertex buffer and one index buffer for
  all of them, and a range a mesh. The indices of a mesh are its own, from
  zero: the corners of a mesh are moved by the place of the mesh in the
  shared buffer, so a draw names no base corner. The range carries the
  half-length of the body, which is the envelope of the wiggle.
- **The depth the models sort by.** The G-buffer's depth is a colour target
  and nothing tested against it: the painter's order ruled. A model cannot
  be painter-sorted — it is three-dimensional and its depth varies across
  it — so a `Depth32Float` attachment is **seeded** from the G-buffer's
  depth, and the models test against it. The seed is a pass of its own
  because it reads the depth while the mesh pass writes it. The one number
  the sort depends on is the far plane, and it is one uniform that both
  passes read.
- **A pixel that nothing drew is the far end.** The depth of a pixel that
  nothing drew is zero, which is the camera plane and the same value as a
  surface standing exactly at the camera. The alpha of the albedo is what
  tells them apart — a surface writes one, nothing writes zero — and the
  seed sends a pixel that nothing drew to the far end, so what is drawn in
  front of it wins. A depth that is negative (a surface above the camera at
  the camera's own ground line, which the oblique projection shows) is
  nearer than everything and clamps to the near end on both sides.
- **The models load the six targets and never clear them.** A clear would
  wipe the baked shadow of the painted layers and the sky of the picture;
  what the scene pass wrote is the world, and a model draws over the part
  of it it covers. The shadow of a model is one: it says nothing about its
  own shadow (ADR 0009, none for F1 to F6).
- **The wiggle is a wave along the body.** The body runs along the local x,
  the head at +x, and the wave travels from the head to the tail with an
  amplitude that grows toward the tail — the way the mockup poses its fish.
  A rigid model has a wiggle of zero.
- **A frame of no models runs neither pass.** The seed is a fullscreen draw
  and there is nothing for it to sort, so the common case — the slice, the
  sandbox, any scene without models — pays nothing.

Tests: the layouts of the frame uniform and the instance pinned (the way
the layer uniforms are), the far plane, the migration and the round trip of
a scene with a model and a body of water, and on a device a model **in
front of** and **behind** a painted layer and a raised tile sorts by the
depth the world itself wrote there. The two shaders validate with naga in
a test that needs no GPU. `gf_editor` captures the three new components
with the rest.

The slice's close-out fixed a test of its own that was **flaky**: it put two
meshes in the store under identities that are random, and then assumed the
mesh of the smaller identity was the one with three corners, which is a coin
flip and failed about two runs in three. The layout of the shared buffers is
now `build_layout` (`MeshLayout`), a pure function of the store that
`MeshBuffers::new` uploads, and the test asserts what its name says: the
ranges are one after the other, and the indices of a mesh land on its own
corners in the shared buffers.

**732 tests pass.**

Updated the next day: **F1, the fisch scaffold**, and the game has a place
to stand.

- **`games/fisch`** sits beside `games/vertical_slice`, the same shape: a
  plugin, a simulation, screens, `project.ron` and `assets/`. It is the
  first crate of the L6 game layer that is not a demo, and `gf_cli layers`
  now counts 23 members and 212 edges.
- **The scale convention is settled, and it is the mockup's.** The mockup
  rasterises at 3x6 a cell with `ppu: 50`; the engine's cell is 6x12, exactly
  twice, so `fisch_projection()` is `Projection25::pitch_52()` with
  `pixels_per_unit = 100`. A fish two and a half units long is then about
  forty-one columns wide, the way the mockup shows it, and the art rule of
  the plan — a model at least six cell rows tall — is a model of about
  1.17 units of height, which is what the fish of F3 is built to.
- **The pond biome is data.** `scenes/pond.scene.ron` is a v3 scene: a
  dock of wood tiles, a pond of water tiles, banks, a dawn light, a dock
  lantern, the fisher as a placeholder sprite, and a `water_body` whose
  region is marked by the water tile material. The pond's glyph materials
  are the plan's pond ramp (` .:-~=+oO0@`) for the water, with the bank, the
  wood and the stone beside it.
- **The modes exist and the transitions between them are deterministic.**
  `FischMode` is the plan's nine screens; F1 wires the title, the dock, the
  pause and the stubs that F2 and F4 fill, and the ten-thousand-tick
  determinism test of the simulation is in.
- The screens pass `check_ui_readability` in both themes, and
  `gf_assetc validate games/fisch` is in the CI assets job.

Tests: the project and every asset through the full registry, the camera
preset and the scale arithmetic, the readability of every screen, and on a
device the pond drawn through `WorldPipeline` — a frame with the fisher and
a frame without it are different pictures, which is what says the fisher
stands on the dock.

**745 tests pass.**

Updated the next day: **M13f1, the water pass**, and the pond has water.

- **The water is a post pass, and the region is a mask.** `WaterBody` was
  already in the scene format; now the extract carries it
  (`ExtractedWaterBody`, `RenderWorld::water`), and the **mask** is what
  the pass samples: `build_scene` walks the tiles of the layer the body
  sits on and marks the ones whose tileset material is the one the body
  names (`tile_material`), one texel a tile, uploaded as an `R8Unorm`
  texture and re-uploaded only when it changed. The mask is on the ground,
  not on the screen, which is what lets a fish over the lake be underwater
  without being the lake — and because it is resolved from the tiles every
  frame, painting the lake in the editor moves the water.
- **The pass** (`gf_render::water`, `water.wgsl`): after the lighting, it
  unprojects every pixel from the G-buffer's depth (the inverse of
  `lighting.wgsl`), and a pixel is underwater when the place of the surface
  it shows is inside the mask and below the level. The ray runs along
  `(k_height, −k_depth)`, so the path is the drop over the depth part of
  that direction; the colour is absorbed toward the water's own by
  `1 − e^(−kA·path)` times a per-material exemption (the fish, 45 %), and
  the visibility `e^(−kV·path)` goes to the **`water.visibility`** target
  (`Rg8Unorm`, cleared to full where there is no water) for the glyphize
  of M13g. The CPU side of both formulas (`water_path`, `water_terms`) is
  public and unit-tested, and a device test holds the shader to it.
- **The look is a file.** `gf_world::settings::WaterSettings`
  (`*.water.ron`), a resource of the world the way the graphics settings
  are: the mockup's water keys, with a default that is the pond. The pond
  scene's water body is now `level: 128` — half a unit above the bed —
  which is what gives the lake its depth; the bank stays at the level.
- Two things the tests caught, both worth writing down. The mask is
  sampled at the **place of the surface**, not at the ray's crossing of
  the water surface: the mockup tests the crossing point, which is the
  same thing over a lake of many units and is not over a lake of one-unit
  tiles (a half-tile band at the far shore went unshaded). And the camera
  of the uniform was in **sub-units** rather than units, which moved every
  pixel of the pond a whole tile to the right and shaded nothing; the
  device test could not see it because its camera stands at the origin,
  so the uniform test now pins the camera and its height.

Tests: the mask and its grid, the extract, the uniform layout, the two
CPU formulas, the shader's validation and its agreement with the CPU, and
on a device the visibility and the absorption of a pixel over the water
against the formula, the raised tile above the surface left untouched, and
the pond with and without its body of water a different picture (over five
thousand pixels of the lake). **775 tests pass.**

Updated the next day: **M13f2a, the biome light**, and a scene has a sun.

- **The key light is a direction, and it is the orientation of its entity.**
  `LightKind::Directional` is the third kind beside the ambient and the
  point light; it has no place and no falloff, and its direction is the
  `Orientation25` of the entity that carries it — the yaw is the azimuth
  from straight ahead, the pitch is how high the sun stands. The
  trigonometry is `gf_core::dmath`, so the direction is the same on every
  machine, and the tests pin it: the mockup's pond sun (`L: [-0.62, -0.28,
  0.55]`) is an azimuth of −115° and an elevation of 39°. A scene with more
  than one key light uses the first of the order of the identities and says
  so once, the way the water pass leaves out a second body of water.
- **The ambient is two-tone.** `Light25` has a `ground_colour`, and the
  lighting pass mixes the sky's and the ground's light by how much of the
  surface faces up (`n.z·0.5 + 0.5`), the mix of the mockup. A light that
  says no ground colour is flat, which is what a scene of version 3 does:
  `None` keeps the older scenes looking exactly as they did.
- **The scene format is v4.** The migration chain gained a v3→v4 step, the
  textual one the other steps are; a light with no transform is now at the
  origin, so a sun can be authored without a place, and the editor's
  hierarchy and inspector know the new kind and the new colour.
- **The pond says its dawn.** `pond.scene.ron` is v4: the `dawn_light` is
  the mockup's key (`#ffd9a0`, intensity 255, the orientation of the sun),
  and the ambient carries the mockup's ground (`#3c3a38`) beside the colour
  the pond was tuned with.

Tests: the direction of an orientation (straight ahead, to the right,
overhead, and the mockup's dawn sun), the ground colour and the flat
fallback of `gpu_lights`, the first key light of the order, the uniform
layout and its offsets, the CPU mirror of the two-tone ambient and the key
light, the v3→v4 migration and the round trip of a scene with a sun, the
extract of a key light, the reflection of the new field, and on a device the
lit pixel held to the CPU **with a key light overhead and a two-tone
ambient**. **790 tests pass.**

## 1. Where the repository stands

Repository: `github.com/iutinx/glyphforge` (renamed from `gylphforge`; the
local folder was moved to `~/Documents/40Projects/glyphforge` and the remote
URL updated).

Toolchain: Rust **1.100.1**, pinned in `rust-toolchain.toml` (ADR 0001),
edition 2024, rust-version 1.100. Install with rustup; the pinned toolchain
installs itself.

### Branches

| Branch | Commits | Contents |
|---|---|---|
| `main` | `65f9037` (merged M0–M9 PR chain, PRs #7–#14) | Default branch. Contains all of M0–M9; CI green on macOS, Ubuntu and Windows. |
| `m4-glyphize` | M4a–M4i (done) | `gf_cellgrid`: `GlyphMaterialFile`/`Asset`/`Loader`/`resolve` (ADR 0004), `GlyphSetFile`/`Loader`, `reference_glyphize`; `gf_render`: `MaterialRegistry`/`Table`, `GlyphizePass` (Modes A/B/C, edge overlay, colour rules, emissive target, temporal ping-pong), `PresentPass::create_external_layer`; `gf_gpu`: `#include` preprocessor; `sandbox`: live glyphized world + 7 `.glyphmat.ron` materials; ADR 0005. **518 tests passing.** |
| `m5-effects` | S6 + M5a–M5h (done) | Spike S6 10k-tick determinism test (`gf_testing`); `RenderRng` (`gf_core`); `GraphicsSettings` + `vsync` (`gf_world`); `RenderPhase`/`PassSchedule`, `CellFxPass`, `WorldColorTarget` + `GlowPass`, `FreeGlyphPass` + `ParticleSystem`, `ScreenShake` + `PostFinalPass` (CRT/vignette/fog) (`gf_render`); `PaletteFile` + `GlyphMaterialFile` v1→v2 shimmer (`gf_cellgrid`); `sandbox` live M5 pipeline & hotkeys. **539 tests passing.** |
| `m6-ui` | `e869d9b` (S4 + M6a–M6i, done) | Spike S4 + ADR 0006 (`gf_ui::layout`); `GamepadButton`/`GamepadAxis` (`gf_platform`); `ActiveDevice` + `PromptTable` (`gf_input`); `gf_ui` (text shaping/wrapping/wide-chars, `StringTable`, `UiCanvas` + `PROTECTED`, `ThemeLoader` + `neon`/`high_contrast`, integer cell flexbox, all v1 widgets, spatial `FocusGraph`, `UiAnimState` + `reduce_motion`, WCAG contrast checker); `gf_app::UiPlugin`; `sandbox` Battle Menu + Dialog demo (`u`/`h`). **559 tests passing.** |
| `m13-meshes` | M13a, M13c, M13d, M13e, M13f1, M13f2a (**in progress**) | The **meshes** (ADR 0009): the pitch-52 projection preset, the scene format v3, `gf_render::mesh` (`MeshFile`, `MeshAsset`, `MeshLoader`, the placeholder cube, `Meshes`, `MeshBuffers` — one vertex buffer and one index buffer for all the meshes), the **depth seed** (the G-buffer's `R32Float` depth remapped into a `Depth32Float` attachment) and the **mesh pass** (the six targets loaded and never cleared, the depth tested, the vertex wiggle); the **water pass** (`WaterBody` extracted, the region as a tile-material mask, the absorption and the `Rg8Unorm` visibility target, `WaterSettings`), and the **biome light** (`LightKind::Directional`, the two-tone ambient, the scene format v4). **790 tests passing.** |
| `m11` | M11.0–M11.10 (done) | The content model and the last editor stage: the project file and `gf_cli new`, the painted layers (the third layer type), the art pipeline of them (`gf_assetc derive-maps`, the Blender exporter), the baked shadows, the assets browser, the prefab editing, the rebinding, and the asset identity as the id of the path. **681 tests passing.** |
| `m9-authoring` | M9a–M9d (done) | Editor Stage E3 + Play-in-Editor: `CreateEntityCmd`/`DeleteEntityCmd`/`MoveEntityCmd`/`PaintTilesCmd`, `HierarchyPanel` lifecycle toolbar, `File -> Save Scene`, `SceneViewportPanel` picking/2.5D move gizmo/`TileBrush`/`TileEraser`/`PlaceLight`, `WorldSnapshot` PIE Play/Pause/Step/Stop, and `ReplayPanel` scrubber. |
| `m8-vertical-slice` | M8.0–M8.5 (done) | Pre-M8 (`gilrs`, `gf_assetc`, `GFARCH01` `.gfpack`, `SceneFile`/`PrefabFile`, `GFSAVE01` `postcard` snapshots, `gf_audio` `kira` + WAV synth, `gf_cli package` / Spike S7); `Name` component; `AssetServer::from_bundle_or_dirs`; reusable `gf_render::WorldPipeline`; `games/vertical_slice` (*Ruins Outpost* 2.5D scene, `VerticalSlicePlugin`, `VerticalSliceEditorHost`, and standalone bundle/replay/app acceptance tests). |
| `m7-editor` | S5 + M7a–M7i (done) | Spike S5 + ADR 0007 (`egui 0.38` + `egui-winit` + `egui_dock` with in-tree `EguiWgpuRenderer`, `("sandbox", "gf_editor")` exception); ADR 0008 `gf_reflect` + `TypeRegistry` (`gf_world::reflect`); `LogBuffer` (`gf_core`) + `CommandStack` & `ConsoleRegistry` (`gf_editor`); `EditorApp` + 8 dockable panels (Scene Viewport, Hierarchy, Inspector, Tuner, Glyph Picker, Material Editor, Cell Inspector + `inspect_cell` oracle, Readability, Console, Profiler); `gf_editor_app --headless-smoke` & `sandbox --features editor`. **573 tests passing.** |
| `m0-workspace-skeleton` | `3f9c4c2`, `6b3daf4` | Historical base branch (renamed to `main` on GitHub). |
| `m0-gf-core` | `0d658ec`, `854cd93` (serde off the yanked 1.0.229; merged forward through m1, m2, m3) | `gf_core`: ids, time, errors, logging, `dmath`, `random` |
| `m1-platform` | `71e22a9` (platform), `904bfbd` (GPU context), `b416652` (GPU surface), `f50f39a` (shaders and timing), `2e43cf9` (cell grid), `d6202bf` (fonts and baker), `abfca8e`…`abe7ec9` (the renderer), `b0342cd`…`2936202` (the close-out), `a02be09` (the cells of a layer), `16db606` (the spikes) | `gf_platform`: window, event loop, traits; `gf_gpu`: context, surface lifecycle, shaders, pipeline cache, frame timing, headless smoke test; `gf_cellgrid`: the cell grid and the CPU rasteriser; `gf_fontbake`: the fonts and the atlases. The sandbox opens a real window, presents frames through it, and draws a picture with the baked glyphs |
| `m2-app-sim` | fourteen commits: `7f1c732` (the asset layer), `2073a6f` (the atlas through it), `457ad5f` (the docs), `0cb97e9` (the clock, the input, the schedule), `cce8983` (the hash and the replay), `01581c3` (the docs), `243038d` (the fixed-point numbers), `5f6a10e` (the identities), `f4dcf4e` (the ECS facade and the components), `84302ab` (the camera), `61021ce` (the docs), `ae64ee6` (the actions, the bindings, the contexts), `5dd720a` (the mapper), `c8436b8` (the docs) — plus `84896af` (the app), `6766ab2` (the hash of the world), `bb00016` (the harness and the first replay), `907f372` (the colours of the picture) and the docs — plus the close-out: `5a87816` (the test of the timestamps), `0b95eef` (the data of a file read from its bytes), `8b7fb2c` (the SimDriver stage and the errors of a stage), `5190e09` (the sandbox as a plugin) and the docs | `gf_assets`: the asset server, the handles, the loader registry, the versioned file reader with its migration chain, and the watcher of the files. The atlas of the cell grid is loaded through it now, and the sandbox watches its own atlas and its own colours. `gf_sim`: the clock, the input of a tick, the schedule, the hash of the state, the replay and the allocator of the identities. `gf_world`: the ECS behind the engine's own paths, the components, the camera and the hash of the world. `gf_input`: the actions, the bindings, the contexts and the mapper. `gf_app`: the app, the plugins, the stages of the frame and the headless runner. `gf_testing`: the headless harness, the golden helpers and the first replay. The sandbox is a plugin of the app now, and the bindings of it are a file. **Milestone 2, done.** |
| `m3-scene` | `fb2f13f` (the projection, and the record of the tick before), `be33c45` (the extract, and the record at the boundary of the tick), `c9d3213` (the G-buffer, and the scene pass that draws it), `23e3068` (the sandbox as a scene, and the key of the view), `a93313d` (the light as a transform), `1eb0a33` (the inverse of the projection), `b4b7b3d` (the lighting pass, and the lit view), `58c407a` (the lamp that walks), `f66fb6a` (the sprite sheet), `4965ecd` (the sprites among the tiles), `724f5a6` (the wanderer) | `gf_world`: `Projection25` with the four presets of the document, `PreviousTransform`, which the app records at the boundary of every tick, and the **inverse** of the projection — the depth and the place of a pixel together say where in the world it is. `gf_render`: the extract (the camera, the layers, the sprites far-ones-first, the lights, interpolated between the ticks); the **G-buffer** (albedo, normal, depth as a colour attachment, material, each with its own clear); the **scene pass** (a tile is a parallelogram of forty-four bytes and a sprite of sixty-eight, far ones first, all four targets in one pass); the **tileset**; the **debug view**; the **lighting pass** — one fullscreen draw over the albedo, the normal and the depth, into the `lit` target in `Rgba16Float`, with the ambient light and the point lights of a bounded list; and the **sprite sheet** — a versioned RON and a PNG, whose sheets share one 2D array texture. The sandbox: the demo scene, the extract stage running, the key of the view (six things: the cells, the four targets, the lit world), the lamp that walks the map, and the wanderer, a sprite of two frames. **Milestone 3, five of its slices.** |
| `spike-s1` | `dbacb48`…`b059a63` (nineteen commits) | The throwaway code of the four spikes: a 2.5D scene, a deferred shade pass, the glyphize with its three modes, a live window, the measure of the shimmer, the measure of the performance, and the check of the readability of the UI. **The code is deleted** (the last commit); the branch is never merged. Its result is the four ADRs — `spike-s1.md`, `spike-s2.md`, `spike-s3.md` and `spike-s8.md` — which are on `m1-platform` |

The stack is linear: `m0-workspace-skeleton` → `m0-gf-core` → `m1-platform` →
`m2-app-sim`.
The spike branch hangs off `m1-platform` and is never merged: what survives it
is the two ADRs and their pictures, which were carried over by hand.

### The GPU context, surface and pipeline slices

- `crates/gf_gpu/` — `config.rs` (`GpuBackend`, `GpuConfig`), `context.rs`
  (`GpuContext`), `surface.rs` (`GpuSurface`, `PresentPolicy`,
  `AcquireOutcome`, `SkipReason`), `shader.rs` (`ShaderLibrary`,
  `ShaderCaps`, `ValidatedShader`, `ShaderError`), `cache.rs`
  (`PipelineCache`, `Inputs`, `BuildFailure`), `timing.rs` (`FrameTimer`),
  `error.rs` (`GpuError`), `device_tests.rs` (the tests that need a real
  GPU). Passes fmt, clippy `-D warnings` and its own thirty-one tests.
- `.github/workflows/ci.yml` — the Linux test job installs
  `mesa-vulkan-drivers libvulkan1 vulkan-tools` so the GPU smoke test has a
  software Vulkan driver to talk to.
- Dependency versions now all live in `[workspace.dependencies]`, and `wgpu`
  is configured there with default features off. The build confirms it: no
  `wasm-bindgen`, `web-sys` or `js-sys` appears anywhere in `gf_gpu`'s tree.
- `gf_platform` gained `--minimise-after` and `--restore-after`, so the
  minimise and restore paths can be checked from the command line instead of
  by hand.

### The asset layer (milestone 2, first slice)

- `crates/gf_assets/` — `server.rs` (`AssetServer`, `AssetEvent`, `Assets`),
  `handle.rs` (`Handle`, `WeakHandle`), `loader.rs` (`AssetLoader`,
  `FileSource`, `LoaderRegistry`), `version.rs` (`Versioned`, `Migration`,
  `read_versioned`), `watcher.rs` (`Watcher`), `error.rs` (`AssetError`).
  Layer L1: it depends on `gf_core` and nothing else.
- The **atlas is an asset of the cell grid** now: `gf_cellgrid::atlas` has
  `AtlasAsset` (the description, the coverage and the descriptors) and
  `AtlasLoader`. The renderer keeps only the GPU upload, and no longer
  reads files — `gf_render` has no `png` and no `ron` any more.
- The **sandbox watches its atlas** and loads it again when the bake of it
  changes, which is the hot reload of the milestone.

### Verification that passes right now

```sh
cargo fmt --all --check                                # clean
cargo clippy --workspace --all-targets --all-features -- -D warnings  # clean
cargo test --workspace                                 # 623 tests
cargo run -p gf_cli -- layers                          # "layer rules: ok (22 members, 191 edges)"
cargo deny check                                       # all four checks ok
```

## 2. CI (retired 2026-12-15)

The branch stack was merged through PRs #7–#14, and the CI jobs — fmt +
clippy, cargo-deny, layer rules, the three-OS test matrix, asset validation
for both games and the release packaging job — have run and passed. The
blocker this section once described is gone; the section is kept as the
record of how it was unblocked. Windows behaviour is still best verified on
a real machine now and then; the checklist for that lives in the M10c slice
of `docs/next-steps.md`.

## 3. What each piece proves

- **`gf_cli layers`** — the layer table of architecture.md §4.3 enforced
  mechanically, not by discipline. The `deliberate_violation` test builds a
  throwaway workspace on disk with a same-layer dependency and proves the
  checker rejects it.
- **`gf_core::random`** — the RNG golden vectors were generated from the
  *reference C implementations* (prng.di.unimi.it splitmix64.c and
  xoshiro256starstar.c), not from our own code, so they are a real
  cross-platform anchor. This caught a transcription typo of 30 in a
  constant.
- **`gf_core::dmath`** — `libm` bit patterns are pinned, so a `libm` upgrade
  or a platform divergence fails loudly.
- **`gf_gpu`** — creates a real device with no surface (Metal on this Mac)
  and submits a command buffer.
- **`gf_platform`** — the sandbox opens a real window: a 640×480 *logical*
  window reported as 1280×960 *physical* at scale factor 2.0, with resize,
  DPI, focus and minimise events logged, exiting 0.
- **`gf_gpu::surface`** — the window's swap chain, end to end: created from
  the platform's handle, configured as `Bgra8UnormSrgb` with vsync, resized
  with the window, skipped entirely while the window is minimised, and
  reconfigured when it comes back. The sandbox presents 60 frames a second
  through it, stops drawing when the window is minimised, and starts again
  when it is restored (`--minimise-after`, `--restore-after`).
- **`gf_gpu::shader`** — a WGSL source is parsed and validated by `naga`
  before the GPU sees it, so a mistake is a message with a line and a column.
  The library keeps the last working version: a shader that stops validating
  is reported and the one that worked before stays in place.
- **`gf_gpu::cache`** — pipelines are kept per slot and rebuilt when their
  inputs change. A rebuild that fails leaves the previous pipeline in use, and
  the same bad inputs are not retried every frame.
- **`gf_gpu::timing`** — GPU timestamp queries where the adapter has them,
  the CPU clock where it does not. The measurements are one frame late, so a
  frame never waits for the GPU to be measured.
- **`gf_cellgrid`** — the cell grid: a cell is sixteen bytes, the layout is
  written down once and the WGSL mirror is generated from it, and the
  colours are packed sRGB with red in the low byte. The buffer is bounds
  safe, the rasteriser draws it to pixels in linear light, and the text
  snapshot writes it out as characters.
- **`gf_render`** — the present pass: one fullscreen draw that works out
  the cell from the pixel, reads the cell from the storage buffer and
  samples the coverage of the glyph from the atlas. The CPU rasteriser
  and the GPU draw the same picture, and the test that compares them is
  what pins the colour: the cells hold sRGB, the blending is in linear
  light, and the shader decodes the colours before it mixes them.
- **The world can be bigger than the window.** The world is the whole
  buffer of cells and the window shows the top left corner of it, so a
  world of sixty-five thousand cells is held and uploaded while the
  screen shows the part of it that fits. The device test draws such a
  world into a window that is narrower than the world and compares every
  pixel with the CPU rasteriser: the rows of the cells are the width of
  the world and not the width of the window.
- **`gf_fontbake`** — the fonts and the baker. Iosevka Term and Unifont
  are bundled, and the baker draws them into coverage atlases of four
  cell sizes and two weights, writes the glyph tables beside them, and
  writes the shape features of every glyph as the plain bytes the GPU
  uploads. The bake is deterministic, and the goldens in the baker hold
  it to that.
- **The sandbox draws a real picture.** The baked atlas is loaded, the
  demo picture is drawn with it through the CPU rasteriser, and the
  result is a PNG that reads as text:

  ```text
  ╔══════════════════════════════════════╗
  ║ Glyphforge cell grid                 ║
  ║ 16 bytes per cell, one glyph         ║
  ║ Iosevka Term, with Unifont behind it ║
  ║ ▀▄█▓▒░ ⠿⠟                            ║
  ╚══════════════════════════════════════╝
  ```

  `cargo run -p sandbox -- --png out.png` writes it as an image.

Nothing reaches the screen yet: the window still shows a cleared colour,
because no pass draws the cells. That is M1.5.

## 4. The acceptance of milestone 2, and what it says

The acceptance of milestone 2 (docs/architecture.md 17): "replay produces
identical hashes on all three OSes; edit a RON file and see it reload
live".

| The acceptance | What was measured | Where |
|---|---|---|
| a replay produces identical hashes | The replay of `crates/gf_testing/tests/data/slice_basic.replay` is played twice, and the two runs are the same; the run is also the one the replay says, hash for hash. **On one machine.** The three operating systems are not verified — CI has never run (section 2) | the tests of `gf_testing` |
| a RON file reloads while the game runs | The colours of the demo picture are a hand-written RON file. The sandbox loads it through the asset layer, watches it, and loads it again when it changes: the picture changes while the sandbox runs | `cargo run -p sandbox`, with the file edited while it runs |

The rest of the milestone is in the tree: the asset layer with its
watcher, the clock and the input of a tick, the schedule, the hash of
the state, the replay, the ECS facade and the components, the camera,
the actions and the bindings, the app and its plugins, the headless
runner, and the first replay.

### What is not done of milestone 2

- **The gamepad half of the input layer.** `gf_platform` does not poll a
  stick yet, so the bindings file has no gamepad bindings and the raw
  events of a stick are not here.
- **The scene, the prefabs and the projection** are in milestone 3, with
  the scene pass.

Everything else of the milestone is done: the sandbox runs through the
app now (the last thing that ran its own loop), in slices — the events
of the assets are read at `FrameStage::First`, the picture is built at
`PreRender`, the GPU side is made at `Render` when the window first has
a handle, and the frame is presented and measured at `Present`. The
bindings of the sandbox are a file (`games/sandbox/assets/bindings.ron`),
watched like the colours are, and the picture carries the tick of the
simulation and the actions the player holds.

## 4. Remaining Milestone 1

| Slice | Crate | Contents | Dependency direction |
|---|---|---|---|
| M1.2a | `gf_gpu` | context, adapter selection and logging, headless context, CI smoke test | **done** |
| M1.2b | `gf_gpu` | surface lifecycle: create, configure, resize, zero-size skip, `Lost`/`Outdated` recovery | **done** |
| M1.2c | `gf_gpu` | shader library with `naga` validation (fail-soft: keep the previous pipeline), pipeline cache, timestamp queries with CPU fallback | **done** |
| M1.3 | `gf_cellgrid` | `Cell`, `GpuCell` (16 bytes, `repr(C)`, bytemuck), `CellBuffer`, `CellLayerDesc`, glyph set/ramp types, atlas types, text snapshots, the layout test with WGSL parity from one source, CPU rasteriser to RGBA | **done** (L2 → `gf_core`) |
| M1.4 | `gf_fontbake` | the fonts, the baker, the R8 atlases, the glyph tables and the glyph descriptors per cell size and weight; the sandbox draws the demo with the baked atlas | **done** (tool, L6 → `gf_cellgrid`) |
| M1.5 | `gf_render` | cell buffer + atlas upload, one fullscreen draw (appendix B), layer uniforms, GPU timing HUD as cells | **done** (L4 → `gf_gpu`, `gf_cellgrid`) |
| M1.6 | CI + polish | resize/DPI checks, perf measurement, docs | **done** (the CI part is the author's, see section 2) |

M1 acceptance: 60 fps for 65k cells on an integrated GPU; runs on macOS and
Windows; the atlas renders box-drawing, blocks and Cyrillic correctly;
resize, minimise and DPI changes are handled.

Then: spikes **S1** (does the glyphize look reach reference quality?), **S8**
(camera movement vs glyph shimmer), **S2** (performance at 30k/65k/130k cells),
**S3** (UI readability over a busy world) — before M3/M4. Then M2 (app model,
sim, assets, input).

### The acceptance of milestone 1, and what it says

Measured on the machine of the author: an Apple M4, Metal, macOS. Every
number below is macOS only — see section 2.

| The acceptance | What was measured | Where |
|---|---|---|
| 60 fps for 65k cells on an integrated GPU | The window presents a world of **65,536 cells** at 60 fps with vsync, and at **88 to 141 fps** without it (`--world 256x256 --no-vsync`). The whole world drawn at once, into a picture of 4.7 megapixels, takes **2.79 ms** on the GPU. The pass of the window takes **2.2 ms** (2560×1440) and **1.16 ms** after a resize to 800×600. | the sandbox, and the device tests of `gf_render` |
| runs on macOS and Windows | **macOS: yes.** Windows: **not verified** — CI has never run, and there is no Windows machine here. | section 2 |
| the atlas shows box-drawing, blocks and Cyrillic correctly | The demo picture of the window shows `╔═║╗`, `▀▄█▓▒░` and `⠿⠟`; the goldens of the baker hold the atlas to that, and they hold the Cyrillic as well — the exact coverage bytes of `Ж` are pinned by a golden, and the manifest test holds the Cyrillic block of the bake. | `cargo run -p sandbox`, the tests of `gf_fontbake` |
| resize is handled | The window is resized during the run (`--resize-after 1 --resize-to 800x600`): the layer is made again with a grid of 133 by 50 cells, and the picture written is 1600×1200 and is right. | the sandbox, with `--png-window` |
| minimise is handled | The window is minimised and restored during the run (`--minimise-after`, `--restore-after`); no frame is drawn while it is minimised. | the sandbox, the tests of `gf_gpu` |
| DPI changes are handled | The scale factor of the screen is followed: the cells are 6×12 logical pixels at 1× and 12×24 at 2×, and the atlas is read again when it changes. **A change of screen is still a manual check** — no flag can move a window to another display. | the tests of the sandbox, and by hand |

### Fonts (bundled and baked)

- **Iosevka Term 34.9.2** — primary, SIL OFL 1.1. The *Term* family: its
  glyphs are half an em wide, so a cell of six pixels holds a glyph of six
  pixels. The unhinted package is the one bundled, because the baker
  draws the outlines itself and never uses the hints of the font.
- **GNU Unifont 18.0.02** — fallback, dual-licensed SIL OFL 1.1 and
  GPLv2+ with the font embedding exception. 18.x ships **OTF**, not TTF.
- Both are in `assets/fonts/`, unmodified, with `LICENSES.md` (version,
  licence, source, SHA-256) and the licence texts beside them.
- The Iosevka release has **no single-file assets**: the smallest package
  is `PkgTTF-Unhinted-IosevkaTerm-34.9.2.zip` at 123 MB (the TTC packages
  are 144 MB, the hinted ones 178 MB). The zip is fetched once, its hash
  checked against the one Iosevka publishes, and only the two faces are
  kept — 17 MB in the repository.
- Baked: 6×12, 12×24, 10×20 and 20×40, regular and bold — eight atlases
  of 592 glyphs, plus the glyph tables and the descriptors. The bake is
  deterministic, and `--check` says so when the files on disk are not
  what the baker would write.
- Only one character came from the fallback font: U+2800, the blank
  braille pattern. Iosevka has everything else the manifest asks for.

## 5. API facts verified in this session (do not rediscover them)

These cost the most time to establish. All verified against the pinned
versions' sources.

### winit 0.30.13

- `EventLoop::run` is **deprecated**; use `EventLoop::run_app(&mut app)` with
  a `winit::application::ApplicationHandler` impl. The trait in 0.30.13
  returns `()`, not `Result`: `resumed(&mut self, &ActiveEventLoop)`,
  `window_event(&mut self, &ActiveEventLoop, WindowId, WindowEvent)`,
  `about_to_wait(&mut self, &ActiveEventLoop)`.
- `EventLoop::create_window` is deprecated; use `ActiveEventLoop::create_window`.
- `WindowEvent::Focused(bool)` carries focus loss as `false`; there is no
  `Unfocused` variant. `WindowEvent::Occluded(bool)` means occluded.
- The press/release type is `winit::event::ElementState`, not `KeyState`.
- `winit::keyboard::Key<Str = SmolStr>` has variants
  `Named(NamedKey)`, `Character(Str)`, `Unidentified(NativeKey)`,
  `Dead(Option<char>)`.
- `MouseScrollDelta::PixelDelta(PhysicalPosition<f64>)` takes **one** field;
  `LineDelta(f32, f32)` takes two.
- `Fullscreen::Exclusive(VideoModeHandle)` and
  `Fullscreen::Borderless(Option<MonitorHandle>)`. Get a video mode from
  `monitor.video_modes()` (an iterator); `monitor.video_mode()` does not exist.
- `Window::is_minimized()` returns `Option<bool>`.
- `Window::request_inner_size(LogicalSize)` returns
  `Option<PhysicalSize<u32>>` — `None` when the request could not be
  made. It is the way a window is resized from the program.
- `Window` implements `rwh_06::HasWindowHandle` and `HasDisplayHandle`
  behind the default-on `rwh_06` feature.

### wgpu 31.0.1

- `Instance::new(InstanceDescriptor)` takes the descriptor **by value**, and
  `InstanceDescriptor` has **no `Default`**: all five fields must be given
  (`backends`, `flags`, `memory_budget_thresholds`, `backend_options`,
  `display`).
- `RequestAdapterOptions` has four fields: `power_preference`,
  `force_fallback_adapter`, `compatible_surface`, `apply_limit_buckets`.
  `compatible_surface` is only mandatory for WebGL, so headless contexts work.
- `Instance::request_adapter` and `Adapter::request_device` are async; use
  `pollster::block_on`. An adapter may only be used once for `request_device`.
- `Queue::submit([command_buffer])`; `CommandBuffer::submit` is gone.
- `SurfaceTarget::DisplayAndWindow(Box<dyn DisplayAndWindowHandle>)`, and
  `DisplayAndWindowHandle` is blanket-implemented for any type implementing
  `HasWindowHandle + HasDisplayHandle` — which is how `gf_platform`'s handle
  reaches `gf_gpu` without either crate depending on the other.
- `wgpu::naga` is re-exported, but `gf_gpu` depends on `naga` directly
  instead, so shader validation does not depend on that re-export.
- Used with **default features off** (`std`, `metal`, `dx12`, `vulkan`,
  `wgsl`, `naga-ir`): the defaults pull in webgpu and wasm-bindgen.

### wgpu 31, surfaces (established in the M1.2b slice)

These differ from older `wgpu` versions and cost the most time to establish.

- `Instance::create_surface<'window>(target: impl Into<SurfaceTarget<'window>>)`
  returns `Result<Surface<'window>, CreateSurfaceError>`. The surface
  **borrows** the window handle for `'window`; a handle that is owned (an
  `Arc` inside) gives a `'static` surface.
- The handle type must be `Send + Sync`: `wgpu`'s own `WindowHandle` trait
  requires `HasWindowHandle + WasmNotSendSync`, and on native
  `WasmNotSendSync` means `Send + Sync`. `winit`'s window qualifies because
  `objc2`'s `MainThreadBound<T>` is `Send + Sync` for any `T`.
- `Surface::configure(&device, &config)` returns `()` and **panics** if
  `config.width` or `config.height` is zero. A minimised window therefore
  must never be configured — check the size first (this is why
  `GpuSurface::resize` treats a zero size as "no drawable").
- `Surface::get_current_texture()` returns an **enum**, not a `Result`:
  `CurrentSurfaceTexture::{Success, Suboptimal, Timeout, Occluded, Outdated,
  Lost, Validation}`. `Success` and `Suboptimal` carry the texture; the rest
  do not.
- `present` lives on the **queue**, not on the texture:
  `Queue::present(surface_texture)`. A `SurfaceTexture` that is dropped
  without being presented is discarded by `wgpu`.
- `SurfaceConfiguration` is `wgt::SurfaceConfiguration<Vec<TextureFormat>>`
  with nine fields: `usage`, `format`, `color_space`, `width`, `height`,
  `present_mode`, `desired_maximum_frame_latency` (2 by default), `alpha_mode`
  and `view_formats`. `Surface::get_default_config(adapter, w, h)` returns a
  ready-made one, which is easier than listing the fields.
- `SurfaceCapabilities` has `formats`, `format_capabilities`, `present_modes`,
  `alpha_modes` and `usages`. `Fifo` is the only present mode every
  platform supports; `Mailbox` is Windows-only in practice.
- `SurfaceTexture` holds a public `texture: Texture` field; the view is made
  with `texture.create_view(&TextureViewDescriptor::default())`.
- `RenderPassDescriptor` has a `multiview_mask` field and
  `RenderPassColorAttachment` has `depth_slice`; both must be given.
- `wgpu::Color` components are `f64`.
- `wgpu` re-exports the handle crate as `wgpu::rwh`, but `gf_gpu` depends on
  `raw-window-handle` directly instead, so the traits it names are not at the
  mercy of a re-export.

### naga 31.0.1

- `naga::front::wgsl::parse_str(source) -> Result<Module, ParseError>`.
- `naga::valid::Validator::new(ValidationFlags::all(), capabilities)` and
  `validator.validate(&module)` — the validator is **not** `Copy`: it takes
  `&mut self`, so make a new one per validation.
- `validate` returns `Result<ModuleInfo, Box<WithSpan<ValidationError>>>`.
- Where the problem is: `ParseError::location(source) -> Option<SourceLocation>`
  and `WithSpan::location(source) -> Option<SourceLocation>`;
  `SourceLocation` has `line_number` (1-based), `line_position` (1-based
  column in bytes) and `offset`.
- The readable message: `ParseError::emit_to_string(source)` and
  `WithSpan::emit_to_string(source)` quote the source with a marker.
- `naga::valid::Capabilities` is **not** derived from anything `wgpu` exposes.
  `wgpu-naga-bridge::features_to_naga_capabilities(features, downlevel)`
  does it, and it is the same mapping the GPU library uses internally — the
  engine depends on the bridge rather than copying the mapping.

### wgpu 31, shaders

- `ShaderSource::Naga(Cow<'static, naga::Module>)` — the module is handed to
  the GPU by value, so it is cloned (the `naga-ir` feature exists for this).
  The module has to be the *same* `naga` crate as the one `wgpu` uses, or the
  types do not match.
- `Device::create_shader_module(ShaderModuleDescriptor { label, source })` —
  two fields only, and it returns the module, not a `Result`.
- **The GPU library validates the module again**, even when it is given as
  Naga IR (`create_validator(...).validate(&module)` in `wgpu-core`). The
  engine's own validation is for the *message* and for failing soft, not for
  saving work.

### wgpu 31, timestamps

- `Features::TIMESTAMP_QUERY` is enough for `RenderPassDescriptor::timestamp_writes`.
  The two extra features (`TIMESTAMP_QUERY_INSIDE_ENCODERS`,
  `TIMESTAMP_QUERY_INSIDE_PASSES`) are only for writing timestamps at
  arbitrary points, and the latter is **not available on Apple GPUs**.
- `QuerySetDescriptor { label, ty: QueryType::Timestamp, count }`; a part of
  a frame needs two slots (start and end).
- `RenderPassTimestampWrites { query_set, beginning_of_pass_write_index,
  end_of_pass_write_index }`.
- `encoder.resolve_query_set(&set, 0..count, &buffer, 0)` — the destination
  offset must be a multiple of `QUERY_RESOLVE_BUFFER_ALIGNMENT` (256), and the
  buffer needs the `QUERY_RESOLVE` usage.
- `queue.get_timestamp_period()` is the **nanoseconds per tick** (1.0 on Metal,
  1.0 on WebGPU).
- `buffer.map_async(MapMode::Read, 0..size, callback)` — three arguments, and
  the callback style; `get_mapped_range(0..size)` returns a `Result`.
- `device.poll(PollType::wait_indefinitely())` waits for the GPU;
  `PollType::Poll` does not block.
- **On Metal the timestamps of a pass are resolved by a *later* command
  buffer**, and the frame that is resolved is a few frames old. What
  the samples do and do not measure is in "wgpu 31, the timestamps on
  Metal, in full" below.
- What the samples do and do not measure, and why the measurement of a
  frame that is drawn into the swap chain is sometimes empty, is in
  "wgpu 31, the timestamps on Metal, in full" below. The note that a
  same-buffer resolve "gives zeros" was wrong: it was measured with a
  pass that had no draw commands.

### gf_cellgrid, the facts

- `bytemuck`'s `Pod` and `Zeroable` **derive macros** need the `derive`
  feature; without it the traits exist but cannot be derived.
- `glam`'s vector types need glam's `serde` feature before they can travel
  in an asset file.
- **The colour convention, settled:** the cells hold packed sRGB RGBA8 with
  **red in the low byte**, which is what the WGSL side unpacks
  (architecture.md appendix B). Blending happens in **linear light**
  (8.9), through the transfer functions in `gf_core::dmath`, so the goldens
  are the same on every platform.
- A consequence worth remembering: half coverage between black and white
  is **188**, not 128. The linear middle is brighter than the sRGB middle,
  which is the whole point of blending in linear light — and the reason a
  terminal, which blends in sRGB space, looks different.
- The cell layout is written down once, in `CELL_FIELDS`, and the WGSL
  mirror is generated from it. The shader source is composed from that
  text, so there is no second copy of the struct to drift.
- `std::mem::offset_of!` is the way to check the offsets of a `repr(C)`
  struct without unsafe.

### ab_glyph 0.2.32

- **`PxScale` does not mean what it looks like.** The horizontal scale is
  pixels per **em**, and the vertical scale is pixels per **height of the
  font** (the ascender plus the descender). Those are different numbers:
  Iosevka Term's height is 1250 units and its em is 1000, so
  `PxScale::from(12.0)` draws the glyphs **squashed to 80%**. The baker
  builds the scale itself, `PxScale { x: per_unit * units_per_em, y:
  per_unit * height }`, so the glyphs keep their shape.
- **`OutlinedGlyph::draw` draws the glyph in its own box.** The position
  of the glyph cancels out: the callback's `(0, 0)` is the top left of
  the *ink*, not of the cell. The box has to be placed in the cell by
  hand, using the bounds of the outline.
- **`Outline.bounds` is already turned the right way up**: `min.y` is the
  top of the ink (the font's `y_max`) and `max.y` is the bottom. The
  baseline of the font is at the height zero.
- `Font::outline(id)` gives the outline in font units, which is what the
  placement is worked out from. `Font::outline_glyph` gives the same
  outline, scaled and positioned.
- The first glyph of a font is the one for a character it does not have,
  so `font.glyph_id(ch) != GlyphId(0)` is how a character is asked for.

### wgpu 31, the shapes that are not obvious

- `PipelineLayoutDescriptor` has `bind_group_layouts: &[Option<&BindGroupLayout>]`
  (the layouts are options) and **`immediate_size`**, not
  `push_constant_ranges`: the push constants are called *immediate data*
  now.
- `TextureDescriptor` needs `texture_binding_view_dimension:
  Option<TextureViewDimension>` — a new field, and it is not optional in
  practice.
- `SamplerDescriptor.mipmap_filter` is a `MipmapFilterMode` of its own, not
  a `FilterMode`.
- **`TextureFormat` has no `Ord`**, so a cache key that holds a format has
  to hold its name.
- `RenderPassDescriptor.multiview_mask` and
  `RenderPipelineDescriptor.multiview_mask` are `Option<NonZeroU32>`.
- `PollType::wait_indefinitely()` waits for the GPU; `PollType::Poll` does
  not block — and on Metal the second one does **not** deliver the
  callbacks of a finished readback promptly, so the timestamps arrive
  late.

### wgpu 31, the timestamps on Metal, in full

This is the most expensive set of facts in the project, and they cost
three slices to get right. Everything here was measured on Metal.

- The samples of a pass live in a **counter sample buffer that belongs to
  the query set**. Every query set has one of its own, so a query set per
  frame in flight keeps the frames apart.
- The samples are written by the **GPU, when the pass has run**: the
  sample of the start is taken when the vertex stage starts, and the
  sample of the end when the fragment stage ends.
- **A resolve in the same command buffer as the pass races the fragment
  stage.** The resolve can read the samples before they are written, and
  the end of the pass then comes back as zero. The note that a
  same-buffer resolve "gives zeros" was measured with a pass that had no
  draw commands — and such a pass writes no samples at all. Both things
  are true, and they were confused.
- **A resolve in a later command buffer is right** — the pass has run by
  then, and the samples are there.
- **A window is three frames ahead.** The GPU is about three frames
  behind the application: the pass of a frame has not run yet when the
  frame is over. A resolve that reads a frame straight away therefore
  reads the samples of an *earlier* frame — and the reading is empty, or
  the time of another frame in it. What came back was the end of the
  pass *before* the start of it, three frames older.
- So the timer keeps a **ring of six frames in flight**, each with a
  query set and buffers of its own, and **each frame resolves the oldest
  frame of the ring**. Its pass has certainly run, so its samples are
  certainly there. The reading is a few frames old, which is what a
  profiler shows anyway.
- A reading that is not there yet is not shown as zero: the frame before
  it is shown instead.
- A readback that is still in flight when its frame comes round again is
  **cancelled** (`Buffer::unmap`), so the buffer is free and the frame
  is measured.
- The resolve is followed by a **compute shader** that normalises the
  samples, and it is that shader that reads the counter sample buffer.
- A pass with no draw commands writes no samples on Metal: the samples
  are taken at the vertex and fragment stage boundaries, and the stages
  do not run for an empty pass. A frame that only clears measures zero,
  which is correct but worth knowing.
- `Queue::present` commits a command buffer of its own, after the
  command buffer of the frame.

### reading a texture back

- The rows of a copy into a buffer must start at a multiple of **256
  bytes**, so the rows of the picture that comes back are padded and the
  padding has to be taken out. `Queue::write_texture` does not have that
  rule.
- The swap chain can be read back when its usage has `COPY_SRC`.

### the atlas layout

- The atlas is a **grid of cells**, because that is how the GPU reads it
  (architecture.md appendix B): the glyph at index *n* is at
  `(n % cols, n / cols)`, and the pixels of a glyph are **a row apart**,
  not together. A baked atlas therefore cannot hand out a glyph's
  coverage as one block, which is why the trait the rasteriser reads
  coverage through asks for **one pixel at a time**
  (`GlyphCoverage::coverage_at`).
- The bake puts the tile of a glyph where `AtlasDesc::position` says, and
  the loader reads it back with the width of the atlas as the stride.

### the fonts

- Iosevka Term: em 1000, ascender 965, descender 285 — a line box of
  1250, a quarter taller than the em. A cell of one em has to cut
  something, so the baker centres the line box in the cell and cuts the
  top and the bottom equally.
- The advance is 500 units, half the em, so a cell of six pixels is
  exactly one glyph wide.
- Unifont 18.x is an **OTF** built from the bitmaps of the font, and it
  has the drawing characters Iosevka lacks — here, only U+2800, the
  blank braille pattern, was needed.

### raw-window-handle 0.6.2

- `HasWindowHandle::window_handle(&self) -> Result<WindowHandle<'_>, HandleError>`
  and `HasDisplayHandle::display_handle(&self) -> Result<DisplayHandle<'_>, HandleError>`.
  The traits live in `src/borrowed.rs`; `HasRawWindowHandle` is the old 0.5 style.
- A trait object may only have **one** non-auto trait, so a window handle
  that must expose both traits is a concrete type that forwards to them
  (`gf_platform::window::NativeWindowHandle`).

### directories 6.0.0

- `ProjectDirs::data_dir()`, `config_dir()` and `cache_dir()` return
  `&Path`, **not** `Option<&Path>`.

### gf_assets, the facts

- **The data of a file is read from its bytes, not from the value.**
  `read_versioned` reads the file as a `ron::Value` first, to find the
  fields the engine does not know among the keys, and then reads the
  data from the **bytes**. It used to read the data from the value, and
  a bare identifier of an enum does not survive that: a `Button`
  becomes `Value::Unit` in it, and the variant of it is lost. The
  bindings of the sandbox were the file that found it; the regression
  test is `a_variant_of_an_enum_survives_the_reading`.
- **`ron` 0.12.3** — there is no `ron::from_bytes`: it is `ron::de::from_bytes`
  and `ron::de::from_str`; the top level only re-exports `from_str`,
  `Deserializer`, `to_string` and `Serializer`. `ron::de::from_value` takes a
  `ron::Value` and gives a type back, and `ron::Value` is a map with `Value`
  keys, so a map of characters survives the trip.
- **`ron` and the struct fields** — a struct of the file is deserialized
  field by field, and the fields the type does not know are ignored, so a
  file of a newer version still reads. The version is read first with a
  small struct of its own, which is how a file of an unknown version is
  refused before its data is read.
- **The fields a file has that the engine does not know** are found by
  comparing the keys of the file with the fields of the format, which are
  the keys of a **default value** of the type. The check follows the type,
  so it works for a format whose field is a map of characters — which is how
  the atlas keeps its glyph table. (`serde_ignored` cannot do this: its
  map wrapper wants string keys, and it says "non-string key" for the
  glyph table of the atlas.)
- **`notify` 9.0.0** — `notify::recommended_watcher` takes a closure of
  `notify::Result<Event>` and gives a `RecommendedWatcher` that has to be
  kept alive; the paths come out of `Event::paths`, and the kind is
  `EventKind::Create`, `Modify` or `Remove`. The watcher runs on a thread
  of its own, and the server reads the paths through a channel, so nothing
  blocks the game.
- **The ids of the assets are random**, so the order of the assets is not
  the order they were loaded in. Anything that has to be in a fixed order
  sorts by the id, or by the path.
- **`serde` 1.0.229 was yanked upstream**; the pin is 1.0.230 now, and
  `cargo deny check` is what says so.

### gf_sim, the facts

- **The hash of the state** is the FNV-1a of 64 bits: the offset basis
  `0xcbf29ce484222325` and the prime `0x100000001b3`. The test vectors of
  the reference are the tests of it: "a" is `0xaf63dc4c8601ec8c` and
  "foobar" is `0x85944171f73967e8`.
- **`postcard` 1.1.1** — `postcard::to_allocvec` gives the bytes of a
  value and `postcard::from_bytes` reads them back. A newtype struct is
  its inner value, so `StateHash` and `Tick` travel as the numbers they
  are.
- **The container of a replay** is a header and a payload: the magic
  `GFREPLAY`, the version of the format (u32), the version of the engine
  and of the game (u16 length and the bytes), the length of the payload
  (u32), the payload, and the checksum of the payload (u64, the FNV-1a
  of it). The header is what says a file is a replay at all, and the
  checksum is what says it is not damaged.
- **A float that becomes a whole number** needs an `#[allow]` and a
  comment: `u32::try_from(f64)` does not exist, so the number is checked
  against the range and cast. The same is true of `f64` to `f32`.
- **The actions of a frame are numbers** (`u16`) and not names, and the
  axes are `i16`: the layer above holds the names and the bindings, and
  a replay has to mean the same thing on every machine.

### gf_input, the facts

- **The actions are numbers and the names are the game's.** The map
  gives each action a number — its place in the list — and the
  simulation only sees the number, so a replay means the same thing on
  every machine.
- **The edges of the frame belong to the frame.** A key that goes down
  is an edge of the frame it happened in; the key that is still down is
  in the held list for as long as it is. The frame is the same for
  every tick of the frame, because the input is sampled once a frame.
- **An axis that is let go of reads zero**, and every action that has
  an axis is in the frame even when it is at the middle: the
  simulation should not have to know whether it is there.
- **The bindings file is RON and it is loaded through the asset
  layer**, so a change to the bindings is noticed while the game runs.
  The atlas and the bindings are both RON, and the two loaders do not
  confuse each other: the loader of a file that is not its own refuses
  it, and the next one is tried.
- **The keys of the platform are serialisable**, because the bindings
  name them; that is the only change `gf_platform` has had.

### gf_app and gf_testing, the facts

- **The stages of the frame are eight**, and the simulation is the other
  half of the app: it runs at its own rate, out of the clock, and one
  frame may run at most five ticks.
- **The SimDriver stage runs the ticks now.** It existed and was never
  run: the runner stepped the simulation on its own. The app comes with
  one system of its own, registered in `App::new`, and the runner runs
  the stages in their order. A system a game adds at the stage runs
  after the stepping.
- **A stage that fails stops the app.** `App::fail_stage(stage,
  message)` records the first failure, and the runner says so and stops
  after the frame: `AppError::Stage { stage, message }`. The first
  failure wins; the later ones are symptoms, not causes.
- **The actions of a game are handed to the app with `set_input`.** The
  app starts with an empty map, because only a game knows what its
  actions are. A plugin that loads a bindings file builds `Actions`
  from it and hands them over. The ids of the actions are **1-based**:
  `id_of` gives the place in the list plus one, and 0 means none.
- **Field borrows through a `RefCell` guard are not split.** A system
  that borrows one field of its state through `RefCell`'s `deref_mut`
  holds the whole state, as far as the borrow checker can see: a plain
  `let state = &mut *guard;` at the top of the system is what makes two
  fields usable at the same time. (A `&mut` of a local struct splits
  fields on its own — which is why the renderer of the sandbox, before
  it was a plugin, never ran into this.)
- **The headless runner** is the same app without a window: the stages
  that do not need one, and the ticks of the simulation. A test plays a
  game with it and never opens a screen. It stops at the first stage
  that failed, too.
- **A plugin that needs another one** is remembered by the app, and the
  app says so when it runs — the plugins are built in the order they
  were added, and the missing one is a mistake of the game, not a
  crash.
- **The state of the world is hashed in the order of the identities**,
  and the hash of the run is what the replay holds.

### the sandbox as a plugin, the facts

- **The stages do the work.** First reads the events of the assets (the
  colours, the bindings, the atlas — consumers update at the start of
  the stage, §11.6); PreRender builds the picture; Render makes the GPU
  side when the window first has a handle, holds a frame and draws;
  Present takes the screenshot, presents and measures.
- **The paths are anchored to the repository**, through
  `CARGO_MANIFEST_DIR` two levels up, so the tool and its tests read
  the same files from wherever it is run. Before that, the paths were
  relative to the current directory, which is why the tests could not
  read the files the run reads.
- **The server reloads every asset of a watched directory**, not the
  one file that changed: an asset can be more than one file, and the
  server cannot know which. A change to the look reloads the bindings
  too — harmless, because both are idempotent.
- **The GPU side waits for the window.** The context, the surface, the
  atlas texture and the layer are made at Render, the first time the
  window has a handle; a failure to start is a failure of the stage,
  and the app stops. A lost surface is recreated on the next frame.
- **What is still by hand:** the window path itself (resize, minimise,
  DPI, the keys) — the headless tests cover the ticking, the picture
  and the assets, and the rest is the same behaviour the sandbox had
  before, now through the stages.

### bevy_ecs 0.20.1

- **`World::query` gives a `QueryState`, not a `Query`.** The state is
  what a test iterates with (`state.iter(&world)`); the `Query` is what
  a system gets. A helper that takes a `Query` cannot be tested outside
  a system, so the helper that sorts the entities takes the pairs
  themselves and there is a second one for the systems.
- **`World::spawn` gives an `EntityWorldMut`**, so the entity is
  `world.spawn(component).id()`.
- **The `Query` has two lifetimes** (`Query<'world, 'state, D, F>`), and
  the data is written `&'static Identity` for a read-only access — the
  `'static` there is the marker of the borrow, not a promise about the
  component.
- **The crate brings its own `glam` (0.33)**, and the engine's is
  0.34.3. The two sets of types are different types, which is why the
  engine's own world types are its own.
- **A resource is mutable by default** and the derive of a component
  takes `#[component(immutable)]` to make it read-only. `ResMut` wants
  a mutable one.
- **The derive of a component needs the ECS crate in the crate that
  uses it**: the macro writes the path of the crate into the code it
  makes, so a game that has components of its own has `bevy_ecs` in its
  manifest — even though it never names it.
- **`World::query` gives a `QueryState`**, and the state of a query of
  the world is not ordered: the hash of the world sorts the entities by
  their identity, because of that.
- **The world has an entity of its own** — the one of the resources —
  and a query for the entity itself finds that one as well.

### the lighting pass, the facts

- **The position of a fragment is in pixels, not in clip space.**
  `@builtin(position)` means the clip position in the vertex stage and
  the window position in the fragment stage: the origin is the top left
  and the y grows down, so the texel of a fragment is its own position.
  The lighting shader spent an afternoon reading the wrong texel before
  this was clear.
- **The world position of a pixel comes from the inverse of the
  projection.** The depth is `dy·depth_a + dz·depth_b` and the screen
  place is `dy·k_depth + dz·k_height`; the 2×2 solve is exact for all
  four presets (the determinants are −0.875, 0.25, −1 and −0.85575).
  A projection with neither a depth nor a height has no inverse.
- **A `vec4` in a uniform or a storage struct sits on a sixteen byte
  edge**, so a Rust struct that mirrors a WGSL one has to be laid out
  with the `vec4`s first and the scalars after, and the offsets are
  pinned by a test rather than trusted.
- **The lit target is `Rgba16Float` and comes back as two bytes a
  channel**; a readback of it needs a half-float decode, which the
  device test carries.
- **The `Rgba16Float` target binds as a float texture** with the same
  layout the other float targets use, filterable or not.

### the sprite sheets, the facts

- **A sheet is an asset of the renderer, like the tileset.** The data
  and the loader are in `gf_render`, the image is a PNG, and the GPU
  upload is the renderer's (docs/architecture.md 11.2).
- **The frames of a sheet are a grid, and the columns are read out of
  the image.** The file does not say how many frames fit in a row: the
  loader divides the width of the image by the size of a frame, and the
  asset carries the answer.
- **The sheets share one 2D array texture**, one layer a sheet, so that
  every sprite is in one draw call and the painter's order holds. The
  texture is the size of the largest sheet; a smaller sheet sits in the
  corner of its layer and the rest of the layer is transparent.
- **The v of a frame runs against the v of the quad.** A texture's
  first row is the top of the image, and a sprite stands from its feet
  up, so the base of the sprite is the bottom of the frame — `1 - sy`.
- **A sprite is cut out, not blended.** The pixels whose alpha is under
  half are discarded, so a pixel of the picture belongs to one surface
  and the depth, the normal and the material of the G-buffer stay
  coherent.

### cargo-deny 0.22.3
- `[graph]` accepts `targets`, `exclude`, `features`, `all-features`,
  `no-default-features`, `exclude-dev`, `exclude-unpublished` — there is no
  `all-targets`.
- `[licenses] private = { ignore = true }` exempts unpublished workspace
  members, which is why the engine's own crates (no `license` field yet,
  open question O12) pass the license policy.
- `directories` → `dirs-sys` → `option-ext` is **MPL-2.0**; it is allowed
  explicitly in `deny.toml` with a comment.

## 6. Decisions and deviations to be aware of

- **ADR 0001** — toolchain pin (1.100.1) and edition 2024.
- **ADR 0002** — layers for the reserved crates: `gf_net` and `gf_script` are
  L6 leaves, `gf_reflect` is L2 because `gf_world`'s reflection facade is its
  only consumer. The layer table in architecture.md §4.3 was updated to match.
- **The spikes of §18 decided three things** that the engine has to build:
  - **The edge overlay is a switch of its own**, per material or global, and
    not one of the three modes of §9.3. The shape matching fills the inside
    of a cell and the edges draw its outline.
  - **The normal of the G-buffer is `Rgba8Unorm`** with three numbers, not
    `Rg16Float` with the normal folded: the banding of an eight-bit normal is
    under the resolution of an eight-bit picture, and the bandwidth is the
    same. (§8.3 leaves it open; the spike answered it.)
  - **The camera snaps to a quarter of a cell** and the hysteresis is 0.15
    (O16, appendix F).
  - **The text of the UI needs a backplate**, and it has to be about three
    quarters opaque: over the lit windows of the world, the contrast of the
    text is 1.0 without one and 8.0 with one at three quarters. The
    present pass draws several layers in one pass now, and the ones after
    the world blend over it — the UI layer could not be drawn over anything
    before that.
  - **The glyphize reads the block sparsely.** At sixty-five thousand cells it
    costs 25.7 ms when every texel of a block is read, and 3.4 ms when every
    third one is — and the look does not need more than one texel a cell
    pixel (S1e), so the G-buffer is at the resolution of the cells (the
    supersample of O17 is one) and the block is read with a stride. The
    candidate list of a material stays small: the shape matching is a quarter
    of the pass.
  - **The asset layer is type-agnostic.** The server knows the loaders and
    the handles, and nothing about the kinds of asset there are: the atlas of
    the cell grid registers its own loader, and the renderer only takes what
    the server has. A file that cannot be read is an event and a logged error,
    and the handle of it points at nothing, so the caller draws its
    placeholder (§11.7).
  - **A file of a version the engine does not know is refused**, not guessed
    at: the version is read first, and the migration chain runs from there up
    to the version the engine knows (§11.3).
  - **The atlas is an asset of the cell grid, not of the renderer.** The
    architecture's table (§11.2) names `gf_cellgrid` as the loader crate of
    the font atlas, and the renderer keeps the GPU upload, which is what it
    is for.
  - **The open questions O3 and O4 are answered.** The simulation works
    in fixed point — `i32` sub-units, 256 to the unit — which is the
    default of the document, and the ECS is `bevy_ecs`, pinned behind
    the facade of `gf_world`, which is the other default. The cost of
    the fixed point is that a position has to be converted to a float
    at the edge of the presentation, and the cost of the ECS is a
    dependency the engine does not own.
  - **The camera snaps to a quarter of a cell** and the hysteresis is
    0.15 (S8), and both are in `gf_world` now.
  - **The light is a transform.** The light keeps what it is — the kind,
    the reach, the brightness, the colour — and stands where its
    `Transform25` says, the way a sprite and a layer do. The reasons are
    the interpolation between the ticks and the hash of the world, which
    is over the transforms: a light that could not move smoothly and
    that the hash could not see was a light the simulation did not own.
  - **The emissive target is not in the G-buffer yet.** §8.3 lists it and
    §9.1 has the glyphize read it, but the scene pass writes four
    targets and the only consumer is the glyphize. It arrives with the
    glyphize, and the lighting adds no emissive of its own.
  - **Painted layers are deferred** (the author's decision, 2026-12-11).
    §7.3 and §17 name three kinds of source layer — tiles, sprites and
    painted layers — and the acceptance of M3 names only the views and
    the lighting. A painted layer needs a texture-set asset and a
    per-pixel depth of its own, so it is not in this milestone.
- **Deviation (flagged for the author):** the layer rules now apply to
  **dev-dependencies** too, which is stricter than the document's wording. It
  means a lower-layer crate tested through `gf_testing` will need an ADR and
  an exception entry. This was documented in architecture.md §4.3.
- **Deviation:** the RNG is implemented in-tree (xoshiro256\*\* + SplitMix64)
  rather than taken from `rand_xoshiro`, so determinism does not ride on a
  third-party crate's release cadence. Recorded in `docs/deps.md` under
  "Deliberately not taken".
- **Note:** the engine's own licence is still undecided (open question O12).
  The workspace crates deliberately carry no `license` field.

## 7. First steps for the next session

> **The forward look is `docs/next-steps.md` now.** It holds the slices of
> milestone 4, the decisions they settle and the loose ends. This section
> stays as the record of how the project got here, and the branch table,
> the test counts and the acceptance tables above are the parts to keep
> current.

1. Ask the author whether the default branch has been renamed and the PRs
   opened; watch CI on all three operating systems. Nothing else should be
   assumed green until that has happened. **The acceptance of milestone 1
   says "runs on macOS and Windows", and the Windows half is still open.**
2. Keep this file updated as each slice lands: the branch table, the test
   counts and the "next steps" list should reflect reality, not intention.
3. **Milestone 1 is done** (see the acceptance table in section 4). The risk
   spikes of architecture.md §18 came first, and **S1 and S8 are done**:
   - **S1** — does glyphize look good from 2.5D layers? **Done.** The
     verdict is in `docs/adr/spike-s1.md`: the shape matching and the edges
     together, the edge overlay as a switch of its own, the format of the
     normal (§8.3) settled as `Rgba8Unorm`, and the supersample factor
     (O17) settled as one.
   - **S8** — camera movement against glyph shimmer. **Done.** The verdict is
     in `docs/adr/spike-s8.md`: the hysteresis (0.15) does more for the
     shimmer than the snap, and the camera takes the hybrid of §7.5 — a
     quarter of a cell (O16).
   - **S2** — performance at 30k, 65k and 130k cells. **Done.** The verdict
     is in `docs/adr/spike-s2.md`: the glyphize is seventeen times over its
     budget as the spike has it, three quarters of the cost is the reading of
     the block texel by texel, and reading every third texel brings thirty
     thousand cells inside the budget. The engine's cell size is half the
     spike's, which helps again.
   - **S3** — UI readability over a busy world. **Done.** The verdict is in
     `docs/adr/spike-s3.md`: without a backplate the text is not readable at
     all (the contrast over the lit windows is 1.0), and the backplate has to
     be about three quarters opaque to pass the threshold of the
     accessibility standards. The spike is also the reason the present pass
     can draw several layers in one pass now — the UI layer could not be
     drawn over anything before it.
   Then **M2**: `gf_app`, `gf_sim`, `gf_world`, `gf_assets` (the atlas
   loader moves there), `gf_input`, the headless runner and the first
   replay. **Milestone 2 is done** (the branch `m2-app-sim`), in slices:
   - **M2a** — `gf_assets`: the asset server, the handles, the loaders,
     the versioned file reader and the watcher of the files. The atlas
     of the cell grid is loaded through it.
   - **M2b** — `gf_sim`: the clock, `SimInput` and `ActionFrame`, the
     stage runner, the state hash and the replay.
   - **M2c** — `gf_world`: the ECS facade (`bevy_ecs`, pinned — O4 is
     answered), `Transform25` in fixed-point (O3 is answered), the v1
     components, the minimal camera and the hash of the world.
   - **M2d** — `gf_input`: the context stack, the action map and the
     bindings. The gamepad half waits for `gf_platform` to poll one.
   - **M2e** — `gf_app`: the plugin traits, the two schedules, the main
     loop and the headless runner.
   - **M2f** — `gf_testing`: the headless harness, the determinism test
     of §15.4 and the first replay.
   - **M2 close-out** — the sandbox runs through the app now: the
     stages of the frame do its work, the bindings of it are a file,
     and the picture carries the tick of the simulation and the held
     actions. Two fixes came with it: the test of the timestamps now
     gives the resolve one whole pass of slack (a resolve that is
     straight after its own pass can race the end of the pass on a
     busy machine), and the data of a versioned file is read from its
     bytes, because a bare identifier of an enum does not survive the
     value the file is checked against.

   **Then M3**: the scene pass, the G-buffer, the lighting, the camera
   and the projection — the 2.5D world drawn for the first time. The
   material table and the glyphize of milestone 4 lean on it.
   **The spikes are over** — S1, S2, S3 and S8 are done, and their results
   are the four ADRs in `docs/adr`. The code of the spike lives on the
   branch `spike-s1` and is throwaway: it is deleted when the branch is.

   **M3a is done** (the branch `m3-scene`): the projection
   (`Projection25` with its presets, in `gf_world`) and the extract (in
   `gf_render`): the sprites sorted far-ones-first with ties by
   identity, culled against the picture, interpolated between the
   ticks in whole sub-units; the record of the transforms at the
   boundary of the tick, which the app does. Two conventions the
   extract settles, which the scene pass leans on:
   - **The picture is in the space of the projection, and the camera's
     own ground point is its bottom left corner.** The world ahead of
     the camera is up the screen, which is the negative y of the
     projection, so the picture reaches up from the camera; the ground
     level of a side-on world sits at its bottom edge.
   - **A sprite stands up in the world.** Its size is how wide and how
     tall it is (the width along x, the height up), so the depth of it
     is the depth of where it stands. A sprite that lies flat on the
     ground is a different component, when one is needed.
   The next slice of M3 is the scene pass: the G-buffer, the tile
   layers drawn into it, and the wiring of the app's Extract stage,
   which has sat empty since milestone 2. It is done now, and this is
    what it settles:
    - **The G-buffer is the window, and its clear values are values of
      their own.** The albedo clears to transparent; the normal to the
      encoded face-up one, because the ground that is not drawn is
      flat; the depth to zero, because what is not drawn is as near as
      the camera itself; the material to none. The formats are the ones
      §8.3 names and the spikes settled: `Rgba8UnormSrgb`,
      `Rgba8Unorm`, `R32Float` as a colour attachment — there is no
      hardware depth buffer, the painter's order rules — and
      `R16Uint`.
    - **A tile is a parallelogram of forty-four bytes.** The instance
      carries the near corner and the two edges of the tile's ground
      square, in the space of the projection, so every preset is the
      same shape to the shader; the depth is the near corner's, and how
      much deeper the far edge is, which the GPU interpolates — the
      depth is linear in the forward axis, and the interpolation is
      exact. The offsets are checked by the tests, the way the layer
      uniforms are.
    - **The painter's order is one sort, on the CPU.** The instances
      are sorted far-first with a stable sort, so ties keep the order
      the builder made them in — the layers in the order of their
      identities, the tiles of a layer row by row. A ground tiling of
      one-unit tiles never overlaps itself; what overlaps is a raised
      tile over the rows behind it, and the depth of the projection
      decides which one wins (a device test holds a raised tile over
      the ground tile two rows behind it).
    - **The v1 tileset is flat, and tile zero draws nothing.** One
      versioned RON: per tile, a colour, a normal (default face-up), a
      material and a height offset. The textures of tiles come with
      the sprites and the painted layers, where the atlas machinery is
      needed anyway. A layer whose tileset is not loaded, or whose
      tile the tileset does not have, is left out, with one warning,
      not one every frame.
    - **The debug view is a pass of its own, and the material target
      is read, not sampled.** A target of whole numbers (`R16Uint`)
      binds as a texture of whole numbers, so the viewer has two
      fragment stages: one that samples a target of floats, one that
      reads texels. The window starts on the world, and the key of the
      view (`v`) walks the picture of cells and the four views.
    - **The extract stage runs.** The sandbox registers a system at
      `FrameStage::Extract` that runs `gf_render::extract` with the
      projection the game picked, the size of the window and
      `clock.alpha()`, and hands the `RenderWorld` to its Render
      stage. The headless run extracts too, with nothing to cull
      against.
    - **The picture of the demo is drawn.** The sandbox window shows
      the world of the demo scene in each of the four views (`cargo
      run -p sandbox`, `--view albedo|normal|depth|material`): the
      gradient of the depth runs up the screen, the lake is a hole in
      it, the raised tiles are where they should be, and the material
      view is one colour per material, with the boundaries where the
      map has them. The device test covers every pixel of all four
      targets of a small scene, exact but for the encoding of the
      colour, which is held to two.

    The lighting pass came next, and it is what the acceptance of the
    milestone names. It settles this:
    - **The light is a transform.** A light had its own place in the
      component, and nothing else in the world does; now the light keeps
      what it is (the kind, the reach, the brightness, the colour) and
      stands where its `Transform25` says, so it interpolates between
      the ticks and the hash of the world sees it move.
    - **The inverse of the projection is what the lighting reads.** The
      depth the G-buffer holds is `dy·depth_a + dz·depth_b`, and the
      place of the pixel holds `dy·k_depth + dz·k_height`: two equations
      in the two things the depth cannot say alone. The solve is in
      `gf_world`, tested with no GPU, and a projection with neither a
      depth nor a height says `None` rather than lighting with a place
      that is not a place.
    - **The shading is Lambert + ambient + point, in one fullscreen
      draw**, over the albedo, the normal and the depth, into the `lit`
      target in `Rgba16Float` (§8.3). No PBR and no shadows, both
      deferred by §7.4. The lights are a bounded list of two `vec4`s in
      a storage buffer, in the order of their identities; the ambient
      lights are summed into one term.
    - **The fragment position is in pixels, not clip space.** The texel
      of a fragment is its own position; the projection-space place of
      the pixel is the texel plus half a pixel, with the y turned down
      from the top of the picture. This cost the slice an afternoon.
    - **The debug view has six things to show**, and the last is the lit
      world, brought down from HDR by a tone map (the view carries an
      exposure).
    - **The lamp walks the demo map**, a pure function of the tick the
      `TickInput` carries. It reads that resource and not the reading's
      own counter: two systems that read and write the same resource are
      ambiguous in the ECS, and the order of an ambiguous pair is not a
      promise.
    - **The world is drawn in physical pixels.** The projection is in
      pixels per unit and the picture is in physical pixels, so the
      sandbox scales the projection by the scale factor of the screen —
      without it the world filled three fifths of the window on this
      Retina screen (§8.7).

    The sprites came next, and they are in now. What they settle:
    - **A sprite sheet is a file and an image.** A versioned RON with
      the size of a frame, how many frames, the material and the
      normal, and a PNG of RGB or RGBA beside it. The frames are a grid,
      the width of the image over the size of a frame, the way the
      atlas is (appendix B).
    - **All the sheets share one texture**, a 2D array with one layer a
      sheet, in the order of their identities. That is not thrift: the
      painter's order is the only depth there is, so every sprite has
      to be in one draw call, and one draw call binds one texture. The
      texture is the size of the largest sheet and a smaller one sits
      in the corner of its layer, padded.
    - **A sprite stands up.** Its near corner is where it stands, its
      right edge is its width along x and its up edge is its height,
      and its depth is the depth of where it stands. Its colour comes
      from the frame; its normal (the camera's way) and its material
      from the sheet.
    - **Cut out, not blended.** The pixels the frame does not cover are
      discarded, so a pixel of the picture belongs to one surface and
      the G-buffer stays coherent.
    - **The tiles and the sprites are one list, sorted far-first
      together.** The device test holds a raised tile over the sprite
      behind it: the tile wins the pixels they share. Two passes would
      draw the sprite after every tile, and it would win where it
      should not.
    - **The v of the frame runs against the v of the quad.** The image
      has its first row at the top and a sprite stands from its feet
      up, so the base of the sprite is the bottom of the frame. The
      wanderer was upside down before that was clear.

    The milestone's own list is done: the scene pass for the tile layers
    and the sprites, the G-buffer, the lighting, the camera and the
    projection presets, the depth sorting, the debug viewer. **The
    painted layers are the one thing left out of it, deferred** (the
    author's decision): they are in §7.3 and §17, they are not in the
    acceptance sentence, and they need a texture-set pipeline and a
    per-pixel depth of their own. The next milestone is **M4, the
    glyphize** — the critical one.
4. What M1.6 settled, and one thing it did not:
   - **The present pass costs pixels, not cells.** The whole world of
     sixty-five thousand cells, drawn at once into a picture of 4.7
     megapixels, takes 2.79 ms. The per-cell cost is the upload: a
     megabyte of cells a frame. That is where the budget of a cell goes,
     and it is what spike S2 has to look at when the glyphize pass adds
     a cost per cell.
   - **The reading of a frame comes from the frames before it.** The GPU
     is about three frames behind in a window, so the samples of the
     frame that was just submitted are not there yet. The timer resolves
     the oldest frame of its ring. The full story is in section 5.
   - **Not settled: the DPI change across screens.** The scale factor of
     the screen is followed, but a window cannot be moved to another
     display from the command line, so that check is by hand.
5. Things the earlier slices left open, on purpose:
   - **The present mode.** `PresentPolicy` is a parameter of
     `GpuSurface::create`, not a setting. `GraphicsSettings` (appendix F)
     lists `vsync` as a setting, so the policy will have to reach it
     through the app layer in M2. The sandbox has `--no-vsync` for the
     measurements.
   - **The `#include` preprocessor.** §8.9 mentions one. Every shader until
     glyphize (M4) is a single file, so it was deferred to M4, where the
     shaders finally need it. Hot reload from disk is `gf_assets`' job in
     M2; today the sources are embedded with `include_str!`.
   - **The glyph set is a list in the tool.** `gf_fontbake::manifest` holds the
     blocks of characters the bake draws. The asset layer of M2 arrived and
     the list did not move with it, because the glyph set is a file of the
     glyphize, not of the asset layer: it is the first slice of M4
     (`docs/next-steps.md` M4a) that turns it into a versioned file the
     baker reads.
6. **The atlas loader is temporary.** *Superseded: this was done in M2, and
   the note is kept for the record.* `gf_render::atlas` used to read the
   three files of an atlas by hand, because the renderer owns the upload of
   the atlases (architecture.md 4.2). The asset layer of M2 replaced it:
   the loader is `gf_cellgrid::atlas::AtlasLoader` now, and `gf_render` has
   no `atlas` module at all — it keeps the GPU upload. The file format
   itself — `gf_cellgrid::AtlasFile`, with its version — is the part that
   stayed.
