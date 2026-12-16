# Scene files (`*.scene.ron`)

Versioned RON description of a 2.5D scene (docs/architecture.md 11.2, 11.3).
The scene is the world of a game: the camera, the layers of tiles, the
sprites, the painted layers, the models, the water, the lights and the
collision.

## Schema (version 3)

```ron
(
    version: 3,
    name: "pond",
    entities: [
        (
            name: Some("camera"),
            transform: Some((position: (x: 1280, y: 768), height: 0)),
            camera: Some((
                position: (x: 1280, y: 768),
                height: 0,
                zoom: 1.0,
                follow: None,
                smoothing: 8.0,
                snap: ToQuarter,
            )),
        ),
        (
            name: Some("courtyard"),
            transform: Some((position: (x: 0, y: 0), height: 0)),
            tile_layer: Some((
                tileset: "tilesets/ruins.ron",
                columns: 16,
                height: 0,
                tiles: [5, 5, 5, 1, 1, 1],
            )),
        ),
        (
            name: Some("fisher"),
            transform: Some((position: (x: 512, y: 1024), height: 0)),
            orientation: Some((yaw: 64, pitch: 0)),
            mesh: Some((
                mesh: "meshes/fisher.glyphmesh.ron",
                material: 5,
                wiggle: 0.0,
            )),
        ),
        (
            name: Some("pond"),
            transform: Some((position: (x: 0, y: 0), height: 0)),
            water_body: Some((level: 0, size: (x: 4096, y: 3072))),
        ),
        (
            name: Some("torch"),
            transform: Some((position: (x: 1024, y: 512), height: 64)),
            light: Some((kind: Point, radius: 512, intensity: 200, colour: (r: 255, g: 180, b: 90, a: 255))),
        ),
    ],
)
```

An entity is a list of the things it carries; every field is optional and
the entity is the empty one that says nothing:

| Field | Type | Holds |
|---|---|---|
| `name` | `String` | a label, for the editor. Not a simulation identity. |
| `sim_id` | `SimId` | the identity of the entity, when the file says it. |
| `transform` | `Transform25` | where it is, and how high. |
| `orientation` | `Orientation25` | which way a fixed-angle model faces: yaw and pitch, in sub-degrees (256 a degree). |
| `sprite` | `Sprite` | a picture of a sheet, and how big it is. |
| `mesh` | `Mesh25` | a fixed-angle model: the asset of the mesh, a material, a tint, a glow scale and a wiggle (ADR 0009). |
| `tile_layer` | `TileLayer` | a grid of tiles of a tileset. |
| `painted_layer` | `PaintedLayer` | a picture whose every pixel says what it is. |
| `material` | `Material` | the glyph material of the entity. |
| `light` | `Light25` | an ambient or point light; *where* it is, is the transform. |
| `water_body` | `WaterBody` | a body of water: the height of its surface and the region it covers. |
| `collider` | `Collider` | an axis-aligned box. |
| `camera` | `Camera25` | the camera that draws, and how it follows. |

An asset is named by the **path** of the file or by its id, and both read
as the same asset (docs/architecture.md 11.1).

A body of water is the surface and the region:

| Field | Type | Holds |
|---|---|---|
| `level` | `i32` | how high the surface stands above the ground, in sub-units. |
| `size` | `Vec2Fx` | how far it reaches to the right and ahead, in sub-units, from where the entity stands. |
| `tile_material` | `Option<u32>` | which tile material marks a tile as water inside the region. `None` is the whole region. |

The water is not drawn as a surface: the G-buffer is opaque, so the water
is a post pass that shades what is below the surface (ADR 0009, D5). The
pass is the water pass of M13f; the data is here so that the scene format
has one bump in M13.

## Changelog

- **v3**: the mesh, the orientation and the body of water of an entity
  (ADR 0009). A file of version 2 is a file of version 3 that does not say
  them, and the migration step moves the version and keeps the data.
- **v2**: the painted layer of an entity.
- **v1**: the initial schema (`name`, `entities` with optional `name`,
  `sim_id`, `transform`, `sprite`, `tile_layer`, `material`, `light`,
  `collider`, `camera`).

A prefab (`*.prefab.ron`) is one entity and follows the same schema; its
version is 2, which adds the mesh and the orientation.
