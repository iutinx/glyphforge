---
title: Next steps
aliases: [roadmap, plan]
tags:
  - glyphforge
  - plan
status: active
milestone: M4
updated: 2026-12-11
---

# Next steps

> [!abstract] What this note is
> The forward look: what is left, in what order, and what each step has to
> prove. [[progress]] is the log of what happened; this is what happens next.
> The design is [[architecture]]; the open questions are its §20.

> [!warning] Everything below is verified on macOS only
> Continuous integration has **never run**. Until the jobs of [[architecture]]
> §16 have run on macOS, Windows and Linux, nothing in this note is
> cross-platform, the determinism goldens included. See [[progress]] §2.

---

## 1. Where the project stands

Branch `m3-scene`, pushed. The last code commit is `a3ce8e5` — the sprites,
which closed M3 — and the commits after it are the documents; the newest of
them is the top row of §8. The 483 tests of [[progress]] §1 are green on
macOS; nothing should be called green anywhere else until CI has run.

| Milestone | State | Where |
|---|---|---|
| **M0** foundations | done | `m0-workspace-skeleton`, the GitHub default branch |
| **M1** window, GPU, cell grid | done, macOS only | `m1-platform` |
| **M2** app model, sim, assets | done **except the gamepad half of the input layer** | `m2-app-sim` |
| **M3** 2.5D scene to G-buffer, lighting | done **except the painted layers** (deferred by the author, 2026-12-11) | `m3-scene` |
| **M4** glyphize v1 | **next** | — |

What the tree holds now, because M4 builds on all of it:

- The world is drawn: the extract, the G-buffer (four targets), the scene pass
  for the tile layers and the sprites, the lighting pass, and the debug view
  with its six things to show (`v` walks them: the cells, the four targets and
  the lit world).
- The projection and its **inverse** are in `gf_world`, with the four presets
  of §7.1, and the camera already carries `CameraSnap::ToQuarter` and
  `CAMERA_HYSTERESIS = 0.15` (spike S8).
- The glyph side of the cell grid is already there: `GpuCell` (16 bytes), the
  `GlyphSet` type with its tags, the baked `GlyphDesc` (4×8 coverage, mean,
  orientation, 48 bytes) and the glyph table of the atlas.
- The present pass draws **several layers in one pass**, the later ones
  blending over the first, and its `Layer::cell_buffer()` hands out the buffer
  a pass may write into. That is the hook the glyphize will use.

What is **not** there, and M4 is where it arrives:

- the glyphize itself: no material table, no compute pass, no `cells.world`;
- the **emissive** target of the G-buffer (§8.3 lists it; [[progress]] §6 says
  it arrives with the glyphize);
- `cells.world.prev`, the history the hysteresis reads;
- the `#include` preprocessor for WGSL (§8.9), deferred to M4;
- the glyph set as a **file** — it is still the `BLOCKS` list in
  `tools/gf_fontbake/src/manifest.rs`.

---

## 2. The three things to clear before M4

None of these is on the M4 path, and the first is one click. All three are
cheap to do and expensive to leave, and they are the reason M4 should not be
started in the dark.

1. **CI has never run — but it is one pull request away.** The workflow file
   is on the default branch (`m0-workspace-skeleton`, since the first commit
   `3f9c4c2`), and `on: pull_request:` has **no branch filter**, so GitHub
   runs the jobs for a pull request into **any** base branch. `main` is needed
   only by the `push` trigger. The reason the jobs have never run — **0 runs**,
   checked against the API on 2026-12-11 — is that **no pull request has ever
   been opened**.
   The first one is
   `https://github.com/iutinx/glyphforge/compare/m0-workspace-skeleton...m0-gf-core?expand=1`;
   the rest of the stack follows, and an M4 slice is verified by a PR into
   `m3-scene`. The full history is in [[progress]] §2.
   > [!important] Nothing is cross-platform until a job has run
   > Until then every number in this file is a macOS number, and the
   > determinism goldens are one machine's goldens. There is no Windows
   > machine here, so this is the only way that half of the acceptance is
   > checked at all.
2. **The gamepad half of the input layer.** `gf_platform` does not poll a
   stick, so `gilrs` is still in "planned, not yet added" in [[deps]] and the
   bindings file has no gamepad bindings. This is the one unmet item of M2's
   own acceptance.
