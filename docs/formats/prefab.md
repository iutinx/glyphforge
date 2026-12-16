# Prefab files (`*.prefab.ron`)

Versioned RON description of a reusable entity blueprint (docs/architecture.md 11.2, 11.3).
A prefab is one entity and the things it carries, and it follows the schema
of the scene file ([scene.md](scene.md)): the same `EntityBlueprint`, field
for field.

## Schema (version 2)

```ron
(
    version: 2,
    name: "crate_prop",
    root: (
        transform: Some((position: (x: 0, y: 0), height: 0)),
        collider: Some((half: (x: 128, y: 128))),
    ),
)
```

## Changelog

- **v2**: the mesh and the orientation of the root entity, the fields the
  scene format gained in the same bump (ADR 0009). A file of version 1 is a
  file of version 2 that does not say them, and the migration step moves
  the version and keeps the data.
- **v1**: Initial schema (`name`, `root` `EntityBlueprint`).
