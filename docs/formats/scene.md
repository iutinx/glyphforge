# Scene files (`*.scene.ron`)

Versioned RON description of a 2.5D scene (docs/architecture.md 11.2, 11.3).

## Schema (version 1)

```ron
(
    version: 1,
    name: "ruins_outpost",
    entities: [
        (
            name: Some("player"),
            transform: Some((position: (x: 512, y: 256), height: 0)),
            collider: Some((half: (x: 128, y: 128))),
        ),
        (
            name: Some("torch"),
            transform: Some((position: (x: 1024, y: 512), height: 64)),
            light: Some((kind: Point, radius: 1024, intensity: 220, colour: (r: 255, g: 180, b: 90, a: 255))),
        ),
    ],
)
```

## Changelog

- **v1**: Initial schema (`name`, `entities` with optional `name`, `sim_id`, `transform`, `sprite`, `tile_layer`, `material`, `light`, `collider`, `camera`).