3. **`gf_assetc` is a stub.** Eight lines. The asset compiler of §11.5
   (`validate`, `build`, `bake-fonts`) is what CI's `assets-validate` job
   runs and what packaging needs. It is not needed for M4, and it is needed
   before M8.

---

## 3. Milestone 4 — the glyphize, the critical one

[[architecture]] §17 calls M4 the critical milestone, and it is where the
engine's whole premise is either made or broken: the world has to **read as a
picture made of characters**.

### 3.1 The acceptance

| The acceptance (§17) | How it is measured |
|---|---|
| the demo scene reads as a coherent glyph image | the sandbox, the demo scene, in the six views of the debug viewer (the cells, the four targets and the lit world); the author's eyes |
| the CPU/GPU parity test passes | the compute pass and `reference_glyphize` are run over the same synthetic G-buffers, and the cells are compared glyph for glyph |
| no visible flicker on static frames | the cell buffer is read back on a still frame, twice, and compared; a static frame is a frame that changes nothing |
| performance within §9.8 on at least one iGPU | the pass timings of the sandbox: the glyphize ≤ 1.5 ms at ~30k cells, the whole frame ≤ 8 ms |

### 3.2 The slices

| Slice | Crate | What lands | Done when |
|---|---|---|---|
| **M4a** | `gf_cellgrid` | the glyph material as data: the type, the versioned RON file, the loader, a page beside [[formats/versioned_ron]]; the **glyph set becomes a file** and the baker reads it | the file round-trips through `read_versioned`; the baker bakes from a file; a page beside [[formats/versioned_ron]] describes the format |
| **M4b** | `gf_cellgrid` | the **CPU reference glyphize** (§9.7): the statistics of §9.2, the modes A/B/C of §9.3, the colour rules of §9.4, the tie-break rules | a synthetic G-buffer gives a `CellBuffer`; the goldens are snapshots |
| **M4c** | `gf_render` | the compute pass, mode A: the WGSL, the material registry and the table upload, `cells.world` | a device test draws a scene and reads the cells back |
| **M4d** | `gf_render` | mode B, and the edge overlay as a switch of its own | a material with edges on and off is compared |
| **M4e** | `gf_render` | mode C, the shape matching against the baked descriptors | the candidate list is bounded and the cost is a quarter of the pass |
| **M4f** | `gf_render` | the colour rules on the GPU; the **emissive** target joins the G-buffer | the glow source is written by the scene pass |
| **M4g** | `gf_render` | temporal stability: `cells.world.prev`, the hysteresis of 0.15, the motion gating, the world-anchored dithering | a static frame is byte-identical frame to frame |
| **M4h** | `gf_render`, `gf_gpu` | the world on screen: the present pass draws the GPU-owned cell buffer, the `#include` preprocessor, and the debug viewer's *picture* shows the glyphized world | the sandbox shows the world as glyphs; a shader can include another |
| **M4i** | all of it | the parity test, the flicker test, the performance numbers, the docs | §3.1 is met, and this note is updated |

Every slice is one commit on one branch, and every slice ends with the
checklist of [[architecture]] §19.4.

The branch of M4 is `m4-glyphize`, off `m3-scene`, and the stack is linear:
`m0-workspace-skeleton` → `m0-gf-core` → `m1-platform` → `m2-app-sim` →
`m3-scene` → `m4-glyphize`. A slice is verified by a pull request into
`m3-scene`, which runs the jobs today (§2) — it does not wait for `main`:

```sh
git switch -c m4-glyphize m3-scene
```

### 3.3 The first slice in files

The format of a milestone session is [[architecture]] §19.2: *first produce a
plan listing files to create/change and tests to add; wait for confirmation.*
This is that plan for **M4a**, the first slice of M4. M4b and the rest get
theirs when they are next.

