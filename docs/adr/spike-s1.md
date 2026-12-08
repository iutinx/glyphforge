# Spike S1 — does glyphize look good?

The risk spike of architecture.md §18. The question:

> Does glyphize look good (reference-quality) from 2.5D layers?

**Status: in progress.** The slices S1a, S1b, S1c and S1d are done; the tuning
and the verdict (S1e), and the camera against the shimmer (S8) are not.

The code of the spike is in `spikes/glyphize_s1` and is throwaway: it is not in
the crate graph of the engine, CI does not test it, and it will be deleted when
the spike is over. This file is what survives.

## What was built

A small 2.5D scene — a plain with grass, a pool, a stone, a wall with lit
windows, and the sky above it — drawn by a fragment shader into the five
G-buffer targets of architecture.md §8.3 (albedo, normal, depth, material,
emissive). A compute pass, one thread per cell, turns the G-buffer into cells
(§9.1, §9.2), and the present pass of the engine draws them.

The scene is procedural, so the camera can pan over it and the world can be
looked at from anywhere. The materials are data (§9.5), and the ramps, the
edge sets and the colour rules are all in the material table.

The pictures of the slices are in `spikes/glyphize_s1/pictures`.

## S1a — the plumbing

One ramp, mode A, for the whole world.

![mode A with one ramp](../spikes/glyphize_s1/pictures/s1a-mode-a-one-ramp.png)

**What it shows.** The sky is sparse dots, the grass is a field of colons, and
the lit windows of the wall are the only bright thing in the picture.

**What it settles.** The ramp tells the *brightness* of a cell and nothing
else. A shape is there because it is shaded (the stone) or because it is lit
(the windows) — not because of its outline. The pass is O(pixels of the
block), and the cost of a cell is its upload: the world of sixty-five
thousand cells is a megabyte a frame.

## S1b — the materials

The material table of §9.5, written out: a ramp of its own for each material,
how much brighter the glyph is than the scene, how much darker the background
is, and how much of the colour of the scene the glyph keeps. The material of a
cell is the one most of its block is made of.

![the materials](../spikes/glyphize_s1/pictures/s1b-materials.png)

**What it shows.** The sky is a smooth gradient, the grass is a fine field of
dots, the wall reads as a building with its windows lit, and the pool is a
flat blue. The stone is the only shape, and it is there because of its
shading.

**What it settles.** The materials make more difference than the mode does.
A scene with a good material table reads even when the glyphize is the
cheapest one there is.

## S1c — the edge-aware ramp

Mode B of §9.3: the edge of a cell is the gradient of the brightness over the
block, the share of the block that is not the material of the cell, and the
step in the depth over it. The direction of the edge is the gradient turned by
a quarter, bucketed into four.

![mode B, the edges](../spikes/glyphize_s1/pictures/s1c-mode-b-edges.png)

**What it shows.** The stone has a silhouette. The wall has edges down its
sides. The pool has a boundary.

**What it settles.** The edge of a shape is worth more than a better ramp:
the difference between a smudge and a shape is a handful of edge glyphs and a
Sobel operator.

**What it does not settle.** The edges are too eager on the wall — the windows
get diagonals in them. The threshold and the weights are knobs, and the tuning
pass (S1e) is where they are turned.

## S1d — the shape matching

Mode C of §9.3. Every glyph of the atlas has a descriptor the baker wrote
down: a coverage grid of four by eight, the mean of it, and the direction the
coverage grows in (`desc_*.bin`). The block of a cell is downsampled to the
same grid, and every candidate of the material is scored against it — how close
its mean is to the mean of the block, how close its coverage is to the
brightness of the block, and how close the direction its coverage grows in is
to the direction the brightness of the block grows in. The weights are the ones
of the material.

The modes are data too: a material has a mode of its own, and the materials
that have no opinion take the global default.

![mode B, the edges only](../spikes/glyphize_s1/pictures/s1d-mode-b.png)

![mode C, the shape matching](../spikes/glyphize_s1/pictures/s1d-mode-c.png)

![mode C with the edges over it](../spikes/glyphize_s1/pictures/s1d-mode-c-with-edges.png)

**What it shows.** Mode B on its own gives the stone a silhouette and the pool
a boundary, but the inside of both is flat. Mode C on its own gives the inside
a texture — the pool is a field of dots, the lit windows are at-signs — and the
silhouette is gone. Mode C with the edges laid over it has both: the stone is
a shape with marks in it, and the pool is a pool with a rim.

![the modes of the materials, with the edges](../spikes/glyphize_s1/pictures/s1d-mix-with-edges.png)

