# Palette files (`*.palette.ron`)

A palette file defines a bounded list of up to 32 sRGB colors used for
optional glyphize color quantization (`gf_cellgrid::palette::PaletteFile`).

## Fields (version 1)

| Field | Type | Required | Description |
|---|---|---|---|
| `version` | `u32` | yes | Format version (`1`). |
| `id` | `String` | yes | Unique palette identifier. |
| `colors` | `Vec<Rgba8>` | yes | Up to 32 sRGB palette entries. |

## Changelog

- **Version 1:** initial format (`version`, `id`, `colors`). Migration chain is empty.
