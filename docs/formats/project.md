# Project files (`project.ron`)

The manifest of a project (docs/architecture.md 13.10). It is not an asset:
it is read by the tools and by the editor before they know what the game is,
and by the game to find the scene it starts in.

```ron
(
    version: 1,
    name: "ruins_outpost",
    engine_version: "0.1.0",
    startup_scene: "scenes/ruins_outpost.scene.ron",
    layers: (world_cell_px: (6, 12), ui_cell_px: (10, 20)),
    platform: (window_width: 1280, window_height: 720, fullscreen: false),
)
```

## Fields

| Field | Meaning |
|-------|---------|
| `version` | The version of the format. Version 1 is the first. |
| `name` | The name of the game. Required. |
| `engine_version` | The version of the engine the project was made with. The editor reports a mismatch and offers to migrate. |
| `startup_scene` | The scene the game starts in, relative to `assets/`. Required, and may be empty for a data-only project (the editor working on scenes and materials, with no game). |
| `layers.world_cell_px` | The cell size of the world layer, in logical points (docs/architecture.md 8.7). Default `(6, 12)`. |
| `layers.ui_cell_px` | The cell size of the UI layer, in logical points. Default `(10, 20)`. |
| `platform.window_width` | The window width, in logical points. Default `1280`. |
| `platform.window_height` | The window height, in logical points. Default `720`. |
| `platform.fullscreen` | Whether the game starts fullscreen. Default `false`. |

## Where it is read

- `gf_assetc validate` reads it and checks that the startup scene is in
  `assets/`.
- `gf_cli new` writes it, from the same model the editor uses.
- A game reads it to find `startup_scene` and its window settings. The file
  is at the root of the project, beside `assets/`, and the game looks for it
  in the directory it runs in and beside the executable (the bundle of a
  packaged game).

## Versioning

Version 1 has no migrations yet. A step is added to
`gf_assets::project::PROJECT_MIGRATIONS` when the shape of the file changes,
and a project of a version the engine does not know is refused with the
version it found (docs/architecture.md 11.3).