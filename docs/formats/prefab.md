# Prefab files (`*.prefab.ron`)

Versioned RON description of a reusable entity blueprint (docs/architecture.md 11.2, 11.3).

## Schema (version 1)

```ron
(
    version: 1,
    name: "crate_prop",
    root: (
        transform: Some((position: (x: 0, y: 0), height: 0)),
        collider: Some((half: (x: 128, y: 128))),
    ),
)
```

## Changelog

- **v1**: Initial schema (`name`, `root` `EntityBlueprint`).
