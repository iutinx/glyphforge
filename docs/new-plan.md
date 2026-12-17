---
title: Fisch plan
aliases: [fisch, fishing-game]
tags:
  - glyphforge
  - plan
  - fisch
status: proposal
milestone: M13 (engine) + F1–F6 (game)
updated: 2026-12-16
---

# Fisch: a 3D-model ASCII fishing game on Glyphforge

> [!abstract] What this note is
> The plan for building a Fisch-style fishing game (fish, sell, upgrade rods,
> unlock biomes) on this engine, with an ARPG camera (Path of Exile / League of
> Legends angle) and **real 3D models** rendered as ASCII with depth-based
> opacity. It says what the repo already has, what has to change, in what
> order, and what each step has to prove.
>
> It follows the format of [next-steps.md](next-steps.md). `games/vertical_slice`
> (Ruins Outpost) is **not touched**: it stays on M10 polish. Fisch is a second
> game in `games/fisch`.
>
> **This plan is a living document.** Fisch is the second game and the first
> proving ground for fixed-angle meshes and water; more games and more scope
> will follow. The engine slices are written to be reusable, not fisch-specific,
> and this plan changes as they land.

---

## 1. The target

| Aspect | Target |
|---|---|
| Camera | Fixed-angle orthographic, ARPG style: about 50–55° pitch. **Yaw 0** (League of Legends look) for F1–F5 — preset data only, no projection change. The mockup's 40° Path-of-Exile yaw is a conditional later slice (ADR 0009 D2). At yaw 0, pitch 52° is `k_depth 0.788, k_height 0.616, depth_a 0.616, depth_b −0.788`. |
| Models | Fisher, fish, dock, props are **real meshes**, not ASCII-drawn sprites. Their silhouettes come from geometry. |
| Look | A glyph ramp picks density from light; colour comes from the scene; **opacity and density fall off with depth**; silhouettes get outline glyphs (`\| / - \`); emissive things (lantern, lure, glowing fish) get a glow halo. |
| Biomes | Pond (dawn), swamp (dusk), moonlit lake, volcanic lake. A biome is **data**: a palette, light, glyph materials, water settings and post-fx preset. |
| Game | Cast, wait, bite, reel (tension mini-game), catch, inventory, sell, buy rods and bait, unlock biomes by rod tier. |

---

## 2. What the mockup proved

`fisch_ascii_preview.html` is a self-contained, software-rendered prototype (a
browser canvas demo, no GPU; the rasterizer, the lighting and the water are all
plain JavaScript). It rasterizes low-poly meshes into a G-buffer, lights them,
applies underwater shading, then converts cells to glyphs. It is **not** engine
output. It proves the look is reachable and shows which pieces are needed.

| Mockup piece | Engine counterpart | State today |
|---|---|---|
| Software mesh rasterizer into albedo / normal / depth / material id / emissive | A new `MeshPass` writing the existing **six**-target G-buffer (the baked-shadow target included) | **missing** |
| Deferred lighting (key light, ambient, point lights for lantern and glowing fish) | `LightingPass` (`lighting.wgsl`) | **partly**: ambient + point lights exist; the directional key light does not (M13f) |
| Underwater absorption, caustics, glints, ripple rings, shoreline foam | A new `WaterPass` | **missing** |
| Cell glyph from density ramp (Mode A) | `GlyphizePass` Mode A | exists |
| Outline glyphs oriented by silhouette (Mode B) | `GlyphizePass` Mode B + `edge_overlay` | exists |
| Per-cell alpha from depth | `Cell.fg: Rgba8` already carries alpha | exists, but **no source for the value** (and the glyphize rules hardcode alpha 255 today; M13g) |
| Bloom halos in empty cells | `GlowPass` (HDR) and `CellFxPass` | partly: no glyph-halo rule |
| Per-biome look | `.glyphmat.ron`, `GraphicsSettings`, `PostFinalPass` presets | **ingredients only**: no per-biome keying mechanism; a game-side `BiomeLook` applies it (F5) |
| HUD (tension bar, status) | `gf_ui` | exists |
| Pass switcher (lit / normals / depth) | `ViewPass` debug viewer | exists |

What the mockup does **not** prove: temporal stability while the camera or fish
move (S8 shimmer), Mode C shape matching on mesh silhouettes, GPU cost, and
compositing meshes with tiles and sprites.

---

## 3. What the repo constrains

These were found by reading the code, not assumed.

1. **Meshes are a declared non-goal.** [architecture.md](architecture.md) §1.3: "Full 3D (free camera, meshes, skeletal animation). The world is 2.5D." The risk register (§21 appendices) also lists "scope creep (MMO, full editor, 3D)" as high likelihood and high impact, mitigated by an ADR gate for scope changes. Fisch needs an ADR to amend this. **Done: ADR 0009 (accepted 2026-12-16).**
2. **The scene pass has no depth buffer.** `scene.rs` draws tiles far to near ("the painter's order is the only depth there is", `depth_stencil: None`). The G-buffer `Depth` target is an `R32Float` **colour** target, not a depth attachment. A mesh pass needs real depth testing against what the scene pass already drew.
3. **Depth has a fixed convention.** `depth = dy·depth_a + dz·depth_b` (`Projection25`). Meshes must write the same value so they sort correctly against tiles and sprites.
4. **`Projection25` has no yaw.** Screen X is always world X. `isometric_like` is an oblique shear (`k_depth` 0.577), not a rotation. A Path-of-Exile 45° look needs a rotation added. A League-of-Legends look (yaw 0) works today. A rotation-like preset (`k_depth = sin p`, `k_height = cos p`, `depth_a = cos p`, `depth_b = −sin p`) reproduces an ARPG pitch at yaw 0 with no code change.
5. **G-buffer formats:** albedo `Rgba8UnormSrgb`, normal `Rgba8Unorm`, depth `R32Float`, material `R16Uint`, emissive `Rgba16Float`, **shadow `R8Unorm`** (M11.4; the lighting pass multiplies light by it). The material id already selects the glyph material per pixel, so a mesh can pick "fish" or "wood" by id.
6. **`unproject_at` exists** on `Projection25`, so a post pass can rebuild world position from depth. This is what makes screen-space water shading possible. `lighting.wgsl` already implements the same formula in WGSL — the WaterPass copies it.
7. **Cells already support alpha.** `Cell { glyph, fg: Rgba8, bg: Rgba8, flags }` and `Rgba8::blend_over` handle translucent foregrounds. Depth opacity needs a new *input*, not a new cell format — but the glyphize rules hardcode alpha 255 on both the CPU and the GPU, so the new rule is a lockstep change.
8. **The extract carries tile layers, painted layers, sprites, lights, settings and free glyphs** (`RenderWorld`). It has no mesh list.
9. **No mesh-loading dependency** appears in [deps.md](deps.md).
10. **Layer rules apply.** `gf_world` and `gf_sim` never touch `wgpu`. Mesh *components* are plain data in `gf_world`; mesh *assets and passes* live in `gf_render` (precedent: ADR 0004, tileset and spritesheet live with the crate that owns the concept).
11. **Determinism.** Fish positions, bites and catches are simulation state (fixed point, `SimRng`). Body wiggle, ripples and glints are cosmetic and use frame time or `RenderRng`.
12. **Lighting is ambient + point only.** `LightKind` has no directional variant ("the directional light of the document is not here yet"). The mockup's biomes are lit by a directional key plus a two-tone (sky/ground) ambient; M13f adds both.

---

## 4. Decisions to make (ADR 0009)

One ADR, "Fixed-angle meshes", settles these. **Settled with the author on
2026-12-16; the ADR is `docs/adr/0009-fixed-angle-meshes.md` (Accepted).**
Recommended answers are in bold.

| # | Decision | Options | Recommendation |
|---|---|---|---|
| D1 | Scope of 3D | (a) stay 2.5D, pre-render models to sprites via M11 painted layers; (b) allow **fixed-angle orthographic meshes**, no free camera, no skeletal animation | **(b).** Fish thrash in any direction while reeling; pre-rendering many headings per species is heavy. Keeps "no free camera, no skeletons" intact. |
| D2 | Camera yaw | (a) yaw 0 (League of Legends look), no projection change; (b) add yaw to `Projection25` (Path of Exile look) | **(a) for F1–F5.** Ship on preset data. Decide on (b) after seeing the mockup at yaw 0; the yaw slice stays conditional (M13b) and must include the editor viewport path. |
| D3 | Mesh format | (a) procedural builders in game code only; (b) engine `.glyphmesh` format with offline glTF import | **(a) first, (b) after.** The mockup's fish and character are procedural and look fine. Add `gf_cli mesh import` (glTF to `.glyphmesh`) once an artist needs it. The `gltf` crate then lives in the tool, not the runtime. Needs a [deps.md](deps.md) row. |
| D4 | Animation | (a) vertex-shader wiggle (head-to-tail sine); (b) skeletal | **(a).** Enough for fish. The fisher can be rigid parts plus a few animated transforms. Skeletal stays a non-goal. |
| D5 | Water | (a) real transparent surface; (b) opaque G-buffer plus a post-pass that shades what is below the surface | **(b).** The G-buffer is opaque and deferred; blending would break it. See M13f. |
| D6 | Mesh depth testing | (a) re-render tiles with a depth buffer; (b) seed a depth attachment from the scene pass's `R32Float` depth, then draw meshes with depth testing | **(b).** Does not disturb the painter's-order tile pass. The seed remaps the sort key (linear in world space) into clip depth with one scale+offset; with the pitch-52 preset the key is the true view depth. |

---

## 5. Engine work: M13, meshes and water

New milestone, independent of M10 and of the parked M12 items (§8.5 procedural
scene materials, height-field tile shadows). Slices touch `gf_world`,
`gf_render`, `gf_cellgrid`, `gf_testing` and docs, all dependency-downward.

| Slice | Crates | What lands | Done when |
|---|---|---|---|
| **M13a** ADR 0009 | docs | The decisions in §4. Updates architecture §1.3, §7 and §8. | ADR merged. Non-goal rewritten to "no free camera, no skeletal animation; fixed-angle orthographic meshes allowed". |
| **M13b** projection yaw *(only if D2 = b)* | `gf_world` | `Projection25` gains a ground-plane rotation (fixed-point angle, trig via `gf_core::dmath`). `project`, `unproject_at`, `is_invertible` and tile parallelograms updated. | Existing presets are bit-identical at yaw 0. Round-trip project/unproject tests at several yaws, including the editor viewport path. `layers` and `deny` clean. |
| **M13c** mesh data | `gf_render` (asset) | `MeshFile` (versioned RON or binary), `MeshAsset`, loader. Vertex layout: position, normal, vertex colour, optional emissive. Per-mesh material id. Procedural builders (box, beam, sphere, cone, revolved fish body) as a **separate game-side helper** so the runtime format stays small. | Round-trip and validation tests. Bad meshes fail soft to a placeholder cube with a logged error. |
| **M13d** components and extract | `gf_world`, `gf_render` | `Mesh25 { mesh, material, tint, emissive_scale, wiggle }` component; a fixed-point `Orientation25` (yaw, optional pitch); `ExtractedMesh` list in `RenderWorld`, with the orientation interpolated between ticks like transforms are. | The extract hands meshes over; the sim never imports rendering; `state_hash` unchanged for existing games. |
| **M13e** `MeshPass` | `gf_render` | (1) depth-seed fullscreen pass copies (remaps) the scene `R32Float` depth into a `Depth32Float` attachment; (2) meshes draw with depth testing into **all six G-buffer targets** (MRT), the shadow target cleared to white, using the `Projection25` map and the same depth formula; (3) WGSL vertex wiggle; (4) per-mesh material id and emissive. | Golden image of a known scene. **Parity test:** a mesh behind, inside and in front of a tile wall sorts correctly (and against a painted layer). `FrameTimer` numbers recorded. Fail-soft on shader or asset errors. |
| **M13f** `WaterPass` and the biome light | `gf_render`, `gf_world` | A `WaterBody` scene element (level plus region; a tile material id can mark the region) — **scene format v3**, one bump covering it and the directional light field. A directional key light (`LightKind::Directional`) and a two-tone ambient term in `lighting.wgsl`. A pass after `LightingPass` that rebuilds world position from depth (`unproject_at`), then applies absorption tint, caustics, sky reflection, glints, shoreline foam and ripple rings, and writes a new **visibility + glint** target (`Rg8Unorm`, cleared to full in scenes with no water) for Glyphize. Per-biome `WaterSettings` (RON, versioned) — the schema is the mockup's `BIOMES` dict: absorption `kA`, falloff `kV`, caustics, sparkle, foam, mist, sky reflection, `waterEmit`, and a per-material absorption exemption (fish absorb 45% of the seabed). Ripple sources come from sim events (position, start tick) so the sim stays deterministic; their propagation is frame-time cosmetic. **In three slices: M13f1 is the pass, the mask and the settings (done); M13f2a is the biome light (done); M13f2b is the look.** | Golden per biome preset. Pixels above the waterline are untouched (test). Visibility falls with depth below the surface (test). |
| **M13g** Glyphize reads visibility | `gf_cellgrid`, `gf_render` | Glyph material format **v3** (migration from v2): a colour/opacity rule such as `opacity: FromVisibility(curve)` that scales `fg.a` and shifts ramp density. Update `reference_glyphize` (CPU) and the GPU pass **in lockstep** (both hardcode alpha 255 today), plus the `GpuMaterial` layout and the migration chain. Check Mode B/C outline quality on mesh silhouettes and tune weights. | CPU/GPU parity tests pass with the new rule. Existing v2 materials load unchanged. **New harness:** a scripted camera pan with moving fish, counting changed cells per frame against a budget (the S8 harness was throwaway and is not in the repo). |
| **M13h** glyph halos *(optional)* | `gf_render` | A `CellFxPass` rule that writes light glyphs (`.` `:`) around strong emissive cells, using the glow colour. Complements the existing HDR `GlowPass`. | Goldens; can be turned off in `GraphicsSettings`. |

Order: a → (b) → c → d → e → f → g → (h). c and d can overlap; f and g can
overlap once e lands.

> [!note] Interop with the painted layers
> The depth-seed in M13e and the per-pixel depth the painted layers already
> write (M11.2) use the same `R32Float` target and the same
> `dy·depth_a + dz·depth_b` convention, so meshes depth-test against painted
> layers for free. What M11 did **not** land is §8.5, the procedural scene
> materials — Fisch does not need them: the water animation lives in the
> `WaterPass`, not in a scene-material snippet.

---

## 6. Game work: `games/fisch`

New crate beside `games/vertical_slice`, same structure: `lib.rs`, `plugin.rs`,
`sim.rs`, `ui.rs`, `assets/`, plus the project model (`project.ron`,
`gf_assetc validate games/fisch` in the CI assets-validate job).

### 6.1 Modes

```rust
pub enum FischMode {
    Title, Dock, Cast, Wait, Reel, CatchResult, Shop, Inventory, Pause,
}
```

This is the same shape as `SliceMode`. `Shop` replaces `Dialog` and `Reel`
replaces `Battle`.

### 6.2 Data files (all versioned `.ron`, lowercase `snake_case`)

| File | Holds |
|---|---|
| `fish.ron` | id, biome, size range, rarity, base value, pull strength, mesh params (length, girth, height, tail), colour, glow |
| `rods.ron` | id, cast range, reel speed, max pull, price, tier |
| `bait.ron` | id, rarity bias, price |
| `biomes.ron` | id, scene, `water_settings`, glyph-material set, light, post-fx preset, `unlock_rod_tier`, fish table |
| `economy.ron` | price curves, sell multipliers |
| `en.strings.ron` | shop and dialog text through `StringTable` |

### 6.3 Reel mini-game

Tension bar: a moving indicator is kept inside a target zone while progress
fills. Driven by a per-catch `SimRng` stream (named from a deterministic
counter, e.g. `stream("fisch_reel_7")`, never from iteration order), advanced
once per sim tick, input through `ActionFrame`. It is isolated in `sim.rs`, so
it can be swapped later for rhythm or timing.

### 6.4 Slices

| Slice | What lands | Done when |
|---|---|---|
| **F1** scaffold | Crate, `Title` and `Dock` modes, one biome, camera preset, tiles and placeholder **sprites** (meshes arrive in F3). | Stand on the dock, camera correct, pond glyph materials applied. CI green on three OSes. (**Done 2026-12-17.**) |
| **F2** cast, wait, bite, reel | State machine, deterministic fish roll from `fish.ron`, tension mini-game, `CatchResult`. Fish are sim entities (fixed-point position, heading). | 10k-tick determinism test on the reel sim, mirroring the S6 spike. A catch is fully playable on keyboard and gamepad. |
| **F3** models in the scene | Fisher, fish and dock as meshes (needs **M13e**). Fish wiggle, rod tip and line (a thin beam mesh), bobber. | Fish silhouettes read clearly as models at normal zoom in a golden. |
| **F4** inventory and economy | Inventory component, `Shop` mode (sell fish, buy rods and bait) with `gf_ui` widgets. | Sell a fish, buy a rod, state round-trips through save/load like `SliceSaveData`. |
| **F5** water and biomes | Water look (needs **M13f/g**), second biome, `unlock_rod_tier` gating, per-biome presets applied through a game-side `BiomeLook`. | Cannot enter the swamp without the required rod. Biomes are visually distinct. Opacity falls with depth in goldens. |
| **F6** polish | Bite and catch juice (ripples, shake, glow pulse), audio via `gf_audio`, HUD, readability check. | A stranger can play 5 minutes across 2 biomes and it feels intentional. |

Dependencies: F1 starts immediately. F2 and F4 do not need the mesh pass. F3
needs M13e. F5 needs M13f and M13g.

---

## 7. Art direction spec

One table for the look; each row becomes data, not code.

| Rule | Value |
|---|---|
| Model readability | A model should be **at least 6 cell rows tall** on screen. Height is foreshortened by cos(pitch), so zoom in tighter than a normal ARPG. **Settled in F1:** `ppu = 100` (the mockup's 3×6 cell and `ppu: 50` at the engine's 6×12 cell), which is a model of ~1.17 units of height for six rows and a 2.5-unit fish ~41 columns wide. |
| Silhouette | Mixed cells (object partly covering background) get an outline glyph from the shape; interior cells get a density ramp from light. |
| Depth opacity | Glyph density and alpha both fall with depth below the surface. Deep seabed is sparse and faint; fish dim as they sink. |
| Absorption exemption | Fish and props absorb less than the seabed (45% in the mockup) so they stay readable at depth. |
| Water | Wave texture from the density ramp modulated by ripple normals; sparkle glints become `*` / `+` at full alpha. Ripple rings around the bobber and a hooked fish. |
| Emissive | Lantern, lure and glowing fish add light to nearby cells and a glow halo. |
| Per-biome ramps | Pond ` .:-~=+oO0@`, swamp ` .,;:~=*%&`, moonlit ` .\`:*oO0`, volcanic ` .:-=+*x%#@`. |
| Palette per biome | Sky, key and ambient light, water colour, absorption, terrain, wood, foliage, fish colours, mist. |
| Readability | The HUD uses `PROTECTED` cells and passes `check_ui_readability`. |

---

## 8. Test strategy

| Area | Tests |
|---|---|
| Mesh pass | Golden images; depth-parity scene against tiles **and painted layers**; fail-soft shader and asset paths |
| Water pass | Goldens per biome; "nothing changes above the waterline"; visibility monotonic with depth |
| Glyphize | CPU reference vs GPU parity with the visibility rule; v2 to v3 material migration |
| Stability | **New harness:** a scripted camera pan with moving fish, counting changed cells per frame against a budget (the S8 harness was throwaway and does not exist in the repo) |
| Determinism | Reel sim 10k-tick hash; fish roll and path hash; save/load round trip |
| Layers | `gf_cli layers` and `cargo deny` on every slice |
| Performance | `FrameTimer` before and after M13e and M13f; set the budget from the numbers, not a guess |

Definition of done per slice is the one in [next-steps.md](next-steps.md) §4:
three-OS CI, fmt and clippy clean, tests and goldens reviewed, layers and deny
pass, docs and [progress.md](progress.md) updated, new dependency noted in
[deps.md](deps.md).

---

## 9. Risks and open questions

| Risk | Why it matters | Mitigation |
|---|---|---|
| Tiles and sprites are painter-sorted; meshes are depth-tested | Billboard sprites have one depth value per sprite, so a mesh can clip through them | Keep the fisher and fish as meshes; use sprites only for flat UI-like props. Test intersections in M13e. |
| Glyph flicker on moving meshes | Edge glyphs re-pick every frame | Existing temporal hysteresis (S8, ADR 0005); extend the new harness to meshes. `CameraSnap::ToQuarter` is already the default. |
| Water by post-process only | At shallow angles the refraction-free assumption shows seams near the shoreline and under the dock | Keep pitch above about 40° in the game; shoreline foam hides the join. |
| Yaw distorts tile art | Rotated parallelograms shear painted tiles | Start at yaw 0 (D2). Use generated or flat tiles if yaw is added. |
| Scope creep toward full 3D | Meshes invite skeletons, shadows, free camera | ADR 0009 states the limits; the ADR gate for scope changes in the risk register applies. |
| Model pipeline | glTF import adds a dependency and tooling | Defer (D3); procedural builders first. |
| Licence blocker | O12 (the engine's licence) is still open and blocks any public release | Unchanged by this plan. |

Open questions, **answered 2026-12-16**:

1. **Yaw:** yaw 0 (League of Legends look) for F1–F5; look at the mockup's yaw
   slider before ever cutting the 40° slice.
2. **Meshes:** procedural builders are enough for the first playable; glTF
   import comes later, in the tool.
3. **Shadows:** none for F1–F6 — the mockup proves the look holds without them.
   A WaterPass retrofit (darkening the bed near fish) is the cheap fallback.
4. **Repo:** fisch stays in this workspace under `games/`.

---

## 10. Suggested first steps

1. ~~Write **ADR 0009** (M13a) and settle D1–D6.~~ **Done 2026-12-16** (branch
   `m13-meshes`).
2. ~~Start **M13c and M13d** (mesh data, component, extract) on `m13-meshes`.~~
   **Done 2026-12-16.**
3. ~~In parallel, cut `games/fisch` and build **F1** on tiles and placeholder
   sprites.~~ **Done 2026-12-17** (the scale convention is in §1: `ppu = 100`).
4. ~~Land **M13e** (mesh pass) and move F3 onto real models.~~ **M13e done
   2026-12-16**; F3 is next after the water.
5. ~~**M13f1**: the water pass and the visibility target.~~ **Done
   2026-12-17.** The region is a mask of the tiles of the water material
   (which is what lets the lake be painted in the editor and the water
   follow), the bed is authored below the level, and the look is a
   `*.water.ron` file (`WaterSettings`, a resource of the world).
6. ~~**M13f2a** — the biome light.~~ **Done 2026-12-17.** The key light is
   `LightKind::Directional`, its direction is the `Orientation25` of its
   entity, the ambient is two-tone through a new `ground_colour`, and the
   scene format is **v4** with a v3→v4 migration. The pond says its dawn.
7. **M13f2b** — the look (caustics, foam, glints, ripples, mist, the sky
   reflection) in `water.wgsl`, reading the fields the `*.water.ron` file
   already carries, and the ripple sources the simulation hands over.
8. **M13g** — the glyphize reads the visibility: the glyph material v3,
   the opacity rule, the CPU/GPU lockstep, the stability harness.
9. **F2** beside the engine work (it touches only `games/fisch`), then
   **F3** (the models), then the editor authoring path.

The mockup is the visual reference for steps 6 and 7: match its fish,
fisher and four biomes, then tune.
