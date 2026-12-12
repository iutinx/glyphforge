# Glyph set files (`*.glyphset.ron`)

A glyph set file lists the Unicode characters that a font bake includes
and that a cell layer can draw (docs/architecture.md 9.9). The format is
versioned RON (`gf_cellgrid::glyph_set::GlyphSetFile`), read through
`gf_assets::read_versioned`.

## The order rule

**File order is atlas order.** The baker (`gf_fontbake`) assigns atlas
indices in the order the entries appear in `entries`, with the first
character of the first entry (space `' '`) taking index `0`.

`GlyphSet::characters()` returns the characters in this authored order
(first occurrence wins if a character appears twice), while
`GlyphSet::iter()` iterates by code-point order. Keeping Cyrillic after
Braille in `default.glyphset.ron` preserves the existing atlas numbering
even though Cyrillic has lower Unicode code points.

## Fields (version 1)

| Field | Type | Required | Description |
|---|---|---|---|
| `version` | `u32` | yes | Format version (`1`). |
| `fallback` | `Option<char>` | no | Character drawn for glyphs missing from the set (e.g. `Some('?')`). |
| `entries` | `Vec<GlyphSetEntry>` | yes | Ordered list of `Range` or `Chars` entries. |

Each entry in `entries` is either:

- `Range(name: String, start: char, end: char, tags: Vec<String>)` — inclusive code-point range (`tags` is optional, defaults to `[]`). A backwards range (`end < start`) is empty.
- `Chars(name: String, chars: String, tags: Vec<String>)` — explicit characters given as one string (`tags` is optional, defaults to `[]`).

## Example

```ron
(
    version: 1,
    fallback: Some('?'),
    entries: [
        Range(name: "ascii", start: ' ', end: '~'),
        Range(name: "box drawing", start: '\u{2500}', end: '\u{257f}'),
        Range(name: "block elements", start: '\u{2580}', end: '\u{259f}'),
        Range(name: "braille", start: '\u{2800}', end: '\u{28ff}'),
        Range(name: "cyrillic", start: '\u{0401}', end: '\u{0451}'),
    ],
)
```

## Changelog

- **Version 1:** initial format (`version`, `fallback`, `entries`). Migration chain is empty.
