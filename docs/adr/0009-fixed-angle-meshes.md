# ADR 0009: Fixed-angle meshes

- Status: Accepted
- Date: 2026-12-16

## Context

`docs/architecture.md` §1.3 lists "Full 3D (free camera, meshes, skeletal
animation)" as a non-goal: "The world is 2.5D." The risk register (§21, risk
"Scope creep (MMO, full editor, 3D)", high likelihood and high impact) mitigates
scope changes with an ADR gate, and §16.3 requires an ADR for changes to the
decision table or the non-goals.

`games/fisch` (the plan in `docs/new-plan.md`) needs real mesh geometry: fish
that thrash in any direction while reeling, a fisher, a dock. Pre-rendering
models to sprites through the painted layers (M11) was considered and rejected:
a thrashing fish needs many headings per species, and the mockup
(`docs/fisch_ascii_preview.html`) shows the look is reachable with a
software-rasterized mesh pipeline.

The repo today (verified in code, 2026-12-16):

- The scene pass draws tiles far-to-near with `depth_stencil: None`; the
  G-buffer `Depth` is an `R32Float` colour target holding
  `dy·depth_a + dz·depth_b` (`crates/gf_render/src/scene.rs`,
  `crates/gf_render/src/gbuffer.rs`). Nothing in the repo does depth testing;
  the G-buffer has **six** targets since M11.4 (albedo, normal, depth,
  material, emissive, shadow).
- `Projection25` (`crates/gf_world/src/projection.rs`) is an oblique shear with
  no yaw; `unproject_at` rebuilds world position from a screen point and the
  depth value, and `lighting.wgsl` already implements the same formula.
- `Transform25` has no rotation; there is no mesh component, no mesh asset and
  no `gltf` dependency.
- `LightKind` is `Ambient | Point` only; the directional key light of
  architecture §7.4 is not built (`crates/gf_world/src/components.rs`).
- `RenderWorld` carries tile layers, painted layers, sprites, lights, settings
  and free glyphs; it has no mesh list.
- Glyph materials are at format v2; the CPU and GPU glyphize rules hardcode
  foreground alpha to 255.

## Decision

**Fixed-angle orthographic meshes are allowed.** The non-goal becomes: no free
camera, no skeletal animation. Meshes are static or per-frame posed triangle
geometry under the existing fixed-angle `Projection25`, drawn by a `MeshPass`
that writes the same six G-buffer targets as the scene pass.

The specifics (settled with the author, 2026-12-16):

1. **Scope (D1).** Meshes yes; free camera no; skeletal animation no. Fish
   animation is a vertex-shader wiggle; the fisher is rigid parts.
2. **Camera yaw (D2).** Yaw 0 for F1–F5. At yaw 0 an ARPG pitch is preset data:
   `k_depth = sin p`, `k_height = cos p`, `depth_a = cos p`, `depth_b = −sin p`
   (52°: `0.788, 0.616, 0.616, −0.788`; determinant −1, a true rotation). A
   40° Path-of-Exile yaw stays a conditional slice; if cut, it also updates the
   editor viewport's `Projection25` use.
3. **Mesh data (D3).** Procedural builders in game code first. A `.glyphmesh`
   format with an offline `gf_cli mesh import` (glTF in the tool, never the
   runtime) later; the `gltf` crate then needs a `docs/deps.md` row.
4. **Animation (D4).** Vertex-shader wiggle; no skeletons.
5. **Water (D5).** Opaque G-buffer plus a post pass (`WaterPass`) that shades
   what is below the surface; no transparent surface blending.
6. **Depth testing (D6).** A depth-seed pass remaps the scene's `R32Float` sort
   key into a `Depth32Float` attachment; meshes depth-test against it and
   against the painted layers, which already write the same target with the
   same convention.
7. **Biome light.** `LightKind::Directional` and a two-tone (sky/ground)
   ambient term are added to the lighting pass; per-biome water settings are
   versioned RON, applied by the game through a game-side `BiomeLook` (no
   engine-side per-biome keying until a second game needs it).
8. **Shadows.** None for F1–F6. The mesh pass clears the shadow target to white
   (fully lit); a WaterPass retrofit (darkening the bed near fish) is the
   fallback if playtests want grounding.
9. **Depth opacity.** Glyph material format v3 gains an opacity rule driven by
   the water pass's visibility target (`Rg8Unorm`: visibility + glint); the CPU
   reference and the GPU pass change in lockstep.
10. **Milestone.** The engine work is **M13** (M13a–h). The parked items
    (§8.5 procedural scene materials, height-field tile shadows) keep the M12
    label they already have in `docs/next-steps.md` §3.

## Consequences

- `docs/architecture.md` §1.3, §7 and §8 are updated; `docs/new-plan.md` is
  the plan of record for M13 and F1–F6.
- New engine surface: `Mesh25`/`Orientation25` components (`gf_world`),
  `MeshFile`/`MeshAsset`/loader (`gf_render`), `MeshPass` + depth-seed,
  `WaterPass`, `LightKind::Directional`, a `Rg8Unorm` visibility target, glyph
  material v3, scene format v3 (`WaterBody`, the directional light field).
- Meshes depth-test against tiles **and** painted layers for free (same depth
  target, same convention); sprites stay painter-sorted, so sprites remain
  flat UI-like props in fisch.
- The pass registry means the editor's scene view and play-in-editor render
  meshes without editor work.
- Follow-ups: glTF import (tools-only, deps.md row), the yaw slice, blob
  shadows, engine-side per-biome keying, and `.glyphmesh` authoring in the
  editor.
- Revisit when: a second game wants meshes under a different projection, or an
  artist asks for skeletal animation or a free camera — each of those reopens
  this ADR.
