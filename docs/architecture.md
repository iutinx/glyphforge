# Glyphforge Engine: Architecture Document

> **Working name:** `Glyphforge` (placeholder; crate prefix `gf_`). Rename freely.
> **Status:** Draft v0.1, intended as the planning input for Claude Code sessions.
> **Audience:** the engine author (solo or small team) and Claude Code acting as implementer.
> **How to read this:** Sections 1-3 set intent and decisions. Sections 4-14 are the technical design. Sections 15-18 are process: testing, CI, roadmap, risk spikes. Section 19 explains how to use this document with Claude Code. Section 20 lists open questions.
>
> **Verification note:** crate names and APIs below reflect general knowledge of the Rust ecosystem. Before pinning any dependency, check its current stable version, maintenance status and license. Where a design depends on a specific crate behaviour (notably egui/wgpu integration), it is flagged **[VERIFY]**.

---

## Table of contents

1. [Vision, goals, non-goals](#1-vision-goals-non-goals)
2. [Decision log](#2-decision-log)
3. [Glossary](#3-glossary)
4. [Workspace layout and crate map](#4-workspace-layout-and-crate-map)
5. [Application model: plugins, schedules, main loop](#5-application-model-plugins-schedules-main-loop)
6. [Simulation layer and determinism](#6-simulation-layer-and-determinism)
7. [2.5D world model](#7-25d-world-model)
8. [Rendering architecture](#8-rendering-architecture)
9. [Glyphize: the core algorithm](#9-glyphize-the-core-algorithm)
10. [Game UI toolkit (ASCII)](#10-game-ui-toolkit-ascii)
11. [Assets, data formats, hot reload](#11-assets-data-formats-hot-reload)
12. [Input, audio, platform layer](#12-input-audio-platform-layer)
13. [Editor architecture](#13-editor-architecture)
14. [Build, packaging, distribution (macOS + Windows)](#14-build-packaging-distribution-macos--windows)
15. [Testing strategy](#15-testing-strategy)
16. [CI/CD](#16-cicd)
17. [Roadmap and milestones](#17-roadmap-and-milestones)
18. [Risk spikes](#18-risk-spikes)
19. [Using this document with Claude Code](#19-using-this-document-with-claude-code)
20. [Open questions](#20-open-questions)
21. [Appendices](#21-appendices)

---

## 1. Vision, goals, non-goals

### 1.1 Vision

Glyphforge is a **native desktop game engine whose games are rendered entirely as text glyphs**. A game made with it looks like a living ASCII/ANSI image: a 2.5D world converted to colored characters in real time, with glow, particles and animation, plus an ASCII-styled UI (menus, dialogs, HUD).

The distinguishing idea is **not** "a terminal UI library". It is a GPU pipeline that turns a rendered 2.5D scene into a grid of glyphs with per-cell color, at densities high enough that the result reads as a picture from a distance and as characters up close (reference: the "waterfall test" video, and the *Effulgence RPG* style).

### 1.2 Goals

| ID | Goal |
|----|------|
| G1 | Games ship as **standalone native apps** for **macOS and Windows** (not browser games). |
| G2 | The look is produced by a **real-time GPU glyphize pipeline** over a 2.5D scene. |
| G3 | The **editor and tools use a normal modern UI** (Unity-like docked panels). ASCII style applies **only inside the game**. |
| G4 | **Extensibility without breakage:** new features arrive as plugins; lower layers never depend on higher layers; enforced mechanically. |
| G5 | **Deterministic simulation**, headless-capable, to enable tests, replays and a future server. |
| G6 | **Readability is a first-class feature**, not a late fix (protected text layers, adjustable effect intensity). |
| G7 | **Data-driven content** (materials, glyph sets, themes, scenes) with versioned formats and hot reload. |
| G8 | Developed on **macOS**, with Windows continuously verified through CI from week one. |
| G9 | **Controller-first** input design (Steam Deck-friendly) with keyboard/mouse equally supported. |

### 1.3 Non-goals (for now)

- Full 3D (free camera, skeletal animation). The world is 2.5D. Fixed-angle
  orthographic meshes are allowed (ADR 0009): static or per-frame posed
  triangle geometry under the fixed-angle projection, no free camera and no
  skeletal animation.
- Browser/WASM target.
- Networking/MMO implementation. The architecture **reserves room** for it (Section 6.7) but builds none of it.
- A scripting language. Gameplay is Rust systems initially (Section 20 lists the revisit trigger).
- A full Unity-class editor. Scope is staged (Section 13.9).
- Mobile and console targets (platform layer is trait-based so they are not precluded).
- Public API stability guarantees (private engine first).

### 1.4 Design principles

1. **Layers depend only downward.** Enforced by Cargo crate boundaries plus a CI test (Section 4.4).
2. **The simulation never imports rendering.** Not GPU, not glyphs, not windowing.
3. **Everything visual is a view of simulation state**, extracted into a render world each frame.
4. **Data over code.** Materials, glyph sets, themes, UI layouts, scenes and tuning parameters are files, hot-reloadable.
5. **Platform behind traits.** Window, input, audio, filesystem and time sources are interfaces.
6. **Fail soft.** A bad asset or shader shows a visible placeholder (e.g. magenta `?` cells) and a console error. It never crashes the running game or editor.
7. **Measure early.** GPU pass timers and a frame profiler exist before optimization is needed.
8. **One reference glyphizer on the CPU** to test the GPU shader against.
9. **Readability budget.** Every visual effect has an intensity setting and can be disabled by the player.
10. **No premature generality.** Build for the vertical slice (Section 17), generalize when a second use appears.

---

## 2. Decision log

Status values: **Accepted** (settled), **Proposed** (default unless challenged), **Open** (needs a decision). "Revisit when" states the trigger for reconsidering.

| # | Decision | Status | Rationale | Revisit when |
|---|----------|--------|-----------|--------------|
| D1 | Language: **Rust**, stable toolchain | Accepted | Performance, safety, strong wgpu ecosystem, single language for engine and editor | n/a |
| D2 | Targets: **native macOS + Windows**; Linux optional later | Accepted | User requirement; Linux/Steam Deck largely free if paths/assets are clean | Steam Deck native build wanted |
| D3 | No web/WASM target | Accepted | User requirement (real app, not browser) | Never planned |
| D4 | GPU API: **wgpu** (Metal on macOS, DX12 on Windows, Vulkan fallback) | Accepted | One codebase, WGSL shaders | wgpu limits block a feature |
| D5 | Windowing: **winit**; input: winit + **gilrs** for gamepads | Accepted | Standard stack; `gf_platform::GamepadPoller` verified in M8 | Gamepad edge cases |
| D6 | ECS: **bevy_ecs used standalone** (pinned) | Proposed | Mature scheduling, change detection, resources | API churn cost exceeds benefit; alternative `hecs` |
| D7 | World dimension: **2.5D** | Accepted | User requirement; avoids 3D tooling cost. ADR 0009 allows fixed-angle orthographic meshes under this dimension | Free-camera 3D desired |
| D8 | Look: render scene to G-buffer, **GPU glyphize** to cell buffer | Accepted | Core differentiator | Spike S1 fails |
| D9 | Content model: **hybrid**: authored 2.5D layers/tiles/sprites (with normal/depth/material maps) through glyphize, plus hand-authored UI | Accepted | Matches reference look and keeps UI crisp | Authoring cost too high |
| D10 | Editor: separate native app, **egui/eframe** with normal fonts and docking | Accepted | User requirement: tools look normal | egui limits block needed UX |
| D11 | Editor links the **game crate statically** (game binary built with `editor` feature) | Accepted (ADR 0007) | Rust has no stable ABI; `sandbox` and `vertical_slice` both link `gf_editor` behind `--features editor` | Scripting or WASM modules adopted |
| D12 | Sim: **fixed timestep, deterministic, headless-capable** | Accepted | Tests, replays, future server | n/a |
| D13 | Data formats: **RON** (authoring) -> packed **binary** (release), all versioned | Accepted | Human-editable RON + `GFARCH01` `.gfpack` archives (`gf_assetc build`) + `GFSAVE01` `postcard` saves | Format pain |
| D14 | Layout engine for game UI: evaluate **taffy** vs custom integer-cell layout | Open | Cells are integers; flex semantics are valuable | Spike S4 |
| D15 | Font atlas: **bitmap atlas per cell size**, optional SDF mode | Accepted (ADR 0003) | Crisp glyphs at integer sizes | Smooth scaling needed |
| D16 | Reflection for inspector: **engine-owned `gf_reflect` + `gf_world::reflect`** | Accepted (ADR 0008) | Native `Vec2Fx`/`AssetId`/`SimId`/`Rgba8` & `FieldAttrs` without proc-macro coupling | Proc-macro ergonomics wanted |
| D17 | Audio: **kira** (on cpal) | Accepted | Mixer tracks (`music`/`sfx`/`ui`), tweens, 2D spatial pan/attenuation, fail-soft headless fallback | Audio needs outgrow it |
| D18 | Golden-image tests compare **cell buffers**, not pixels | Accepted | GPU-independent, exact | n/a |
| D19 | Cross-platform verification via **CI matrix** (macOS + Windows + Linux-software-GPU) | Accepted | Cannot test Windows locally | n/a |
| D20 | Project goal: private engine first | Proposed | Avoid API-stability burden | Open-sourcing decision |

---

## 3. Glossary

| Term | Meaning |
|------|---------|
| **Cell** | One grid position showing one glyph with foreground/background color and flags. |
| **Glyph** | A character image from the font atlas, identified by an atlas index. |
| **Cell buffer** | 2D array of cells: the final "image" before presentation. |
| **Layer (render layer)** | An independent cell grid with its own cell pixel size, blend mode and rules (e.g. World layer, UI layer). |
| **G-buffer** | Offscreen textures holding per-pixel scene data: albedo, normal, depth, material ID, emissive, entity ID. |
| **Glyphize** | The pass converting G-buffer/lit color into a cell buffer by choosing glyph + colors per cell. |
| **Glyph set** | Data defining a group of usable glyphs with metadata (density, orientation tags). |
| **Glyph ramp** | Ordered glyph list from sparse to dense, used to express brightness. |
| **Material (glyph material)** | Data mapping a material ID to glyph selection rules (ramps, edge glyphs, color rules, animation). |
| **Protected text layer** | UI layer rendered after glow/effects, with opaque backplates, so text stays readable. |
| **Sim / simulation** | Deterministic game logic run at a fixed rate; no rendering knowledge. |
| **Extract** | Copying visible state from the sim world to the render world each frame. |
| **Render world** | Snapshot data structures consumed only by rendering. |
| **Plugin** | A unit of functionality that registers systems, passes, assets and resources with the app. |
| **Vertical slice** | The minimal playable game used to validate the engine (Section 17). |
| **Spike** | A short throwaway experiment to retire a technical risk (Section 18). |
| **Cosmetic state** | Visual-only state (particles, shake) living in the render side; may use non-deterministic RNG. |
| **2.5D** | Fixed-angle orthographic/oblique world: 2D layers and sprites with height and depth information. |

---

## 4. Workspace layout and crate map

### 4.1 Repository layout

```
glyphforge/
├── Cargo.toml                  # workspace root, shared lints, profiles
├── rust-toolchain.toml         # pinned stable toolchain
├── deny.toml                   # cargo-deny: licenses, advisories, bans
├── CLAUDE.md                   # instructions for Claude Code (Section 19)
├── docs/
│   ├── architecture.md         # this document
│   ├── adr/                    # one file per accepted decision change
│   └── formats/                # schema docs for RON formats
├── crates/
│   ├── gf_core/                # math, ids, time, errors, logging, utils
│   ├── gf_platform/            # traits + winit/fs/time backends
│   ├── gf_gpu/                 # wgpu wrapper, pipelines, shader loading
│   ├── gf_assets/              # asset server, handles, loaders, hot reload
│   ├── gf_cellgrid/            # Cell, CellBuffer, glyph sets, font atlas
│   ├── gf_sim/                 # fixed timestep, sim schedule, RNG, replay, hashing
│   ├── gf_world/               # ECS facade, components, 2.5D world, camera
│   ├── gf_input/               # raw input -> actions, contexts, rebinding
│   ├── gf_render/              # render world, phases, passes (scene, glyphize, fx)
│   ├── gf_ui/                  # game UI toolkit (ASCII widgets, layout, themes)
│   ├── gf_audio/               # audio wrapper (kira)
│   ├── gf_app/                 # App, Plugin trait, runner, default plugin groups
│   ├── gf_testing/             # headless harness, golden/snapshot helpers
│   ├── gf_net/                 # RESERVED: not implemented in v1
│   ├── gf_script/              # RESERVED: not implemented in v1
│   ├── gf_editor/              # editor library (egui panels, hosting)
│   └── gf_reflect/             # (if custom) reflection derive for inspector
├── tools/
│   ├── gf_assetc/              # CLI: asset compiler / packer / validator
│   ├── gf_fontbake/            # CLI: font atlas + glyph descriptor baker
│   └── gf_cli/                 # project tooling (new project, build, package)
├── games/
│   ├── sandbox/                # dev playground using every feature
│   └── vertical_slice/         # the first real game
├── assets/                     # shared engine assets: default fonts, glyph sets, shaders, themes
└── .github/workflows/          # CI (Section 16)
```

### 4.2 Crate responsibilities

Each crate lists **owns**, **exposes**, **must not**.

**`gf_core`**
- Owns: math types (re-export `glam`), stable ID types (`Uuid`-backed `AssetId`, `SimId`), time types (`Tick`, `Duration` helpers), error types (`thiserror`), logging setup (`tracing`), small utilities, deterministic RNG wrapper (Section 6.4), `libm`-based deterministic math helpers.
- Exposes: `prelude`.
- Must not: depend on any other `gf_*` crate, or on GPU/window crates.

**`gf_platform`**
- Owns: traits `PlatformWindow`, `PlatformInput`, `PlatformFs`, `PlatformClock`, `PlatformDirs`; the **winit backend**; save/config directory resolution; clipboard; fullscreen/DPI handling; gamepad polling (gilrs).
- Exposes: `trait Platform`, event types (`RawInputEvent`, `WindowEvent`), `NativeWindowHandle` for wgpu surface creation.
- Must not: know about rendering, ECS or game logic.

**`gf_gpu`**
- Owns: wgpu `Instance/Adapter/Device/Queue` wrapper (`GpuContext`), surface management and resize/loss recovery, buffer/texture helpers, pipeline cache, WGSL loading with include preprocessing and validation (naga), GPU timestamp queries, a headless (offscreen, no surface) context for tests.
- Exposes: `GpuContext`, `GpuTexture`, `GpuBuffer`, `PipelineCache`, `ShaderLibrary`, `GpuProfiler`.
- Must not: know about cells, glyphs, ECS or assets (it takes bytes and descriptors).

**`gf_assets`**
- Owns: `AssetServer`, `Handle<T>`, `AssetId`, loader registry, dependency tracking, hot reload (file watcher), versioned format migration framework, asset manifest and packed-archive reader.
- Exposes: `trait AssetLoader`, `Assets<T>`, events `AssetEvent<T>::{Loaded, Modified, Removed, Failed}`.
- Must not: know about specific asset types (other crates register loaders).

**`gf_cellgrid`**
- Owns: `Cell`, `CellBuffer`, `CellLayerDesc`, glyph set and glyph ramp data types, font atlas data types and runtime lookup (char -> atlas index), glyph descriptors (shape feature vectors), box-drawing and block-glyph tables, **CPU reference rasterizer of a cell buffer to RGBA** (for tests and screenshots), text-snapshot serialization of a cell buffer.
- Exposes: pure data and CPU algorithms.
- Must not: use wgpu directly (GPU upload lives in `gf_render`). This keeps it testable with no GPU.

**`gf_sim`**
- Owns: fixed-timestep driver, sim schedule definitions, `SimInput` (per-tick input frame) **and the plain-data `ActionFrame` type it contains** (defined here so that `gf_input`, a higher layer, can produce it without creating a dependency cycle), deterministic RNG streams, state hashing, replay recorder/player, snapshot (save/restore) traits.
- Exposes: `SimClock`, `SimSchedule`, `SimInput`, `ActionFrame`, `Replay`, `StateHash`.
- Must not: import `gf_render`, `gf_gpu`, `gf_ui`, `gf_audio`, `gf_platform` window/input types.

**`gf_world`**
- Owns: the ECS facade (re-exporting `bevy_ecs` types through engine paths so a swap is localized), core components (`Transform25`, `Sprite`, `TileLayer`, `Material`, `Light25`, `Collider`...), 2.5D projection and camera math, scene (de)serialization, prefab definitions.
- Exposes: `World`, `Schedule` wrappers, component types, `Scene`, `Camera25`.
- Must not: import GPU/render. Components describe *what* exists, never *how it is drawn on GPU*.

**`gf_input`**
- Owns: `ActionMap`, `InputContext` stack, binding definitions (RON), rebinding, active-device detection (keyboard vs gamepad), glyph/prompt naming for UI, per-tick `ActionFrame` generation.
- Exposes: `Actions`, `ActionEvent`; produces `gf_sim::ActionFrame` values each tick (depends on `gf_sim`, which is a lower layer).
- Must not: access windows directly (consumes `RawInputEvent`).

**`gf_render`**
- Owns: render world types, **extract** systems, render phases and pass registry, G-buffer management, scene pass, lighting pass, **glyphize pass**, cell effects, glow, layer compositing, present pass, picking pass, GPU upload of cell buffers and atlases, screenshot/readback.
- Exposes: `RenderPlugin`, `RenderPass` trait, `RenderPhase` enum, `Layers`, `GlyphizeSettings`.
- Must not: mutate sim state. One-way: sim -> extract -> render.

**`gf_ui`**
- Owns: game UI toolkit: widget tree, layout, styles/themes, focus navigation, UI animation, text shaping for cells (wide chars, spans), draw-list output into a UI cell layer.
- Exposes: `UiPlugin`, `Widget` trait, `UiTree`, `Theme`, `UiEvent`.
- Must not: depend on egui (that is editor-only), or mutate sim directly (emits `UiEvent`s that game systems consume).

**`gf_audio`**
- Owns: kira wrapper, sound/music assets, mixer tracks, `AudioEvent` handling.
- Must not: be required by the sim (sim emits events; audio listens).

**`gf_app`**
- Owns: `App`, `Plugin` and `PluginGroup` traits, main loop runner (winit event loop), `DefaultPlugins` wiring, frame scheduling, headless runner.
- Exposes: `App::new().add_plugins(...).run()`.

**`gf_testing`**
- Owns: headless app builder, deterministic stepping helpers, golden cell-buffer comparison, snapshot (text) helpers, replay assertions.

**`gf_editor`** (library)
- Owns: egui/eframe application shell, docking, panels, gizmos, selection, undo/redo command stack, play-in-editor, editor settings, project manifest handling.
- Must not: be depended on by anything except editor binaries.

**`gf_net`, `gf_script`**: reserved empty crates with doc comments describing intended boundaries (Section 6.7). Do not implement.

### 4.3 Dependency rules (layer table)

Lower layers must not depend on higher layers. A crate may depend on any crate in a **strictly lower** layer.

| Layer | Crates |
|-------|--------|
| L0 | `gf_core` |
| L1 | `gf_platform`, `gf_gpu`, `gf_assets` (assets may depend on `gf_core` only) |
| L2 | `gf_cellgrid`, `gf_sim`, `gf_reflect` (reserved) |
| L3 | `gf_world`, `gf_input` (`gf_input` depends on `gf_platform` for raw events and `gf_sim` for `ActionFrame`) |
| L4 | `gf_render`, `gf_ui`, `gf_audio` |
| L5 | `gf_app` |
| L6 | `gf_testing`, `gf_editor`, `gf_net` (reserved), `gf_script` (reserved), `tools/*`, `games/*` |

Notes:
- Same-layer crates must not depend on each other, with the explicit exceptions listed in the exception table below.
- Reserved crates are empty placeholders; their layers are set by [ADR 0002](adr/0002-reserved-crate-layers.md). `gf_net` and `gf_script` are leaves on purpose: no engine crate may depend on them.
- The layer rules apply to **all** dependency kinds, including `dev-dependencies`. A test-only dependency is still a dependency: `cargo test` compiles it, and a dev-dependency on a higher layer is how editor or GPU code leaks into a sim crate in practice. If a test harness edge is genuinely needed (for example a lower-layer crate tested through `gf_testing`), it requires an ADR and an entry in the exception table.
- `gf_render` depends on `gf_cellgrid`, `gf_gpu`, `gf_world`, `gf_assets`. It does **not** depend on `gf_ui` internals: UI produces a cell layer (`gf_cellgrid::CellBuffer`) that `gf_render` consumes through the `Layers` resource.
- `gf_ui` depends on `gf_cellgrid`, `gf_input`, `gf_assets`, `gf_world` (for resources). It does not depend on `gf_gpu` or `gf_render`.

**Exception table (explicit, minimal):**

| From | To | Reason |
|------|----|--------|
| `sandbox` | `gf_editor` | Game binary links `gf_editor` behind `--features editor` (Decision D11, ADR 0007) |

### 4.4 Mechanical enforcement

Do not rely on discipline. Add all three:

1. **Cargo structure:** separate crates already prevent accidental imports of crates not listed in `Cargo.toml`.
2. **Layer test** (`tools/gf_cli` or a workspace test): runs `cargo metadata`, assigns each `gf_*` crate its layer from a table in the test, and fails if any crate depends on a same-or-higher layer (outside the exception table).
3. **`cargo-deny`** (`deny.toml`): ban list. For example, `egui`, `eframe`, `winit` banned in `gf_sim`, `gf_world`, `gf_cellgrid`, `gf_ui` via `bans.deny` with `wrappers`/skip rules, and `wgpu` banned outside `gf_gpu` and `gf_render`. **[VERIFY]** exact `cargo-deny` syntax when writing the config.

### 4.5 Cargo and profile conventions

```toml
# Cargo.toml (workspace root, sketch)
[workspace]
resolver = "2"
members = ["crates/*", "tools/*", "games/*"]

[workspace.package]
edition = "2021"        # or 2024 if toolchain supports; decide at start
license = "TBD"
rust-version = "TBD"    # pin at project start

[workspace.lints.rust]
unsafe_code = "forbid"          # allow per-crate only in gf_gpu/gf_platform if truly needed
missing_docs = "warn"

[workspace.lints.clippy]
all = { level = "warn", priority = -1 }
pedantic = { level = "warn", priority = -1 }
# relax specific pedantic lints in crates as needed, with a comment

[profile.dev]
opt-level = 1

[profile.dev.package."*"]
opt-level = 3           # dependencies optimized even in dev builds (wgpu, egui are slow at opt-level 0)

[profile.release]
lto = "thin"
codegen-units = 1
panic = "abort"         # consider; keep "unwind" if crash handler needs it
debug = "line-tables-only"
```

Conventions:
- **Error handling:** `thiserror` in library crates, `anyhow` only in binaries/tools.
- **Logging:** `tracing` everywhere; spans around each phase and pass.
- **Features:** each optional capability behind a Cargo feature (e.g. `gf_render/pick`, `gf_app/editor_hooks`).
- **No `unsafe`** unless justified in an ADR.
- **Public API:** `#[non_exhaustive]` on public enums/structs likely to grow.
- **Naming:** crates `gf_*`; files lowercase, no spaces, `snake_case` (case-sensitivity safe for Linux/Steam Deck).
- **Text encoding:** all data files UTF-8, LF line endings (`.gitattributes` enforces `* text=auto eol=lf`).

---

## 5. Application model: plugins, schedules, main loop

### 5.1 The App and plugins

Everything is a plugin. The core `App` knows nothing about what plugins exist.

```rust
// sketch, gf_app
pub trait Plugin {
    fn name(&self) -> &'static str;
    /// Register systems, resources, assets, render passes, UI widgets, etc.
    fn build(&self, app: &mut App);
    /// Optional: declare plugin dependencies; the app errors clearly if missing.
    fn requires(&self) -> &'static [&'static str] { &[] }
}

pub trait PluginGroup {
    fn plugins(self) -> Vec<Box<dyn Plugin>>;
}

fn main() {
    App::new()
        .add_plugins(DefaultPlugins)       // platform, assets, input, sim, render, ui, audio
        .add_plugin(MyGamePlugin)
        .run();
}
```

Registration surface available inside `build`:

| Capability | Example |
|------------|---------|
| Sim systems | `app.add_sim_system(SimStage::Update, my_system)` |
| Frame (non-sim) systems | `app.add_frame_system(FrameStage::PreRender, ui_logic)` |
| Resources | `app.insert_resource(MySettings::default())` |
| Components (with reflection) | `app.register_component::<Health>()` |
| Asset types and loaders | `app.register_asset::<Theme>().register_loader(ThemeLoader)` |
| Render passes | `app.add_render_pass(RenderPhase::CellFx, MyPass::new())` |
| Glyphize modes | `app.register_glyphize_mode("shape_match", ...)` |
| UI widgets | `app.register_widget::<HealthBar>()` |
| Input contexts | `app.register_input_context("battle", bindings)` |
| Editor panels (feature `editor`) | `app.add_editor_panel(MyPanel)` |
| Console commands | `app.add_console_command("spawn", ...)` |

**Rule:** a plugin may only use registration APIs. It never reaches into another plugin's internals. Cross-plugin communication uses **events** (typed messages) and **resources**.

### 5.2 Two schedules

There are two distinct schedules with different timing guarantees.

| | **Sim schedule** | **Frame schedule** |
|---|---|---|
| Rate | Fixed (default 60 Hz, configurable per game) | Once per rendered frame (variable) |
| Determinism | **Required** | Not required |
| Contents | Gameplay: movement, combat, AI, rules, physics-lite | Input sampling, UI logic, camera smoothing, interpolation, cosmetic particles, audio triggers, hot reload |
| May read | Sim world, `SimInput`, sim RNG | Everything |
| May write | Sim world | Render-side/cosmetic state; **enqueues** commands for the sim (never mutates sim state directly) |

Sim stages (ordered):

```
SimStage::PreUpdate    // apply SimInput to input resources, advance tick counter
SimStage::Update       // game rules
SimStage::PostUpdate   // resolve collisions/spawns/despawns, emit events
SimStage::Cleanup      // end-of-tick bookkeeping, state hash (if enabled)
```

Frame stages (ordered):

```
FrameStage::First        // time, platform events, asset events, hot reload
FrameStage::Input        // raw input -> actions; produce ActionFrame for next tick(s)
FrameStage::SimDriver    // run 0..N sim ticks (fixed-timestep accumulator)
FrameStage::PreRender    // UI logic, camera smoothing, interpolation, cosmetic systems
FrameStage::Extract      // sim/frame state -> render world
FrameStage::Render       // build + submit render phases
FrameStage::Present      // present, frame pacing
FrameStage::Last         // housekeeping, screenshots, profiler flush
```

### 5.3 Main loop (pseudocode)

```rust
// Runs inside winit's event loop on the MAIN thread (required on macOS).
fn frame(app: &mut App) {
    app.run_frame_stage(First);

    // Fixed timestep with accumulator and a hard catch-up cap
    app.clock.accumulate(real_delta.min(MAX_FRAME_DELTA));
    app.run_frame_stage(Input);
    let mut steps = 0;
    while app.clock.can_step() && steps < MAX_SIM_STEPS_PER_FRAME {
        let input = app.input.take_action_frame_for_tick();   // recorded for replay
        app.sim.insert_input(input);
        app.run_sim_schedule();                               // deterministic
        app.clock.consume_step();
        steps += 1;
    }
    app.clock.alpha = app.clock.remaining / SIM_DT;           // interpolation factor 0..1

    app.run_frame_stage(PreRender);
    app.run_frame_stage(Extract);       // uses alpha to interpolate transforms
    app.run_frame_stage(Render);
    app.run_frame_stage(Present);
    app.run_frame_stage(Last);
}
```

Details:
- `MAX_FRAME_DELTA` (e.g. 250 ms) and `MAX_SIM_STEPS_PER_FRAME` (e.g. 5) prevent the spiral of death; excess time is discarded and a warning is logged.
- When the window is minimized or zero-sized, skip Render/Present but keep ticking the sim (configurable: pause on focus loss).
- **Headless runner:** same stages minus Platform/Render/Present, stepping the sim with a synthetic clock. Used by tests and the future server.

### 5.4 Threading model

- **v1: single-threaded** main loop for sim + render submission. wgpu command encoding is cheap relative to our workload.
- **Always off-main-thread:** asset loading/decoding (thread pool), audio (kira's own thread), file watching.
- **Designed for later:** the Extract stage is the seam where sim and render could be pipelined onto separate threads. Keep the render world a plain-data snapshot with no references into the sim world so this remains possible.
- macOS requires the event loop and window on the main thread. Never move them.

### 5.5 Events

Typed, double-buffered event queues per frame stage, provided by the ECS facade.

- **Sim events** (e.g. `EntityDied`, `DamageDealt`) are produced in sim and are part of deterministic behavior. They are also forwarded to presentation (audio, particles, UI) after the tick.
- **Frame events** (e.g. `WindowResized`, `AssetEvent`, `UiEvent`) are not deterministic.
- UI and presentation react to sim events but never feed back into sim except via enqueued **commands** (`SimCommand`), which are applied at the start of the next tick and are recorded in replays.

---

## 6. Simulation layer and determinism

### 6.1 Why

Deterministic sim gives: replay-based regression tests, bug reproduction from recorded inputs, headless CI of gameplay, desync detection, and a straight path to a server-authoritative design. The cost is discipline, cheapest at the start.

### 6.2 Determinism rules (enforced by review and tests)

1. **No wall-clock time** in sim. Time is `Tick` count only.
2. **No `HashMap`/`HashSet` iteration** in sim code where order matters. Use `IndexMap`, `BTreeMap`, or sort by `SimId`. Consider banning std `HashMap` in `gf_sim`/gameplay crates via clippy `disallowed_types`.
3. **All randomness via `SimRng`** streams (6.4). Never `thread_rng`.
4. **Math functions:** Rust `f32`/`f64` `+ - * /` and `sqrt` are IEEE-deterministic across x86_64 and aarch64 (Rust does not auto-fuse FMA or enable fast-math). But `sin`, `cos`, `exp`, `powf`, `atan2` etc. may call platform libm and **can differ across OS/CPU**. Use the `libm` crate (pure Rust) through `gf_core::dmath` for those in sim code. Alternatively use fixed-point for positions (decision below).
5. **Float vs fixed-point:** default decision: **sim positions in fixed-point integers** (e.g. `i32` sub-cell units) for anything that affects collision/logic; floats allowed for cosmetic and interpolation. Revisit only if it proves painful. **(Open item O3.)**
6. **ECS iteration order:** query iteration order is not a stable contract. Where order affects results, collect and sort by `SimId` first. Run the sim schedule **single-threaded** (or with explicitly ordered systems) in v1.
7. **No uninitialized/ASLR-dependent behavior:** never use pointer values or addresses for ordering or hashing.
8. **Sim uses its own copy of data** (e.g. balance tables loaded at start); asset hot reload must not alter sim data mid-run unless routed through a recorded command.
9. **Threading:** no parallel sim systems unless proven order-independent.
10. **No floating-point parsing or formatting in sim logic paths.**

### 6.3 Per-tick input: `SimInput`

```rust
pub struct SimInput {
    pub tick: Tick,
    pub actions: ActionFrame,          // discrete actions pressed/held/released + analog axes (quantized)
    pub commands: Vec<SimCommand>,     // UI/editor-originated commands for this tick
}
```

- Analog axes are **quantized** (e.g. to `i8`/`i16`) before entering sim so replays are exact.
- A **replay** is: initial state (or seed + scene id), engine/game version, and the ordered `Vec<SimInput>`.

### 6.4 Randomness

```rust
pub struct SimRng { /* PCG or xoshiro, seeded */ }

impl SimRng {
    pub fn from_seed(seed: u64) -> Self;
    /// Derive an independent stream by name so systems don't perturb each other's sequences.
    pub fn stream(&self, name: &str) -> SimRng;   // hash of (seed, name), stable hash (not std Hasher)
}
```

- One root seed per run, stored in the save/replay.
- Each system that needs randomness takes a named stream. Adding a new random system then does not change existing systems' outcomes (important for keeping old replays valid).
- Cosmetic code uses a separate `RenderRng`; never mixes with sim streams.

### 6.5 State hashing and desync detection

- `StateHash`: stable hash (e.g. FNV/xxhash with fixed seed) over registered sim components and resources, in a canonical order.
- Computed every N ticks (configurable; every tick in tests).
- Replays store hashes at checkpoints; replay playback asserts they match. This catches determinism bugs immediately.

### 6.6 Snapshots, saving, loading

- `trait SimSnapshot { fn save(&self, w: &mut dyn Write); fn load(r: &mut dyn Read) }` implemented via the reflection/serde path for registered components.
- Save files are **versioned binary** (see Section 11.4) containing: format version, game version, sim seed/RNG state, tick, world state, and a hash.
- The same snapshot mechanism powers **play-in-editor** (snapshot before play, restore on stop).
- Savegame migration: every component schema change that affects saves bumps a version and adds a migration function.

### 6.7 Reserved: networking readiness (no implementation in v1)

Constraints kept so networking stays possible:
- Sim is headless and deterministic (above).
- Every sim entity has a stable `SimId` (`u64`, allocated deterministically by the sim, never reused within a run).
- All sim-affecting input flows through `SimInput`.
- No sim code reads from rendering, UI, audio or window state.
- Presentation is a pure function of sim state plus cosmetic state.
- `gf_net` exists as an empty crate with docs describing the intended model: **server-authoritative**, clients send `SimInput`, server sends state snapshots/deltas, client-side prediction via re-simulation (requires snapshot + deterministic sim).

An MMO adds persistence, sharding, anti-cheat, interest management and operations. It is a separate project that this engine only keeps room for.

### 6.8 Time and gameplay pacing

- Default `SIM_HZ = 60`. Turn-based games may tick slower (e.g. 30) or run logic only on actions; the tick remains the unit of time.
- Visual animation timings use **frame time** (cosmetic), not ticks, unless they gate gameplay.
- Provide `SimTimeScale` for pause/slow-mo implemented as skipping or repeating sim ticks, never altering `dt`.

---

## 7. 2.5D world model

### 7.1 Coordinate system and projection

World space (sim, fixed-point): `x` right, `y` forward/depth along the ground plane, `z` up.

A fixed-angle projection maps world to screen (in "world pixels" before glyphization):

```
screen_x =  (x - cam_x) * ppu
screen_y = -((y - cam_y) * k_depth + (z - cam_z) * k_height) * ppu
depth    =  y * a + z * b   // used for sorting and G-buffer depth
```

```rust
pub struct Projection25 {
    pub pixels_per_unit: f32,   // ppu
    pub k_depth: f32,           // how much ground-plane depth compresses vertically (e.g. 0.5 for classic oblique)
    pub k_height: f32,          // vertical scale of height (e.g. 1.0)
    pub depth_a: f32,
    pub depth_b: f32,
}
```

Presets: `top_down` (k_depth=1, k_height=0), `oblique` (k_depth≈0.5, k_height≈1), `side_on` (k_depth=0, k_height=1; layers parallax by depth), `isometric_like`. Games choose one; the engine supports all via the same struct.

A rotation-like preset — `k_depth = sin p`, `k_height = cos p`,
`depth_a = cos p`, `depth_b = −sin p` — reproduces an ARPG pitch at yaw 0 with
no projection change (ADR 0009): at 52° that is `(0.788, 0.616, 0.616,
−0.788)`, a true rotation (determinant −1). A non-zero yaw is not in the
struct; adding one is the conditional slice of ADR 0009 D2.

### 7.2 Scene structure

A **Scene** is a collection of:

| Element | Description |
|---------|-------------|
| **Layer stack** | Ordered 2.5D layers (see 7.3), each with a depth offset and parallax factor |
| **Entities** | ECS entities with components (transform, sprite, mesh, collider, light, gameplay data) |
| **Meshes** | Fixed-angle mesh entities (`Mesh25`), drawn by `MeshPass` with depth testing against a hardware depth attachment seeded from the scene pass's depth target (ADR 0009) |
| **Lights** | `Light25` entities (ambient, point, directional; spot-like is deferred) with position including height; the ambient has a two-tone sky and ground, and a key light's direction is the `Orientation25` of its entity (ADR 0009) |
| **Camera** | `Camera25` with position, zoom, bounds, follow target, smoothing |
| **Environment** | Ambient color, fog/haze, sky/background layer, global material animation params |
| **Metadata** | Name, version, referenced assets, spawn points |

Scenes are authored as RON (human-editable, diffable) and compiled to binary for release (Section 11).

### 7.3 Layer types (the content model)

Four source types produce the data the scene pass renders into the G-buffer. All carry **material information**, not just color, because glyph selection depends on materials.

1. **Painted layers ("billboards with depth")**
   - Per-layer texture set: `albedo` (RGBA), `normal` (tangent/world normal), `depth` (height or per-pixel depth), `material_id` (index map), optional `emissive`.
   - Authored via pre-rendered 3D (e.g. Blender passes), painted art, or generated.
   - This is how a photographic scene like the waterfall reference is produced.

2. **Tile layers with height**
   - Tileset atlas with per-tile `albedo`, `normal`, `height`, `material_id`.
   - Tilemap data: `grid[x,y] -> tile_id`, optional per-cell `height_offset`.
   - Rendered as chunked quads (instanced) with height affecting projected position and depth.
   - Chunking (e.g. 32x32 tiles) for culling and fast updates.

3. **Sprites and actors**
   - Sprite sheet frames with `albedo`, optional `normal`, `material_id` (single value or map), `emissive`.
   - Anchored in world space; depth derived from `y`/`z`, optionally per-pixel depth for tall objects.
   - Animation clips (frame sequences, timing) are assets.

4. **Meshes (fixed-angle, ADR 0009)**
   - Static or per-frame posed triangle meshes (`Mesh25`): vertex position, normal, vertex colour, optional emissive; one material id per mesh.
   - Authored procedurally in game code first; a `.glyphmesh` format with an offline glTF import comes later (the tool owns the `gltf` crate, never the runtime).
   - Drawn by `MeshPass` into the same six G-buffer targets (the shadow target cleared to white), with depth testing against a hardware depth attachment seeded from the scene pass's `R32Float` depth target; they sort against tiles and painted layers by the same `dy·depth_a + dz·depth_b` value.
   - Animation is a vertex-shader wiggle plus per-part transforms; skeletal animation stays a non-goal.

Plus **procedural/animated materials** evaluated in the scene pass shader (water flow, foliage sway, fire flicker), driven by uniform parameters and flow-map textures. These are shader snippets registered by plugins (Section 8.5).

### 7.4 Lighting (2.5D)

- Light types: ambient, directional (fixed direction, e.g. sun), point (position with height, radius, falloff), optional spot.
  - **Built:** ambient, point and directional (ADR 0009, M13f2a). A directional light has no place and no falloff: its direction is the `Orientation25` of its entity (yaw = azimuth from straight ahead, pitch = elevation), and the first key light of the order of the identities is the one that is used. **Still deferred:** spot.
  - The ambient is **two-tone**: the sky's colour for a surface that faces up and the ground's for one that faces down, mixed by `n.z·0.5+0.5` (the `ground_colour` of `Light25`). A light that says no ground colour is flat, which is the behaviour of the older scenes.
- Shading model: Lambert using the normal map, plus emissive, plus ambient. No PBR. Optional rim light for readability.
- Shadows: **baked in the painted layers** (built: the shadow map of a texture set is a target of the G-buffer, and the lighting pass multiplies the light of a pixel by it). A tile layer says nothing about its shadow, and the target is one for it. **Still deferred:** height-field shadow marching for the tile layers, which would need the height field of the tiles in the lighting pass.
- Output: `lit_color` HDR (RGBA16F), emissive written separately for the glow pass.
- Lighting runs in screen space over the G-buffer (one fullscreen pass, loop over a bounded light list per tile/cell).

### 7.5 Camera

```rust
pub struct Camera25 {
    pub position: Vec2Fx,           // sim-owned for gameplay camera targets
    pub zoom: f32,                  // cosmetic; quantized steps recommended
    pub bounds: Option<Rect>,
    pub follow: Option<SimId>,
    pub smoothing: f32,             // cosmetic (frame stage)
    pub snap: CameraSnap,           // None | ToCell | ToPixel
}
```

**Important visual consideration, camera and glyph "swimming":** the cell grid is fixed to the screen. If the camera pans by sub-cell amounts, the underlying image moves smoothly but the *chosen glyphs* re-evaluate every frame, which can look like shimmering. Options exposed as a setting:
- `CameraSnap::ToCell`: move in whole-cell steps (crisp retro look, slightly steppy).
- `CameraSnap::None`: smooth motion, relies on temporal stability in glyphize (Section 9.6) to limit shimmer.
- Hybrid: smooth camera, but G-buffer origin quantized to a fraction of a cell (e.g. 1/4), trading smoothness for stability.

This is a **look decision** to be tuned in spike S1; keep it a runtime setting.

### 7.6 Gameplay-facing world features (scope guard)

v1 includes only what the vertical slice needs: grid or free movement on the ground plane, simple collision (AABB / tile blocking), triggers, spawn points, and entity interactions. A physics engine is out of scope. Collision lives in `gf_world` and is deterministic (fixed-point).

### 7.7 Picking and entity IDs

The scene pass writes an `entity_id` (u32 `SimId` low bits or a render-world handle) into a G-buffer target. The picking pass reads back a single pixel/cell on demand (editor selection, in-game cursor targeting). This is cheap and gives the editor click-to-select for free.

---

## 8. Rendering architecture

### 8.1 Pipeline overview

```
 SIM WORLD ──extract──▶ RENDER WORLD
                            │
        ┌───────────────────┴─────────────────────────────────────────┐
        │ PHASE 1  Scene       : layers/tiles/sprites ─▶ G-BUFFER        │
        │          Depth seed  : the G-BUFFER depth ─▶ hardware depth    │
        │          Meshes      : models ─▶ the same G-BUFFER, with       │
        │                        depth testing against the seed (ADR     │
        │                        0009)                                   │
        │ PHASE 2  Lighting    : G-BUFFER + lights ─▶ LIT COLOR (HDR)      │
        │          Water (ADR 0009): shades what is below the surface ─▶   │
        │          visibility + glint                                  │
        │ PHASE 3  Glyphize    : LIT/G-BUFFER ─▶ WORLD CELL BUFFER     │
        │ PHASE 4  CellFx      : cell-space effects (compute)          │
        │ PHASE 5  Glow        : emissive/bright cells ─▶ glow texture │
        │ PHASE 6  Composite   : world cells ─▶ pixels, + glow, + FX   │
        │ PHASE 7  UiLayer     : game UI cell buffer ─▶ pixels (on top)│
        │ PHASE 8  PostFinal   : optional CRT/vignette (never on UI    │
        │                        unless the theme asks)                │
        │ PHASE 9  EditorOverlay (editor only) ─▶ present              │
        └──────────────────────────────────────────────────────────────┘
```

Key ordering rule (readability): **glow and distortion effects are applied before the UI layer is composited.** UI text is drawn crisp on top, with opaque or scrimmed backplates.

### 8.2 Render phases and the pass registry

Instead of a fully general render graph in v1, use **ordered phases + declared resources**:

```rust
pub enum RenderPhase { Scene, Lighting, Glyphize, CellFx, Glow, Composite, UiLayer, PostFinal, EditorOverlay }

pub trait RenderPass: Send + Sync {
    fn name(&self) -> &'static str;
    /// Declare what named resources this pass reads and writes.
    fn resources(&self) -> PassResources;
    /// Create/refresh GPU objects when settings/size/assets change.
    fn prepare(&mut self, ctx: &mut PrepareCtx);
    /// Record GPU commands.
    fn record(&self, ctx: &mut RecordCtx, encoder: &mut wgpu::CommandEncoder);
}

app.add_render_pass(RenderPhase::CellFx, WaveDistortPass::new())
   .after("glyphize").before("glow");   // ordering constraints within/between phases
```

- Passes in a phase run in declared order (topological sort over `before/after`). Cycles are a startup error.
- `PassResources` lists named slots (`"gbuffer.albedo"`, `"cells.world"`, `"glow"`...). The scheduler validates that every read has a prior write and manages **transient texture pooling** (reuse of same-size/format textures between non-overlapping passes).
- Upgrade path: this can grow into a full render graph later without changing pass authors' code much, since passes already declare resources.

### 8.3 GPU resources and formats

| Resource | Format | Notes |
|----------|--------|-------|
| `gbuffer.albedo` | `Rgba8UnormSrgb` | base color, alpha for coverage |
| `gbuffer.normal` | `Rgba8Unorm` (xyz encoded, w spare) or `Rg16Float` octahedral | decide in spike S1 |
| `gbuffer.depth` | `R32Float` (color attachment) plus hardware depth if needed | sorting + effects (fog, DOF-like fade) |
| `gbuffer.material` | `R16Uint` | material ID index into material table |
| `gbuffer.emissive` | `Rgba16Float` or `Rg11b10Ufloat` | glow source |
| `gbuffer.shadow` | `R8Unorm` | how much of the light reaches a pixel: what the baked shadow map of a painted layer says, and one for a surface that says nothing (7.4) |
| `gbuffer.depth` (hardware) | `Depth32Float` | the depth the meshes test against: the G-buffer's `R32Float` sort key remapped into it by the depth-seed pass, and the number a model writes to its clip z (ADR 0009, D6) |
| `water.visibility` | `Rg8Unorm` | per-pixel visibility and glint, written by the water post pass (ADR 0009) over the whole picture, read by glyphize (M13g); a scene with no body of water has no target at all, which the glyphize reads as fully visible |
| `gbuffer.entity` | `R32Uint` | picking (feature `pick`) |
| `lit` | `Rgba16Float` | HDR lit color |
| `cells.world` | storage buffer of `GpuCell` | glyphize output |
| `cells.world.prev` | storage buffer | previous frame for temporal stability |
| `cells.ui` | storage buffer of `GpuCell` | uploaded from CPU (UI changes rarely) |
| `glyph.atlas.*` | `R8Unorm` array or atlas texture per layer cell size | coverage |
| `glyph.desc` | storage buffer of `GlyphDesc` | shape descriptors for matching |
| `material.table` | storage buffer of `GpuMaterial` | per-material glyphize rules |
| `glow.*` | `Rgba16Float` mip chain | bloom-style blur |
| `frame` | surface format (sRGB) | final |

### 8.4 The cell structure

```rust
// gf_cellgrid, CPU representation (also mirrored in WGSL; keep layout in ONE place + a test)
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct GpuCell {
    pub glyph: u32,   // atlas index; 0 = empty/space
    pub fg: u32,      // RGBA8 packed (linear or sRGB, decide once and document)
    pub bg: u32,      // RGBA8 packed
    pub flags: u32,   // bit 0 BOLD-ish (use alt atlas), 1 GLOW, 2 WIDE_LEAD, 3 WIDE_CONT,
                      // 4 PROTECTED (exempt from fx), 5 BLINK, 6 INVERT, 8..15 fx_param, 16..31 reserved
}
```

16 bytes per cell. At 480x135 cells = 64,800 cells = ~1 MB. Trivial to upload (UI) or write on GPU (world).

**Layout test:** a unit test asserts `size_of::<GpuCell>() == 16`, field offsets, and that a golden WGSL struct string matches (generated from one source) to prevent CPU/GPU drift.

#### 8.4.1 The meshes, and the depth they sort by (ADR 0009)

The scene pass draws the tiles, the sprites and the painted layers in the
painter's order, and the G-buffer's `R32Float` depth is a **colour** target
that nothing tests against. A fixed-angle model cannot be painter-sorted —
it is three-dimensional, and its depth varies across it — so it sorts by
the same value the tiles write, tested against a hardware depth attachment.

The pass works in three steps, and the order is the whole point:

1. the scene pass writes the six targets of the G-buffer, as it always
   has, and the painter's order is still the only depth there is;
2. the **depth seed** remaps that depth into a `Depth32Float` attachment:
   a pixel is the sort key over the far plane, and a pixel that nothing
   drew is the far end of the depth. The seed is a pass of its own because
   it *reads* the G-buffer's depth while the mesh pass *writes* it, and
   the same texture cannot be both a sampled binding and a writable
   attachment in one pass;
3. the **meshes** draw into the six targets, which are **loaded** and not
   cleared — a clear would wipe the baked shadow of the painted layers —
   and against the seeded attachment.

The one number the sort depends on is the far plane, and it is one uniform
that both passes read, or the two sides disagree by a constant. The mesh
vertex stage writes `clamp(key / far, 0, 1)` to the clip z and the raw key
to the depth target; the seed writes `key / far`, and `1` for a pixel that
nothing drew.

A pixel that nothing drew holds a key of zero, which is the camera plane
and the same value as a surface standing exactly at the camera: the alpha
of the albedo is what tells them apart, because a surface writes one and
nothing writes zero. A depth that is negative — a surface above the camera
at the camera's own ground line, which the oblique projection shows — is
nearer than everything, and clamps to the near end on both sides.

A model of a mesh that is not loaded is not drawn, with one warning for
it, not one every frame; a mesh that does not validate is the placeholder
cube of the loader. Both are the fail-soft rule (1.4, 1.5).

#### 8.4.2 The water, and how it knows where it is (ADR 0009, M13f)

The water is not a surface that is drawn and blended: the G-buffer is
opaque, so a body of water is a **post pass** over it (ADR 0009, D5). The
`WaterBody` component carries the level of the surface and the region; the
pass shades what is below it. A lake bed is authored *below* the level
(`level: 128` is half a unit above the ground of `games/fisch`), and the
bank is at the level, so the water is a property of the ground and not a
second surface drawn over it.

The one thing the G-buffer does not say is **which pixels are over the
water**: the pixels of a fish above the lake are a fish, not a lake. The
answer is a **mask** — one texel per tile of the layer the body sits on,
built each frame by `build_scene` from the tiles whose tileset material is
the one the body names (`WaterBody::tile_material`), and uploaded as an
`R8Unorm` texture. A body that names no material is water over the whole
of the layer it sits on. The mask follows the tiles, which is what lets
the editor paint a lake and see the water follow.

The pass (`gf_render::water`, `water.wgsl`) runs after the lighting and
rebuilds the world position of every pixel from the depth, the inverse of
the projection (`unproject_at`, the formula `lighting.wgsl` has). A pixel
is underwater when the place of the surface it shows is inside the mask
and below the level; the ray runs along `(k_height, -k_depth)`, so the
**path** through the water is the drop divided by the depth part of that
direction:

```
path  = (level - z) * length(k_depth, k_height) / k_depth
tA    = (1 - e^(-kA * path)) * exemption      // the absorption
vis   = e^(-kV * path)                        // the visibility
```

`tA` mixes the lit colour toward the water's own and `vis` goes to the
`water.visibility` target (`Rg8Unorm`) for the glyphize to fade the glyphs
with the depth (M13g); a scene with no body of water makes no target at
all, and the glyphize reads that as fully visible. The
settings are a resource of the world (`gf_world::settings::WaterSettings`,
a `*.water.ron` file), the way the graphics settings are: `kA`, `kV`, the
water colour, and the per-material **exemption** — the fish of the fisch
plan takes 45 % of the absorption, so a model stays readable at depth.

The mask is sampled at the place of the surface the pixel shows, not at
where the ray crosses the surface of the water: the mockup tests the
crossing point, which is the same thing over a lake of many units and is
not over a lake of one-unit tiles.

The CPU side of the two formulas (`water_path`, `water_terms`) is public
and unit-tested, and the device test holds the shader to it — the same
arrangement as `lighting.rs` and its `shade`.

### 8.5 Material shaders (animated materials in the scene pass)

Plugins can register shader snippets for procedural materials:

```rust
app.register_scene_material(SceneMaterial {
    id: "water_flow",
    wgsl: include_str!("water_flow.wgsl"),   // exposes fn shade(in: MatIn) -> MatOut
    params: WaterParams::default(),
});
```

Materials write into the same G-buffer outputs (albedo, normal, emissive, material ID). This is how animated water, foliage sway and fire work without CPU per-pixel code.

**Status: not built (M11 deferred it).** The scene pass has no hook for a
registered snippet yet: the fragment stage writes the G-buffer from the
maps of a surface and nothing else. What it takes, when it is built: a
`SceneMaterials` registry in `gf_render` (the id, the snippet, the params),
the scene shader composed from the registered snippets at pipeline-build
time (the snippet defines `fn shade_<id>(surface: SceneSurface) ->
SceneSurface`, and a generated switch dispatches on the material id), a
uniform buffer of the params of the materials, and the fail-soft path: a
snippet that does not validate keeps the pipeline without the materials,
with one warning. The composition has to be part of the pipeline cache key.

### 8.6 Layers and presentation

Each render layer is an independent grid:

```rust
pub struct CellLayerDesc {
    pub name: &'static str,           // "world", "ui", "overlay"
    pub cell_px: UVec2,               // cell size in physical pixels (e.g. 6x12 world, 10x20 ui)
    pub grid: GridSizing,             // Fill(window) | Fixed(cols, rows) | FitWithMinCols(n)
    pub glyph_set: GlyphSetId,
    pub blend: LayerBlend,            // Opaque | Alpha | Additive
    pub effects: LayerFxMask,         // which fx apply (glow, distortion, post)
    pub protected: bool,              // true for UI: excluded from CellFx/glow/post unless theme opts in
    pub snap_origin: bool,            // snap to integer cell origin
}
```

Presentation of one layer is a **single fullscreen draw**:

- Vertex stage: one oversized triangle.
- Fragment stage: from pixel position compute `cell = floor(px / cell_px)`, `local = px % cell_px`; fetch `GpuCell` from the storage buffer; sample glyph coverage from the atlas at `(glyph, local)`; output `mix(bg, fg, coverage)`.
- This avoids per-cell geometry and scales with pixels, not cells.

**Free glyph sprites (sub-cell positioned glyphs).** The grid quantizes positions to cells, which is wrong for smooth particles and sparkles. Provide a second path: an instanced-quad pass drawing individual glyphs at float pixel positions (particles, floating damage numbers, sparkles like the reference's ✦ highlights), composited with the layer. Particles are cosmetic (render-side).

### 8.7 DPI, sizing, and grid dimensions

- `cell_px` is in **physical pixels**. On Retina/hi-DPI the physical size doubles; a layer config may specify cell size in **logical points** and multiply by `scale_factor` (rounded to integer where possible).
- Grid dimensions = `floor(window_physical / cell_px)`. Remainder pixels become a border (centered) or are absorbed by stretching cell width by a tiny factor (setting).
- Approximate world-layer sizes at 1920x1080 physical: cell 8x16 px -> 240x67 (~16k cells); 6x12 -> 320x90 (~29k); 4x8 -> 480x135 (~65k). All are well within GPU budget.
- **Minimum readable cell size** per layer is configurable. UI layer enforces a floor and scales up on small/hi-DPI windows.
- Resize: recreate G-buffer/cell buffers, reset temporal history (`cells.world.prev`), keep atlas.

### 8.8 Effects catalog (all optional, all parameterized)

| Effect | Space | Notes |
|--------|-------|-------|
| **Glow/bloom** | Pixel (on composite) | Source: `GLOW` flag cells + emissive; blurred mip chain; strength setting; **excluded from protected layers** |
| **Cell wave/distortion** | Cell (compute) | Offsets glyph lookup (heat haze, water ripples) |
| **Matrix/digital rain, dissolve, glitch transitions** | Cell (compute) | Driven by transition params |
| **Screen shake** | Presentation | Applies sub-cell pixel offset to world layer |
| **Particles as glyphs** | Free-glyph pass | CPU-simulated cosmetic, instanced draw |
| **CRT: curvature, scanlines, chromatic aberration, noise** | Pixel (PostFinal) | Off by default; per-layer opt-in |
| **Vignette / fog / depth fade** | Lit color or pixel | Use `gbuffer.depth` |
| **Color grading (LUT)** | Pixel | Optional |

Every effect has a settings struct exposed through a `GraphicsSettings` resource with an in-game accessibility menu: **glow strength, effect intensity, CRT on/off, reduce motion, high-contrast UI, minimum cell size.**

### 8.9 Pipeline, shader and device management

- **Pipeline cache** keyed by descriptor hash; pipelines created lazily, warmed up on scene load.
- **WGSL source loading:** from disk in dev (hot reload), embedded in release. A small preprocessor supports `#include "file.wgsl"` (or adopt `naga_oil` **[VERIFY]** if it fits).
- **Validation:** every shader is parsed/validated with `naga` at load; failures are reported with file/line to the console and the **previous working pipeline stays active** (fail-soft).
- **Surface lifecycle:** handle `SurfaceError::{Lost, Outdated}` by reconfiguring; handle zero-size (minimize) by skipping rendering.
- **Device lost:** log, attempt to recreate device and all GPU resources from CPU-side descriptors; if impossible, show an error dialog and exit cleanly. Keep CPU-side copies (or regenerable data) of all GPU resources to make recreation possible.
- **Present modes:** vsync (`Fifo`) default; option for `Mailbox`/`Immediate` when supported; frame limiter setting.
- **Color management:** pick one convention and document it: surface sRGB; fg/bg stored sRGB-encoded in `GpuCell` (artist-friendly); blending/glow computed in linear in shaders.
- **GPU profiling:** timestamp queries per phase/pass (when the adapter supports them), exposed to the profiler panel. Fallback to CPU timing.
- **Adapter selection:** prefer high-performance adapter; allow override via config/CLI; log adapter name, backend, limits at startup (essential for support).

### 8.10 Extract: sim to render world

The Extract stage copies only what rendering needs:

```rust
pub struct RenderWorld {
    pub camera: ExtractedCamera,
    pub tile_chunks: Vec<ExtractedChunk>,       // visible chunks only
    pub sprites: Vec<ExtractedSprite>,          // sorted by depth, with interpolated transforms
    pub lights: Vec<ExtractedLight>,
    pub free_glyphs: Vec<FreeGlyph>,            // particles, floating text
    pub ui_layer: Option<CellBuffer>,           // from gf_ui
    pub settings: GraphicsSettings,
    pub frame: FrameInfo,                       // time, alpha, frame index
}
```

- Plain owned data, no references into the sim world.
- Transforms interpolated using `alpha` between previous and current sim state (store prev transform in a component).
- Culling happens here (camera rect against chunk/sprite bounds).

### 8.11 Offscreen/headless rendering

`gf_gpu` supports a **headless context** (no surface). `gf_render` can render a frame to an offscreen texture and read back either pixels or the **cell buffer**. This enables: golden tests, screenshot tooling, the editor's scene-view texture, and an in-game photo mode.

---

## 9. Glyphize: the core algorithm

This is the engine's signature feature and its main technical risk. It is specified in layers of increasing quality so a simple version ships first.

### 9.1 Inputs and outputs

- **Inputs (per frame):** `lit` (HDR color), `gbuffer.normal`, `gbuffer.depth`, `gbuffer.material`, `gbuffer.emissive`, material table, glyph atlas descriptors, previous cell buffer, `GlyphizeSettings`.
- **Output:** `cells.world`, one `GpuCell` per cell.
- **Dispatch:** compute shader, one thread per cell, workgroup 8x8.

Each cell covers an `N x M` block of G-buffer pixels. The G-buffer is rendered at `cell_px * supersample` resolution (supersample typically 1 or 2) so each cell can sample several texels.

### 9.2 Per-cell statistics

For each cell, sample its texel block (e.g. 8x16 or 16x32 texels with supersample 2) and compute:

- `avg_color` (linear), `avg_luma`
- `luma_min/max` (local contrast)
- `edge_vec`: gradient direction/magnitude from Sobel over luma, **depth** and **material ID boundaries** (material edges and depth discontinuities give crisp silhouettes)
- `dominant_material`: mode of material IDs in the block (with a weight for the center)
- `emissive_avg`
- `coverage` (alpha-weighted)

### 9.3 Selection modes

Selectable per material (and a global default). All three produce a glyph index; color rules are shared (9.4).

**Mode A: Ramp (cheapest)**
`glyph = ramp[ floor(luma_adjusted * (len-1)) ]` using the material's ordered ramp (e.g. ` .:-=+*#%@`). Optional ordered/blue-noise dithering of `luma` before indexing for smoother gradients.

**Mode B: Edge-aware ramp**
If `edge_strength > threshold`, choose from the material's **edge glyph set** by orientation bucket (`| / - \` for 4 or 8 buckets), else use the ramp. Gives line-art silhouettes against depth/material edges.

**Mode C: Shape matching (highest quality)**
Each glyph has a precomputed **descriptor** `GlyphDesc` (baked by `gf_fontbake`): a coverage grid downsampled to e.g. `4x8` values (32 floats; or packed `u8`), mean coverage, and orientation features. For each cell, downsample the block's luma to the same grid and pick the glyph in the material's **candidate list** minimizing weighted squared error (`mean`, `shape`, `edge` terms). Cost: `cells x candidates x descriptor size`. Example: 65k cells x 64 candidates x 32 = ~133M MAD per frame: trivial for a modern GPU, fine for integrated GPUs. Candidate lists per material keep it bounded.

Weights are per-material parameters (data):

```ron
// assets/materials/water.glyphmat.ron  (v1 shape; see docs/formats/glyph_material.md)
(
    version: 1,
    id: "water",
    mode: ShapeMatch,
    ramp: " .:~oO@",
    edge_glyphs: "|/-\\",
    candidates: "oO0|'.~:*✦",
    edge_overlay: true,
    color: (
        fg: FromScene(boost: 1.1, saturate: 1.0),
        bg: Darken(0.15),
        palette: None,
    ),
    glow: 0.4,
    weights: (mean: 1.0, shape: 0.6, edge: 0.8),
)
```

### 9.4 Color rules

- `fg`: scene color (optionally boosted/saturated/palette-quantized) so the glyph carries the color; brightness mostly comes from glyph density **and** color value together.
- `bg`: darkened scene color, flat color, or transparent (shows layer beneath). Dark backgrounds make glyphs pop; light cell coverage can instead be conveyed purely by `bg` for large smooth areas (a "block" mode using `█▓▒░`).
- **Palette quantization (optional):** snap `fg/bg` to a limited palette (retro look), with optional ordered dithering.
- **Material-driven overrides:** e.g. text-like grass (`"` `'` `,`), or per-material tinting.
- Output color in `GpuCell` is the final sRGB value; glow strength is carried in `flags`/`fx_param`.

### 9.5 Material-specific behavior (from the reference video)

| Material | Glyph behavior |
|----------|----------------|
| Water spray / foam | rings `o O 0`, vertical `|`, sparkles; high-contrast, bright fg |
| Ground / grass | dense fine glyphs, low contrast, blue-green tint |
| Stone / dark rock | block glyphs `▓▒░` or dense `#%@`, low brightness |
| Architecture / buildings | pixel-block glyphs with text runs on lit faces |
| Highlights | sparkle glyphs `✦ * +` driven by emissive threshold |
| Sky/mist | sparse light glyphs `. ·` with soft color |

These are **data**, not code: each row is one `GlyphMaterial` file.

### 9.6 Temporal stability

Static frames must be stable, and motion must not "boil".

1. **Hysteresis:** keep `prev_glyph` for a cell unless the new best score beats it by more than `switch_threshold` (a setting). Prevents flicker on near-ties.
2. **World-anchored dithering:** if dithering is on, anchor the noise pattern to **world/texel coordinates** rather than screen cells so patterns stick to surfaces as the camera moves.
3. **Motion gating:** compute per-cell change magnitude (color/depth/material delta vs previous frame). Only allow glyph changes when the change exceeds a threshold, except on the first frame after a scene change or resize.
4. **Camera snapping options** (Section 7.5).
5. **Per-material stability factor:** water/sparks may boil on purpose; stone should be rock-steady.
6. Expose all as settings in the Glyphize Tuner panel (Section 13.5) with live preview.

### 9.7 CPU reference implementation

`gf_cellgrid::reference_glyphize(inputs, settings) -> CellBuffer` implements modes A, B and C in plain Rust, bit-for-bit mirroring the WGSL logic (same constants, same tie-break rules, same fixed iteration order). Uses:
- Test oracle: render a small known G-buffer (synthetic gradients, shapes, material boundaries), run GPU, read back the cell buffer, compare to the CPU result. Allow a documented tolerance (e.g. >=99.5% identical glyphs; mismatches only on exact-tie cells).
- Tuning and screenshots without GPU.
- Documentation of intent: the WGSL is the optimized version of this.

### 9.8 Performance targets (initial)

| Target | Budget |
|--------|--------|
| 1080p, ~30k cells, shape-match, laptop iGPU | Glyphize pass <= 1.5 ms |
| Full frame (scene + lighting + glyphize + fx + composite + ui) | <= 8 ms on iGPU (leaves headroom for 60 fps = 16.6 ms) |
| Steam Deck-class GPU | 60 fps at native 1280x800 with default effects |

Verify in spike S2; adjust grid density defaults accordingly.

### 9.9 Glyph sets and the font atlas

- **Glyph set asset:** list of Unicode code points (ranges + explicit), grouped with tags (`ramp:dense`, `edge:diag`, `box:single`, `block:shade`, `sparkle`), plus per-set fallback glyph.
- **Atlas baking (`gf_fontbake`):** rasterize each glyph from bundled fonts at each configured **cell size** into a coverage atlas (`R8`). Use a rasterizer crate such as `fontdue` or `ab_glyph` **[VERIFY]**, pack with `etagere` or a similar packer. Output: atlas image(s) + `GlyphTable` (char -> index, metrics) + `GlyphDesc` buffer. Bake offline into assets; the runtime does not rasterize fonts.
- **Fonts:** bundle only fonts with licenses permitting redistribution. Never depend on system fonts. Pick a monospaced font with strong Unicode coverage (box drawing, block elements, braille, geometric shapes) and Cyrillic/Latin-extended support; a second font can be merged for symbols. Record font licenses in `assets/fonts/LICENSES.md`.
- **Wide characters:** CJK/full-width glyphs occupy two cells (`WIDE_LEAD` + `WIDE_CONT` flags). Use `unicode-width` to measure. Plan for it in the UI text layout even if v1 ships Latin/Cyrillic only.
- **Per-layer atlases:** world and UI layers have different cell sizes, so each has its own atlas bake (or a vector/SDF mode that scales; see D15).
- **Missing glyphs:** render the set's fallback glyph and log once per code point.

---

## 10. Game UI toolkit (ASCII)

Scope: **in-game** UI only (menus, dialogs, HUD, inventory, battle UI). The editor does not use it.

### 10.1 Model

- **Retained widget tree** with a declarative builder API in Rust, plus optional RON layout files for hot-reloadable screens.
- Operates in **cell units** (integers). It outputs a `CellBuffer` for the UI layer; it does not touch the GPU.
- Runs in the **frame schedule** (variable rate). It reads sim state through resources/events and emits `UiEvent`s. Game systems turn those into `SimCommand`s (deterministic path).

```rust
// sketch
let screen = ui::column()
    .gap(1)
    .child(ui::panel("Party").border(Border::Double).child(
        ui::list(party.iter().map(|m| ui::row().child(ui::label(&m.name)).child(ui::bar(m.hp, m.max_hp))))
    ))
    .child(ui::menu(["Attack", "Item", "Defend"]).on_select(|i| UiEvent::Menu(i)));
```

### 10.2 Widget set (v1)

| Widget | Notes |
|--------|-------|
| `Panel` | border styles, title, padding, opaque/scrim backplate, optional drop shadow cells |
| `Label` / `RichText` | color spans, bold via alt atlas, **typewriter reveal**, wrapping, alignment, wide-char aware |
| `Menu` / `List` | vertical/horizontal, wrap, scroll, selection marker glyphs, disabled items |
| `Button` | focusable, activation animation |
| `Bar` | progress/health bars using block glyphs (`▏▎▍▌▋▊▉█`) with sub-cell resolution |
| `Tabs` | |
| `Grid` | inventory-style cell grids |
| `Dialog` / `Modal` | focus trap, input context push |
| `TextInput` | IME-aware later; v1 basic |
| `Tooltip` | anchored, auto-flip near edges |
| `Scroll` | scrollbar glyphs |
| `Image/Art` | static glyph art block (authored `.glyphart` asset) |
| `Spacer`, `Divider` | |

### 10.3 Layout

- Flex-like model: `Row`/`Column`, `gap`, `padding`, `align`, `justify`, size modes `Fixed(n) | Fill(weight) | Content | Percent(p)`, min/max.
- **Decision D14:** evaluate **taffy** (flexbox/grid in Rust, with rounding) versus a small custom integer layout. Criteria: correct integer rounding, no 1-cell jitter on resize, cost of text measurement callbacks, hot-reload friendliness. Resolve in spike S4.
- Text measurement uses `unicode-width` (and segmentation via `unicode-segmentation`) so wide characters and combining marks are handled.

### 10.4 Styling and themes

```ron
// assets/themes/neon.theme.ron (sketch)
Theme(
    version: 1,
    palette: { "bg": "#05070d", "fg": "#c9d1d9", "accent": "#39d0ff", "warn": "#ffb454", "danger": "#ff5c5c" },
    box_styles: {
        "single":  BoxStyle(tl:"┌", tr:"┐", bl:"└", br:"┘", h:"─", v:"│"),
        "double":  BoxStyle(tl:"╔", tr:"╗", bl:"╚", br:"╝", h:"═", v:"║"),
        "rounded": BoxStyle(tl:"╭", tr:"╮", bl:"╰", br:"╯", h:"─", v:"│"),
        "ascii":   BoxStyle(tl:"+", tr:"+", bl:"+", br:"+", h:"-", v:"|"),
    },
    selection_marker: ">",
    widgets: { "panel": PanelStyle(border: "double", backplate: Opaque("bg"), title_color: "accent"), /* ... */ },
    fallback_ascii: true,       // if font lacks glyphs, use the "ascii" box style
)
```

- Themes are assets; switching themes at runtime is supported.
- **Accessibility variants:** `high_contrast` theme variant, `large_cells` setting (UI layer bigger cell size), `reduce_motion` (disables typewriter/transition animation).

### 10.5 Focus navigation (controller-first)

- Every interactive widget participates in a **focus graph** built from layout geometry (nearest in direction) with explicit overrides.
- Actions: `ui.up/down/left/right/confirm/cancel/tab_next/tab_prev`, mapped by `gf_input` contexts.
- Mouse is supported as an equal input: hover sets focus, click activates.
- **Prompt display:** the UI asks `gf_input` for the active device and renders only that device's prompts (fixes the "keyboard and gamepad hints both shown" clutter reported for the reference game). Prompt glyph names come from a per-device table (RON).

### 10.6 UI animation

- Transition primitives: typewriter, wipe, dissolve (random cell reveal), glitch, slide (whole-cell steps), blink, pulse.
- Animation state lives in the UI tree (cosmetic, frame-time driven). Respect `reduce_motion`.

### 10.7 Readability guarantees

- UI layer is `protected: true` (excluded from glow, distortion, CRT unless theme opts in).
- `Panel` backplate modes: `Opaque`, `Scrim(alpha)` (dims whatever is below), `Clear` (only borders and text; discouraged).
- A **contrast checker** (editor tool, Section 13.5) renders UI over worst-case world regions and flags low-contrast text against WCAG-like thresholds.

### 10.8 Localization readiness

- All user-facing strings go through `Text::key("menu.attack")` lookups into string tables (RON/CSV), with fallback to key.
- Support Latin, Cyrillic, and wide characters in layout from the start, even if v1 content is English-only.
- Right-to-left scripts and complex shaping (Arabic, Indic) are **out of scope**. Document that limit.

---

## 11. Assets, data formats, hot reload

### 11.1 Asset identity and handles

- Every asset has a stable `AssetId`: the **UUIDv5 of the canonical path of
  its file** (`AssetId::from_path`), in the engine's own uuid namespace. The
  id of a file is therefore the same in a development build, in a release
  build, in the packed archive and on every machine — which is what makes a
  reference in a data file stable, and what lets the archive index answer
  the question a handle asks. `AssetId::new` (a random uuid) is for an
  asset that has no file of its own.
- The canonical path is relative to the asset root, with forward slashes,
  no leading `./` and no empty segment, so `"sprites/wanderer.ron"`,
  `"./sprites/wanderer.ron"` and `"sprites\\wanderer.ron"` are one id.
- A data file names its asset **by the path or by the id**, and both read
  as the same asset (`AssetId::parse`): a hand writes
  `tileset: "tilesets/ruins.ron"`, and the engine writes the uuid when it
  saves a file. The files written before this rule carry the uuid in the
  `("…")` newtype form, and they still load.
- Renaming a file changes the id of it, and so breaks the references to it.
  A sidecar `.meta` file that outlives a rename is **not built** (the
  editor's asset browser is where a rename would be caught).
- Runtime references use `Handle<T>` (strong; ref-counted) and `WeakHandle<T>`.
- Dependencies are tracked: loading a scene loads its referenced textures, materials, tilesets, glyph sets, themes.
- `gf_cli id <path>…` prints the id of a path, for a file written by hand.

### 11.2 Asset types (v1)

| Type | Authoring format | Packed format | Loader crate |
|------|------------------|---------------|--------------|
| Texture set (albedo/normal/depth/material/emissive) | PNG/EXR (+ RON descriptor) | engine texture blob | `gf_render` |
| Tileset | RON + PNG atlas | blob | `gf_world`/`gf_render` |
| Sprite sheet + animation | RON + PNG | blob | `gf_world`/`gf_render` |
| Glyph set | RON | blob | `gf_cellgrid` |
| Font atlas + glyph desc | produced by `gf_fontbake` | blob | `gf_cellgrid` |
| Glyph material | RON | blob | `gf_cellgrid` (ADR 0004) |
| Scene | RON | blob | `gf_world` |
| Prefab | RON | blob | `gf_world` |
| UI theme | RON | blob | `gf_ui` |
| UI layout (screen) | RON | blob | `gf_ui` |
| Glyph art (authored ASCII/ANSI art block) | text or RON | blob | `gf_ui`/`gf_cellgrid` |
| Input bindings | RON | blob | `gf_input` |
| String tables | RON/CSV | blob | `gf_assets` or `gf_ui` |
| Audio (sfx/music) | WAV/OGG/FLAC | as-is | `gf_audio` |
| Shaders | WGSL | embedded/blob | `gf_gpu` |

New asset types are added by plugins registering a loader. `gf_assets` itself stays type-agnostic.

### 11.3 Authoring formats: RON

- **Why RON:** readable, diffable, supports Rust enums/structs naturally via `serde`.
- Every file starts with `version: N`. The loader reads the version first, runs a **migration chain** (`v1 -> v2 -> ...`) to the current in-memory schema, then deserializes. Migrations are pure functions with unit tests using archived sample files from each version.
- Unknown fields: warn in dev, error in strict mode (CI).
- A `docs/formats/*.md` page per format with an example and the changelog of versions.
- **Loader dispatch:** several formats share the `.ron` extension, and a format whose fields are all optional parses *any* file. So a loader is chosen by the **kind of asset it returns**, not by the first parse that succeeds: `LoaderRegistry::load` takes the wanted `TypeId`, skips a loader that read the file as another kind, and returns the first loader of the wanted kind. A format that is easy to parse must also declare its `required` fields (`read_versioned(..., &["entries"])`), so a foreign file is refused with "not of this kind" instead of a misleading unknown-fields warning.

### 11.4 Packed formats (release)

- Binary containers (`postcard`, `bincode` or `rkyv` **[VERIFY]**, choose one; prefer simple and stable) in a single archive per game (or per-scene bundles), with an index of `AssetId -> (offset, length, type, version, hash)`.
- Compression: `zstd` per blob, optional.
- Save files and replays use the same container conventions with a header: magic bytes, format version, engine version, game version, checksum.
- **Rule:** packed formats may change freely between engine versions (rebuilt by the asset compiler), but **save files and replays need migrations**.

### 11.5 Asset compiler (`gf_assetc`)

CLI used by the editor and CI:

```
gf_assetc validate <project>        # parse all assets, read project.ron, check the startup scene
gf_assetc build    <project> --out <dir> [--platform mac|win] [--profile dev|release]
gf_assetc bake-fonts <project>      # run gf_fontbake for configured cell sizes
gf_assetc derive-maps <height.png> --out <dir>   # the normal and the depth of a painted layer (11.8)
gf_assetc clean
```

Responsibilities:
- Validate references (missing assets, wrong types, unused assets).
- Convert images (format normalization, optional channel packing of normal+depth).
- Bake font atlases/descriptors, glyph material tables.
- Generate the packed archive and manifest.
- **Incremental:** content-hash based; only rebuild changed assets.

### 11.6 Hot reload

- Dev builds watch the asset directory (`notify` crate **[VERIFY]**) with debounce.
- Flow: file change -> reload on worker thread -> `AssetEvent::Modified` -> consumers update (GPU upload, material table refresh, UI rebuild) on the main thread at a safe point (start of `FrameStage::First`).
- **Shaders:** recompile + validate; on failure keep old pipeline and display the error in the console/editor.
- **Sim data caution:** gameplay data used by the deterministic sim is **not** hot-swapped mid-run. A reload of such data is applied through a recorded `SimCommand` or only on next scene/run start. Cosmetic/visual assets hot-swap freely.
- **Failure behavior:** a failing reload keeps the previous asset live and logs the error.

### 11.7 Missing/failed asset behavior

- Textures: checkerboard fallback glyph set (magenta/black `?` cells in world, bold red `?` in UI).
- Glyph sets/materials: fallback to a built-in default so the game never renders nothing.
- Every fallback emits a single deduplicated warning with the asset path and requesting system.

### 11.8 Source art guidelines for 2.5D layers

Recommended pipelines for painted layers (documented for artists, and suited to the reference look):
- Render 3D scenes in Blender (or similar) with passes: **albedo, normal, depth (Z), material ID (cryptomatte-like flat index), emissive**. `tools/blender/export_painted_layer.py` writes the passes as a set: the maps beside the descriptor that names them.
- Or paint 2D art and generate normals/depth with tooling, then author the material ID map as an indexed image. `gf_assetc derive-maps <height.png>` derives the normal and the depth of a set from a height map (the leaning of the surface, and the height itself as the depth), and writes the descriptor with them.
- Resolution: author at **cell-pixel multiples** of the target G-buffer resolution to avoid resampling blur (e.g. 2x supersample).
- The format of the set is `docs/formats/texture_set.md`; the derivation is a pure function of the map (`gf_assetc::derive`), so the maps of a set can be rebuilt in the continuous integration. `tools/blender/make_demo_painted_layer.py` is the worked example: it makes the demo set of the sandbox.

---

## 12. Input, audio, platform layer

### 12.1 Input pipeline

```
winit/gilrs events ─▶ RawInputEvent ─▶ InputState (frame) ─▶ ActionMap(contexts) ─▶ ActionFrame (per tick, quantized) ─▶ SimInput
```

- **Contexts:** stack of `InputContext`s (e.g. `gameplay`, `battle`, `menu`, `dialog`). Top context consumes actions first; contexts can block lower ones.
- **Actions:** named, with kinds `Button | Axis1D | Axis2D`, deadzones, sensitivity, repeat rules for UI navigation.
- **Bindings:** RON per context, per device family (keyboard/mouse, Xbox-like, PlayStation-like, Switch-like, Steam Deck). Rebinding stored in user config (`gf_app::user_config::read_user_bindings` / `save_user_bindings`, merged over the bindings of the project by `gf_input::rebind::merged`); defaults ship in assets. `gf_input::rebind::RebindSession` turns the next key or button of the player into a binding, and the escape key cancels it; the raw event is on the app (`App::last_raw_event`), which is where a screen that rebinds reads it.
- **Active device detection:** last-used device determines prompt glyphs and whether the cursor is shown.
- **Gamepad:** `gilrs` for polling and hot-plug; map to a normalized layout; rumble optional later. Test Steam Deck specifics via Steam Input where relevant.
- **Replay:** `ActionFrame` is exactly what gets recorded; raw events are never replayed.
- **Text input:** separate path (character events, IME) used only by `TextInput`; not part of sim.

### 12.2 Audio

- `gf_audio` wraps `kira` (on `cpal`) **[VERIFY]**.
- Sim emits `AudioEvent`s (play, stop, set parameter) as normal events. The audio plugin consumes them in the frame schedule.
- Mixer tracks: `master`, `music`, `sfx`, `ui`, `ambient`. Per-track volume settings saved in user config.
- 2D positional audio: pan/attenuation from world position relative to camera/listener (cheap, no HRTF).
- Music: crossfades and loop points; stems optional later.
- Audio never affects sim. Audio failures (no device) degrade to silent with a log line.

### 12.3 Platform traits

```rust
pub trait PlatformFs {
    fn read(&self, path: &AssetPath) -> io::Result<Vec<u8>>;
    fn exists(&self, path: &AssetPath) -> bool;
    fn write_user(&self, kind: UserDirKind, name: &str, data: &[u8]) -> io::Result<()>;
    fn user_dir(&self, kind: UserDirKind) -> PathBuf;   // Saves, Config, Logs, Cache
}
pub trait PlatformClock { fn now(&self) -> Instant; }
pub trait PlatformWindow { /* size, scale_factor, fullscreen, title, cursor, raw handles for wgpu */ }
```

- User directories via the `directories` crate: macOS `~/Library/Application Support/<Game>`, Windows `%APPDATA%/<Game>`. Never write next to the executable.
- Fullscreen modes: windowed, borderless fullscreen (default), exclusive optional. Remember window position/size/monitor.
- **Single-instance and crash handling:** panic hook writes a crash log + last frame info to `Logs/`. Optional crash reporter later.
- Command-line flags: `--headless`, `--adapter <name>`, `--backend <metal|dx12|vulkan>`, `--scene <id>`, `--replay <file>`, `--gfx-settings <file>`, `--log <level>`.
- **Steam integration (optional, later):** behind a Cargo feature using the `steamworks` crate **[VERIFY]**: achievements, cloud saves, overlay, Steam Input.

### 12.4 Configuration layers

Precedence (low to high): engine defaults < project defaults < user config file < command-line flags. All config is serde/RON with versioning. The `GraphicsSettings`, `AudioSettings`, `InputBindings` live here.

---

## 13. Editor architecture

### 13.1 Positioning

A separate **native desktop application** built with **egui/eframe** (normal fonts, normal widgets, docking), with the engine's renderer embedded in the scene view. ASCII style is **not** used for editor chrome.

### 13.2 Editor <-> game code: the hard constraint

Rust has no stable ABI, so an editor cannot casually load arbitrary game code from a separate build. Decision **D11**:

- The editor is a **library** (`gf_editor`). A game's binary crate enables an `editor` Cargo feature that links `gf_editor` and adds `EditorPlugin`. Running `cargo run --features editor` launches the **editor with the game's plugins compiled in**.
- The shipped game is the same crate built **without** the feature: no egui, no editor code.
- A generic `gf_editor_app` binary exists for working on **data-only** projects (scenes, materials, themes) with the engine's built-in plugins.
- Trade-offs: edits to Rust gameplay code require a rebuild and restart of the editor (mitigated by profile settings in 4.5 and incremental builds). Data/asset/shader edits hot-reload without rebuild.
- Revisit if scripting or WASM modules are adopted (those could load dynamically).

### 13.3 Hosting the engine inside egui

```
eframe::App (editor shell)
  ├─ owns EngineInstance { App, GpuContext (shared), ... }
  ├─ each editor frame:
  │     1. update egui UI (panels), gather editor commands
  │     2. step engine frame stages (First..Extract..Render) in "editor mode"
  │     3. engine renders the scene into an OFFSCREEN texture sized to the scene-view panel
  │     4. texture is registered with egui_wgpu so the panel draws it as an image
  └─ gizmos/overlays are drawn by egui over the image (world->screen projection)
```

- **Share one wgpu `Device/Queue`** via `gf_gpu::GpuContext` and `gf_editor::EguiWgpuRenderer` (ADR 0007, Spike S5): `gf_editor` hosts `egui 0.38` + `egui-winit 0.38` + `egui_dock 0.23` directly on `wgpu 31.0.1` and registers `gf_render::Offscreen::new_sampled` views via `register_native_texture` zero-copy.
- **No `egui-wgpu` version lock:** keeping the `egui` painter in-tree removes the `wgpu` version coupling between `egui` releases and the engine. Document the tested matrix in `docs/deps.md`.
- The editor can render the scene view at a different resolution/cell size than the game (zoom to inspect cells).
- Alternative if sharing proves painful: engine owns its own device and copies the frame to CPU for egui (slow). Only a fallback.

### 13.4 Editor shell layout

```
┌────────────────────────────────────────────────────────────────────────┐
│ Menu: File Edit View Build Tools Help      [▶ Play][⏸ Pause][⏹ Stop]  │
├───────────────┬────────────────────────────────────┬───────────────────┤
│ Hierarchy     │          SCENE VIEW                │ Inspector         │
│ (entities,    │  live glyph render + gizmos        │ (components of    │
│  layers)      │  toggles: layers, cells, grid,     │  selection, via   │
│               │  depth, normals, material IDs      │  reflection)      │
├───────────────┴───────────┬────────────────────────┴───────────────────┤
│ Assets browser            │ Console / Profiler / Glyph tools tabs      │
└───────────────────────────┴────────────────────────────────────────────┘
```

Docking via `egui_dock` or egui's own facilities **[VERIFY]**; layout persisted per user and resettable.

### 13.5 Engine-specific panels (the differentiators)

| Panel | Function |
|-------|----------|
| **Glyphize Tuner** | Live sliders: mode, thresholds, hysteresis, dither, supersample, palette quantization, cell size. Applies to scene view instantly. Presets save to assets. |
| **Glyph Material Editor** | Edit a `GlyphMaterial`: ramps, candidate glyphs (click to add from a glyph picker), weights, color rules, glow, animation. Live preview on a test strip and on the scene. |
| **Glyph Picker / Palette** | Browse the font atlas by Unicode block, tags (density, edge orientation), search by character or name; drag glyphs into ramps. |
| **Cell Inspector** | Click a cell in the scene view: shows glyph, fg/bg, material, entity, **raw statistics** (luma, edge vector, scores of top candidates) and why it won. Essential for debugging looks. |
| **G-buffer Viewer** | Switch the scene view to show albedo, normal, depth, material ID, emissive, entity ID, lit, glow, cell grid overlay. |
| **Readability Checker** | Renders UI themes over worst-case world regions; reports contrast problems; simulates glow strength/CRT settings. |
| **Layer Manager** | Show/hide/solo render layers, change cell sizes live. |
| **Atlas Inspector** | View baked atlases and glyph descriptors, coverage of required Unicode ranges. |
| **Profiler** | CPU frame stages + per-pass GPU timings (when supported), cell counts, memory, history graph. |
| **Console** | Log viewer with filters, command input (`spawn`, `set`, `reload`, ...). |
| **Replay Panel** | Record, save, load, scrub replays; shows state-hash checkpoints and flags desyncs. |

Generic panels: Hierarchy, Inspector, Assets Browser, Scene tabs, Project Settings.

### 13.6 Inspector and reflection (decision D16)

The inspector needs to display/edit arbitrary registered components without per-type UI code.

Options:
1. **`bevy_reflect` (standalone)**: mature derive, type registry, serde support. Cost: another dependency tied to the ECS ecosystem versions.
2. **Custom `gf_reflect` derive**: smaller, tailored to fixed-point types and engine attributes, but you maintain it.

Default recommendation: start with `bevy_reflect` and wrap it behind `gf_world::reflect` so the editor and save system depend on the engine's facade. Resolve by editor stage 2 (see roadmap). Attributes on fields: ranges, units, "readonly", "hidden in inspector", "affects sim determinism".

### 13.7 Undo/redo and editing model

- All edits go through `EditorCommand` objects: `apply(&mut World)`, `revert(&mut World)`, `merge_with(other) -> bool` (drag operations coalesce).
- Command stack with transactions (multi-step operations undo as one).
- Editing happens on the **editor world**; play mode runs on a separate copy.
- Design the command trait in editor stage 2 even if only a few commands exist, so stage 3 authoring does not need a rewrite.

### 13.8 Play-in-editor

1. Press Play: serialize the editor world to a snapshot (Section 6.6).
2. Create the runtime world from the snapshot, switch to the game schedule with real input.
3. Scene view shows the live game; inspector becomes read-only (or live-edit with warning).
4. Press Stop: discard runtime world, restore the editor world.
5. Optional: record the play session as a replay automatically (a free bug reproduction tool).

### 13.9 Staged editor scope

| Stage | Capability | Exit criteria |
|-------|------------|---------------|
| **E1 Viewer** | Window with scene view, FPS/GPU timing, hot reload of assets/shaders, G-buffer viewer, log console | Open a project, view a scene, reload art live |
| **E2 Inspectors** | Hierarchy (read), Inspector (edit values, with undo), Glyphize Tuner, Glyph Material Editor, Cell Inspector, Profiler | Tune the look entirely in-editor and save back to assets |
| **E3 Authoring** | Select/move entities in scene view, tile painting, light placement, create/delete entities, prefab instantiate, scene save | Build the vertical-slice scenes in-editor |
| **E4 Full** | Play-in-editor, replay panel, asset browser import flow, prefab editing, project settings, build/package buttons | Day-to-day production use |

Status: **E1 and E2 are done** (M7), **E3 is done and play-in-editor with
the replay panel is in** (M9). **E4 is nearly done** (M11): the project
settings panel reads and writes `project.ron` and builds the assets and the
bundle, and the asset browser lists the files of the project with their ids
and imports a dropped file (a picture gets a sheet descriptor beside it).
**E4 is done:** the prefab panel reads a `*.prefab.ron`, places it in the
scene as an undoable command, and writes the selected entity back as a
prefab.

**Target for the first game: E2, with E3 only as far as tile painting and entity placement require.**

### 13.10 Project model

```
MyGame/
├── project.ron          # name, engine_version, startup_scene, cell layers config, platform settings
├── assets/              # source assets (RON, PNG, WAV, WGSL)
├── src/                 # the game crate (plugins)
├── Cargo.toml
└── build/               # outputs (gitignored)
```

The model is `gf_assets::project::ProjectFile` (the format page is
`docs/formats/project.md`): `name`, `engine_version`, `startup_scene`, the
cell sizes of the layers and the window settings. It is read with the
versioned reader (§11.3), and `gf_assetc validate` checks that the startup
scene is in `assets/`. `gf_cli new <name>` writes a project: the manifest,
a starter scene with a tileset and the font bake and materials of the
engine, and a game crate that loads the scene and draws it.

`project.ron` records `engine_version`; opening a project from an older engine version triggers the migration flow (backup, run migrations, report). A project made with another engine version than the one reading it is reported by `ProjectFile::is_of_another_engine`.

### 13.11 Editor settings

User-level (not project): window layout, recent projects, theme, autosave interval, keybindings, GPU adapter preference. Stored in the user config directory.

---

## 14. Build, packaging, distribution (macOS + Windows)

### 14.1 Developing on macOS, shipping to both

- Rust, wgpu, winit, gilrs, cpal/kira, and egui all support macOS and Windows from the same source. wgpu uses **Metal** on macOS and **DX12** (Vulkan fallback) on Windows; WGSL is translated by naga.
- **Do not rely on cross-compiling Windows builds from the Mac** for anything GPU-related (possible with tools like `cargo-xwin`, but not a substitute for real testing). Use **CI Windows runners** for builds and a **real Windows machine or VM** for play testing.
- Windows-specific verification needed regularly: DX12 backend behavior, DPI scaling (per-monitor), fullscreen modes, gamepad hot-plug, file paths, installer, antivirus/SmartScreen behavior.

### 14.2 Platform-difference checklist

| Area | macOS | Windows | Action |
|------|-------|---------|--------|
| Main thread | Event loop and window must be on main thread | More flexible | Always run winit on main thread |
| GPU backend | Metal | DX12 (Vulkan fallback) | Log backend; provide `--backend` flag |
| Float behavior | aarch64 and x86_64 | x86_64 | Sim determinism rules (Section 6.2); replay tests on both in CI |
| DPI | Retina: scale factor 2.0 typical | Per-monitor 100-250% | Cell size defined in logical points with integer rounding (8.7) |
| Paths | `~/Library/Application Support` | `%APPDATA%` | `directories` crate |
| Case sensitivity | Usually insensitive | Insensitive | Enforce lowercase asset names (Linux safety) |
| Line endings | LF | CRLF default in some tools | `.gitattributes` forces LF |
| Fonts | Never rely on system fonts | | Bundled fonts only |
| Gamepad | gilrs | gilrs | Test Xbox + PlayStation + Steam Deck layouts |
| Fullscreen | Spaces/Mission Control interplay | Borderless is robust | Default borderless fullscreen |

### 14.3 macOS packaging

- Produce a `.app` bundle (`Info.plist`, icon `.icns`, resources) using `cargo-packager` or `cargo-bundle` **[VERIFY]**, or a small custom script in `gf_cli`.
- **Universal binary:** build `aarch64-apple-darwin` and `x86_64-apple-darwin`, combine with `lipo`. Or ship Apple Silicon only at first and decide on Intel support by audience.
- **Signing and notarization** require an **Apple Developer Program** membership: `codesign` with a Developer ID Application certificate and hardened runtime, then `xcrun notarytool submit --wait`, then `stapler staple`. Distribute as `.dmg` or `.zip`. Without notarization, Gatekeeper blocks or warns users.
- Entitlements: keep minimal (no network entitlement unless networking is added).

### 14.4 Windows packaging

- Build target `x86_64-pc-windows-msvc` on a Windows CI runner. Embed icon and version info (e.g. `winres`/`embed-resource` **[VERIFY]**).
- Installer options: `cargo-packager` (NSIS/WiX), WiX, NSIS, or Inno Setup; or ship a portable `.zip`.
- **Code signing** with an Authenticode certificate reduces SmartScreen warnings (reputation builds over time). Unsigned builds still run with warnings.
- Include the Visual C++ runtime strategy (static CRT via `-C target-feature=+crt-static` avoids requiring a redistributable).
- ARM64 Windows: optional later.

### 14.5 Steam (optional)

- A Steam depot per platform (mac, win). Steam handles distribution and updates; Windows build also runs on Steam Deck via Proton, or add a native Linux build later.
- Steamworks integration behind a Cargo feature. Cloud saves map onto the user save directory.

### 14.6 Release artifacts

Each tagged release produces: `game-macos-universal.dmg` (or arch-specific), `game-windows-x64.zip` or installer, debug symbols archive (dSYM / PDB) for crash analysis, and the packed asset archive hash manifest.

---

## 15. Testing strategy

### 15.1 Test pyramid

| Level | What | Tooling | Where it runs |
|-------|------|---------|---------------|
| Unit | Pure logic: layout, migrations, input mapping, glyph selection math, RNG streams, fixed-point | `cargo test` | all CI jobs |
| Property | Invariants: layout never overflows, migrations idempotent, RNG streams independent, round-trip serialization | `proptest` | all |
| Determinism | Run sim N ticks twice, compare `StateHash`; run recorded replay, compare checkpoints | `gf_testing` | macOS + Windows + Linux (cross-platform equality is the point) |
| Cell-buffer golden | GPU glyphize output vs CPU reference and vs stored goldens | `gf_testing`, `insta` | Linux software GPU (reference), smoke on others |
| UI snapshot | Render a UI screen to a **text snapshot** of the cell buffer | `insta` | all (no GPU needed) |
| Integration | Boot headless app, load scene, tick, assert state | `gf_testing` | all |
| Visual smoke | Launch real window briefly, render N frames, no validation errors | CI with GPU/software adapter | per-platform where available |
| Performance | Pass timings, sim step cost | `criterion` (CPU), GPU timestamps | tracked, non-blocking at first |
| Asset validation | `gf_assetc validate` on all project assets | CLI | all |
| Layering | Crate dependency rules (4.4) | `cargo metadata` test | all |

### 15.2 Cell-buffer testing (key technique)

Because the product *is* a grid of characters, snapshots are natural and GPU-independent:

```
cargo insta snapshot of a UI screen:

╔══ Party ═══════════╗
║ > Aria      ██████▌║
║   Bo        ████▏  ║
╚════════════════════╝
```

- **UI tests** build a `UiTree`, run layout, produce a `CellBuffer`, and snapshot it as text (glyphs only; a second snapshot for colors if needed as a compact palette-indexed grid).
- **Glyphize tests** feed small synthetic G-buffers (gradient, circle, diagonal line, material boundary) and compare glyph output to the CPU reference and stored goldens. Compare **glyph indices** (exact) and colors (small tolerance), not pixels. Pixel-level comparison between different GPUs is fragile; avoid.
- A **visual-diff report** generator (HTML of before/after cell grids as rendered images) helps review golden changes.

### 15.3 GPU testing realities

- GitHub-hosted runners: GPU availability varies; Windows runners typically provide a software DX12 adapter (WARP), macOS runners provide Metal (possibly virtualized). **[VERIFY]** current runner capabilities before depending on them.
- Strategy: golden-image/cell tests run on a **Linux job with a software Vulkan driver (lavapipe)** as the stable reference, plus **smoke tests** (create device, run one frame, no validation errors) on macOS and Windows to catch backend-specific problems.
- Enable wgpu validation layers and fail tests on validation errors.

### 15.4 Determinism test recipe

```rust
#[test]
fn replay_is_deterministic() {
    let replay = Replay::load("tests/data/slice_basic.replay");
    let a = run_headless(&replay);          // returns Vec<(Tick, StateHash)>
    let b = run_headless(&replay);
    assert_eq!(a, b);
    assert_eq!(a, replay.expected_hashes);  // cross-platform: same hashes on mac and windows CI
}
```

Replays committed under `tests/data/` become **regression tests for gameplay and for engine changes**. When an intentional sim change invalidates them, regenerate with a documented command and review the diff.

### 15.5 Coverage of risky areas

- Fixed-point math: exhaustive/property tests.
- Save migration: keep a corpus of saves from each released version; test they load.
- Asset migration: same for RON files.
- Layout: property tests across random trees and widths, including wide characters.

---

## 16. CI/CD

### 16.1 Jobs

```
on: [push, pull_request]

fmt-clippy        (ubuntu)         cargo fmt --check; cargo clippy --workspace --all-targets -- -D warnings
deny              (ubuntu)         cargo deny check
layering          (ubuntu)         layer-rules test
test-linux        (ubuntu)         cargo test --workspace; golden cell tests with lavapipe; shader validation
test-macos        (macos-latest)   build + test + headless determinism + GPU smoke (Metal)
test-windows      (windows-latest) build + test + headless determinism + GPU smoke (DX12/WARP)
assets-validate   (ubuntu)         gf_assetc validate on sandbox + slice projects
build-release     (tag only)       macOS + Windows release builds, package, upload artifacts
```

### 16.2 Practices

- **Windows CI from week one**, when the project is tiny. Cross-platform bugs are cheap early.
- Cache with `Swatinem/rust-cache` or equivalent **[VERIFY]**.
- Shader validation job: run `naga` validation (via a small `gf_cli validate-shaders` command) on all WGSL.
- Determinism job compares state-hash outputs **across** platforms: upload hashes as artifacts, then a final job asserts equality.
- Release signing steps use encrypted secrets; only run on tags.
- Dependabot/Renovate for dependency updates, grouped (egui+wgpu together).

### 16.3 Repository hygiene

- Branch protection: required checks above.
- Conventional commits optional; changelog generated from them.
- ADR required for changes to anything in Section 2's table or the layer rules.

---

## 17. Roadmap and milestones

Estimates assume a single developer working part-time with Claude Code assistance; treat as relative sizing, not commitments.

> The slices of the next milestone, and the decisions they settle, are in
> `docs/next-steps.md`. The tables below are the shape of the roadmap.

### Milestone 0: Foundations (S, 1-2 weeks)
- Workspace skeleton: all crates (reserved ones empty), lints, profiles, `rust-toolchain.toml`, `.gitattributes`, `deny.toml`.
- Layering test and CI (fmt, clippy, tests) on **macOS + Windows + Linux**.
- `gf_core`: ids, time, errors, logging, `dmath`, `SimRng`.
- **Acceptance:** CI green on three OSes; layer test fails when a deliberate violation is introduced.

### Milestone 1: Window, GPU, cell grid (M, 2-3 weeks)
- `gf_platform` (winit), `gf_gpu` (context, surface, resize), `gf_cellgrid` (Cell, CellBuffer), `gf_fontbake` (first atlas), `gf_render` present pass.
- Display an animated cell buffer filled by CPU; one fullscreen draw; GPU timing HUD (debug text via cells).
- **Acceptance:** 60 fps for 65k cells on integrated GPU; runs on macOS and Windows; atlas shows box-drawing/blocks/Cyrillic correctly; handles resize, minimize, DPI change.

### Milestone 2: App model, sim, assets (M, 3 weeks)
- `gf_app` (plugins, schedules, main loop), `gf_sim` (fixed timestep, RNG, hashing, replay), `gf_world` (ECS facade, components), `gf_assets` (server, RON loaders, hot reload), `gf_input`.
- Headless runner + determinism test + first replay.
- **Acceptance:** replay produces identical hashes on all three OSes; edit a RON file and see it reload live.

### Milestone 3: 2.5D scene to G-buffer, lighting (L, 3-4 weeks)
- Scene pass for tile layers, painted layers, sprites; G-buffer; lighting pass; camera and projection presets; depth sorting.
- Debug G-buffer viewer (in-game debug key).
- **Acceptance:** a demo scene renders correct albedo/normal/depth/material views; lighting responds to moving point light.

### Milestone 4: Glyphize v1 (L, 3-4 weeks) - **critical**
- Glyphize compute pass modes A and B, then C; material table; color rules; hysteresis; CPU reference; golden tests.
- Camera snapping options; temporal stability.
- **Acceptance:** the demo scene reads as a coherent glyph image; CPU/GPU parity test passes; no visible flicker on static frames; performance within 9.8 targets on at least one iGPU.

### Milestone 5: Effects (M, 2-3 weeks)
- Glow, cell wave, particles-as-glyphs (free glyph pass), screen shake, optional CRT, `GraphicsSettings` and accessibility toggles.
- **Acceptance:** each effect adjustable/disableable; UI layer unaffected by glow.

### Milestone 6: Game UI toolkit (L, 4 weeks)
- `gf_ui`: tree, layout (per D14), core widgets, themes, focus navigation, input contexts, prompt display, typewriter, UI snapshot tests.
- **Acceptance:** build a battle menu and a dialog box with controller-only navigation; snapshot tests pass; reduce-motion respected.

### Milestone 7: Editor E1 + E2 (L, 4-6 weeks)
- `gf_editor` shell, scene view hosting, G-buffer viewer, console, profiler, hierarchy, inspector (reflection), Glyphize Tuner, Glyph Material Editor, Cell Inspector, undo/redo foundation.
- **Acceptance:** tune the look and save to assets without leaving the editor; matched wgpu/egui versions documented.

### Milestone 8: Vertical slice game (L, 6-8 weeks)
- One explorable 2.5D scene with a roaming character, a menu, a turn-based battle (using UI toolkit), audio, save/load, replay recording.
- Packaging for macOS (signed/notarized) and Windows (installer/zip).
- **Acceptance:** a stranger can install and play 10 minutes on either OS; CI produces release artifacts; readability checker passes on all UI.

### Milestone 9+: Authoring (E3), polish, optional Steam, networking study
- Decide next scope based on slice learnings.

> **Status:** E3 authoring and play-in-editor are done (M9), the
> ship-the-slice polish is done (M10), and **M11 is built**: the third layer
> type of the content model (§7.3, the painted layers with their maps, the
> art pipeline of §11.8 and the baked shadows of §7.4), the id of an asset
> as the id of its path (§11.1), the project file and `gf_cli new` (§13.10),
> the last of the editor (§13.9, the stage E4) and the rebinding of §12.1.
> **What M11 did not land is §8.5**, the procedural scene materials, whose
> status says what it takes; it is the first thing of M12, with the
> height-field shadows of the tile layers (§7.4). **M13 is next: fixed-angle
> meshes and water** (ADR 0009, accepted 2026-12-16): a `MeshPass` with a
> seeded depth attachment, a `WaterPass` that shades what is below the
> surface, depth-driven glyph opacity, and a directional key light for the
> biomes — built for `games/fisch`, the second game, and written to be
> reusable. **The meshes are in** (M13a, M13c, M13d and M13e, 2026-12-16):
> the pitch-52 preset, the scene format v3, the mesh data and the store, the
> depth seed and the mesh pass (§8.4.1). **The water pass is in** (M13f1,
> 2026-12-17): the `WaterBody` data is extracted, the region is a mask of
> the tiles of the water material, and the pass shades what is below the
> level into the `water.visibility` target (§8.4.2). **The biome light is
> in** (M13f2a, 2026-12-17): `LightKind::Directional` and the two-tone
> ambient are in the lighting pass, the direction of a key light is the
> `Orientation25` of its entity, and the scene format is **v4** (§7.4).
> **The look of the water is next** (M13f2b): the caustics, the foam, the
> glints, the ripples, the mist and the sky reflection.

### Dependency graph of milestones

```
M0 → M1 → M2 → M3 → M4 → M5 ─┐
            └──→ M6 (needs M1, M2) ─┤
                          M7 (needs M3-M5; E1 can begin after M3) → M8
```

---

## 18. Risk spikes

Run these **before** committing deeply to dependent architecture. Each is throwaway code in `spikes/` (not in the workspace crate graph). Record results in `docs/adr/spike-*.md`.

| ID | Question | Method | Success criteria | If it fails |
|----|----------|--------|------------------|-------------|
| **S1** | Does glyphize look good (reference-quality) from 2.5D layers? | Build a 1-scene prototype: albedo+normal+depth+material maps -> compute shader -> cells. Try modes A/B/C. Tune with the reference video as target. | Subjectively matches reference quality on 3 materials; static frames stable | Reduce ambition: fall back to ramp+edge mode; adjust content model (more authored glyph art) |
| **S2** | Performance at target densities on laptop/handheld GPUs | Run S1 at 30k, 65k, 130k cells on integrated GPU and (if available) Steam Deck-class hardware | Glyphize <= 1.5 ms; total <= 8 ms at 65k cells | Lower default density, reduce candidate counts, simplify mode C |
| **S3** | Does UI text stay readable over a busy world layer? | Overlay panel + text on S1 output with glow on; vary cell sizes (UI 10x20 vs world 6x12) | Text legible at 1080p and 1280x800 with default settings | Raise UI cell size, stronger scrim, restrict glow regions |
| **S4** | taffy vs custom layout for integer cells | Implement a menu/inventory screen in both; resize through many widths | No 1-cell jitter; text measurement correct incl. wide chars; acceptable code complexity | Choose the simpler one that passes |
| **S5** | Does eframe/egui share a wgpu device with the engine and display an offscreen texture? | Minimal egui app with an offscreen render target drawn in a panel | Works on macOS and Windows with matched versions; resizing the panel resizes the target | Fall back to engine-owned device with texture copy, or a separate editor window |
| **S6** | Cross-platform determinism of a toy sim | 10k ticks with fixed-point + `libm` + RNG streams; hash on macOS arm64, Windows x64, Linux x64 | Identical hash on all | Find the divergence (usually float transcendental or iteration order) and ban the offending API |
| **S7** | Toolchain and packaging proof | Hello-triangle app: build, sign, notarize (mac), installer (win) via CI | Artifacts install and run on clean machines | Fix signing/packaging early |
| **S8** | Camera movement vs glyph shimmer | Pan the S1 scene at various speeds with snap modes | One mode chosen as default that looks good in motion | Offer both modes to games as a setting |

Order: **S1 -> S2 -> S3** first (they decide if the concept holds), then S5/S6/S7 (infrastructure), S4 during M6, S8 alongside S1.

---

## 19. Using this document with Claude Code

### 19.1 Recommended project files

1. Put this file at `docs/architecture.md`.
2. Create a short `CLAUDE.md` at the repo root (Claude Code reads it every session). Suggested content:

```markdown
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
```

3. Keep `docs/adr/` for decisions: one file each with Context, Decision, Consequences, Status.

### 19.2 Suggested way to drive Claude Code

- Work **milestone by milestone** (Section 17). For each milestone, start a session with: "Implement Milestone N tasks from docs/architecture.md. First produce a plan listing files to create/change and tests to add; wait for confirmation."
- Ask for **small vertical increments** within a milestone (e.g. "just the winit window + wgpu surface + clear color on macOS and Windows", then "cell buffer + atlas").
- After each increment require: tests written, CI green, a short note in `docs/` if a decision was made.
- Use **spikes** (Section 18) as standalone sessions with a written result file.
- When Claude Code proposes deviating from the architecture, require an ADR first.

### 19.3 First prompts (copy/paste starters)

1. *"Create the Cargo workspace skeleton from architecture.md section 4: all crates with empty `lib.rs` and doc comments describing responsibility, workspace lints/profiles, rust-toolchain, .gitattributes, deny.toml, and the layering test from section 4.4. Add GitHub Actions for fmt, clippy, test on ubuntu, macos, windows."*
2. *"Implement gf_core per section 4.2: ids, Tick, error types, tracing setup, dmath wrappers over libm, SimRng with named streams. Include property tests for stream independence."*
3. *"Spike S1: in `spikes/glyphize_s1`, build a wgpu compute shader that converts albedo/normal/depth/material textures into a cell buffer using ramp mode, and display it with a fullscreen cell-presentation pass. Use the reference description in section 9."*
4. *"Implement gf_cellgrid CellBuffer, GpuCell with layout test, and gf_fontbake producing an R8 atlas plus GlyphTable and GlyphDesc for a bundled monospace font at 8x16."*
5. *"Implement the headless determinism harness in gf_testing and a toy sim to satisfy spike S6 across all CI OSes."*

### 19.4 Definition of done (every task)

- Compiles on macOS and Windows CI.
- Clippy clean; no new warnings.
- Tests added/updated; goldens reviewed.
- Layering test passes.
- Docs updated: public items documented; relevant section of this file updated if the design changed.
- No new dependency without a note (name, version, license, why, alternatives).

---

## 20. Open questions

| # | Question | Needed by | Default if unanswered |
|---|----------|-----------|-----------------------|
| O1 | Final engine name | Before first public repo | `Glyphforge` |
| O2 | Which exact first game / art direction for the vertical slice (genre, setting, tone)? | Milestone 3 | Turn-based RPG slice (explore + battle) |
| O3 | Sim math: fixed-point everywhere vs floats with `libm` | Milestone 2 | Fixed-point for logic-affecting values |
| O4 | ECS: `bevy_ecs` vs `hecs` (D6) | Milestone 2 | `bevy_ecs`, pinned |
| O5 | Layout: taffy vs custom (D14) | Milestone 6 | **Resolved (Spike S4, ADR 0006):** custom integer cell flexbox in `gf_ui::layout` |
| O6 | Reflection: `bevy_reflect` vs custom (D16) | Editor E2 | **Resolved (ADR 0008):** engine-owned `gf_reflect` (L2) + `gf_world::reflect::TypeRegistry` (L3) |
| O7 | Source art pipeline (Blender passes vs painted + generated normals) | Milestone 3 | Blender pass export script + painted option |
| O8 | Intel Mac support (universal vs Apple Silicon only) | Milestone 8 | **Resolved (M8):** Apple Silicon primary + CI `macos-latest`; universal `lipo` optional for release tags |
| O9 | Windows installer technology | Milestone 8 | **Resolved (Spike S7):** Portable `.zip` with `+crt-static` via `gf_cli package` |
| O10 | Steam release planned? | Milestone 8 | **Deferred post-slice;** keep optional Cargo feature flag |
| O11 | Scripting/mod support needed? (affects D11 and editor reload story) | After slice | No |
| O12 | License of engine and dependency policy | Milestone 0 | Decide before accepting outside contributions |
| O13 | Target minimum hardware (iGPU generation, Steam Deck) | Spike S2 | 2019+ integrated GPUs, Steam Deck |
| O14 | Localization languages for the slice | Milestone 6 | **Resolved (M6b):** English `*.strings.ron` + Latin-extended, Cyrillic, and wide CJK layout |
| O15 | Does the game need networking in the near term? | Anytime | No; keep readiness rules |
| O16 | Camera snapping default (S8) | Milestone 4 | Decided by spike |
| O17 | Glyphize supersample factor default | Spike S1/S2 | 2 |

---

## 21. Appendices

### A. Candidate dependency list

Verify current versions, maintenance, and licenses before adding (record in `docs/deps.md`).

| Area | Crate(s) | Purpose | Notes |
|------|----------|---------|-------|
| Math | `glam` | vectors/matrices | `libm` feature for deterministic paths where used |
| Deterministic math | `libm` | sin/cos/etc. | sim code only via `gf_core::dmath` |
| RNG | `rand_pcg` or `rand_xoshiro` | seeded streams | stable algorithm, versioned |
| Ordered maps | `indexmap` | deterministic iteration | |
| ECS | `bevy_ecs` (standalone) | world, systems | pin version; alt `hecs` |
| Reflection | `bevy_reflect` | inspector, save | decision D16 |
| Window | `winit` | window/events | main thread |
| Gamepad | `gilrs` | controllers | |
| GPU | `wgpu`, `naga` | rendering, shader validation | pin together with egui_wgpu |
| Pod casting | `bytemuck` | GPU struct casting | |
| Editor UI | `egui`, `eframe`, `egui_wgpu`, `egui_dock` | tools UI | version-lock with wgpu |
| Serialization | `serde`, `ron`, `postcard` or `bincode` or `rkyv` | data | choose one binary format |
| Compression | `zstd` | packed assets | optional |
| File watching | `notify` | hot reload | debounce |
| Font | `fontdue` or `ab_glyph`, `etagere` | atlas baking | offline only |
| Text | `unicode-width`, `unicode-segmentation` | cell text layout | |
| UI layout | `taffy` (candidate) | flex layout | decision D14 |
| Audio | `kira` (on `cpal`) | mixer, music | |
| Dirs | `directories` | user paths | |
| Logging | `tracing`, `tracing-subscriber` | logs/spans | `tracing-tracy` optional |
| Errors | `thiserror`, `anyhow` | libs / bins | |
| Testing | `insta`, `proptest`, `criterion` | snapshots, props, bench | |
| Tooling | `cargo-deny`, `cargo-packager` or `cargo-bundle` | policy, packaging | |
| Steam (opt) | `steamworks` | integration | feature-gated |

### B. WGSL cell layout and presentation sketch

```wgsl
// cells.wgsl (sketch; layout MUST match GpuCell in Rust and be covered by a layout test)
struct Cell {
    glyph: u32,
    fg: u32,
    bg: u32,
    flags: u32,
};

struct LayerUniforms {
    cell_px: vec2<u32>,
    grid: vec2<u32>,
    origin_px: vec2<i32>,     // centered border offset, shake offset, etc.
    atlas_cols: u32,
    atlas_cell_px: vec2<u32>,
};

@group(0) @binding(0) var<uniform> U: LayerUniforms;
@group(0) @binding(1) var<storage, read> cells: array<Cell>;
@group(0) @binding(2) var atlas: texture_2d<f32>;      // R8 coverage, glyphs laid out in a grid
@group(0) @binding(3) var atlas_samp: sampler;         // nearest

fn unpack_rgba8(c: u32) -> vec4<f32> {
    return vec4<f32>(
        f32((c >>  0u) & 255u), f32((c >>  8u) & 255u),
        f32((c >> 16u) & 255u), f32((c >> 24u) & 255u)) / 255.0;
}

// The colours of the cells are sRGB, and the blending is in linear light
// (8.9), so the two are decoded before they are mixed. The surface is
// sRGB, so the driver encodes the result on the way out.
fn srgb_to_linear(value: vec3<f32>) -> vec3<f32> {
    let low = value / 12.92;
    let high = pow((value + 0.055) / 1.055, vec3<f32>(2.4));
    return select(low, high, value > vec3<f32>(0.04045));
}

@fragment
fn fs_main(@builtin(position) frag: vec4<f32>) -> @location(0) vec4<f32> {
    let p = vec2<i32>(frag.xy) - U.origin_px;
    if (p.x < 0 || p.y < 0) { return vec4<f32>(0.0); }
    let cell_xy = vec2<u32>(p) / U.cell_px;
    if (cell_xy.x >= U.grid.x || cell_xy.y >= U.grid.y) { return vec4<f32>(0.0); }
    let local = vec2<u32>(p) % U.cell_px;
    let cell = cells[cell_xy.y * U.grid.x + cell_xy.x];
    let gx = cell.glyph % U.atlas_cols;
    let gy = cell.glyph / U.atlas_cols;
    let texel = vec2<i32>(vec2<u32>(gx, gy) * U.atlas_cell_px + local);
    let cov = textureLoad(atlas, texel, 0).r;
    let bg = unpack_rgba8(cell.bg);
    let fg = unpack_rgba8(cell.fg);
    let mixed = mix(srgb_to_linear(bg.rgb), srgb_to_linear(fg.rgb), cov);
    return vec4<f32>(mixed, bg.a);
}
```

### C. Glyphize compute sketch (structure only)

```wgsl
@compute @workgroup_size(8, 8, 1)
fn cs_glyphize(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= G.grid.x || id.y >= G.grid.y) { return; }
    let stats = gather_block_stats(id.xy);            // avg color/luma, edge vec, material mode, emissive
    let mat   = materials[stats.material];
    var glyph = 0u;
    switch (mat.mode) {
        case MODE_RAMP:   { glyph = select_ramp(mat, stats); }
        case MODE_EDGE:   { glyph = select_edge_aware(mat, stats); }
        default:          { glyph = select_shape_match(mat, stats, id.xy); }
    }
    glyph = apply_hysteresis(id.xy, glyph, stats, mat);    // uses cells_prev
    let colors = apply_color_rule(mat, stats, glyph);
    cells_out[id.y * G.grid.x + id.x] = Cell(glyph, pack(colors.fg), pack(colors.bg), flags_for(mat, stats));
}
```

### D. ADR template (`docs/adr/NNNN-title.md`)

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

### E. Risk register

| Risk | Likelihood | Impact | Mitigation |
|------|-----------|--------|-----------|
| Glyphize does not reach the reference look | Medium | High | Spike S1 first; layered quality modes; authored glyph art fallback |
| Readability complaints (cf. reference game feedback) | High | High | Protected UI layer, intensity settings, readability checker, S3 |
| Cross-platform float divergence breaks replays | Medium | Medium | Fixed-point logic, `libm`, S6, cross-OS CI hash comparison |
| egui/wgpu version coupling blocks upgrades | Medium | Medium | Pin as a set, S5, upgrade playbook in `docs/deps.md` |
| Scope creep (MMO, full editor, 3D) | High | High | Non-goals list, vertical slice, ADR gate for scope changes |
| Windows-only bugs discovered late | Medium | Medium | Windows CI from week one, real-device testing each milestone |
| bevy_ecs API churn | Medium | Low-Med | Facade in `gf_world`, pinned version, upgrade as a task |
| Authoring cost of 2.5D layers (normals/depth/material maps) | Medium | High | Blender pass export script, generation tools, reuse via tilesets |
| Shader hot-reload errors crash dev loop | Low | Low | Fail-soft policy, previous pipeline retained |
| Performance on integrated GPUs/Steam Deck | Medium | Medium | S2, configurable density, candidate list limits, perf CI tracking |
| Font licensing issues | Low | Medium | Bundle only redistributable fonts; track licenses |
| Solo-dev burnout / unclear first game | Medium | High | Milestone sizing, vertical slice with fixed scope, ship small |

### F. Glossary of settings (initial `GraphicsSettings`)

| Setting | Type | Default | Notes |
|---------|------|---------|-------|
| `world_cell_px` | UVec2 | (6,12) logical | after DPI scaling |
| `ui_cell_px` | UVec2 | (10,20) logical | floor enforced |
| `glyphize_mode` | enum | ShapeMatch | per-material override |
| `supersample` | u8 | 2 | |
| `hysteresis` | f32 | 0.15 | |
| `dither` | enum | WorldAnchoredBlueNoise | |
| `palette_quant` | Option<PaletteId> | None | |
| `camera_snap` | enum | decided by S8 | |
| `glow_strength` | f32 | 0.6 | UI exempt |
| `effects_intensity` | f32 | 1.0 | global multiplier |
| `crt` | bool | false | |
| `reduce_motion` | bool | false | |
| `high_contrast_ui` | bool | false | |
| `vsync` | enum | Fifo | |
| `fullscreen` | enum | Borderless | |

---

*End of document. Update this file as decisions change; log material changes as ADRs.*