| | File | What |
|---|---|---|
| create | `crates/gf_cellgrid/src/material.rs` | `GlyphMaterialFile` (the versioned RON), `GlyphMaterialAsset`, `GlyphMaterialLoader`, the modes, the colour rules, the weights — the pattern of `crates/gf_cellgrid/src/atlas.rs` |
| create | `crates/gf_cellgrid/tests/data/material_v1.ron` | the sample of version 1, for the migration test |
| create | `docs/formats/glyph_material.md` | the format page, beside [[formats/versioned_ron]] |
| create | `docs/formats/glyph_set.md` | the format page of the glyph set |
| create | `assets/fonts/glyph_sets/default.glyphset.ron` | the list, out of the baker |
| create | `docs/adr/0004-glyph-material.md` | the ADR of the first decision of §3.4 |
| change | `crates/gf_cellgrid/src/lib.rs` | the module and the exports |
| change | `crates/gf_cellgrid/src/glyph_set.rs` | the set is read from a file, not handed a list |
| change | `tools/gf_fontbake/src/manifest.rs` | `BLOCKS` goes; the file replaces it |
| change | `tools/gf_fontbake/src/bake.rs` | the bake takes the set from the file |
| change | `tools/gf_fontbake/src/main.rs` | the path of the set, as a flag |
| change | `docs/architecture.md` §11.2 | the loader crate of a glyph material — the ADR's decision |

The tests, in the order they are written:

1. the file round-trips through `read_versioned`, and a file of a version the
   engine does not know is refused before its data is read;
2. a field the engine does not know is a warning in development and an error
   in strict mode — the fields are those of a default value of the type;
3. the migration chain is **empty** at version 1, and the first change of the
   shape adds the step (the atlas is the example);
4. the candidates are authored as **characters** and resolved to atlas indices
   through the glyph table; a character the atlas does not have is a warning
   and the fallback glyph;
5. **the bake does not move a byte.** The atlases under `assets/fonts/bake/`
   are golden today, and the bake is deterministic, so lifting the list of
   characters into a file must leave every one of those files what it is.
   That is the proof the move was a move and not a change.

### 3.4 The decisions M4 settles

Each of these changes something the architecture left open, so each wants an
ADR before or with the slice that lands it. The house rule: a numbered ADR is
`NNNN-short-title.md` in `docs/adr/` **and a row in that folder's index**
(`docs/adr/README.md`); a spike verdict is `spike-*.md` and takes no number.

1. **Where the glyph material lives.** §11.2 says the loader crate of a glyph
   material is `gf_render`; §9.7 says the CPU reference is
   `gf_cellgrid::reference_glyphize`, and `gf_cellgrid` is L2, which cannot
   look up at L4. The precedent does not settle it by itself:

   | File | Where it lives | What it describes |
   |---|---|---|
   | the atlas | `gf_cellgrid` | the coverage of the cell grid — a cell-grid thing |
   | the tileset | `gf_render` | what the scene pass writes — world content |
   | the sprite sheet | `gf_render` | the frames of an actor — world content |

   The rule under the examples is that a file lives with the crate that owns
   the thing it describes, and a material describes glyphs, ramps and
   colours — cell-grid concepts. **Recommendation: the type, the file, the
   loader and the CPU reference in `gf_cellgrid`**; `gf_render` owns the
   registry, the table upload and the pass. The other way is honest too: keep
   §11.2 and put the reference in `gf_render` with it, which breaks §9.7
   instead. Either way one line of [[architecture]] changes, and the ADR says
   which and why.
2. **Characters or indices.** A material is authored as **characters** (the
   ramps, the candidate lists), and the loader resolves each character to an
   atlas index through the glyph table. The GPU table holds indices, never
   characters. A character the atlas does not have is a warning and the
   fallback glyph.
3. **The material id space.** The G-buffer's material target is `R16Uint`
   (§8.3), so the id is an index into the table and the table has a bound
   (`MAX_MATERIALS`, the way `MAX_LIGHTS` bounds the lights). The ids are
   assigned by the renderer in the order of the materials' identities, and the
   tilesets and the sprite sheets refer to a material by id.
4. **The statistics of a cell.** §9.2 lists them. The spike of S1
   settled that the block is read sparsely, so the statistic that costs is the
   reading. **Recommendation: compute what the modes need** — the average
   colour and luma, the min and max, the material mode, the coverage — and
   drop the edge vector from the first version, because the edge overlay of
   S1 is drawn from the **depth and material boundaries**, not from a Sobel.
   Re-measure before adding it back.
5. **The tie-break rule.** Two candidates with the same score: the lower
   atlas index wins, and the iteration over the candidate list is in index
   order. It has to be the same in the WGSL and in the reference, and it is
   pinned by a test, because a tie is where the CPU and the GPU drift apart.
