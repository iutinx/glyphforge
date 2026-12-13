# UI theme format (`*.theme.ron`)

Versioned RON asset loaded by `gf_ui::ThemeLoader` (`docs/architecture.md` §10.4).

## Schema (v1)

- `version`: `u32` (`1`).
- `palette`: `BTreeMap<String, String>` of `#RRGGBB` / `#RRGGBBAA` hex colors (`bg`, `fg`, `accent`, `muted`, `warn`, `danger`, `shadow`).
- `box_styles`: `BTreeMap<String, BoxGlyphs>` (`single`, `double`, `rounded`, `ascii`).
- `selection_marker`: `char` (default `'>'`).
- `panel_border`: `String` key into `box_styles`.
- `panel_backplate`: `Opaque(palette_key)` | `Scrim(color: palette_key, alpha: u8)` | `Clear`.
- `panel_shadow`: `bool`.
- `fallback_ascii`: `bool` (when `true`, falls back to `"ascii"` if the font atlas lacks any border glyph).
- `protected`: `bool` (when `true`, tags UI cells with `CellFlags::PROTECTED`).