**What it settles.** The three modes are not rivals — they answer three
different questions. **The ramp answers "how bright is this cell", the edges
answer "where is the outline of this shape", and the shape matching answers
"what is the texture of this cell".** A picture that reads needs the outline
*and* the texture, so the engine's glyphize needs the shape matching **and**
the edges, and they are not the same mode: the edges have to be able to win
over the matched glyph. In §9.3 the modes are a per-material choice, and this
slice says that choice is not exclusive — the edge overlay is its own switch,
per material or global.

**What it costs.** The matching is O(candidates × 32 samples) a cell, and the
descriptors are a buffer of 48 bytes a glyph. The candidates are what keep it
bounded: the grass has seven of them, the stone ten.

**What it does not settle.** The weights are untuned — every material has the
same ones so far, and the candidate lists are the first guess. The matching
also loses the *strength* of an edge: a cell that is half in shadow and half
in light is matched against the brightness, and the edge term only knows the
direction. The tuning pass (S1e) is where these are turned.

## S1e — the tuning, and the verdict

The scene of the spike is lit *after* it is drawn: the scene pass writes what
the world is made of — the colour of it, the normal of it, how far away it is,
what glows — and a shade pass turns that into light. That is the way the
engine will do it (§8.3, §8.9), and it is the only way to see what the
packing of a normal costs.

![the world before the glyphize, with the normal of eight bits](../spikes/glyphize_s1/pictures/s1e-lit-normal8.png)

### The normal of the G-buffer — the question of §8.3

`Rgba8Unorm` with the normal in three numbers, or `Rg16Float` with the normal
folded into two numbers (octahedral). Both are four bytes a pixel. The spike
renders the world both ways and measures the banding: the stone is round, so
its shading is a smooth curve, and a normal of too few bits turns that curve
into steps.

| The normal | The steps of the stone's shading | The biggest jump | The difference from the sixteen-bit picture |
|---|---|---|---|
| four bits (the control) | 15 | 8 levels | 12 levels |
| eight bits | 60 | 1 level | 1 level |
| sixteen bits, octahedral | 60 | 1 level | — |

**The answer: the format does not matter for the look.** The banding of an
eight-bit normal is under the resolution of an eight-bit picture: the two
worlds differ by at most one level, in nine cells in ten the same, and
nowhere is there a band to see. The control is what makes the answer
trustworthy — with four bits the stone drops to fifteen steps with jumps of
eight levels, so the probe can see banding, and there is none at eight.

The engine should therefore take **`Rgba8Unorm` with three numbers**: the same
bandwidth as the octahedral one, and no folding and no unpacking to pay for.
The only reason to want the sixteen-bit one is a pipeline that keeps more
precision than eight bits a channel — the lighting of a deferred renderer on
a high-dynamic-range surface — and the spike has no such pipeline.

### The supersample — the question of O17

The G-buffer at twice the resolution changes **nine cells in ten** not at all,
and the ones that change are the ones at the edge of a shape. The difference
is not there to be seen.

**The answer: the supersample factor is one.** A cell of twelve by twenty-four
pixels is two hundred and eighty-eight samples of the world, and the matching
and the edges have more than enough to work with. The resolution of the
G-buffer is the scene pass's business — a real game has geometry that needs
the antialiasing — and not the glyphize's.

![the supersample at one](../spikes/glyphize_s1/pictures/s1e-supersample1.png)

### The instrument

The tuning needs an eye and a hand, so the spike has a window: the arrows
pan the world, `1`, `2` and `3` are the three modes for every material, `0`
is the modes of the materials as they are written, `e` lays the edges over the
glyph, and the brackets and the punctuation turn the knobs. Every setting is
written to the log when it is turned, so the picture and the settings that
made it are one thing.

### The verdict

<!-- The verdict of the author, after the tuning session. -->

## Still to come

- **S1e** — the tuning, and the verdict: the author judges the pictures, and
  the ADR records the mode, the settings and the look decisions. The probes it
  owes an answer on: the supersample factor (O17 says 2) and the format of the
  normal (§8.3 leaves it open).
- **S8** — the camera against the shimmer, in the same spike (§7.5, §9.6):
  `CameraSnap::None`, `ToCell` and the hybrid, and the default that is chosen
  (O16). The hysteresis (`cells.world.prev`) lands here as well: it only does
  anything across frames.
- **The close-out**: the spike is on a branch that is never merged, so the ADRs
  and the pictures they point at have to be carried over to the engine's line
  by hand, before the spike is deleted.