6. **The hysteresis is on the score, not on the glyph.** A cell keeps the
   glyph of the last frame unless the new best score beats it by more than the
   threshold. The threshold is 0.15, the number S8 measured. It is a setting.
7. **The world cells never touch the CPU.** `cells.world` is written by the
   compute pass and read by the present pass; there is no upload of a
   megabyte a frame. The present pass's `Layer` has one buffer today, so the
   world layer needs **two** and the glyphize ping-pongs between them.
8. **The failed material.** A material file that does not load, or a material
   id the table does not have, is a placeholder — the magenta `?` of §11.7 —
   and **one** deduplicated warning with the path. Never a panic, never a
   blank world.
9. **The palette quantisation and the material animations are not in M4.**
   The seam is left in the colour rule (a `palette` field that is `None`),
   and the shimmer of the water is M5. Deciding this now keeps M4's shader
   from growing a second set of uniforms it will have to change later.

### 3.5 What the spikes already settled

> [!tip] Do not re-litigate these
> The four spike ADRs in `docs/adr/` are the verdicts, and they are why M4 is
> smaller than §9 reads.
>
> - **The block is read sparsely.** Every third texel: 3.4 ms at 65k cells
>   instead of 25.7 ms, and the look does not change ([[adr/spike-s2]]).
> - **The supersample is one.** The G-buffer is the size of the picture, and a
>   cell covers the block of its own size ([[adr/spike-s1]]).
> - **The normal is `Rgba8Unorm` with three numbers**, not `Rg16Float`
>   ([[adr/spike-s1]]).
> - **The edge overlay is a switch of its own**, per material or global, and
>   not one of the three modes ([[adr/spike-s1]]).
> - **The camera snaps to a quarter of a cell**, and the hysteresis of 0.15
>   does more for the shimmer than the snap ([[adr/spike-s8]]).
> - **The materials matter more than the mode.** A scene with a good
>   material table reads even with the cheapest glyphize ([[adr/spike-s1]]).
> - **The UI backplate is about three quarters opaque**, and it is the reason
>   the present pass draws several layers ([[adr/spike-s3]]). M6's problem,
>   but the reason M4h may draw a second layer.

---

## 4. The remaining spikes

[[architecture]] §18 lists eight. Four are done and their verdicts are the
four spike ADRs. Four are not, and each has a milestone it is due before.

| Spike | Question | Due before | Why it matters now |
|---|---|---|---|
| **S4** | taffy vs a custom integer layout (§10.3, D14) | **M6** | it decides whether `gf_ui` grows a dependency or a layout engine; the spike is the decision |
| **S5** | does egui share a wgpu device with the engine? | **M7** | it decides the editor's architecture and the version lock of `wgpu` + `egui` + `eframe` |
| **S6** | is a toy sim bit-identical across the three OSes? | **as soon as CI runs** | it is the cross-platform determinism proof; without CI it is untested, and it is the cheapest thing CI can prove |
| **S7** | does the toolchain and packaging work end to end? | **M8** | signing and notarization on macOS, an installer on Windows; the risk is late and expensive |

The order §18 gives is still right: **S1 → S2 → S3** are done, and S5/S6/S7
are infrastructure, S4 belongs to M6, S8 is done.

---

## 5. Milestones 5 to 8, in outline

One row each. These are the shape, not the plan; each gets its own slice
table when its milestone is next.

| Milestone | What | Crates | Acceptance (§17) | Blocked by |
|---|---|---|---|---|
| **M5** effects | glow, cell wave, particles as glyphs, screen shake, optional CRT, `GraphicsSettings` and the accessibility toggles | `gf_render`, `gf_app`, `gf_world` (the settings resource) | each effect adjustable and disableable; the UI layer unaffected by glow | M4 |
| **M6** game UI toolkit | the widget tree, the layout (S4 decides), the core widgets, themes, focus navigation, prompts, the typewriter, the snapshot tests | `gf_ui` (empty today) | a battle menu and a dialog with controller-only navigation; snapshots pass; `reduce_motion` respected | M4, **S4** |
| **M7** editor E1 + E2 | the egui shell, the scene view, the console, the profiler, the hierarchy, the inspector, the Glyphize Tuner, the material editor, the cell inspector, undo/redo | `gf_editor` (empty today) | the look can be tuned and saved without leaving the editor; the `wgpu`/`egui` version matrix is documented in [[deps]] | M3–M5, **S5** |
| **M8** vertical slice | one explorable scene, a menu, a turn-based battle, audio, save/load, replay; packaging for both OSes | `games/vertical_slice`, `gf_audio` (both empty today); `gf_net` stays reserved | a stranger installs and plays ten minutes on either OS; CI produces the artifacts; the readability checker passes on all UI | M6, **S7**, **CI** |

