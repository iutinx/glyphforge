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

## The axes of a model

The model is drawn at the place of its entity, turned by the yaw and the
pitch of the entity, and the wiggle of the vertex stage runs along the
body. The convention of the three is the one the mockup uses, so a model
built by the builders of a game looks the way the mockup looks:

- the **body** runs along the local `x`, the **head at +x**;
- the **girth** is the local `y`, and the **height** the local `z`;
- the **wiggle** swings the body along the local `y`, with an amplitude
  that is zero at the head and one at the tail.

A rigid model — the fisher, a dock, a rod — has a wiggle of zero and does
not move.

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

A model whose mesh is not loaded at all is not drawn, with one warning for
it, not one every frame: the store of the meshes says so once, the way the
tilesets and the sheets do.

## How the meshes are drawn

The meshes share **one** vertex buffer and **one** index buffer, and a
draw names the range of a mesh in them (the way the sheets share one
texture). The index of a mesh is its own, from zero: the corners of a mesh
are moved by the place of the mesh in the shared buffer, so the indices
land on the right corners and a draw names no base corner.

The depth of a model sorts against the tiles and the painted layers by the
same value they write: the depth-seed pass remaps the G-buffer's depth
into the hardware depth attachment, and the model writes the same number
to the clip z (`docs/architecture.md` 8.3).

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
