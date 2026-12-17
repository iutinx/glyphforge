# Water settings files (`*.water.ron`)

The look of a body of water (ADR 0009, the water of M13f). The file is
versioned RON (`gf_world::settings::WaterSettings`), read through
`gf_assets::read_versioned` by `WaterSettingsLoader`, and it is a
**resource of the world** — a game sets the one of the biome it is on and
the extract copies it into the render world each frame, the way the
graphics settings do (`docs/architecture.md` 8.4.2). It never takes part
in the simulation: a test holds the state hash to that.

The schema is the mockup's water keys (`docs/fisch_ascii_preview.html`,
the `kA`, `kV`, `water`, `sparkle`, `foam`, `mist`, `skyR`, `waterEmit` of
`BIOMES`), so a biome of the game is a file and not code.

## Fields (version 1)

| Field | Type | Default | Description |
|---|---|---|---|
| `version` | `u32` | yes | Format version (`1`). |
| `absorption_k` | `f32` | `0.5` | How much the water absorbs over a unit of path (`kA`): `1 - e^(-kA·path)` of the colour becomes the water's own. |
| `visibility_k` | `f32` | `0.32` | How fast the visibility falls over a unit of path (`kV`); the glyphize scales a cell's opacity by `e^(-kV·path)`. |
| `water_colour` | `Rgba8` | teal | The colour the water absorbs toward, in sRGB. |
| `exemption` | `Option<(material, factor)>` | `None` | A material that absorbs less than the rest: the fish of the fisch plan takes `0.45`, so a model stays readable at depth. |
| `glint_colour` | `Rgba8` | warm white | The colour of the sparkle glints. |
| `caustics` | `f32` | `0.0` | How strong the caustics are on the bed (`0.0` is off). |
| `sparkle` | `f32` | `0.0` | How strong the sparkle glints are (`0.0` is off). |
| `foam` | `f32` | `0.0` | How strong the shoreline foam is (`0.0` is off). |
| `mist` | `f32` | `0.0` | How much mist hangs over the water (`0.0` is off). |
| `mist_colour` | `Rgba8` | white | What colour the mist is. |
| `sky_reflection` | `Rgba8` | dawn | The colour of the sky the surface reflects. |
| `sky_reflection_amount` | `f32` | `0.0` | How much of the sky the surface reflects, out of one. |
| `water_emit` | `f32` | `0.0` | How much the water itself glows (`0.0` is off). |
| `bed_material` | `Option<u32>` | `None` | Which material is the bed, for the caustics. |

Every field has a default, so a file may say only what it wants to differ
on; the fields a version does not know are a warning in a development
build and an error in the continuous integration.

## Example

The pond of `games/fisch`, which is the mockup's pond water with the fish
exempt from half of the absorption:

```ron
(
    version: 1,
    absorption_k: 0.5,
    visibility_k: 0.32,
    water_colour: (r: 47, g: 163, b: 179, a: 255),
    exemption: Some((material: 5, factor: 0.45)),
    glint_colour: (r: 255, g: 240, b: 200, a: 255),
    sky_reflection: (r: 255, g: 227, b: 189, a: 255),
)
```

## Changelog

- **Version 1 (M13f1):** the format. The pass of M13f1 reads `absorption_k`,
  `visibility_k`, `water_colour` and `exemption`; the rest is the look of
  M13f2 (the caustics, the foam, the glints, the ripples, the mist and the
  sky reflection), which is why they are in the file already.