---

## 6. The loose ends

Small, cheap, and not on the M4 path. Pick them up when a slice is waiting on
a build.

- **The present mode is a parameter, not a setting.** `PresentPolicy` is
  handed to `GpuSurface::create`; [[architecture]] appendix F lists `vsync`
  as a setting, so the policy has to reach it through the app layer. M4h
  touches the same code.
- **The DPI change across displays is a manual check.** The scale factor is
  followed, but a window cannot be moved to another display from the command
  line. Still open from M1.6.
- **The dev-dependency layer rule is a deviation.** [[architecture]] §4.3 was
  made stricter than the document's wording, so a lower-layer crate tested
  through `gf_testing` needs an ADR and an exception entry. Flagged for the
  author, still unwritten.
- **The licence is undecided** (open question O12). The workspace crates
  deliberately carry no `license` field, and `deny.toml` exempts unpublished
  members. Decide before accepting outside contributions.
- **The glyph set is still the baker's list.** `tools/gf_fontbake/src/manifest.rs`
  holds `BLOCKS`. M4a turns it into a file the baker reads, which is the
  third of the three items §7.5 of [[progress]] left open on purpose.
- **`gf_render` has no `atlas` module any more**, so §7 item 6 of
  [[progress]] ("the atlas loader is temporary") is stale: the loader is
  `gf_cellgrid::atlas::AtlasLoader` since M2. The file format it reads is the
  part that stayed.

---

## 7. The rules that do not change

- The layer table of [[architecture]] §4.3 is enforced mechanically
  (`cargo run -p gf_cli -- layers`), not by discipline. No exception without
  an ADR.
- `gf_sim`, `gf_world`, `gf_cellgrid` and `gf_ui` never depend on `wgpu`,
  `winit`, `egui` or any GPU/window crate. M4 adds no GPU code below L4.
- The simulation is deterministic: no wall-clock, no `HashMap` iteration
  order, no `thread_rng`, `libm` through `gf_core::dmath`, `SimRng` streams.
  M4's hysteresis and dithering are **presentation** — the world cells are
  render-side state, so they may use the render RNG and the frame index.
- Editor-only code never leaks into runtime crates.
- No `unsafe` without an ADR.
- Every data file is UTF-8, LF, lower case `snake_case`, with a `version`
  field and a migration path. M4a adds two formats and two pages.
- Every shader or asset failure fails soft: a placeholder and a logged error,
  never a panic.
- A new dependency needs a row in [[deps]]: name, version, licence, why,
  alternatives. M4 should need none; if it does, the row lands with it.

### The definition of done, per slice

1. It compiles on macOS and Windows CI.
2. `cargo fmt --all --check` and
   `cargo clippy --workspace --all-targets -- -D warnings` are clean.
3. Tests added or updated; the goldens reviewed.
4. The layering test passes.
5. The docs are updated: the public items documented, the relevant section of
   [[architecture]] updated if the design changed, [[progress]] updated with
   the slice and its test counts.
6. No new dependency without a note in [[deps]].

---

## 8. The log

One line per slice, newest at the top. This is where the next session looks
first.

| Date | Slice | What landed | Test count |
|---|---|---|---|
| 2026-12-11 | — | The branches pushed: `m3-scene` (this note) and `m2-app-sim` (the five close-out commits its remote was missing). The pull request is the step that makes the jobs run. | 483 |
| 2026-12-11 | — | The first slice given its files (§3.3, in the format §19.2 asks for), and the first decision given its second way: the tileset and the sheets are also precedents, so the rule is stated under the examples. | 483 |
| 2026-12-11 | — | This note extended: the CI blocker re-read (a pull request runs the jobs on any base), the branch of M4 named, the ADR index completed. | 483 |
| 2026-12-11 | — | M3 closed: the sprites are in, and the milestone's own list is done. The painted layers are deferred. This note written. | 483 |
