# ADR 0003: The fonts, and the bitmap atlas
- Status: Accepted
- Date: 2026-12-08

## Context

Decision D15 of architecture.md section 2 asks for a "bitmap atlas per cell
size, optional SDF mode", and marks it *Proposed*. Section 9.9 asks for the
atlas to be baked offline by `gf_fontbake`, with a rasteriser crate such as
`fontdue` or `ab_glyph`, and with fonts that permit redistribution and are
never taken from the system.

Milestone 1 has to bake the first atlas, and that forces the decisions:

- **Which fonts.** The engine draws a world as characters, so it needs a
  monospaced font with good coverage of the drawing characters (box
  drawing, block elements, braille) and of the Latin and Cyrillic
  letters. The glyphs are stamped into cells of six by twelve pixels,
  so the font has to be narrow.
- **How the atlas is laid out.** The GPU reads the atlas as a texture
  (appendix B): the glyphs are laid out in a grid of cells, and the
  shader works out the cell and the pixel inside it. That fixes the
  layout of the image, and with it the fact that the pixels of a glyph
  are a row apart, not together.
- **How the glyphs are placed in their cell.** The cell is a fixed size,
  and the font has its own metrics. The two have to agree, or the
  glyphs are cut off or float in the cell.
- **Whether the atlas holds a description of the glyphs** — the shape
  features the shape-matching mode of the glyphize compares
  (section 9.3).

Constraints:

- The fonts must be redistributable, and their licences recorded.
- The bake must be the same on every machine, or the goldens are worth
  nothing (section 15.2).
- No GPU or window crate may reach the runtime crates, and the bake is a
  tool, so it may use anything.

Options considered:

1. **Iosevka and Unifont.** Iosevka is a narrow, high-coverage
   monospaced family under the OFL; Unifont is the bitmap font under the
   GPL with a font embedding exception, and under the OFL as well, and it
   has every character there is. Chosen.
2. **One font only.** Simpler to bake and to licence. Rejected: no
   single OFL font has both the drawing characters and a design that
   works at six pixels.
3. **A bitmap font of the engine's own design.** The best possible fit
   for the cell, and the only way to have a look of our own. Rejected
   for now: it is a drawing project of its own, and the spikes need a
   look to judge before that effort is worth spending.
4. **SDF atlases.** One atlas for every cell size, smooth when scaled.
   Rejected for now: the cells are drawn at their own size, so a bitmap
   atlas is both simpler and sharper where it matters. The choice stays
   open (D15 keeps SDF as an option).

## Decision

**The fonts.** Iosevka Term 34.9.2 is the primary font; GNU Unifont
18.0.02 is the fallback, used for the characters Iosevka does not have.
Both are bundled unmodified in `assets/fonts/`, with their licences and
their SHA-256 sums in `assets/fonts/LICENSES.md`. The engine never takes
a font from the system.

**The rasteriser.** `ab_glyph` 0.2.32. The baker draws the outlines of
the font itself; the hints of the font are not used, so the unhinted
package of Iosevka is the one that is bundled.

**The atlas.** One atlas per cell size and weight, as an `R8` image of
cells laid out in a grid, so that the GPU can find a glyph with a
multiply and an add (appendix B). Four cell sizes are baked: 6x12 and
12x24 for the world, 10x20 and 20x40 for the interface, each in the
regular and the bold weight, because the `BOLD` flag of a cell picks the
other atlas.

**The file.** Each atlas is three files: the image, the atlas file in RON
(the layout, the characters and where they are, the version of the
format) and the descriptor blob, which is the plain bytes of the shape
features of every glyph, because the GPU uploads them as they are
(section 9.3).

**The placement of a glyph.** The glyphs fill the width of the cell: the
advance of the font is the width of the cell, so the glyphs tile without
a gap. The font's line box is then centred in the cell, so that what
does not fit is cut off equally at the top and at the bottom. Iosevka's
line box is a quarter taller than its em, so a cell of one em has to cut
something; cutting the ascenders and the descenders equally is fairer
than cutting one of them entirely.

**The descriptors.** The coverage of a glyph, downsampled to four by
eight, the mean of that coverage, and the direction the coverage grows
in. The downsampling weighs every pixel by how much of it the sample
holds, so a cell of six pixels, whose samples are one and a half pixels
wide, is sampled exactly and not approximately.

## Consequences

- The atlas of a cell size is a few tens of kilobytes, and the fonts are
  about twenty megabytes. Both are in the repository.
- The bake is deterministic: the same fonts and the same code give the
  same bytes, and the goldens in the baker check it.
- The pixels of a glyph are a row apart in the atlas, so the coverage
  of a glyph is read one pixel at a time. The trait that gives the
  rasteriser its coverage was changed to match, because a baked atlas
  cannot give a glyph's pixels as one block.
- The look of the engine is the look of Iosevka Term. If the spikes
  (S1, S3) say the glyphs are too thin or too wide for the cells, the
  answer is another font or another cell size, not a change of the
  baker.
- A font of the engine's own design stays on the table, and the atlas
  layout, the placement rule and the descriptors do not change when it
  arrives: only the fonts do.
