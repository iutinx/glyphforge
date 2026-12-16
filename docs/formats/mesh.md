# Mesh files (`*.glyphmesh.ron`)

A mesh file is the geometry of a fixed-angle model (ADR 0009): a triangle
soup in the space of the world, drawn by the `MeshPass` with depth testing
against the G-buffer (`docs/architecture.md` 7.3, 8.3). The format is
versioned RON (`gf_render::mesh::MeshFile`), read through
`gf_assets::read_versioned` by `MeshLoader` in `gf_render`, watched like
the other asset files.

Positions are in **world units**: one unit is the `SUB` (256) sub-units of
a `Transform25`. A fish two and a half units long is two and a half units
long, the way the mockup (`docs/fisch_ascii_preview.html`) thinks of it.

## Fields (version 1)

| Field | Type | Required | Description |
|---|---|---|---|
| `version` | `u32` | yes | Format version (currently `1`). |
| `name` | `String` | no | Human-readable name, for the editor and the warnings. Default `""`. |
| `material` | `u32` | no | The material id the mesh is, as the G-buffer holds it (the index into the glyph material table). Default `0`, the placeholder material. A `Mesh25` component may override it. |
| `vertices` | `[MeshVertex]` | yes | The corners of the triangles. |
| `triangles` | `[u32]` | yes | Three indices a triangle, naming the vertices. |

A `MeshVertex` is:

| Field | Type | Required | Description |
|---|---|---|---|
| `position` | `(x: f32, y: f32, z: f32)` | yes | Where the corner is, in world units. |
| `normal` | `(x: f32, y: f32, z: f32)` | yes | Which way the surface faces there, a unit vector. |
| `colour` | `Rgba8` | yes | The colour of the corner, in sRGB. |
| `emissive` | `f32` | no | How much the corner glows, `0.0`..`1.0`. Default `0.0`. |

## Validation and fail-soft

The loader refuses a file whose version it does not know, and a file that
is not of this kind is refused with "not of this kind" (it has no
`vertices` or `triangles`). A file that parses but does not validate — an
index out of range, an unwhole number of triangles, or a corner that is not
a number — is not an error either: the loader logs one warning and hands
back the **placeholder cube** (`gf_render::mesh::unit_cube`), a one-unit
cube of the placeholder material, so a bad model shows up as a visible
cube instead of a hole or a crash (`docs/architecture.md` 1.4, 1.5).

## Example

```ron
(
    version: 1,
    name: "fish",
    material: 5,
    vertices: [
        (position: (x: -0.5, y: 0.0, z: 0.0), normal: (x: 0.0, y: 0.0, z: 1.0), colour: (r: 255, g: 180, b: 80, a: 255)),
        (position: (x: 0.5, y: 0.0, z: 0.0), normal: (x: 0.0, y: 0.0, z: 1.0), colour: (r: 255, g: 180, b: 80, a: 255), emissive: 0.2),
    ],
    triangles: [0, 1, 0],
)
```

## Changelog

- **Version 1:** initial format (`version`, `name`, `material`, `vertices`
  with `position`/`normal`/`colour`/`emissive`, `triangles`).
