# The fonts

The engine draws with two fonts. They are bundled here, unmodified, and
the engine never takes a font from the system
(docs/architecture.md 9.9, 19.3).

| File | Font | SHA-256 |
|---|---|---|
| `iosevka_term_regular.ttf` | Iosevka Term 34.9.2, regular | `2a10db4b51673b5775f01baddd62ea80434b0db6b01e66049f57215d537a9925` |
| `iosevka_term_bold.ttf` | Iosevka Term 34.9.2, bold | `8cabf6cf8bd3be7a9008fcfabb9f97422493195f106793da65837dca5a3e663c` |
| `unifont_18.0.02.otf` | GNU Unifont 18.0.02 | `0ff8da810d395c4211187c4a2dcb5e0daf93a97e175ffc68f1a96d99d622a8e7` |

## Iosevka Term

The primary font: the glyphs the world is drawn with.

- **Version:** 34.9.2, released on 26 November 2026.
- **Licence:** SIL Open Font License 1.1. The full text is in
  `iosevka_license.md`, as the licence asks for it to travel with every
  copy.
- **Source:** <https://github.com/be5invis/Iosevka/releases/tag/v34.9.2>
- **Taken from:** `PkgTTF-Unhinted-IosevkaTerm-34.9.2.zip`, whose SHA-256
  is `f5f5bbe06f693fb95528b30de32349b6d16e6434e950f43d5d6659d1f9ee27c0`
  — the hash Iosevka publishes for that package, and the hash GitHub
  publishes for the download.

The Term family is the one made for terminals: its glyphs are half an em
wide, so a cell of six pixels holds a glyph of six pixels. The unhinted
package is the one used, because the baker draws the outlines itself and
never applies the hints of the font.

## GNU Unifont

The fallback font: the characters Iosevka does not have.

- **Version:** 18.0.02, released on 30 November 2026.
- **Licence:** two of them, and either may be used.
  - The GNU General Public License, version 2, with the font embedding
    exception. The text is in `unifont_gpl.txt`.
  - The SIL Open Font License, version 1.1. The text is in
    `unifont_ofl.txt`.

The two texts are the ones of the distribution, with the line endings
made into the LF the repository uses everywhere else. The fonts
themselves are the bytes of the distribution, untouched.
- **Source:** <https://unifoundry.com/pub/unifont/unifont-18.0.02/>

Unifont is a bitmap design of sixteen pixels, so it is crisp at the
larger cell sizes and soft at the smaller ones. That is why it is the
fallback and not the primary. It is the only font that has every
character: the braille patterns, the box drawing and the block elements
are all there.

## If a font is ever changed

The fonts here are unmodified, so the rules about reserved font names do
not bite. They would if a font were ever subset or edited:

- Unifont reserves the name **Unifont**.
- Iosevka's licence names no reserved font name after its copyright
  notice, but the family is **Iosevka**, and a change would have to say
  so.

The bake records which font every glyph came from, so it is always
clear which font a glyph belongs to.
